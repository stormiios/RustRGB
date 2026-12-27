use std::{
    cell::Cell,
    ffi::c_void,
    marker::PhantomData,
    mem::{size_of, zeroed},
    ptr,
    rc::Rc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        BOOL, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SetLastError, WPARAM,
    },
    Graphics::Gdi::*,
    System::{
        LibraryLoader::GetModuleHandleW,
        RemoteDesktop::{
            NOTIFY_FOR_THIS_SESSION, ProcessIdToSessionId, WTS_CURRENT_SERVER_HANDLE, WTSActive,
            WTSConnectState, WTSFreeMemory, WTSGetActiveConsoleSessionId,
            WTSQuerySessionInformationW, WTSRegisterSessionNotification,
            WTSUnRegisterSessionNotification,
        },
        StationsAndDesktops::{
            CloseDesktop, DESKTOP_READOBJECTS, GetThreadDesktop, GetUserObjectInformationW,
            OpenInputDesktop, UOI_NAME,
        },
        Threading::{GetCurrentProcessId, GetCurrentThreadId},
    },
    UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
        GetWindowLongPtrW, MONITORINFOF_PRIMARY, MSG, PM_REMOVE, PeekMessageW, RegisterClassW,
        SetWindowLongPtrW, UnregisterClassW, WM_CLOSE, WM_DISPLAYCHANGE, WM_ENDSESSION,
        WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_QUIT, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_POPUP,
    },
};

pub(crate) const WIDTH: usize = 64;
pub(crate) const HEIGHT: usize = 36;
pub(crate) const PIXELS: usize = WIDTH * HEIGHT;
const BYTES: usize = PIXELS * 4;
// Hard cap; runtime may request a slower 15Ã¢â‚¬â€œ30 fps cadence. Round up so
// no consecutive capture starts can exceed 30 frames per second.
const MAX_FPS: u64 = 30;
const MAX_BLACK_WAIT: Duration = Duration::from_secs(2);
const INTERVAL: Duration = Duration::from_nanos(1_000_000_000u64.div_ceil(MAX_FPS));

#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum CaptureError {
    NotActivated,
    Cancelled,
    SessionUnavailable,
    DesktopUnavailable,
    DisplayChanged,
    SessionOrDisplayEvent(WatchEvent),
    NativeFailure { stage: &'static str, code: u32 },
    DisplayGeometryMismatch { monitor: (i32, i32), dc: (i32, i32) },
    CaptureUnavailable,
    BlackFrame,
    WaitingBlack,
    Stopped,
}

// Static stage names and numeric Win32 errors only. No monitor/device names,
// window titles, screen data or unrelated OS metadata are exposed.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum WatchEvent {
    Session,
    Display,
    Power,
    Shutdown,
    WindowClosed,
    QueueFlood,
}

impl std::fmt::Debug for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotActivated => f.write_str("explicit Apply required"),
            Self::Cancelled => f.write_str("cancelled; Apply again only when ready"),
            Self::SessionUnavailable => f.write_str("active local Windows console session required (not remote/disconnected)"),
            Self::DesktopUnavailable => f.write_str("normal unlocked Windows desktop required"),
            Self::DisplayChanged => f.write_str("primary display unavailable or changed; Apply again after display/game mode is stable"),
            Self::SessionOrDisplayEvent(event) => write!(f,"Windows {event:?} change; capture stopped for privacy. Apply again only after the normal desktop/display is stable"),
            Self::NativeFailure{stage,code} => {
                write!(f,"{stage} failed (Win32 code {code}; zero means no extended error reported)")?;
                if matches!(*stage,"CreateDCW"|"StretchBlt"|"GdiFlush") {
                    f.write_str(". If an ordinary game is in exclusive fullscreen, try borderless/windowed on the primary display, then explicitly Apply again")?;
                } else if matches!(*stage,"OpenInputDesktop"|"GetUserObjectInformationW"|"WTSRegisterSessionNotification"|"WTSQuerySessionInformationW") {
                    f.write_str(". Capture needs the active local unlocked desktop and working session notifications; do not bypass this guard")?;
                }
                Ok(())
            }
            Self::DisplayGeometryMismatch{monitor,dc} => write!(f,"unsupported primary display geometry: monitor {:?}, display DC {:?} (must match and be within supported bounds). Apply again after mode is stable; no pixels taken",monitor,dc),
            Self::CaptureUnavailable => f.write_str("capture resource unavailable; no pixels sent"),
            Self::BlackFrame => f.write_str("GDI returned all-black frames for up to two seconds. This may be a genuinely black screen or unavailable/protected/fullscreen content; no black pixels sent. For ordinary games try borderless/windowed on the primary display, then explicitly Apply again"),
            Self::WaitingBlack => f.write_str("waiting briefly for a non-black screen frame; no new color sent"),
            Self::Stopped => f.write_str("capture stopped; explicit Apply required"),
        }
    }
}

