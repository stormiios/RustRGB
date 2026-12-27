use super::*;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceState {
    Unknown,
    Detected,
    Disconnected,
    Connected,
    Locked,
}
#[derive(Clone, Debug)]
pub struct DeviceStatus {
    pub state: DeviceState,
    pub detail: String,
    pub supports_color: bool,
    pub supports_brightness: bool,
    pub supports_effects: bool,
    pub zones: Option<(usize, usize)>,
    pub leds: Option<usize>,
}
impl Default for DeviceStatus {
    fn default() -> Self {
        Self {
            state: DeviceState::Unknown,
            detail: "Not scanned".into(),
            supports_color: false,
            supports_brightness: false,
            supports_effects: false,
            zones: None,
            leds: None,
        }
    }
}
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub devices: [DeviceStatus; 3],
    pub attached: bool,
    pub backend_path: Option<PathBuf>,
    pub busy: bool,
    pub active: bool,
    pub message: String,
    pub last_error: Option<String>,
    pub screen_frames_sent: u64,
    pub screen_waiting_black: bool,
    pub last_scan: Option<Instant>,
    pub screen_ambience_active: bool,
    pub screen_ambience_target: Option<usize>,
    pub screen_ambience_last_rgb: Option<[u8; 3]>,
    pub spatial_geometry: [Option<SpatialGeometry>; 2],
    pub spatial_active: bool,
    pub spatial_target_fps: Option<u8>,
    pub spatial_rate_cap: u8,
    pub spatial_sent_fps: Option<f32>,
    pub album_ambience_active: bool,
    pub album_waiting: bool,
    pub album_ambience_target: Option<usize>,
    pub album_palette: Option<[[u8; 3]; 3]>,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            devices: std::array::from_fn(|_| DeviceStatus::default()),
            attached: false,
            backend_path: None,
            busy: false,
            active: false,
            message: "No hardware scanned".into(),
            last_error: None,
            screen_frames_sent: 0,
            screen_waiting_black: false,
            last_scan: None,
            screen_ambience_active: false,
            screen_ambience_target: None,
            screen_ambience_last_rgb: None,
            spatial_geometry: Default::default(),
            spatial_active: false,
            spatial_target_fps: None,
            spatial_rate_cap: SPATIAL_SAFE_RATE_CAP,
            spatial_sent_fps: None,
            album_ambience_active: false,
            album_waiting: false,
            album_ambience_target: None,
            album_palette: None,
        }
    }
}
impl Snapshot {
    /// Same observed status gate used by frontend and worker. Historical scan
    /// authorizes nothing itself; actual Apply still revalidates exact devices.
    pub fn apply_block_reason(&self, p: Profile) -> Option<String> {
        if let Err(e) = p.validate() {
            return Some(e.to_string());
        }
        if self.busy {
            return Some("En operasjon pågår. Vent på resultatet.".into());
        }
        if p.target != 2 && !self.attached {
            return Some("Koble til bekreftet lokal OpenRGB og søk etter enheter først.".into());
        }
        if self.last_scan.is_none() {
            return Some("Ingen vellykket enhetssøk ennå. Velg Koble til og søk.".into());
        }
        for (i, d) in self.devices.iter().enumerate() {
            if p.selected(i) {
                if !d.supports_color || !d.supports_brightness {
                    return Some(format!(
                        "{} kan ikke styres: {}. Søk på nytt.",
                        TARGET_NAMES[i], d.detail
                    ));
                }
                if p.effect != 0 && !d.supports_effects {
                    return Some(format!("{} støtter ikke denne effekten.", TARGET_NAMES[i]));
                }
            }
        }
        None
    }
    pub fn target_capabilities(&self, target: usize) -> (bool, bool, bool) {
        match target {
            0..=2 => {
                let d = &self.devices[target];
                (d.supports_color, d.supports_brightness, d.supports_effects)
            }
            3 => (
                self.devices.iter().all(|d| d.supports_color),
                self.devices.iter().all(|d| d.supports_brightness),
                false,
            ),
            4 => (
                self.devices[..2].iter().all(|d| d.supports_color),
                self.devices[..2].iter().all(|d| d.supports_brightness),
                self.devices[..2].iter().all(|d| d.supports_effects),
            ),
            _ => (false, false, false),
        }
    }
}
pub enum Command {
    Connect(PathBuf),
    /// Explicit read-only adoption+scan. None discovers only the actual verified localhost SDK process image.
    ConnectAndScan(Option<PathBuf>),
    Disconnect,
    Scan,
    Apply(Profile),
    /// Explicit owner click/confirmation only. Never generated by profile load, draft or preview.
    ApplyScreenAmbience(Profile),
    /// Explicit separate confirmation with a frozen exact SDK-index plan.
    ApplySpatialAmbience(Profile, SpatialPlan),
    /// Explicit local media consent, separate from screen capture or ordinary Apply.
    ApplyAlbumAmbience(Profile, SpatialPlan),
}

