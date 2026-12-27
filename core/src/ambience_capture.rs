use std::{
    ffi::c_void,
    marker::PhantomData,
    mem::{size_of, zeroed},
    ptr,
    rc::Rc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{BOOL, POINT},
    Graphics::Gdi::*,
    System::{
        RemoteDesktop::{
            ProcessIdToSessionId, WTS_CURRENT_SERVER_HANDLE, WTSActive, WTSConnectState,
            WTSFreeMemory, WTSGetActiveConsoleSessionId, WTSQuerySessionInformationW,
        },
        StationsAndDesktops::{
            CloseDesktop, DESKTOP_READOBJECTS, GetThreadDesktop, GetUserObjectInformationW,
            OpenInputDesktop, UOI_NAME,
        },
        Threading::{GetCurrentProcessId, GetCurrentThreadId},
    },
    UI::WindowsAndMessaging::MONITORINFOF_PRIMARY,
};

pub(crate) const WIDTH: usize = 64;
pub(crate) const HEIGHT: usize = 36;
pub(crate) const PIXELS: usize = WIDTH * HEIGHT;
const BYTES: usize = PIXELS * 4;
const INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum CaptureError {
    NotActivated,
    Cancelled,
    SessionUnavailable,
    DesktopUnavailable,
    DisplayChanged,
    CaptureUnavailable,
    BlackFrame,
    Stopped,
}

// Not serializable, Clone or Debug. Consume immediately on the same worker;
// only derived lighting colors may leave it. Never hand this to UI/logs.
pub(crate) struct Frame {
    pixels: [[u8; 3]; PIXELS],
    _thread: PhantomData<Rc<()>>,
}

impl Frame {
    pub(crate) fn pixels(&self) -> &[[u8; 3]; PIXELS] {
        &self.pixels
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        for rgb in &mut self.pixels {
            for byte in rgb {
                unsafe { ptr::write_volatile(byte, 0) };
            }
        }
    }
}

fn decode(bgra: &[u8; BYTES]) -> Result<Frame, CaptureError> {
    let mut frame = Frame {
        pixels: [[0; 3]; PIXELS],
        _thread: PhantomData,
    };
    let mut any = false;
    for (dst, src) in frame.pixels.iter_mut().zip(bgra.chunks_exact(4)) {
        *dst = [src[2], src[1], src[0]];
        any |= *dst != [0, 0, 0];
    }
    if !any {
        // An actual black screen and non-capturable content may appear
        // identical. Stop instead of claiming protected-content detection.
        return Err(CaptureError::BlackFrame);
    }
    Ok(frame)
}

fn require_activation(explicit: bool, cancelled: &impl Fn() -> bool) -> Result<(), CaptureError> {
    if !explicit {
        return Err(CaptureError::NotActivated);
    }
    if cancelled() {
        return Err(CaptureError::Cancelled);
    }
    Ok(())
}

fn local_console() -> Result<u32, CaptureError> {
    let mut process_session = u32::MAX;
    let active = unsafe { WTSGetActiveConsoleSessionId() };
    if active == u32::MAX
        || active == 0
        || unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut process_session) } == 0
        || active != process_session
    {
        return Err(CaptureError::SessionUnavailable);
    }
    // Query only the connection-state enum; do not query names or profile data.
    let mut raw = ptr::null_mut();
    let mut bytes = 0u32;
    let ok = unsafe {
        WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            active,
            WTSConnectState,
            &mut raw,
            &mut bytes,
        )
    };
    let connected = ok != 0
        && !raw.is_null()
        && bytes as usize == size_of::<i32>()
        && unsafe { ptr::read_unaligned(raw.cast::<i32>()) } == WTSActive;
    if !raw.is_null() {
        unsafe { WTSFreeMemory(raw.cast()) };
    }
    if !connected {
        return Err(CaptureError::SessionUnavailable);
    }
    Ok(active)
}

fn named_default(desktop: isize) -> bool {
    let mut name = [0u16; 64];
    let mut needed = 0u32;
    if desktop == 0
        || unsafe {
            GetUserObjectInformationW(
                desktop,
                UOI_NAME,
                name.as_mut_ptr().cast(),
                size_of::<[u16; 64]>() as u32,
                &mut needed,
            )
        } == 0
        || needed as usize > size_of::<[u16; 64]>()
    {
        return false;
    }
    let Some(end) = name.iter().position(|&x| x == 0) else {
        return false;
    };
    name[..end].iter().copied().eq("Default".encode_utf16())
}

