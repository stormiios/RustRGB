//! Explicit, independent native Govee-only worker. No OpenRGB connection,
//! no HID, screen/album capture, process launch, power-on or automatic Apply.
use super::{NativeDevice, NativeError as E, NativeFrame, NativePermit};
use crate::{
    ambience_capture::LocalSessionGuard,
    govee::{Lamp, LampStatus},
    native_govee::{NativeGovee, scan_exact},
};
use std::{
    os::windows::io::{FromRawHandle, OwnedHandle},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, SetLastError},
    System::Threading::CreateMutexW,
};
const SCAN_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeGoveeStatus {
    NotScanned,
    Ready,
    Locked,
    Sent,
    Incomplete,
    Stopped,
}

#[derive(Debug, Clone, Copy)]
pub struct NativeGoveeSnapshot {
    pub busy: bool,
    pub status: NativeGoveeStatus,
    pub message: &'static str,
    /// Historical read-only status, never the unacknowledged requested value.
    pub brightness: Option<u8>,
    pub rgb: Option<[u8; 3]>,
    pub can_apply: bool,
    scanned_at: Option<Instant>,
}
impl Default for NativeGoveeSnapshot {
    fn default() -> Self {
        Self {
            busy: false,
            status: NativeGoveeStatus::NotScanned,
            message: "Native desk-light control is idle. Scan explicitly before Apply.",
            brightness: None,
            rgb: None,
            can_apply: false,
            scanned_at: None,
        }
    }
}
impl NativeGoveeSnapshot {
    fn readiness(&self) -> bool {
        !self.busy
            && matches!(
                self.status,
                NativeGoveeStatus::Ready | NativeGoveeStatus::Sent
            )
            && self.scanned_at.is_some_and(|t| t.elapsed() < SCAN_TTL)
    }
    fn stopped(&mut self) {
        self.status = NativeGoveeStatus::Stopped;
        self.message =
            "Stopped. Last or partially sent light color may remain. Scan again before Apply.";
        self.brightness = None;
        self.rgb = None;
        self.scanned_at = None;
        self.can_apply = false;
    }
}

#[derive(Clone, Copy)]
enum Command {
    Scan,
    Apply { rgb: [u8; 3], brightness: u8 },
}
struct Context {
    generation: Arc<AtomicU64>,
    token: u64,
}
impl Context {
    fn cancelled(&self) -> bool {
        self.generation.load(Ordering::Acquire) != self.token
    }
}

trait Ops: Send + 'static {
    type Proof: Send + 'static;
    fn scan(&mut self, c: &Context) -> Result<(Self::Proof, LampStatus), E>;
    fn apply(
        &mut self,
        proof: &Self::Proof,
        rgb: [u8; 3],
        brightness: u8,
        c: &Context,
    ) -> Result<(), E>;
}
struct LiveOps;
impl Ops for LiveOps {
    type Proof = Lamp;
    fn scan(&mut self, c: &Context) -> Result<(Lamp, LampStatus), E> {
        // Local session guard only (never takes a desktop frame).
        let session =
            LocalSessionGuard::start(true, &|| c.cancelled()).map_err(|_| E::NotAuthorized)?;
        let cancelled = || c.cancelled() || session.check(&|| c.cancelled()).is_err();
        scan_exact(&cancelled)
    }
    fn apply(&mut self, desk: &Lamp, rgb: [u8; 3], brightness: u8, c: &Context) -> Result<(), E> {
        let session =
            LocalSessionGuard::start(true, &|| c.cancelled()).map_err(|_| E::NotAuthorized)?;
        let cancelled = || c.cancelled() || session.check(&|| c.cancelled()).is_err();
        if cancelled() {
            return Err(E::Cancelled);
        }
        // Only this child module can mint authority. An owner-confirmed
        // command, scan proof, same session, absence of competing writer and
        // generation are required. The adapter repeats the writer guard.
        if crate::backend::native_competing_writer() {
            return Err(E::NotAuthorized);
        }
        if cancelled() {
            return Err(E::Cancelled);
        }
        let mut permit = NativePermit::physical_govee(
            desk.clone(),
            rgb,
            brightness,
            c.generation.clone(),
            c.token,
        )?;
        NativeGovee::new().apply(
            NativeFrame::Static { rgb, brightness },
            &mut permit,
            &cancelled,
        )
    }
}