fn last_error(stage: &'static str) -> CaptureError {
    CaptureError::NativeFailure {
        stage,
        code: unsafe { GetLastError() },
    }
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
    if active == u32::MAX || active == 0 {
        return Err(CaptureError::SessionUnavailable);
    }
    unsafe { SetLastError(0) };
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut process_session) } == 0 {
        return Err(last_error("ProcessIdToSessionId"));
    }
    if active != process_session {
        return Err(CaptureError::SessionUnavailable);
    }
    // Query only the connection-state enum; do not query names or profile data.
    let mut raw = ptr::null_mut();
    let mut bytes = 0u32;
    unsafe { SetLastError(0) };
    let ok = unsafe {
        WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            active,
            WTSConnectState,
            &mut raw,
            &mut bytes,
        )
    };
    let failure = (ok == 0).then(|| last_error("WTSQuerySessionInformationW"));
    let connected = ok != 0
        && !raw.is_null()
        && bytes as usize == size_of::<i32>()
        && unsafe { ptr::read_unaligned(raw.cast::<i32>()) } == WTSActive;
    if !raw.is_null() {
        unsafe { WTSFreeMemory(raw.cast()) };
    }
    if let Some(e) = failure {
        return Err(e);
    }
    if !connected {
        return Err(CaptureError::SessionUnavailable);
    }
    Ok(active)
}

fn named_default(desktop: isize) -> Result<(), CaptureError> {
    if desktop == 0 {
        return Err(CaptureError::DesktopUnavailable);
    }
    let mut name = [0u16; 64];
    let mut needed = 0u32;
    unsafe { SetLastError(0) };
    if unsafe {
        GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            size_of::<[u16; 64]>() as u32,
            &mut needed,
        )
    } == 0
    {
        return Err(last_error("GetUserObjectInformationW"));
    }
    if needed as usize > size_of::<[u16; 64]>() {
        return Err(CaptureError::DesktopUnavailable);
    }
    let Some(end) = name.iter().position(|&x| x == 0) else {
        return Err(CaptureError::DesktopUnavailable);
    };
    if !name[..end].iter().copied().eq("Default".encode_utf16()) {
        return Err(CaptureError::DesktopUnavailable);
    }
    Ok(())
}

fn default_desktop() -> Result<(), CaptureError> {
    // Read-only desktop identity; never switch desktops, request input or elevation.
    unsafe { SetLastError(0) };
    let input = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS) };
    if input == 0 {
        return Err(last_error("OpenInputDesktop"));
    }
    let result = named_default(input)
        .and_then(|_| named_default(unsafe { GetThreadDesktop(GetCurrentThreadId()) }));
    unsafe { SetLastError(0) };
    let closed = unsafe { CloseDesktop(input) };
    if closed == 0 {
        return Err(last_error("CloseDesktop"));
    }
    result
}

// A hidden top-level window on the capture worker (not a visible UI and not
// a message-only window, which would miss broadcast display notifications).
// Latch *any* local WTS session transition or display/power event, including
// lock+unlock between frames, until the entire capture is explicitly restarted.
const WATCH_CLASS: windows_sys::core::PCWSTR =
    windows_sys::core::w!("RustRGB_Ambience_SessionWatch");