fn default_desktop() -> Result<(), CaptureError> {
    // Read-only desktop identity; never switch desktops, request input or elevation.
    let input = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS) };
    if input == 0 {
        return Err(CaptureError::DesktopUnavailable);
    }
    let ok =
        named_default(input) && named_default(unsafe { GetThreadDesktop(GetCurrentThreadId()) });
    let closed = unsafe { CloseDesktop(input) };
    if !ok || closed == 0 {
        return Err(CaptureError::DesktopUnavailable);
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Display {
    monitor: HMONITOR,
    name: [u16; 32],
    bounds: [i32; 4],
}

fn primary() -> Result<Display, CaptureError> {
    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut info: MONITORINFOEXW = unsafe { zeroed() };
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if monitor == 0
        || unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) } == 0
        || info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY == 0
        || info.szDevice[0] == 0
        || !info.szDevice.contains(&0)
    {
        return Err(CaptureError::DisplayChanged);
    }
    let r = info.monitorInfo.rcMonitor;
    if r.left != 0 || r.top != 0 || r.right <= 0 || r.bottom <= 0 {
        return Err(CaptureError::DisplayChanged);
    }
    Ok(Display {
        monitor,
        name: info.szDevice,
        bounds: [r.left, r.top, r.right, r.bottom],
    })
}

struct Resources {
    source: HDC,
    target: HDC,
    dib: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut [u8; BYTES],
    width: i32,
    height: i32,
    // HDC must stay on the exact thread that created it.
    _thread: PhantomData<Rc<()>>,
}

impl Resources {
    fn new(display: &Display) -> Result<Self, CaptureError> {
        let mut r = Resources {
            source: 0,
            target: 0,
            dib: 0,
            previous: 0,
            bits: ptr::null_mut(),
            width: 0,
            height: 0,
            _thread: PhantomData,
        };
        // Exact monitor device name, never a virtual-desktop DISPLAY/null DC.
        let driver = [68u16, 73, 83, 80, 76, 65, 89, 0]; // DISPLAY
        unsafe {
            r.source = CreateDCW(
                driver.as_ptr(),
                display.name.as_ptr(),
                ptr::null(),
                ptr::null(),
            );
            if r.source == 0 {
                return Err(CaptureError::CaptureUnavailable);
            }
            r.width = GetDeviceCaps(r.source, HORZRES as i32);
            r.height = GetDeviceCaps(r.source, VERTRES as i32);
            // Conservative fail-closed for unsupported DPI/device geometries.
            if r.width != display.bounds[2]
                || r.height != display.bounds[3]
                || r.width > 16384
                || r.height > 16384
            {
                return Err(CaptureError::DisplayChanged);
            }
            r.target = CreateCompatibleDC(r.source);
            if r.target == 0 {
                return Err(CaptureError::CaptureUnavailable);
            }
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = WIDTH as i32;
            info.bmiHeader.biHeight = -(HEIGHT as i32); // top-down rows
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut raw: *mut c_void = ptr::null_mut();
            r.dib = CreateDIBSection(r.target, &info, DIB_RGB_COLORS, &mut raw, 0, 0);
            if r.dib == 0 || raw.is_null() {
                return Err(CaptureError::CaptureUnavailable);
            }
            r.bits = raw.cast();
            let previous = SelectObject(r.target, r.dib);
            if previous == 0 || previous == -1 {
                return Err(CaptureError::CaptureUnavailable);
            }
            r.previous = previous;
            if SetStretchBltMode(r.target, HALFTONE) == 0
                || SetBrushOrgEx(r.target, 0, 0, ptr::null_mut()) == 0
            {
                return Err(CaptureError::CaptureUnavailable);
            }
            r.clear();
        }
        Ok(r)
    }

    unsafe fn clear(&mut self) {
        if !self.bits.is_null() {
            for i in 0..BYTES {
                unsafe { ptr::write_volatile(self.bits.cast::<u8>().add(i), 0) };
            }
        }
    }

    fn capture(&mut self) -> Result<Frame, CaptureError> {
        unsafe {
            // No CAPTUREBLT, no DRM bypass, no full-resolution intermediate bitmap.
            let copied: BOOL = StretchBlt(
                self.target,
                0,
                0,
                WIDTH as i32,
                HEIGHT as i32,
                self.source,
                0,
                0,
                self.width,
                self.height,
                SRCCOPY,
            );
            let flushed = GdiFlush();
            let result = if copied == 0 || flushed == 0 {
                Err(CaptureError::CaptureUnavailable)
            } else {
                decode(&*self.bits)
            };
            self.clear();
            result
        }
    }
}