// One worker, one pending operation at most. Frontend draft state and local previews live separately.
// Submit only from explicit user action; Apply must follow user confirmation for actual light writes.
// Stop is asynchronous; no in-flight SDK operation can be interrupted once dispatched.
pub struct Controller {
    tx: Option<SyncSender<(Command, u64)>>,
    shared: Arc<Mutex<Snapshot>>,
    busy: Arc<AtomicBool>,
    cancel: Arc<AtomicU64>,
}
impl Controller {
    /// Acquire the same per-session singleton as the proven original RustRGB.
    /// Never call in preview; it is specifically for the real controller.
    pub fn new() -> io::Result<Self> {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::{
            Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
            System::Threading::CreateMutexW,
        };
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide("RustRGB").as_ptr()) };
        let status = unsafe { GetLastError() };
        if handle == 0 {
            return Err(Error::from_raw_os_error(status as i32));
        }
        let guard = unsafe { OwnedHandle::from_raw_handle(handle as _) };
        if status == ERROR_ALREADY_EXISTS {
            return Err(Error::new(
                io::ErrorKind::AlreadyExists,
                "RustRGB kjører allerede. Bruk det eksisterende LIVE-vinduet.",
            ));
        }
        Self::spawn(Some(guard))
    }
    fn spawn(guard: Option<std::os::windows::io::OwnedHandle>) -> io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        let shared = Arc::new(Mutex::new(Snapshot::default()));
        let busy = Arc::new(AtomicBool::new(false));
        let cancel = Arc::new(AtomicU64::new(0));
        let (s, b, c) = (shared.clone(), busy.clone(), cancel.clone());
        thread::Builder::new()
            .name("RustRGB I/O".into())
            .spawn(move || {
                let _guard = guard;
                run(rx, s, b, c)
            })?;
        Ok(Self {
            tx: Some(tx),
            shared,
            busy,
            cancel,
        })
    }
    pub fn snapshot(&self) -> Snapshot {
        let mut s = self.shared.lock().unwrap().clone();
        s.busy = self.busy.load(Ordering::Acquire);
        s
    }
    pub fn submit(&self, command: Command) -> io::Result<()> {
        match &command {
            Command::Apply(p) => validate_apply(*p, false)?,
            Command::ApplyScreenAmbience(p) => validate_apply(*p, true)?,
            Command::ApplySpatialAmbience(p, plan) => {
                validate_spatial_mode(*p, plan, &self.snapshot().spatial_geometry, false)?
            }
            Command::ApplyAlbumAmbience(p, plan) => {
                validate_spatial_mode(*p, plan, &self.snapshot().spatial_geometry, true)?
            }
            _ => {}
        }
        let profile = match &command {
            Command::Apply(p)
            | Command::ApplyScreenAmbience(p)
            | Command::ApplySpatialAmbience(p, _)
            | Command::ApplyAlbumAmbience(p, _) => Some(*p),
            _ => None,
        };
        if let Some(p) = profile {
            if let Some(reason) = self.snapshot().apply_block_reason(p) {
                return Err(Error::other(reason));
            }
        }
        let token = self.cancel.load(Ordering::Acquire);
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(Error::other("Operation already pending"));
        }
        if self
            .tx
            .as_ref()
            .unwrap()
            .try_send((command, token))
            .is_err()
        {
            self.busy.store(false, Ordering::Release);
            return Err(Error::other("Worker unavailable"));
        }
        Ok(())
    }
    pub fn stop(&self) {
        // Share the short publication mutex: if Stop wins, the worker cannot publish a stale success.
        let _publication = self.shared.lock().unwrap();
        self.cancel.fetch_add(1, Ordering::AcqRel);
    }
}
impl Drop for Controller {
    fn drop(&mut self) {
        self.stop();
        self.tx.take();
    }
}
struct State {
    backend: backend::Backend,
    lamp: Option<govee::Lamp>,
    lan: Option<govee::Lan>,
    sdk: Option<sdk::Sdk>,
    profile: Profile,
    start: Option<Instant>,
    last: Option<[u8; 3]>,
    snapshot: Snapshot,
    ambience: Option<ambience_runtime::Ambience>,
    spatial: Option<ambience_runtime::SpatialAmbience>,
    album: Option<album_runtime::AlbumAmbience>,
    proofs: [Option<sdk::GeometryProof>; 2],
    spatial_last: [Option<Vec<[u8; 3]>>; 2],
    spatial_last_sent: Option<Instant>,
    screen_last_sent: Option<Instant>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            backend: Default::default(),
            lamp: None,
            lan: None,
            sdk: None,
            profile: Default::default(),
            start: None,
            last: None,
            snapshot: Default::default(),
            ambience: None,
            spatial: None,
            album: None,
            proofs: Default::default(),
            spatial_last: Default::default(),
            spatial_last_sent: None,
            screen_last_sent: None,
        }
    }
}
struct Cancel<'a> {
    generation: &'a AtomicU64,
    token: u64,
}
fn check(cancel: &Cancel) -> io::Result<()> {
    if cancel.generation.load(Ordering::Acquire) != cancel.token {
        Err(Error::other(
            "Cancelled; in-flight commands may already have been sent.",
        ))
    } else {
        Ok(())
    }
}
fn validate_apply(p: Profile, screen: bool) -> io::Result<()> {
    p.validate()?;
    if p.effect == ALBUM_AMBIENCE {
        return Err(Error::other(
            "Album Ambience requires explicit local media activation and calibrated plan",
        ));
    }
    if screen != (p.effect == SCREEN_AMBIENCE) {
        return Err(Error::other(
            "Screen Ambience requires explicit activation, not ordinary Apply",
        ));
    }
    if screen && !matches!(p.target, 0 | 1 | 4) {
        return Err(Error::other(
            "Screen Ambience supports only verified USB targets",
        ));
    }
    Ok(())
}
fn validate_spatial_mode(
    p: Profile,
    plan: &SpatialPlan,
    geometry: &[Option<SpatialGeometry>; 2],
    album: bool,
) -> io::Result<()> {
    if (album && p.effect != ALBUM_AMBIENCE) || (!album && p.effect != SCREEN_AMBIENCE) {
        return Err(Error::other(
            "Ambience mode requires its own explicit consent",
        ));
    }
    plan.validate(p, geometry)
}
fn lost(d: &mut DeviceStatus, detail: &str) {
    *d = DeviceStatus {
        state: DeviceState::Locked,
        detail: detail.into(),
        ..Default::default()
    };
}
impl State {
    fn stop(&mut self) {
        self.ambience = None;
        self.spatial = None;
        self.album = None;
        self.snapshot.album_ambience_active = false;
        self.snapshot.album_waiting = false;
        self.snapshot.album_ambience_target = None;
        self.snapshot.album_palette = None;
        self.spatial_last = Default::default();
        self.spatial_last_sent = None;
        self.screen_last_sent = None;
        self.snapshot.spatial_active = false;
        self.snapshot.spatial_target_fps = None;
        self.snapshot.spatial_sent_fps = None;
        self.snapshot.screen_ambience_active = false;
        self.snapshot.screen_waiting_black = false;
        self.snapshot.screen_ambience_target = None;
        self.snapshot.screen_ambience_last_rgb = None;
        self.start = None;
        self.last = None;
        self.sdk = None;
        self.lan = None;
        self.snapshot.active = false;
    }
    fn clear_geometry(&mut self) {
        self.proofs = Default::default();
        self.snapshot.spatial_geometry = Default::default();
    }
    fn invalidate_target_geometry(&mut self, p: Profile) {
        for i in 0..2 {
            if p.selected(i) {
                self.proofs[i] = None;
                self.snapshot.spatial_geometry[i] = None;
            }
        }
    }
    fn disconnect(&mut self) -> io::Result<()> {
        self.stop();
        self.backend.request_stop()?;
        self.snapshot.attached = false;
        self.snapshot.backend_path = None;
        self.clear_geometry();
        for d in &mut self.snapshot.devices[..2] {
            lost(d, "SDK detached; scan again");
        }
        Ok(())
    }
    fn invalidate_scan(&mut self) {
        self.clear_geometry();
        self.snapshot.last_scan = None;
        self.lamp = None;
        for d in &mut self.snapshot.devices {
            lost(d, "Søk ikke fullført");
        }
    }
    fn connect_existing(
        &mut self,
        selected: Option<&std::path::Path>,
        c: &Cancel,
    ) -> io::Result<()> {
        free()?;
        check(c)?;
        if self.snapshot.attached {
            if selected.is_some() {
                return Err(Error::other(
                    "Koble fra før du velger en annen OpenRGB-fil.",
                ));
            }
            if let Err(e) = require_backend(&mut self.backend) {
                let _ = self.disconnect();
                return Err(e);
            }
            check(c)?;
            return Ok(());
        }
        let path = self.backend.connect_existing(selected)?;
        if let Err(e) = check(c).and_then(|_| require_backend(&mut self.backend)) {
            let _ = self.disconnect();
            return Err(e);
        }
        self.snapshot.attached = true;
        self.snapshot.backend_path = Some(path);
        self.snapshot.message = "OpenRGB verified; scan devices".into();
        Ok(())
    }
    fn cancelled_completion(&mut self, is_scan: bool, was_connect: bool, applied: Option<Profile>) {
        self.stop();
        if was_connect {
            let _ = self.disconnect();
        }
        if is_scan {
            self.invalidate_scan();
        }
        if let Some(p) = applied {
            self.invalidate_target_geometry(p);
            for i in 0..3 {
                if p.selected(i) {
                    lost(
                        &mut self.snapshot.devices[i],
                        "Apply cancelled/unknown; scan again",
                    );
                }
            }
        }
        self.snapshot.message =
            "Cancelled; in-flight commands may already have been sent. Scan again.".into();
    }
    fn monitor(&mut self) {
        if self.snapshot.attached {
            match self.backend.ready() {
                Ok(true) => {}
                result => {
                    let detail = match result {
                        Err(e) => e.to_string(),
                        _ => "OpenRGB SDK no longer available".into(),
                    };
                    let _ = self.disconnect();
                    self.snapshot.last_error = Some(detail.clone());
                    self.snapshot.message =
                        format!("OpenRGB no longer verified; sending stopped. {detail}");
                }
            }
        }
    }
    fn command(&mut self, cmd: Command, c: &Cancel) -> io::Result<()> {
        self.stop();
        self.snapshot.last_error = None;
        check(c)?;
        if let Some(p) = match &cmd {
            Command::Apply(p)
            | Command::ApplyScreenAmbience(p)
            | Command::ApplySpatialAmbience(p, _)
            | Command::ApplyAlbumAmbience(p, _) => Some(*p),
            _ => None,
        } {
            if let Some(reason) = self.snapshot.apply_block_reason(p) {
                return Err(Error::other(reason));
            }
        }
        match cmd {
            Command::Connect(path) => self.connect_existing(Some(&path), c),
            Command::ConnectAndScan(path) => {
                self.connect_existing(path.as_deref(), c)?;
                self.scan(c)
            }
            Command::Disconnect => {
                self.disconnect()?;
                self.snapshot.message = "Detached; OpenRGB still running".into();
                Ok(())
            }
            Command::Scan => self.scan(c),
            Command::Apply(p) => self.apply(p, c, false),
            Command::ApplyScreenAmbience(p) => self.apply(p, c, true),
            Command::ApplySpatialAmbience(p, plan) => self.apply_spatial(p, plan, c, false),
            Command::ApplyAlbumAmbience(p, plan) => self.apply_spatial(p, plan, c, true),
        }
    }
    fn scan(&mut self, c: &Cancel) -> io::Result<()> {
        self.clear_geometry();
        self.snapshot.devices = std::array::from_fn(|_| DeviceStatus::default());
        self.snapshot.last_scan = None;
        self.lamp = None;
        let present = usb()?;
        for (i, found) in present.into_iter().enumerate() {
            self.snapshot.devices[i].state = if found {
                DeviceState::Detected
            } else {
                DeviceState::Disconnected
            };
            self.snapshot.devices[i].detail = if found {
                "USB detected; SDK not verified"
            } else {
                "USB not found"
            }
            .into();
        }
        free()?;
        check(c)?;
        if self.snapshot.attached {
            match require_backend(&mut self.backend)
                .and_then(|_| sdk::Sdk::open())
                .and_then(|s| {
                    require_backend(&mut self.backend)?;
                    Ok(s)
                }) {
                Ok(s) => {
                    for (i, d) in s.devices.iter().enumerate() {
                        if let Some(d) = d.filter(|_| present[i]) {
                            let ready = d.active == d.zones;
                            if ready {
                                self.proofs[i] = s.geometry_proof(i);
                                self.snapshot.spatial_geometry[i] =
                                    self.proofs[i].as_ref().map(|proof| proof.public());
                            }
                            self.snapshot.devices[i] = DeviceStatus {
                                state: if ready {
                                    DeviceState::Connected
                                } else {
                                    DeviceState::Locked
                                },
                                detail: format!(
                                    "Direct - {}/{} zones, {} LEDs",
                                    d.active, d.zones, d.count
                                ),
                                supports_color: ready,
                                supports_brightness: ready,
                                supports_effects: ready,
                                zones: Some((d.active as usize, d.zones as usize)),
                                leds: Some(d.count as usize),
                            };
                        } else {
                            lost(
                                &mut self.snapshot.devices[i],
                                "Required Direct device not found",
                            );
                        }
                    }
                }
                Err(e) => {
                    self.disconnect()?;
                    let detail = format!("OpenRGB USB scan failed: {e}");
                    self.snapshot.last_error = Some(detail.clone());
                    self.snapshot.message = detail;
                }
            }
        }
        check(c)?;
        free()?;
        let g = &mut self.snapshot.devices[2];
        match govee::Lan::discover() {
            Ok(mut l) => match govee::AllowedId::load().and_then(|id| l.restrict(&id)) {
                Ok(excluded) => {
                    check(c)?;
                    free()?;
                    match l.read_status(&l.lamps[0]) {
                        Ok(s) => {
                            *g = DeviceStatus {
                                state: if s.state.on {
                                    DeviceState::Connected
                                } else {
                                    DeviceState::Locked
                                },
                                detail: govee_readout(s, excluded),
                                supports_color: s.state.on,
                                supports_brightness: s.state.on,
                                supports_effects: false,
                                zones: None,
                                leds: None,
                            };
                        }
                        Err(e) => lost(g, &format!("Status unavailable: {e}")),
                    }
                    self.lamp = l.lamps.pop();
                }
                Err(_) => lost(g, "PC light not authorized or identity ambiguous"),
            },
            Err(e) => lost(g, &format!("Scan failed: {e}")),
        };
        check(c)?;
        self.snapshot.last_scan = Some(Instant::now());
        self.snapshot.message = if let Some(e) = &self.snapshot.last_error {
            format!("Scan finished with USB error: {e}. PC light status shown separately.")
        } else {
            "Scan finished; status is historical; Apply revalidates".into()
        };
        Ok(())
    }