pub struct NativeGoveeController {
    tx: Option<SyncSender<(Command, u64)>>,
    shared: Arc<Mutex<NativeGoveeSnapshot>>,
    generation: Arc<AtomicU64>,
}
impl NativeGoveeController {
    /// Called only by explicit native-live launch; same per-session singleton
    /// as legacy RustRGB. Inert worker: no discovery/session/network/process
    /// checks until explicit Scan or Apply. No existing app is stopped.
    pub fn new() -> Result<Self, E> {
        let name = windows_sys::core::w!("RustRGB");
        unsafe { SetLastError(0) };
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name) };
        let status = unsafe { GetLastError() };
        if handle == 0 {
            return Err(E::Unavailable);
        }
        let guard = unsafe { OwnedHandle::from_raw_handle(handle as _) };
        if status == ERROR_ALREADY_EXISTS {
            return Err(E::NotAuthorized);
        }
        Self::spawn(LiveOps, Some(guard))
    }
    fn spawn<O: Ops>(ops: O, guard: Option<OwnedHandle>) -> Result<Self, E> {
        let (tx, rx) = mpsc::sync_channel(1);
        let shared = Arc::new(Mutex::new(NativeGoveeSnapshot::default()));
        let generation = Arc::new(AtomicU64::new(0));
        let (shared_worker, generation_worker) = (shared.clone(), generation.clone());
        thread::Builder::new()
            .name("RustRGB native desk light".into())
            .spawn(move || {
                let _singleton = guard;
                run(ops, rx, shared_worker, generation_worker);
            })
            .map_err(|_| E::Unavailable)?;
        Ok(Self {
            tx: Some(tx),
            shared,
            generation,
        })
    }
    pub fn snapshot(&self) -> NativeGoveeSnapshot {
        let mut s = *self.shared.lock().unwrap();
        s.can_apply = s.readiness();
        if !s.busy
            && matches!(s.status, NativeGoveeStatus::Ready | NativeGoveeStatus::Sent)
            && !s.can_apply
        {
            s.message = "Desk-light status is historical and expired. Scan again before Apply.";
        }
        s
    }
    pub fn scan(&self) -> Result<(), E> {
        self.submit(Command::Scan)
    }
    /// UI must call only after separate confirmation of frozen RGB/brightness.
    /// This API has no other device target or dynamic-effect argument.
    pub fn apply(&self, rgb: [u8; 3], brightness: u8, confirmed: bool) -> Result<(), E> {
        if !confirmed {
            return Err(E::NotAuthorized);
        }
        if !(1..=100).contains(&brightness) {
            return Err(E::InvalidFrame);
        }
        self.submit(Command::Apply { rgb, brightness })
    }
    fn submit(&self, cmd: Command) -> Result<(), E> {
        let mut state = self.shared.lock().map_err(|_| E::Unavailable)?;
        if state.busy {
            return Err(E::Unavailable);
        }
        if matches!(cmd, Command::Apply { .. }) && !state.readiness() {
            return Err(E::NotAuthorized);
        }
        let token = self.generation.load(Ordering::Acquire);
        state.busy = true;
        state.can_apply = false;
        state.message = match cmd {
            Command::Scan => "Scanning approved desk light (read-only)...",
            Command::Apply { .. } => {
                "Revalidating same desk light and sending confirmed static color..."
            }
        };
        if self
            .tx
            .as_ref()
            .ok_or(E::Unavailable)?
            .try_send((cmd, token))
            .is_err()
        {
            state.busy = false;
            state.status = NativeGoveeStatus::Locked;
            state.scanned_at = None;
            state.message = "Worker unavailable. Scan again.";
            return Err(E::Unavailable);
        }
        Ok(())
    }
    pub fn stop(&self) {
        if let Ok(mut state) = self.shared.lock() {
            // Serialized with worker publication: Stop cannot be overwritten
            // by a late successful completion of an older generation.
            self.generation.fetch_add(1, Ordering::AcqRel);
            state.stopped();
        } else {
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
    }
}
impl Drop for NativeGoveeController {
    fn drop(&mut self) {
        self.stop();
        self.tx.take();
    }
}