impl Drop for Resources {
    fn drop(&mut self) {
        unsafe {
            GdiFlush();
            self.clear();
            if self.target != 0 && self.previous != 0 {
                SelectObject(self.target, self.previous);
            }
            // Destroy DC first so a failed restore cannot leave a selected bitmap.
            if self.target != 0 {
                DeleteDC(self.target);
            }
            if self.dib != 0 {
                DeleteObject(self.dib);
            }
            if self.source != 0 {
                DeleteDC(self.source);
            }
        }
    }
}

pub(crate) struct PrimaryCapture {
    resources: Option<Resources>,
    display: Display,
    session: u32,
    next: Instant,
}

impl PrimaryCapture {
    /// Only from an explicit user click on "Start Screen Ambience", never
    /// startup, preview, loading profiles, or unattended restoration.
    pub(crate) fn start(
        explicit_user_activation: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self, CaptureError> {
        require_activation(explicit_user_activation, cancelled)?;
        let session = local_console()?;
        default_desktop()?;
        let display = primary()?;
        let resources = Resources::new(&display)?;
        let result = Self {
            resources: Some(resources),
            display,
            session,
            next: Instant::now(),
        };
        result.check(cancelled)?;
        Ok(result)
    }

    fn check(&self, cancelled: &impl Fn() -> bool) -> Result<(), CaptureError> {
        if cancelled() {
            return Err(CaptureError::Cancelled);
        }
        if local_console()? != self.session {
            return Err(CaptureError::SessionUnavailable);
        }
        default_desktop()?;
        if primary()? != self.display {
            return Err(CaptureError::DisplayChanged);
        }
        Ok(())
    }

    /// None means wait; never catch up missed frames. Any error permanently
    /// stops this instance; resume requires new explicit start.
    pub(crate) fn sample(
        &mut self,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<Frame>, CaptureError> {
        let result = self.sample_inner(cancelled);
        if result.is_err() {
            self.resources.take();
        }
        result
    }

    fn sample_inner(
        &mut self,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<Frame>, CaptureError> {
        if self.resources.is_none() {
            return Err(CaptureError::Stopped);
        }
        self.check(cancelled)?;
        if Instant::now() < self.next {
            return Ok(None);
        }
        // Last cancellation check before the GDI copy.
        if cancelled() {
            return Err(CaptureError::Cancelled);
        }
        let frame = self
            .resources
            .as_mut()
            .ok_or(CaptureError::Stopped)?
            .capture()?;
        self.next = Instant::now() + INTERVAL;
        // Drop/zero temporary frame if display, session, or cancellation changed.
        self.check(cancelled)?;
        Ok(Some(frame))
    }

    /// Repeat immediately before each asynchronous-ready output commit;
    /// paired with the usual hardware authorization and cancellation gate.
    pub(crate) fn guard_write(
        &mut self,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), CaptureError> {
        if self.resources.is_none() {
            return Err(CaptureError::Stopped);
        }
        let result = self.check(cancelled);
        if result.is_err() {
            self.resources.take();
        }
        result
    }

    pub(crate) fn stop(&mut self) {
        self.resources.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_activation_and_cancel_gate_without_windows_calls() {
        assert_eq!(
            require_activation(false, &|| false),
            Err(CaptureError::NotActivated)
        );
        assert_eq!(
            require_activation(true, &|| true),
            Err(CaptureError::Cancelled)
        );
        assert!(require_activation(true, &|| false).is_ok());
        assert!(matches!(
            PrimaryCapture::start(false, &|| false),
            Err(CaptureError::NotActivated)
        ));
        assert!(matches!(
            PrimaryCapture::start(true, &|| true),
            Err(CaptureError::Cancelled)
        ));
    }

    #[test]
    fn synthetic_top_down_bgra_to_rgb_and_exact_length() {
        let mut raw = [0; BYTES];
        raw[..4].copy_from_slice(&[3, 2, 1, 255]);
        raw[BYTES - 4..].copy_from_slice(&[6, 5, 4, 0]);
        let frame = decode(&raw).unwrap();
        assert_eq!(frame.pixels().len(), 2304);
        assert_eq!(frame.pixels()[0], [1, 2, 3]);
        assert_eq!(frame.pixels()[1], [0, 0, 0]);
        assert_eq!(frame.pixels()[PIXELS - 1], [4, 5, 6]);
    }

    #[test]
    fn black_ignores_alpha_and_fails_closed() {
        let mut raw = [0; BYTES];
        for px in raw.chunks_exact_mut(4) {
            px[3] = 255;
        }
        assert!(matches!(decode(&raw), Err(CaptureError::BlackFrame)));
    }

    #[test]
    fn cadence_is_at_most_ten_hz() {
        assert_eq!(INTERVAL, Duration::from_millis(100));
    }
}
