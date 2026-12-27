use crate::album_color::{Palette, extract_palette};
use image::{ImageFormat, ImageReader, Limits};
use std::{
    io::Cursor,
    marker::PhantomData,
    ptr,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::{
    Foundation::{AsyncStatus, EventRegistrationToken, IAsyncInfo, TypedEventHandler},
    Media::Control::{
        CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
        MediaPropertiesChangedEventArgs, PlaybackInfoChangedEventArgs,
    },
    Storage::Streams::DataReader,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::Interface,
};

const MAX_ENCODED: usize = 4 * 1024 * 1024;
const MAX_SIDE: u32 = 1024;
const MAX_ALLOC: u64 = 16 * 1024 * 1024;
const PALETTE_SIDE: usize = 64;
const READ_BUDGET: Duration = Duration::from_millis(1500);
const POLL_INTERVAL: Duration = Duration::from_secs(1);
const VALID_FOR: Duration = Duration::from_secs(5);
const FORCE_REFRESH: Duration = Duration::from_secs(10);
const TRACK_WAIT_BUDGET: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AlbumMediaError {
    NotActivated,
    Cancelled,
    Unavailable,
    Timeout,
    Stale,
    WaitingTrack,
    SessionChanged,
    PlaybackChanged,
    ArtworkLimit,
    InvalidArtwork,
    Stopped,
}

impl std::fmt::Display for AlbumMediaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Album Ambience unavailable: {self:?}")
    }
}
impl std::error::Error for AlbumMediaError {}

fn gate(explicit: bool, cancelled: &impl Fn() -> bool) -> Result<(), AlbumMediaError> {
    if !explicit {
        return Err(AlbumMediaError::NotActivated);
    }
    if cancelled() {
        return Err(AlbumMediaError::Cancelled);
    }
    Ok(())
}

fn spotify(source: &str) -> bool {
    // Conservative candidate native Windows source IDs. Never inspect
    // browser media or a similarly named arbitrary process. Verify on the
    // user-present machine; unknown IDs fail closed instead of guessing.
    source.eq_ignore_ascii_case("Spotify.exe")
        || source.eq_ignore_ascii_case("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify")
}

fn local_console() -> Result<(), AlbumMediaError> {
    use windows_sys::Win32::System::{
        RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId},
        Threading::GetCurrentProcessId,
    };
    let active = unsafe { WTSGetActiveConsoleSessionId() };
    let mut ours = u32::MAX;
    if active == 0
        || active == u32::MAX
        || unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut ours) } == 0
        || active != ours
    {
        return Err(AlbumMediaError::Unavailable);
    }
    Ok(())
}

struct Apartment(PhantomData<Rc<()>>);
impl Apartment {
    fn new() -> Result<Self, AlbumMediaError> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| AlbumMediaError::Unavailable)?;
        Ok(Self(PhantomData))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

// WinRT async calls are polled with a common deadline; no blocking .get()
// before completion. On cancel/deadline request cancellation, then release.
// WinRT itself owns provider operations and may still finish after cancellation;
// RustRGB never uses late results.
fn wait(
    info: &IAsyncInfo,
    deadline: Instant,
    cancelled: &impl Fn() -> bool,
) -> Result<(), AlbumMediaError> {
    loop {
        if cancelled() {
            let _ = info.Cancel();
            return Err(AlbumMediaError::Cancelled);
        }
        if Instant::now() >= deadline {
            let _ = info.Cancel();
            return Err(AlbumMediaError::Timeout);
        }
        match info.Status().map_err(|_| AlbumMediaError::Unavailable)? {
            AsyncStatus::Completed => {
                if cancelled() {
                    let _ = info.Cancel();
                    return Err(AlbumMediaError::Cancelled);
                }
                return Ok(());
            }
            AsyncStatus::Started => thread::sleep(Duration::from_millis(10)),
            _ => return Err(AlbumMediaError::Unavailable),
        }
    }
}

fn awaited<T: windows::core::RuntimeType + 'static>(
    op: windows::Foundation::IAsyncOperation<T>,
    deadline: Instant,
    cancelled: &impl Fn() -> bool,
) -> Result<T, AlbumMediaError> {
    let info: IAsyncInfo = op.cast().map_err(|_| AlbumMediaError::Unavailable)?;
    wait(&info, deadline, cancelled)?;
    let result = op.GetResults().map_err(|_| AlbumMediaError::Unavailable);
    let _ = info.Close();
    gate(true, cancelled)?;
    result
}