fn error_message(e: E, apply: bool) -> &'static str {
    if apply {
        use super::GoveeApplyIssue as I;
        return match e {
            E::GoveeApply { issue, attempted: false } => match issue {
                I::Permit => "No color packet attempted: frame permit denied. Scan again.",
                I::Binding => "No color packet attempted: private binding validation failed. Scan again.",
                I::CompetingWriter => "No color packet attempted: competing RGB writer detected. Close it and scan again.",
                I::SessionOrCancel => "No color packet attempted: local session invalidated or cancelled. Scan again.",
                I::Discovery => "No color packet attempted: fresh LAN discovery or exclusive UDP failed. Scan again.",
                I::Identity => "No color packet attempted: identity or discovery freshness check failed. Scan again.",
                I::Status => "No color packet attempted: fresh ON status missing or expired. Scan again.",
                I::Off => "No color packet attempted: desk light is OFF. Turn it on first.",
                I::Guard => "No color packet attempted: authorization, binding or competing-writer recheck failed. Scan again.",
                I::BrightnessSocket | I::ColorSocket => "No color packet attempted: send unavailable. Scan again.",
            },
            E::GoveeApply { issue, attempted: true } => match issue {
                I::Identity => "Possible partial send: identity or discovery freshness expired. Scan and verify.",
                I::Status => "Possible partial send: ON status expired between sends. Scan and verify.",
                I::Guard | I::Permit | I::Binding | I::CompetingWriter => "Possible partial send: authorization recheck failed. Scan and verify.",
                I::SessionOrCancel => "Possible partial send: local session invalidated or cancelled. Scan and verify.",
                I::BrightnessSocket => "Brightness datagram attempted but failed or incomplete. Scan and verify.",
                I::ColorSocket => "Color datagram attempted but failed or incomplete. Scan and verify.",
                I::Discovery | I::Off => "Possible partial send: device availability changed. Scan and verify.",
            },
            E::NotAuthorized => "No color packet attempted: scan expired or local session/permit not authorized. Scan again.",
            E::Cancelled => "No color packet attempted: operation cancelled before authorization.",
            _ => "No color packet attempted: invalid frame or worker preflight failed. Scan again.",
        };
    }
    match e {
        E::NotAuthorized => {
            "Native control locked. Close competing RGB programs, including OpenRGB, and use the local unlocked desktop."
        }
        E::IdentityMismatch => {
            "Approved desk-light binding missing, unsafe, ambiguous or changed. No control authorized."
        }
        E::Unavailable => {
            "Desk light unavailable or exclusive UDP 4002 unavailable. Check LAN Control and competing writers."
        }
        E::Protocol => "No fresh valid desk-light status. Scan again.",
        E::Cancelled => "Scan stopped. No color sent.",
        _ => "Native desk-light scan failed. No control authorized.",
    }
}