fn watch_event(msg: u32) -> Option<WatchEvent> {
    match msg {
        WM_WTSSESSION_CHANGE => Some(WatchEvent::Session),
        WM_DISPLAYCHANGE => Some(WatchEvent::Display),
        WM_POWERBROADCAST => Some(WatchEvent::Power),
        WM_QUERYENDSESSION | WM_ENDSESSION | WM_QUIT => Some(WatchEvent::Shutdown),
        WM_CLOSE => Some(WatchEvent::WindowClosed),
        _ => None,
    }
}
fn invalidating_message(msg: u32) -> bool {
    watch_event(msg).is_some()
}
fn latch(cell: &Cell<Option<WatchEvent>>, reason: WatchEvent) {
    // Retain first invalidation reason until explicitly restarted.
    if cell.get().is_none() {
        cell.set(Some(reason));
    }
}
unsafe extern "system" fn watch_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(reason) = watch_event(msg) {
        let data = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
        if data != 0 {
            // The capture thread owns the boxed Cell; no pointer from an
            // external window message is read or dereferenced.
            latch(
                unsafe { &*(data as *const Cell<Option<WatchEvent>>) },
                reason,
            );
        }
        return if matches!(msg, WM_POWERBROADCAST | WM_QUERYENDSESSION) {
            1
        } else {
            0
        };
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
struct SessionWatch {
    hwnd: HWND,
    instance: HINSTANCE,
    registered: bool,
    subscribed: bool,
    invalidated: Box<Cell<Option<WatchEvent>>>,
    _thread: PhantomData<Rc<()>>,
}
impl SessionWatch {
    fn start() -> Result<Self, CaptureError> {
        unsafe { SetLastError(0) };
        let mut w = Self {
            hwnd: 0,
            instance: unsafe { GetModuleHandleW(ptr::null()) },
            registered: false,
            subscribed: false,
            invalidated: Box::new(Cell::new(None)),
            _thread: PhantomData,
        };
        if w.instance == 0 {
            return Err(last_error("GetModuleHandleW"));
        }
        unsafe {
            let mut class: WNDCLASSW = zeroed();
            class.lpfnWndProc = Some(watch_proc);
            class.hInstance = w.instance;
            class.lpszClassName = WATCH_CLASS;
            SetLastError(0);
            if RegisterClassW(&class) == 0 {
                return Err(last_error("RegisterClassW"));
            }
            w.registered = true;
            // No WS_VISIBLE, no ShowWindow, no focus/foreground request.
            SetLastError(0);
            w.hwnd = CreateWindowExW(
                0,
                WATCH_CLASS,
                windows_sys::core::w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                0,
                0,
                w.instance,
                ptr::null(),
            );
            if w.hwnd == 0 {
                return Err(last_error("CreateWindowExW"));
            }
            let data = (&*w.invalidated as *const Cell<Option<WatchEvent>>) as isize;
            SetLastError(0);
            SetWindowLongPtrW(w.hwnd, GWLP_USERDATA, data);
            if GetWindowLongPtrW(w.hwnd, GWLP_USERDATA) != data {
                return Err(last_error("session watcher userdata"));
            }
            SetLastError(0);
            if WTSRegisterSessionNotification(w.hwnd, NOTIFY_FOR_THIS_SESSION) == 0 {
                return Err(last_error("WTSRegisterSessionNotification"));
            }
            w.subscribed = true;
        }
        Ok(w)
    }
    fn check(&self) -> Result<(), CaptureError> {
        // Drain only this worker-owned hidden window. PeekMessage also
        // delivers synchronous sent messages; never dispatch unrelated UI.
        // Stop under a flood rather than livelock or miss a privacy event.
        for _ in 0..32 {
            if let Some(reason) = self.invalidated.get() {
                return Err(CaptureError::SessionOrDisplayEvent(reason));
            }
            let mut msg: MSG = unsafe { zeroed() };
            if unsafe { PeekMessageW(&mut msg, self.hwnd, 0, 0, PM_REMOVE) } == 0 {
                return match self.invalidated.get() {
                    Some(reason) => Err(CaptureError::SessionOrDisplayEvent(reason)),
                    None => Ok(()),
                };
            }
            if let Some(reason) = watch_event(msg.message) {
                latch(&self.invalidated, reason);
                return Err(CaptureError::SessionOrDisplayEvent(
                    self.invalidated.get().unwrap_or(reason),
                ));
            }
            // Pop irrelevant messages; no dispatch except our own window.
            if msg.hwnd == self.hwnd {
                unsafe { DispatchMessageW(&msg) };
            }
        }
        latch(&self.invalidated, WatchEvent::QueueFlood);
        Err(CaptureError::SessionOrDisplayEvent(
            self.invalidated.get().unwrap_or(WatchEvent::QueueFlood),
        ))
    }
}
impl Drop for SessionWatch {
    fn drop(&mut self) {
        unsafe {
            if self.subscribed {
                WTSUnRegisterSessionNotification(self.hwnd);
            }
            if self.hwnd != 0 {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                DestroyWindow(self.hwnd);
            }
            if self.registered {
                UnregisterClassW(WATCH_CLASS, self.instance);
            }
        }
    }
}

// Album mode reuses the privacy/session latch only. It never constructs a
// display capture, resource DC, image buffer or accesses desktop pixels.
pub(crate) struct LocalSessionGuard {
    session: u32,
    watch: SessionWatch,
}
impl LocalSessionGuard {
    pub(crate) fn start(
        explicit: bool,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self, CaptureError> {
        require_activation(explicit, cancelled)?;
        let session = local_console()?;
        default_desktop()?;
        let guard = Self {
            session,
            watch: SessionWatch::start()?,
        };
        guard.check(cancelled)?;
        Ok(guard)
    }
    pub(crate) fn check(&self, cancelled: &impl Fn() -> bool) -> Result<(), CaptureError> {
        require_activation(true, cancelled)?;
        self.watch.check()?;
        if local_console()? != self.session {
            return Err(CaptureError::SessionUnavailable);
        }
        default_desktop()?;
        self.watch.check()?;
        require_activation(true, cancelled)
    }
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
    if monitor == 0 {
        return Err(CaptureError::DisplayChanged);
    }
    unsafe { SetLastError(0) };
    if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) } == 0 {
        return Err(last_error("GetMonitorInfoW"));
    }
    if info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY == 0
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
            SetLastError(0);
            r.source = CreateDCW(
                driver.as_ptr(),
                display.name.as_ptr(),
                ptr::null(),
                ptr::null(),
            );
            if r.source == 0 {
                return Err(last_error("CreateDCW"));
            }
            r.width = GetDeviceCaps(r.source, HORZRES as i32);
            r.height = GetDeviceCaps(r.source, VERTRES as i32);
            // Conservative fail-closed for unsupported DPI/device geometries.
            if r.width != display.bounds[2]
                || r.height != display.bounds[3]
                || r.width > 16384
                || r.height > 16384
            {
                return Err(CaptureError::DisplayGeometryMismatch {
                    monitor: (display.bounds[2], display.bounds[3]),
                    dc: (r.width, r.height),
                });
            }
            SetLastError(0);
            r.target = CreateCompatibleDC(r.source);
            if r.target == 0 {
                return Err(last_error("CreateCompatibleDC"));
            }
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = WIDTH as i32;
            info.bmiHeader.biHeight = -(HEIGHT as i32); // top-down rows
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut raw: *mut c_void = ptr::null_mut();
            SetLastError(0);
            r.dib = CreateDIBSection(r.target, &info, DIB_RGB_COLORS, &mut raw, 0, 0);
            if r.dib == 0 || raw.is_null() {
                return Err(last_error("CreateDIBSection"));
            }
            r.bits = raw.cast();
            SetLastError(0);
            let previous = SelectObject(r.target, r.dib);
            if previous == 0 || previous == -1 {
                return Err(last_error("SelectObject"));
            }
            r.previous = previous;
            SetLastError(0);
            if SetStretchBltMode(r.target, HALFTONE) == 0 {
                return Err(last_error("SetStretchBltMode"));
            }
            SetLastError(0);
            if SetBrushOrgEx(r.target, 0, 0, ptr::null_mut()) == 0 {
                return Err(last_error("SetBrushOrgEx"));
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
            SetLastError(0);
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
            // GetLastError immediately, before the next API can overwrite it.
            let copy_error = (copied == 0).then(|| last_error("StretchBlt"));
            SetLastError(0);
            let flushed = GdiFlush();
            let result = if let Some(e) = copy_error {
                Err(e)
            } else if flushed == 0 {
                Err(last_error("GdiFlush"))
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

// A genuinely black loading screen and protected/unavailable capture may
// look identical. Wait briefly without returning ANY frame or sending color.
// A display/session latch, cancellation or other native error remains fatal.
fn black_wait(since: &mut Option<Instant>, now: Instant) -> Result<(), CaptureError> {
    let first = *since.get_or_insert(now);
    if now.saturating_duration_since(first) >= MAX_BLACK_WAIT {
        return Err(CaptureError::BlackFrame);
    }
    Ok(())
}

pub(crate) struct PrimaryCapture {
    resources: Option<Resources>,
    watch: Option<SessionWatch>,
    display: Display,
    session: u32,
    next: Instant,
    black_since: Option<Instant>,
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
        let watch = SessionWatch::start()?;
        let display = primary()?;
        let resources = Resources::new(&display)?;
        let result = Self {
            resources: Some(resources),
            watch: Some(watch),
            display,
            session,
            next: Instant::now(),
            black_since: None,
        };
        result.check(cancelled)?;
        Ok(result)
    }

    fn check(&self, cancelled: &impl Fn() -> bool) -> Result<(), CaptureError> {
        if cancelled() {
            return Err(CaptureError::Cancelled);
        }
        self.watch.as_ref().ok_or(CaptureError::Stopped)?.check()?;
        if local_console()? != self.session {
            return Err(CaptureError::SessionUnavailable);
        }
        default_desktop()?;
        if primary()? != self.display {
            return Err(CaptureError::DisplayChanged);
        }
        self.watch.as_ref().ok_or(CaptureError::Stopped)?.check()?;
        if cancelled() {
            return Err(CaptureError::Cancelled);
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
            self.stop();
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
        let started = Instant::now();
        let frame = self
            .resources
            .as_mut()
            .ok_or(CaptureError::Stopped)?
            .capture();
        self.next = started + INTERVAL;
        // Recheck even an all-black result; never wait/resume after a session,
        // display or cancellation event. Drop/zero temporary pixels on error.
        self.check(cancelled)?;
        let now = Instant::now();
        if self
            .black_since
            .is_some_and(|since| now.saturating_duration_since(since) >= MAX_BLACK_WAIT)
        {
            return Err(CaptureError::BlackFrame);
        }
        match frame {
            Ok(frame) => {
                self.black_since = None;
                Ok(Some(frame))
            }
            Err(CaptureError::BlackFrame) => {
                black_wait(&mut self.black_since, now)?;
                Ok(None)
            }
            Err(e) => Err(e),
        }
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
            self.stop();
            return result;
        }
        if self.black_since.is_some() {
            // No old frame/write while waiting. Expired wait is fatal.
            if let Err(e) = black_wait(&mut self.black_since, Instant::now()) {
                self.stop();
                return Err(e);
            }
            return Err(CaptureError::WaitingBlack);
        }
        Ok(())
    }

    pub(crate) fn waiting_black(&self) -> bool {
        self.black_since.is_some()
    }

    pub(crate) fn stop(&mut self) {
        self.resources.take();
        self.watch.take();
        self.black_since = None;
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
    fn cadence_is_at_most_thirty_hz() {
        assert_eq!(INTERVAL, Duration::from_nanos(33_333_334));
        assert!(INTERVAL.as_nanos() * MAX_FPS as u128 >= 1_000_000_000);
    }

    #[test]
    fn all_session_change_and_display_messages_latch_without_windows_calls() {
        for msg in [
            WM_WTSSESSION_CHANGE,
            WM_DISPLAYCHANGE,
            WM_POWERBROADCAST,
            WM_CLOSE,
            WM_QUERYENDSESSION,
            WM_ENDSESSION,
            WM_QUIT,
        ] {
            assert!(invalidating_message(msg));
        }
        assert!(!invalidating_message(0));
    }

    #[test]
    fn first_event_reason_is_latched_until_explicit_restart() {
        let state = Cell::new(None);
        latch(&state, watch_event(WM_DISPLAYCHANGE).unwrap());
        latch(&state, watch_event(WM_WTSSESSION_CHANGE).unwrap());
        assert_eq!(state.get(), Some(WatchEvent::Display));
        assert!(
            format!(
                "{:?}",
                CaptureError::SessionOrDisplayEvent(WatchEvent::Display)
            )
            .contains("Apply again")
        );
    }

    #[test]
    fn native_and_black_errors_have_actionable_no_bypass_diagnostics() {
        let e = CaptureError::NativeFailure {
            stage: "StretchBlt",
            code: 5,
        };
        let m = format!("{e:?}");
        assert!(m.contains("Win32 code 5") && m.contains("borderless/windowed"));
        let m = format!("{:?}", CaptureError::BlackFrame);
        assert!(
            m.contains("genuinely black")
                && m.contains("protected")
                && m.contains("explicitly Apply")
        );
        let e = CaptureError::DisplayGeometryMismatch {
            monitor: (1920, 1080),
            dc: (1536, 864),
        };
        assert!(format!("{e:?}").contains("no pixels taken"));
    }

    #[test]
    fn black_wait_is_bounded_no_extension_or_old_frame() {
        let now = Instant::now();
        let mut state = None;
        assert!(black_wait(&mut state, now).is_ok());
        assert_eq!(state, Some(now));
        assert!(black_wait(&mut state, now + Duration::from_millis(1999)).is_ok());
        assert_eq!(state, Some(now));
        assert_eq!(
            black_wait(&mut state, now + MAX_BLACK_WAIT),
            Err(CaptureError::BlackFrame)
        );
        assert!(format!("{:?}", CaptureError::WaitingBlack).contains("no new color sent"));
    }
}