struct Bytes(Vec<u8>);
impl Drop for Bytes {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            unsafe { ptr::write_volatile(byte, 0) };
        }
    }
}

fn checked_dimensions(width: u32, height: u32) -> Result<(usize, usize), AlbumMediaError> {
    if width == 0
        || height == 0
        || width > MAX_SIDE
        || height > MAX_SIDE
        || (width as u64) * (height as u64) * 4 > MAX_ALLOC
    {
        return Err(AlbumMediaError::ArtworkLimit);
    }
    Ok((width as usize, height as usize))
}

fn cover_size(size: u64) -> Result<Option<usize>, AlbumMediaError> {
    if size == 0 {
        return Ok(None);
    }
    if size > MAX_ENCODED as u64 {
        return Err(AlbumMediaError::ArtworkLimit);
    }
    Ok(Some(size as usize))
}

fn image_format(bytes: &[u8]) -> Result<ImageFormat, AlbumMediaError> {
    if bytes.is_empty() || bytes.len() > MAX_ENCODED {
        return Err(AlbumMediaError::ArtworkLimit);
    }
    match image::guess_format(bytes).ok() {
        Some(ImageFormat::Png) => Ok(ImageFormat::Png),
        Some(ImageFormat::Jpeg) => Ok(ImageFormat::Jpeg),
        _ => Err(AlbumMediaError::InvalidArtwork),
    }
}

fn downsample(rgb: &[u8], w: usize, h: usize) -> Result<Palette, AlbumMediaError> {
    if w == 0 || h == 0 || w > MAX_SIDE as usize || h > MAX_SIDE as usize || rgb.len() != w * h * 3
    {
        return Err(AlbumMediaError::ArtworkLimit);
    }
    let tw = w.min(PALETTE_SIDE);
    let th = h.min(PALETTE_SIDE);
    let mut small = Vec::with_capacity(tw * th);
    for y in 0..th {
        for x in 0..tw {
            let (x0, x1, y0, y1) = (x * w / tw, (x + 1) * w / tw, y * h / th, (y + 1) * h / th);
            let mut sums = [0u32; 3];
            let mut count = 0;
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let i = (yy * w + xx) * 3;
                    for c in 0..3 {
                        sums[c] += rgb[i + c] as u32;
                    }
                    count += 1;
                }
            }
            small.push(sums.map(|v| ((v + count / 2) / count) as u8));
        }
    }
    let result = extract_palette(&small, tw, th).map_err(|_| AlbumMediaError::InvalidArtwork);
    for rgb in &mut small {
        for byte in rgb {
            unsafe { ptr::write_volatile(byte, 0) };
        }
    }
    result
}

fn decode_palette(bytes: &[u8], cancelled: &impl Fn() -> bool) -> Result<Palette, AlbumMediaError> {
    gate(true, cancelled)?;
    let format = image_format(bytes)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits.clone());
    let (w, h) = reader
        .into_dimensions()
        .map_err(|_| AlbumMediaError::InvalidArtwork)?;
    let (w, h) = checked_dimensions(w, h)?;
    gate(true, cancelled)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|_| AlbumMediaError::InvalidArtwork)?;
    let owned = Bytes(image.into_rgb8().into_raw());
    gate(true, cancelled)?;
    let result = downsample(&owned.0, w, h);
    gate(true, cancelled)?;
    result
}

fn freshness(
    epoch: &AtomicU64,
    expected: u64,
    until: Instant,
    cancelled: &impl Fn() -> bool,
) -> Result<(), AlbumMediaError> {
    gate(true, cancelled)?;
    if epoch.load(Ordering::Acquire) != expected || Instant::now() >= until {
        return Err(AlbumMediaError::Stale);
    }
    Ok(())
}

// Metadata epochs alone are recoverable; current session or playback transitions are fatal.
// PlaybackInfoChanged has no historical status snapshot, so treating it as fatal also
// prevents auto-resume on a fast pause+play burst that happened between polls.
#[derive(Default)]
struct Invalidations {
    art: AtomicU64,
    session: AtomicBool,
    playback: AtomicBool,
}
impl Invalidations {
    fn fatal(&self) -> Result<(), AlbumMediaError> {
        if self.session.load(Ordering::Acquire) {
            Err(AlbumMediaError::SessionChanged)
        } else if self.playback.load(Ordering::Acquire) {
            Err(AlbumMediaError::PlaybackChanged)
        } else {
            Ok(())
        }
    }
    fn art_epoch(&self) -> u64 {
        self.art.load(Ordering::Acquire)
    }
}
fn track_wait(since: &mut Option<Instant>, now: Instant) -> AlbumMediaError {
    let started = *since.get_or_insert(now);
    if now.saturating_duration_since(started) >= TRACK_WAIT_BUDGET {
        AlbumMediaError::Timeout
    } else {
        AlbumMediaError::WaitingTrack
    }
}