    fn apply_spatial(
        &mut self,
        p: Profile,
        plan: SpatialPlan,
        c: &Cancel,
        album: bool,
    ) -> io::Result<()> {
        validate_spatial_mode(p, &plan, &self.snapshot.spatial_geometry, album)?;
        free()?;
        check(c)?;
        require_backend(&mut self.backend)?;
        let present = usb()?;
        let sdk = sdk::Sdk::open()?;
        require_backend(&mut self.backend)?;
        for d in &plan.devices {
            let actual = sdk.devices[d.slot]
                .filter(|g| present[d.slot] && g.active == g.zones)
                .ok_or_else(|| Error::other("Verified Direct geometry missing"))?;
            if usize::from(actual.count) != d.positions.len()
                || sdk.geometry_proof(d.slot).as_ref() != self.proofs[d.slot].as_ref()
                || self.proofs[d.slot].is_none()
            {
                return Err(Error::other(
                    "Exact device descriptor changed since scan; recalibrate",
                ));
            }
        }
        check(c)?;
        // The plan is now frozen and bound to the freshly opened exact SDK descriptor.
        let fps = plan.fps;
        if !album {
            self.snapshot.screen_frames_sent = 0;
        }
        if album {
            self.album = Some(album_runtime::AlbumAmbience::start(plan, &|| {
                check(c).is_err()
            })?);
        } else {
            self.spatial = Some(ambience_runtime::SpatialAmbience::start(plan, &|| {
                check(c).is_err()
            })?);
        }
        self.sdk = Some(sdk);
        self.profile = p;
        self.start = Some(Instant::now());
        self.snapshot.screen_ambience_active = !album;
        self.snapshot.screen_ambience_target = (!album).then_some(p.target);
        self.snapshot.album_ambience_active = album;
        self.snapshot.album_ambience_target = album.then_some(p.target);
        self.snapshot.spatial_active = true;
        self.snapshot.spatial_target_fps = Some(fps);
        self.tick_spatial(c)?;
        self.snapshot.active = true;
        self.snapshot.message = if !album && self.snapshot.screen_waiting_black {
            "Screen Ambience: black/loading frame detected. Output paused; try borderless/windowed on primary display.".into()
        } else if album && self.snapshot.album_waiting {
            "Album Ambience waiting for fresh same-session cover; no writes while invalid.".into()
        } else if album {
            format!(
                "Album Ambience active, local Spotify palette, brightness capped at 70%, hardware rate capped at {SPATIAL_SAFE_RATE_CAP} Hz. Stop ends local media access."
            )
        } else {
            format!(
                "Spatial capture active: requested {fps} FPS; unvalidated physical rate capped at {SPATIAL_SAFE_RATE_CAP} Hz. Stop ends capture."
            )
        };
        Ok(())
    }
    fn tick_spatial(&mut self, c: &Cancel) -> io::Result<()> {
        check(c)?;
        if self.profile.selected(2) || self.lan.is_some() || self.ambience.is_some() {
            return Err(Error::other("Spatial USB-only path required"));
        }
        // Anchor output cadence to the completed group send, not sample start.
        // Slow descriptor reads can otherwise compress subsequent 1050 sends.
        let cooldown =
            Duration::from_nanos(1_000_000_000u64.div_ceil(SPATIAL_SAFE_RATE_CAP as u64));
        if self
            .spatial_last_sent
            .is_some_and(|last| last.elapsed() < cooldown)
        {
            return Ok(());
        }
        require_backend(&mut self.backend)?;
        check(c)?;
        if self.spatial.is_some() == self.album.is_some() {
            return Err(Error::other("Exactly one approved spatial source required"));
        }
        let spatial = &mut self.spatial;
        let album = &mut self.album;
        let sdk = self
            .sdk
            .as_mut()
            .ok_or_else(|| Error::other("Verified USB SDK missing"))?;
        let (mut frame, palette) = if let Some(album) = album.as_mut() {
            let Some((frame, palette)) = album.step(self.profile.level, &|| check(c).is_err())?
            else {
                if album.waiting() {
                    self.snapshot.album_waiting = true;
                    self.snapshot.album_palette = None;
                    self.snapshot.spatial_sent_fps = None;
                    self.snapshot.message="Album Ambience waiting for fresh same-session cover; no writes while invalid.".into();
                }
                return Ok(());
            };
            (frame, Some(palette.colors))
        } else if let Some(spatial) = spatial.as_mut() {
            let Some(frame) = spatial.step(self.profile.level, &|| check(c).is_err())? else {
                if spatial.waiting_black() {
                    self.snapshot.screen_waiting_black = true;
                    self.snapshot.message="Screen Ambience: black/loading frame detected. Output paused; try borderless/windowed on primary display.".into();
                }
                return Ok(());
            };
            if self.snapshot.screen_waiting_black {
                self.snapshot.message =
                    "Screen Ambience resumed from fresh nonblack frame; output active.".into();
            }
            self.snapshot.screen_waiting_black = false;
            (frame, None)
        } else {
            return Err(Error::other("Spatial source missing"));
        };
        // Validate complete group before the first write; a malformed second vector cannot cause partial output.
        for (i, colors) in frame.iter().enumerate() {
            if self.profile.selected(i) {
                let expected = if i == 0 { 121 } else { 87 };
                if colors.as_ref().is_none_or(|v| v.len() != expected)
                    || sdk.devices[i].is_none_or(|d| usize::from(d.count) != expected)
                {
                    return Err(Error::other(
                        "Spatial vector does not match exact selected LED geometry",
                    ));
                }
            } else if colors.is_some() {
                return Err(Error::other("Unexpected nonselected spatial vector"));
            }
        }
        let mut sent = [false; 2];
        for i in 0..2 {
            if self.profile.selected(i) {
                let colors = frame[i]
                    .take()
                    .ok_or_else(|| Error::other("Missing selected spatial vector"))?;
                if self.spatial_last[i].as_ref() == Some(&colors) {
                    continue;
                }
                let first = self.spatial_last[i].is_none();
                let backend = &mut self.backend;
                let result = check(c)
                    .and_then(|_| require_backend(backend))
                    .and_then(|_| {
                        sdk.colors_guarded(i, &colors, first, || {
                            check(c)?;
                            require_backend(backend)?;
                            if let Some(album) = album.as_ref() {
                                album.guard_write(&|| check(c).is_err())?;
                            } else if let Some(spatial) = spatial.as_mut() {
                                spatial.guard_write(&|| check(c).is_err())?;
                            } else {
                                return Err(Error::other("Spatial source no longer active"));
                            }
                            check(c)
                        })
                    });
                if let Err(e) = result {
                    if album.is_some() && album_runtime::waiting_error(&e) {
                        // Art epoch changed during descriptor/backend checks. Stop this group immediately;
                        // never send the remaining stale vectors. Prior packets may have completed.
                        self.snapshot.album_waiting = true;
                        self.snapshot.album_palette = None;
                        self.snapshot.spatial_sent_fps = None;
                        self.spatial_last_sent = Some(Instant::now());
                        self.snapshot.message="Track changed; waiting for fresh same-session cover. In-flight result may be partial; no further stale writes.".into();
                        return Ok(());
                    }
                    let earlier = (0..2)
                        .filter(|&j| sent[j])
                        .map(|j| TARGET_NAMES[j])
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Err(Error::other(format!(
                        "Spatial partial send; earlier targets: {earlier}; {} incomplete: {e}",
                        TARGET_NAMES[i]
                    )));
                }
                sent[i] = true;
                self.spatial_last[i] = Some(colors);
            } else if frame[i].is_some() {
                return Err(Error::other("Unexpected spatial target vector"));
            }
        }
        if palette.is_some() {
            self.snapshot.album_palette = palette;
            if self.snapshot.album_waiting {
                self.snapshot.message =
                    "Fresh cover verified in the same playing Spotify session; crossfading.".into();
            }
            self.snapshot.album_waiting = false;
        }
        if sent.into_iter().any(|v| v) {
            if self.snapshot.screen_ambience_active {
                self.snapshot.screen_frames_sent =
                    self.snapshot.screen_frames_sent.saturating_add(1);
            }
            let now = Instant::now();
            self.snapshot.spatial_sent_fps = self
                .spatial_last_sent
                .map(|last| 1.0 / now.saturating_duration_since(last).as_secs_f32().max(0.001));
            self.spatial_last_sent = Some(now);
        }
        Ok(())
    }
    fn apply(&mut self, p: Profile, c: &Cancel, screen: bool) -> io::Result<()> {
        validate_apply(p, screen)?;
        free()?;
        check(c)?;
        if p.selected(2) {
            let l = self
                .lamp
                .as_ref()
                .ok_or_else(|| Error::other("Approved desk light missing; scan again"))?;
            if !govee::AllowedId::load()?.matches(l) {
                return Err(Error::other("Desk light changed; scan again"));
            }
        }
        if p.target != 2 {
            require_backend(&mut self.backend)?;
            let u = usb()?;
            let s = sdk::Sdk::open()?;
            require_backend(&mut self.backend)?;
            for i in 0..2 {
                if p.selected(i) {
                    let d = s.devices[i]
                        .filter(|_| u[i])
                        .ok_or_else(|| Error::other("Required Direct USB device missing"))?;
                    if d.active != d.zones {
                        return Err(Error::other("MSI zone lengths not configured"));
                    }
                }
            }
            self.sdk = Some(s);
        }
        check(c)?;
        if p.selected(2) {
            let mut l = govee::Lan::discover()?;
            l.restrict(&govee::AllowedId::load()?)?;
            if l.lamps.first() != self.lamp.as_ref() || l.lamps.len() != 1 {
                return Err(Error::other("Desk identity changed; scan again"));
            }
            check(c)?;
            free()?;
            l.check_status(&l.lamps[0])?;
            self.lan = Some(l);
        }
        check(c)?;
        if screen {
            self.snapshot.screen_frames_sent = 0;
            // USB preflight complete, no capture in profile load, startup/idle, Govee/All or preview.
            require_backend(&mut self.backend)?;
            check(c)?;
            self.ambience = Some(ambience_runtime::Ambience::start(&|| check(c).is_err())?);
            self.snapshot.screen_ambience_active = true;
            self.snapshot.screen_ambience_target = Some(p.target);
        }
        self.profile = p;
        self.start = Some(Instant::now());
        let result = self.tick(true, c);
        if p.selected(2) {
            self.snapshot.devices[2].detail = if result.is_ok() {
                "Command sent; not confirmed"
            } else {
                "Result not confirmed; scan again"
            }
            .into();
        }
        result?;
        if p.effect == 0 {
            self.stop();
            self.snapshot.message = "Color sent; verify actual lights".into();
        } else {
            self.snapshot.active = true;
            self.snapshot.message = if screen && self.snapshot.screen_waiting_black{"Screen Ambience: black/loading frame detected. Output paused; try borderless/windowed on primary display."}else if screen{"Screen Ambience active: primary display, uniform USB color, max 5 Hz. Stop ends capture and further sending."}else{"Effect sending active; Stop ends further sending"}.into();
        }
        Ok(())
    }
    fn tick(&mut self, first: bool, c: &Cancel) -> io::Result<()> {
        check(c)?;
        if self.spatial.is_some() || self.album.is_some() {
            return self.tick_spatial(c);
        }
        let Some(start) = self.start else {
            return Ok(());
        };
        let screen = self.profile.effect == SCREEN_AMBIENCE;
        let (color, effective, first) = if screen {
            let cooldown =
                Duration::from_nanos(1_000_000_000u64.div_ceil(SPATIAL_SAFE_RATE_CAP as u64));
            if self
                .screen_last_sent
                .is_some_and(|last| last.elapsed() < cooldown)
            {
                return Ok(());
            }
            if self.profile.selected(2) || self.lan.is_some() || self.sdk.is_none() {
                return Err(Error::other("Screen Ambience USB-only guard"));
            }
            require_backend(&mut self.backend)?;
            check(c)?;
            let capture = self
                .ambience
                .as_mut()
                .ok_or_else(|| Error::other("Screen capture inactive"))?;
            let Some(rgb) = capture.step(self.profile.level, &|| check(c).is_err())? else {
                if capture.waiting_black() {
                    self.snapshot.screen_waiting_black = true;
                    self.snapshot.message="Screen Ambience: black/loading frame detected. Output paused; try borderless/windowed on primary display.".into();
                }
                return Ok(());
            };
            if self.snapshot.screen_waiting_black {
                self.snapshot.message =
                    "Screen Ambience resumed from fresh nonblack frame; output active.".into();
            }
            self.snapshot.screen_waiting_black = false;
            check(c)?;
            // Analyzer already applies intensity; never scale twice. First is true until first successful sample.
            (rgb, rgb, self.last.is_none())
        } else {
            let color = self.profile.frame(start.elapsed().as_secs_f32());
            (color, scale(color, self.profile.level as f32 / 100.), first)
        };
        if !first && self.lan.is_none() && self.last == Some(effective) {
            return Ok(());
        }
        let mut sent = [false; 3];
        if self.sdk.is_some() && self.lan.is_some() {
            require_backend(&mut self.backend)?;
        }
        if let Some(l) = &self.lan {
            free()?;
            if !first
                || self.profile.effect != 0
                || l.lamps.len() != 1
                || l.lamps.first() != self.lamp.as_ref()
            {
                return Err(Error::other("Fresh desk identity required"));
            }
            check(c)?;
            l.color_guarded(&l.lamps[0], color, self.profile.level, first, || check(c))
                .map_err(|e| {
                    Error::other(format!(
                        "Desk light incomplete; packets may have been sent; no USB sent: {e}"
                    ))
                })?;
            sent[2] = true;
        }
        if let Some(s) = self.sdk.as_mut() {
            for i in 0..2 {
                if self.profile.selected(i) {
                    let backend = &mut self.backend;
                    let capture = &mut self.ambience;
                    let result = check(c)
                        .and_then(|_| require_backend(backend))
                        .and_then(|_| {
                            let mut authorize = || {
                                check(c)?;
                                require_backend(backend)?;
                                if let Some(capture) = capture.as_mut() {
                                    capture.guard_write(&|| check(c).is_err())?;
                                }
                                check(c)
                            };
                            if screen {
                                let d = s.devices[i]
                                    .ok_or_else(|| Error::other("Verified USB target missing"))?;
                                let colors = vec![effective; usize::from(d.count)];
                                s.colors_guarded(i, &colors, first, &mut authorize)
                            } else {
                                s.color_guarded(i, effective, first, &mut authorize)
                            }
                        });
                    if let Err(e) = result {
                        let earlier = (0..3)
                            .filter(|&j| sent[j])
                            .map(|j| TARGET_NAMES[j])
                            .collect::<Vec<_>>()
                            .join(", ");
                        return Err(Error::other(format!(
                            "Partial send; earlier targets: {earlier}; {} incomplete: {e}",
                            TARGET_NAMES[i]
                        )));
                    }
                    sent[i] = true;
                }
            }
            self.last = Some(effective);
            if screen {
                self.screen_last_sent = Some(Instant::now());
                self.snapshot.screen_frames_sent =
                    self.snapshot.screen_frames_sent.saturating_add(1);
                self.snapshot.screen_ambience_last_rgb = Some(effective);
            }
        }
        Ok(())
    }
}
fn run(
    rx: Receiver<(Command, u64)>,
    shared: Arc<Mutex<Snapshot>>,
    busy: Arc<AtomicBool>,
    cancel: Arc<AtomicU64>,
) {
    let mut s = State::default();
    let mut monitor = Instant::now();
    let mut active_token = 0;
    loop {
        let r = if s.snapshot.screen_ambience_active || s.snapshot.album_ambience_active {
            rx.recv_timeout(Duration::from_millis(200))
        } else if s.snapshot.active {
            rx.recv_timeout(Duration::from_millis(100))
        } else if s.snapshot.attached {
            rx.recv_timeout(Duration::from_secs(1))
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let completed = matches!(&r, Ok(_));
        let mut completion: Option<(u64, bool, bool, Option<Profile>)> = None;
        match r {
            Ok((cmd, token)) => {
                active_token = token;
                let is_scan = matches!(&cmd, Command::Scan | Command::ConnectAndScan(_));
                let was_connect = matches!(&cmd, Command::Connect(_) | Command::ConnectAndScan(_));
                let applied = if let Command::Apply(p)
                | Command::ApplyScreenAmbience(p)
                | Command::ApplySpatialAmbience(p, _)
                | Command::ApplyAlbumAmbience(p, _) = &cmd
                {
                    Some(*p)
                } else {
                    None
                };
                completion = Some((token, is_scan, was_connect, applied));
                let gate = Cancel {
                    generation: &cancel,
                    token,
                };
                let result = s.command(cmd, &gate);
                if let Err(e) = result.and_then(|_| check(&gate)) {
                    if was_connect && check(&gate).is_err() {
                        let _ = s.disconnect();
                    }
                    s.stop();
                    s.snapshot.last_error = Some(e.to_string());
                    s.snapshot.message = e.to_string();
                    if let Some(p) = applied {
                        s.invalidate_target_geometry(p);
                        for i in 0..3 {
                            if p.selected(i) {
                                lost(&mut s.snapshot.devices[i], "Apply incomplete; scan again");
                            }
                        }
                    }
                    if is_scan {
                        s.invalidate_scan();
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                let gate = Cancel {
                    generation: &cancel,
                    token: active_token,
                };
                if check(&gate).is_err() && s.snapshot.active {
                    s.stop();
                    s.snapshot.message = "Stopped; last light color may remain".into();
                } else if s.snapshot.active {
                    if let Err(e) = s.tick(false, &gate).and_then(|_| check(&gate)) {
                        let screen =
                            s.snapshot.screen_ambience_active || s.snapshot.album_ambience_active;
                        s.stop();
                        if screen {
                            s.invalidate_target_geometry(s.profile);
                            for i in 0..2 {
                                if s.profile.selected(i) {
                                    lost(
                                        &mut s.snapshot.devices[i],
                                        "Ambience interrupted; scan again before applying",
                                    );
                                }
                            }
                        }
                        s.snapshot.last_error = Some(e.to_string());
                        s.snapshot.message = e.to_string();
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                s.stop();
                let _ = s.disconnect();
                return;
            }
        }
        if monitor.elapsed() >= Duration::from_secs(1) {
            s.monitor();
            monitor = Instant::now();
        }
        // Serialize the final cancellation check and snapshot publication with Controller::stop.
        let mut state = shared.lock().unwrap();
        if let Some((token, is_scan, was_connect, applied)) = completion {
            let gate = Cancel {
                generation: &cancel,
                token,
            };
            // Cancellation may arrive during the readiness monitor after a command returned.
            if check(&gate).is_err() {
                s.cancelled_completion(is_scan, was_connect, applied);
            }
        } else if s.snapshot.active && cancel.load(Ordering::Acquire) != active_token {
            s.stop();
            s.snapshot.message = "Stopped; last light color may remain".into();
        }
        *state = s.snapshot.clone();
        if completed {
            busy.store(false, Ordering::Release);
        }
    }
}
#[test]
fn initial_and_invalid_drafts_are_inert() {
    let worker = Controller::spawn(None).unwrap();
    let snap = worker.snapshot();
    assert!(!snap.attached && !snap.active && !snap.busy);
    assert_eq!(snap.target_capabilities(3), (false, false, false));
    assert!(
        worker
            .submit(Command::Apply(Profile {
                target: 2,
                effect: 1,
                ..Default::default()
            }))
            .is_err()
    );
    worker.stop();
    assert!(!worker.snapshot().active);
}

#[test]
fn cancellation_generation_never_revives_old_work() {
    let a = AtomicU64::new(0);
    let old = Cancel {
        generation: &a,
        token: 0,
    };
    assert!(check(&old).is_ok());
    a.fetch_add(1, Ordering::AcqRel);
    let fresh = Cancel {
        generation: &a,
        token: 1,
    };
    assert!(check(&old).is_err());
    assert!(check(&fresh).is_ok());
}

#[test]
fn cancelled_completion_discards_scan_and_invalidates_apply() {
    let mut s = State::default();
    s.snapshot.devices[0].supports_color = true;
    s.snapshot.last_scan = Some(Instant::now());
    s.cancelled_completion(true, false, None);
    assert!(!s.snapshot.devices[0].supports_color && s.snapshot.last_scan.is_none());
    s.snapshot.devices[1].supports_color = true;
    s.snapshot.active = true;
    s.cancelled_completion(
        false,
        false,
        Some(Profile {
            target: 1,
            ..Default::default()
        }),
    );
    assert_eq!(s.snapshot.devices[1].state, DeviceState::Locked);
    assert!(!s.snapshot.devices[1].supports_color && !s.snapshot.active);
}

#[test]
fn screen_command_is_explicit_and_usb_only() {
    let worker = Controller::spawn(None).unwrap();
    for target in 0..5 {
        let p = Profile {
            target,
            effect: SCREEN_AMBIENCE,
            ..Default::default()
        };
        assert!(worker.submit(Command::Apply(p)).is_err());
        assert_eq!(validate_apply(p, true).is_ok(), matches!(target, 0 | 1 | 4));
    }
    assert!(
        worker
            .submit(Command::ApplyScreenAmbience(Profile::default()))
            .is_err()
    );
    assert!(!worker.snapshot().screen_ambience_active);
    assert_eq!(
        worker.snapshot().target_capabilities(4),
        (false, false, false)
    );
}

#[test]
fn album_requires_separate_command_and_approved_usb() {
    let worker = Controller::spawn(None).unwrap();
    let p = Profile {
        effect: ALBUM_AMBIENCE,
        level: 40,
        ..Default::default()
    };
    assert!(worker.submit(Command::Apply(p)).is_err());
    assert!(worker.submit(Command::ApplyScreenAmbience(p)).is_err());
    let empty = SpatialPlan {
        devices: vec![],
        fps: 30,
    };
    assert!(
        worker
            .submit(Command::ApplySpatialAmbience(p, empty.clone()))
            .is_err()
    );
    assert!(
        worker
            .submit(Command::ApplyAlbumAmbience(p, empty))
            .is_err()
    );
    assert!(!worker.snapshot().album_ambience_active);
    assert!(Profile { target: 3, ..p }.validate().is_err());
    assert!(Profile { level: 71, ..p }.validate().is_err());
}

#[test]
fn apply_gate_requires_successful_scan_without_layout_for_uniform() {
    let mut s = Snapshot::default();
    let p = Profile {
        target: 1,
        effect: SCREEN_AMBIENCE,
        ..Default::default()
    };
    assert!(s.apply_block_reason(p).is_some());
    s.attached = true;
    s.devices[1] = DeviceStatus {
        state: DeviceState::Connected,
        detail: "mock".into(),
        supports_color: true,
        supports_brightness: true,
        supports_effects: true,
        zones: Some((1, 1)),
        leds: Some(87),
    };
    assert!(s.apply_block_reason(p).is_some());
    s.last_scan = Some(Instant::now());
    assert!(s.apply_block_reason(p).is_none());
    assert!(s.spatial_geometry[1].is_none());
    s.last_scan = None;
    assert!(s.apply_block_reason(p).is_some());
}
#[test]
fn failed_scan_clears_capabilities_and_geometry() {
    let mut s = State::default();
    s.snapshot.last_scan = Some(Instant::now());
    s.snapshot.devices[0].supports_color = true;
    s.invalidate_scan();
    assert!(s.snapshot.last_scan.is_none());
    assert!(!s.snapshot.devices[0].supports_color);
    assert!(s.snapshot.spatial_geometry[0].is_none());
}

#[test]
fn busy_connect_and_scan_rejected_without_native_discovery() {
    let worker = Controller::spawn(None).unwrap();
    worker.busy.store(true, Ordering::Release);
    assert!(worker.submit(Command::ConnectAndScan(None)).is_err());
    assert!(!worker.snapshot().attached);
    worker.busy.store(false, Ordering::Release);
}