fn run<O: Ops>(
    mut ops: O,
    rx: Receiver<(Command, u64)>,
    shared: Arc<Mutex<NativeGoveeSnapshot>>,
    generation: Arc<AtomicU64>,
) {
    let mut proof: Option<(O::Proof, Instant)> = None;
    while let Ok((cmd, token)) = rx.recv() {
        let c = Context {
            generation: generation.clone(),
            token,
        };
        let apply = matches!(cmd, Command::Apply { .. });
        let mut observed = None;
        let result = if c.cancelled() {
            Err(E::Cancelled)
        } else {
            match cmd {
                Command::Scan => {
                    proof = None;
                    ops.scan(&c).map(|(identity, status)| {
                        observed = Some(status);
                        if status.on {
                            proof = Some((identity, Instant::now()))
                        }
                    })
                }
                Command::Apply { rgb, brightness } => match proof.as_ref() {
                    Some((identity, at)) if at.elapsed() < SCAN_TTL => {
                        ops.apply(identity, rgb, brightness, &c)
                    }
                    _ => Err(E::NotAuthorized),
                },
            }
        };
        let mut state = match shared.lock() {
            Ok(s) => s,
            Err(_) => return,
        };
        state.busy = false;
        if c.cancelled() || matches!(result, Err(E::Cancelled)) {
            proof = None;
            state.stopped();
            continue;
        }
        match result {
            Ok(()) if apply => {
                // UDP success is not confirmation; preserve historical scan
                // RGB/brightness rather than displaying requested values as observed.
                state.status = NativeGoveeStatus::Sent;
                state.message =
                    "Static commands sent. Verify actual desk light; no hardware acknowledgement.";
            }
            Ok(()) => {
                let Some(status) = observed else {
                    proof = None;
                    state.status = NativeGoveeStatus::Locked;
                    state.message = "No valid observed desk-light status.";
                    state.scanned_at = None;
                    state.rgb = None;
                    state.brightness = None;
                    state.can_apply = false;
                    continue;
                };
                state.rgb = Some(status.rgb);
                state.brightness = Some(status.brightness);
                state.scanned_at = proof.as_ref().map(|(_, t)| *t);
                if status.on {
                    state.status = NativeGoveeStatus::Ready;
                    state.message = "Approved desk light responded ON. Static Apply requires fresh confirmation.";
                } else {
                    state.status = NativeGoveeStatus::Locked;
                    state.message = "Approved desk light responded OFF. No automatic power-on.";
                }
            }
            Err(e) => {
                proof = None;
                state.scanned_at = None;
                state.rgb = None;
                state.brightness = None;
                state.status = if apply && matches!(e, E::GoveeApply { attempted: true, .. }) {
                    NativeGoveeStatus::Incomplete
                } else {
                    NativeGoveeStatus::Locked
                };
                state.message = error_message(e, apply);
            }
        }
        state.can_apply = state.readiness();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    struct Mock {
        scans: Arc<AtomicUsize>,
        applies: Arc<AtomicUsize>,
        on: bool,
        hold: bool,
    }
    impl Ops for Mock {
        type Proof = u8;
        fn scan(&mut self, _: &Context) -> Result<(u8, LampStatus), E> {
            self.scans.fetch_add(1, Ordering::SeqCst);
            Ok((
                7,
                LampStatus {
                    on: self.on,
                    rgb: [8, 9, 10],
                    brightness: 20,
                    kelvin: 0,
                },
            ))
        }
        fn apply(&mut self, p: &u8, _: [u8; 3], _: u8, c: &Context) -> Result<(), E> {
            assert_eq!(*p, 7);
            self.applies.fetch_add(1, Ordering::SeqCst);
            if self.hold {
                let until = Instant::now() + Duration::from_secs(2);
                while !c.cancelled() && Instant::now() < until {
                    thread::sleep(Duration::from_millis(2));
                }
                return Err(E::Cancelled);
            }
            Ok(())
        }
    }
    fn make(on: bool, hold: bool) -> (NativeGoveeController, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let scans = Arc::new(AtomicUsize::new(0));
        let applies = Arc::new(AtomicUsize::new(0));
        let c = NativeGoveeController::spawn(
            Mock {
                scans: scans.clone(),
                applies: applies.clone(),
                on,
                hold,
            },
            None,
        )
        .unwrap();
        (c, scans, applies)
    }
    fn wait(c: &NativeGoveeController) -> NativeGoveeSnapshot {
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            let s = c.snapshot();
            if !s.busy {
                return s;
            }
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(2))
        }
    }
    #[test]
    fn inert_and_only_explicit_confirmed_static_after_scan() {
        let (c, scans, applies) = make(true, false);
        assert_eq!(c.snapshot().status, NativeGoveeStatus::NotScanned);
        assert_eq!(scans.load(Ordering::SeqCst), 0);
        assert_eq!(c.apply([20; 3], 25, true), Err(E::NotAuthorized));
        c.scan().unwrap();
        let s = wait(&c);
        assert_eq!(s.status, NativeGoveeStatus::Ready);
        assert!(s.can_apply);
        assert_eq!(c.apply([20; 3], 25, false), Err(E::NotAuthorized));
        assert_eq!(c.apply([20; 3], 0, true), Err(E::InvalidFrame));
        c.apply([20; 3], 25, true).unwrap();
        let s = wait(&c);
        assert_eq!(s.status, NativeGoveeStatus::Sent);
        assert_eq!(s.rgb, Some([8, 9, 10]));
        assert_eq!(s.brightness, Some(20));
        assert_eq!(applies.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn off_status_and_stop_are_fail_closed() {
        let (c, _, applies) = make(false, false);
        c.scan().unwrap();
        assert_eq!(wait(&c).status, NativeGoveeStatus::Locked);
        assert_eq!(c.apply([20; 3], 25, true), Err(E::NotAuthorized));
        assert_eq!(applies.load(Ordering::SeqCst), 0);
        c.stop();
        assert_eq!(c.snapshot().status, NativeGoveeStatus::Stopped);
    }
    #[test]
    fn stop_cancels_inflight_and_blocks_late_success() {
        let (c, _, applies) = make(true, true);
        c.scan().unwrap();
        wait(&c);
        c.apply([20; 3], 25, true).unwrap();
        let until = Instant::now() + Duration::from_secs(1);
        while applies.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(2))
        }
        c.stop();
        let s = wait(&c);
        assert_eq!(s.status, NativeGoveeStatus::Stopped);
        assert!(!s.can_apply);
        assert_eq!(c.apply([20; 3], 25, true), Err(E::NotAuthorized));
    }
    #[test]
    fn apply_messages_report_phase_without_identity_or_false_send_claim() {
        use super::super::GoveeApplyIssue as I;
        let pre = error_message(E::GoveeApply { issue: I::Status, attempted: false }, true);
        assert!(pre.starts_with("No color packet attempted:"));
        assert!(pre.contains("status"));
        let partial = error_message(E::GoveeApply { issue: I::Status, attempted: true }, true);
        assert!(partial.starts_with("Possible partial send:"));
        assert!(error_message(E::GoveeApply { issue: I::BrightnessSocket, attempted: true }, true)
            .starts_with("Brightness datagram attempted"));
        assert!(error_message(E::GoveeApply { issue: I::ColorSocket, attempted: true }, true)
            .starts_with("Color datagram attempted"));
        assert!(error_message(E::NotAuthorized, true).starts_with("No color packet attempted:"));
    }

    #[test]
    fn stale_scan_never_enables_apply() {
        let s = NativeGoveeSnapshot {
            status: NativeGoveeStatus::Ready,
            scanned_at: Some(Instant::now() - SCAN_TTL),
            ..Default::default()
        };
        assert!(!s.readiness());
    }
}