struct CurrentWatch {
    manager: Manager,
    token: EventRegistrationToken,
}
impl CurrentWatch {
    fn new(manager: Manager, events: &Arc<Invalidations>) -> Result<Self, AlbumMediaError> {
        let e = events.clone();
        let token = manager
            .CurrentSessionChanged(
                &TypedEventHandler::<Manager, CurrentSessionChangedEventArgs>::new(move |_, _| {
                    e.session.store(true, Ordering::Release);
                    Ok(())
                }),
            )
            .map_err(|_| AlbumMediaError::Unavailable)?;
        Ok(Self { manager, token })
    }
}
impl Drop for CurrentWatch {
    fn drop(&mut self) {
        let _ = self.manager.RemoveCurrentSessionChanged(self.token);
    }
}

struct SessionWatch {
    session: Session,
    art: EventRegistrationToken,
    playback: Option<EventRegistrationToken>,
}
impl SessionWatch {
    fn new(session: Session, events: &Arc<Invalidations>) -> Result<Self, AlbumMediaError> {
        let e = events.clone();
        let art = session
            .MediaPropertiesChanged(
                &TypedEventHandler::<Session, MediaPropertiesChangedEventArgs>::new(move |_, _| {
                    e.art.fetch_add(1, Ordering::AcqRel);
                    Ok(())
                }),
            )
            .map_err(|_| AlbumMediaError::Unavailable)?;
        let mut watch = Self {
            session,
            art,
            playback: None,
        };
        let e = events.clone();
        watch.playback = Some(
            watch
                .session
                .PlaybackInfoChanged(
                    &TypedEventHandler::<Session, PlaybackInfoChangedEventArgs>::new(
                        move |_, _| {
                            e.playback.store(true, Ordering::Release);
                            Ok(())
                        },
                    ),
                )
                .map_err(|_| AlbumMediaError::Unavailable)?,
        );
        Ok(watch)
    }
}
impl Drop for SessionWatch {
    fn drop(&mut self) {
        if let Some(t) = self.playback {
            let _ = self.session.RemovePlaybackInfoChanged(t);
        }
        let _ = self.session.RemoveMediaPropertiesChanged(self.art);
    }
}

fn current_spotify(manager: &Manager) -> Result<Option<Session>, AlbumMediaError> {
    let session = match manager.GetCurrentSession() {
        Ok(s) => s,
        Err(e) if e.code().0 as u32 == 0x80004003 => return Ok(None), // null current session
        Err(_) => return Err(AlbumMediaError::Unavailable),
    };
    let source = session
        .SourceAppUserModelId()
        .map_err(|_| AlbumMediaError::Unavailable)?;
    if !spotify(&source.to_string_lossy()) {
        return Ok(None);
    }
    let status = session
        .GetPlaybackInfo()
        .and_then(|p| p.PlaybackStatus())
        .map_err(|_| AlbumMediaError::Unavailable)?;
    Ok((status == PlaybackStatus::Playing).then_some(session))
}

fn read_cover(
    session: &Session,
    deadline: Instant,
    cancelled: &impl Fn() -> bool,
) -> Result<Option<Palette>, AlbumMediaError> {
    gate(true, cancelled)?;
    let props = awaited(
        session
            .TryGetMediaPropertiesAsync()
            .map_err(|_| AlbumMediaError::Unavailable)?,
        deadline,
        cancelled,
    )?;
    gate(true, cancelled)?;
    // Do not access title, album, artist, audio, lyrics or timeline; only
    // OS-provided thumbnail stream. No file/URL APIs or external fetch.
    let thumb = match props.Thumbnail() {
        Ok(t) => t,
        Err(e) if e.code().0 as u32 == 0x80004003 => return Ok(None),
        Err(_) => return Err(AlbumMediaError::Unavailable),
    };
    let stream = awaited(
        thumb
            .OpenReadAsync()
            .map_err(|_| AlbumMediaError::Unavailable)?,
        deadline,
        cancelled,
    )?;
    let result = (|| {
        let size = stream.Size().map_err(|_| AlbumMediaError::Unavailable)?;
        let Some(bound) = cover_size(size)? else {
            return Ok(None);
        };
        gate(true, cancelled)?;
        let input = stream
            .GetInputStreamAt(0)
            .map_err(|_| AlbumMediaError::Unavailable)?;
        let reader =
            DataReader::CreateDataReader(&input).map_err(|_| AlbumMediaError::Unavailable)?;
        let result = (|| {
            let load = reader
                .LoadAsync(size as u32)
                .map_err(|_| AlbumMediaError::Unavailable)?;
            let info: IAsyncInfo = load.cast().map_err(|_| AlbumMediaError::Unavailable)?;
            wait(&info, deadline, cancelled)?;
            let loaded = load.GetResults().map_err(|_| AlbumMediaError::Unavailable);
            let _ = info.Close();
            if loaded? != size as u32
                || stream.Size().map_err(|_| AlbumMediaError::Unavailable)? != size
            {
                return Err(AlbumMediaError::InvalidArtwork);
            }
            gate(true, cancelled)?;
            let mut bytes = Bytes(vec![0; bound]);
            reader
                .ReadBytes(&mut bytes.0)
                .map_err(|_| AlbumMediaError::Unavailable)?;
            decode_palette(&bytes.0, cancelled).map(Some)
        })();
        let _ = reader.Close();
        let _ = input.Close();
        result
    })();
    let _ = stream.Close();
    result
}

#[derive(Clone, Copy)]
struct CurrentPalette {
    palette: Palette,
    epoch: u64,
    until: Instant,
    read_at: Instant,
}

/// Construct only after explicit user confirmation of Album Ambience.
/// Never expose the OS session, thumbnail, or private metadata to UI.
pub(crate) struct AlbumMedia {
    session: Option<SessionWatch>,
    watch: Option<CurrentWatch>,
    events: Arc<Invalidations>,
    last: Option<CurrentPalette>,
    pending_since: Option<Instant>,
    next: Instant,
    _apartment: Apartment, // last field drops after WinRT objects
}
impl AlbumMedia {
    pub(crate) fn start(
        explicit: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self, AlbumMediaError> {
        gate(explicit, cancelled)?;
        local_console()?;
        let apartment = Apartment::new()?;
        let manager = awaited(
            Manager::RequestAsync().map_err(|_| AlbumMediaError::Unavailable)?,
            Instant::now() + READ_BUDGET,
            cancelled,
        )?;
        let events = Arc::new(Invalidations::default());
        let watch = CurrentWatch::new(manager, &events)?;
        let pinned = current_spotify(&watch.manager)?.ok_or(AlbumMediaError::Unavailable)?;
        let session = SessionWatch::new(pinned, &events)?;
        let media = Self {
            session: Some(session),
            watch: Some(watch),
            events,
            last: None,
            pending_since: None,
            next: Instant::now(),
            _apartment: apartment,
        };
        media.verify_session(cancelled)?;
        Ok(media)
    }

    /// Pin the identical live Spotify session for the entire explicit activation.
    /// Poll only playback/source ID, never title/artist or artwork in this guard.
    fn verify_session(&self, cancelled: &impl Fn() -> bool) -> Result<Session, AlbumMediaError> {
        gate(true, cancelled)?;
        local_console()?;
        self.events.fatal()?;
        let manager = &self.watch.as_ref().ok_or(AlbumMediaError::Stopped)?.manager;
        let pinned = &self
            .session
            .as_ref()
            .ok_or(AlbumMediaError::Stopped)?
            .session;
        let current = current_spotify(manager)?.ok_or(AlbumMediaError::PlaybackChanged)?;
        if &current != pinned {
            return Err(AlbumMediaError::SessionChanged);
        }
        self.events.fatal()?;
        gate(true, cancelled)?;
        Ok(current)
    }
    /// No more than one cover read per second. A metadata-only event immediately
    /// invalidates the old palette; a finite same-session waiting window allows a
    /// fresh cover to replace it. All other failures stop and require new consent.
    pub(crate) fn poll_palette(
        &mut self,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<Palette>, AlbumMediaError> {
        let mut result = self.poll_inner(cancelled);
        if matches!(result, Err(AlbumMediaError::WaitingTrack)) {
            result = Err(track_wait(&mut self.pending_since, Instant::now()));
        }
        if !matches!(result, Ok(Some(_)) | Err(AlbumMediaError::WaitingTrack)) {
            self.stop();
        }
        result
    }
    fn palette_fresh(
        &self,
        epoch: u64,
        until: Instant,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), AlbumMediaError> {
        self.events.fatal()?;
        let result = freshness(&self.events.art, epoch, until, cancelled);
        self.events.fatal()?;
        if matches!(result, Err(AlbumMediaError::Stale)) && self.events.art_epoch() != epoch {
            return Err(AlbumMediaError::WaitingTrack);
        }
        result
    }
    fn poll_inner(
        &mut self,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<Palette>, AlbumMediaError> {
        let session = self.verify_session(cancelled)?;
        let now = Instant::now();
        let epoch = self.events.art_epoch();
        if self.last.is_some_and(|p| p.epoch != epoch) || self.pending_since.is_some() {
            let wait = track_wait(&mut self.pending_since, now);
            if wait != AlbumMediaError::WaitingTrack {
                return Err(wait);
            }
        } else if self.last.is_some_and(|p| now >= p.until) {
            return Err(AlbumMediaError::Stale);
        }
        if now < self.next {
            if self.pending_since.is_some() {
                return Err(AlbumMediaError::WaitingTrack);
            }
            let p = self.last.ok_or(AlbumMediaError::Stale)?;
            if self.events.art_epoch() != p.epoch {
                return Err(track_wait(&mut self.pending_since, Instant::now()));
            }
            self.palette_fresh(p.epoch, p.until, cancelled)?;
            self.events.fatal()?;
            return Ok(Some(p.palette));
        }
        self.next = now + POLL_INTERVAL;
        if self.pending_since.is_none() {
            if let Some(mut p) = self.last {
                if p.epoch == epoch && now.saturating_duration_since(p.read_at) < FORCE_REFRESH {
                    if self.events.art_epoch() != epoch {
                        return Err(track_wait(&mut self.pending_since, Instant::now()));
                    }
                    self.palette_fresh(epoch, now + VALID_FOR, cancelled)?;
                    self.events.fatal()?;
                    p.until = now + VALID_FOR;
                    self.last = Some(p);
                    return Ok(Some(p.palette));
                }
            }
        }
        // Share the single bounded read budget; rapid art events cancel stale reads.
        let invalidated =
            || cancelled() || self.events.fatal().is_err() || self.events.art_epoch() != epoch;
        let result = read_cover(&session, Instant::now() + READ_BUDGET, &invalidated);
        if cancelled() {
            return Err(AlbumMediaError::Cancelled);
        }
        self.verify_session(cancelled)?;
        // A real timeout or decode failure is fatal, even if a metadata event also arrived.
        if let Err(e) = result {
            if e != AlbumMediaError::Cancelled {
                return Err(e);
            }
        }
        if self.events.art_epoch() != epoch {
            return Err(track_wait(&mut self.pending_since, Instant::now()));
        }
        let Some(palette) = result? else {
            return Ok(None);
        };
        let read_at = Instant::now();
        if self
            .pending_since
            .is_some_and(|t| read_at.saturating_duration_since(t) >= TRACK_WAIT_BUDGET)
        {
            return Err(AlbumMediaError::Timeout);
        }
        let until = read_at + VALID_FOR;
        self.events.fatal()?;
        // A metadata event between decode and publication must not expose old output.
        if self.events.art_epoch() != epoch {
            return Err(track_wait(&mut self.pending_since, Instant::now()));
        }
        self.palette_fresh(epoch, until, cancelled)?;
        self.last = Some(CurrentPalette {
            palette,
            epoch,
            until,
            read_at,
        });
        self.pending_since = None;
        Ok(Some(palette))
    }
    /// Immediately before each actual write verify the original current Spotify
    /// session is still Playing. Art-only invalidation is recoverable but forbids
    /// the current vector, never reuse it or fade to black while invalid.
    pub(crate) fn guard_write(&self, cancelled: &impl Fn() -> bool) -> Result<(), AlbumMediaError> {
        self.verify_session(cancelled)?;
        let p = self.last.ok_or(AlbumMediaError::Stale)?;
        if self.events.art_epoch() != p.epoch || self.pending_since.is_some() {
            return Err(AlbumMediaError::WaitingTrack);
        }
        self.palette_fresh(p.epoch, p.until, cancelled)?;
        self.events.fatal()?;
        gate(true, cancelled)
    }
    pub(crate) fn stop(&mut self) {
        self.last = None;
        self.pending_since = None;
        self.session = None;
        self.watch = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activation_rejected_before_any_windows_calls() {
        assert!(matches!(
            AlbumMedia::start(false, &|| false),
            Err(AlbumMediaError::NotActivated)
        ));
        assert!(matches!(
            AlbumMedia::start(true, &|| true),
            Err(AlbumMediaError::Cancelled)
        ));
    }
    #[test]
    fn spotify_only_exact_candidate_sources() {
        assert!(spotify("Spotify.exe"));
        assert!(spotify("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"));
        for source in [
            "Chrome.exe",
            "SpotifyFake.exe",
            "C:\\Spotify.exe",
            "Spotify.exe.fake",
            "",
        ] {
            assert!(!spotify(source));
        }
    }
    #[test]
    fn hard_limits_before_decode() {
        assert_eq!(
            checked_dimensions(1025, 1),
            Err(AlbumMediaError::ArtworkLimit)
        );
        assert_eq!(checked_dimensions(0, 1), Err(AlbumMediaError::ArtworkLimit));
        assert_eq!(image_format(&[]), Err(AlbumMediaError::ArtworkLimit));
        assert_eq!(image_format(&[0; 16]), Err(AlbumMediaError::InvalidArtwork));
        assert_eq!(
            image_format(&vec![0; MAX_ENCODED + 1]),
            Err(AlbumMediaError::ArtworkLimit)
        );
    }
    #[test]
    fn no_cover_and_oversized_stream_are_not_decoded() {
        assert_eq!(cover_size(0), Ok(None));
        assert_eq!(cover_size(MAX_ENCODED as u64), Ok(Some(MAX_ENCODED)));
        assert_eq!(
            cover_size(MAX_ENCODED as u64 + 1),
            Err(AlbumMediaError::ArtworkLimit)
        );
        assert_eq!(cover_size(u64::MAX), Err(AlbumMediaError::ArtworkLimit));
    }

    #[test]
    fn epoch_expiry_and_cancellation_fail_closed() {
        let epoch = AtomicU64::new(2);
        let future = Instant::now() + VALID_FOR;
        assert!(freshness(&epoch, 2, future, &|| false).is_ok());
        assert_eq!(
            freshness(&epoch, 1, future, &|| false),
            Err(AlbumMediaError::Stale)
        );
        assert_eq!(
            freshness(&epoch, 2, Instant::now(), &|| false),
            Err(AlbumMediaError::Stale)
        );
        assert_eq!(
            freshness(&epoch, 2, future, &|| true),
            Err(AlbumMediaError::Cancelled)
        );
    }
    #[test]
    fn bounded_synthetic_png_and_cancel() {
        use image::ImageEncoder;
        let pixels = [240u8, 15, 10].repeat(128 * 128);
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&pixels, 128, 128, image::ExtendedColorType::Rgb8)
            .unwrap();
        let p = decode_palette(&png, &|| false).unwrap();
        assert!(p.colors.iter().all(|c| c[0] > c[1] && c[0] > c[2]));
        assert_eq!(
            decode_palette(&png, &|| true),
            Err(AlbumMediaError::Cancelled)
        );
        assert_eq!(
            decode_palette(&png[..12], &|| false),
            Err(AlbumMediaError::InvalidArtwork)
        );
    }
}

#[test]
fn metadata_wait_is_bounded_without_extending_on_rapid_changes() {
    let now = Instant::now();
    let e = Invalidations::default();
    let mut since = None;
    assert!(e.fatal().is_ok());
    e.art.fetch_add(1, Ordering::AcqRel);
    assert_eq!(track_wait(&mut since, now), AlbumMediaError::WaitingTrack);
    e.art.fetch_add(1, Ordering::AcqRel);
    assert_eq!(
        track_wait(&mut since, now + Duration::from_secs(3)),
        AlbumMediaError::WaitingTrack
    );
    assert_eq!(since, Some(now));
    assert_eq!(
        track_wait(&mut since, now + Duration::from_secs(4)),
        AlbumMediaError::Timeout
    );
}
#[test]
fn playback_and_session_latches_are_not_art_change() {
    let e = Invalidations::default();
    e.art.fetch_add(1, Ordering::AcqRel);
    assert!(e.fatal().is_ok());
    e.playback.store(true, Ordering::Release);
    e.art.fetch_add(1, Ordering::AcqRel);
    assert_eq!(e.fatal(), Err(AlbumMediaError::PlaybackChanged));
    e.session.store(true, Ordering::Release);
    assert_eq!(e.fatal(), Err(AlbumMediaError::SessionChanged));
}
