//! Native, desk-only Govee H6047 adapter for the new driver contract.
//! Reuses the existing LAN driver and exact private approval file; no OpenRGB
//! SDK, public device identity, persistent IP, power-on, or dynamic frames.
//!
//! Official control API: https://app-h5.govee.com/user-manual/wlan-guide
//! It documents discovery/status plus static power, brightness, and color
//! commands, but not a streaming session, authenticated identity on each write,
//! documented sustained update rate, or write acknowledgement. This adapter
//! therefore exposes one logical static color only. The prior LAN path worked
//! physically; this new integration is unverified until user-present acceptance.

use crate::{
    govee::{AllowedId, ColorSendPhase, Lamp, LampStatus, Lan},
    native::{
        GoveeApplyIssue as Issue, NativeCapabilities, NativeDevice, NativeError, NativeFrame, NativePermit, NativeTarget,
    },
    native_binding::BindingGuard,
};
use std::io;

/// Constructing the adapter is inert. It cannot discover devices, read the
/// private approval binding, or open a socket until a native permit is consumed.
#[derive(Default)]
pub struct NativeGovee;

impl NativeGovee {
    pub fn new() -> Self {
        Self
    }
}

fn apply_checked<P>(
    frame: NativeFrame<'_>,
    cancelled: &dyn Fn() -> bool,
    permit: &mut P,
    authorize: impl FnOnce(&mut P) -> Result<(), NativeError>,
    transport: impl FnOnce(&mut P, [u8; 3], u8) -> Result<(), NativeError>,
) -> Result<(), NativeError> {
    if cancelled() {
        return Err(NativeError::Cancelled);
    }
    let (rgb, brightness) = match frame {
        NativeFrame::Static { rgb, brightness } => (rgb, brightness),
        // Even a one-element pixel frame is not a supported capability.
        NativeFrame::Pixels(_) => return Err(NativeError::Unsupported),
    };
    if !(1..=100).contains(&brightness) {
        return Err(NativeError::InvalidFrame);
    }
    authorize(permit)?;
    if cancelled() {
        return Err(NativeError::Cancelled);
    }
    transport(permit, rgb, brightness)
}

fn common_guard(binding: &BindingGuard, cancelled: &dyn Fn() -> bool) -> Result<(), NativeError> {
    if cancelled() {
        return Err(NativeError::Cancelled);
    }
    if crate::backend::native_competing_writer() {
        return Err(NativeError::NotAuthorized);
    }
    binding.check(cancelled)?;
    if cancelled() {
        return Err(NativeError::Cancelled);
    }
    Ok(())
}

fn guard(
    permit: &NativePermit,
    binding: &BindingGuard,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), NativeError> {
    permit.check(NativeTarget::Govee, cancelled).map_err(|e| pre_send(Issue::Permit, e))?;
    permit.allow_physical().map_err(|e| pre_send(Issue::Permit, e))?;
    // Same gates as Scan, but preserve bounded, nonidentifying failure categories.
    common_guard(binding, cancelled).map_err(|e| pre_send(match e {
        NativeError::IdentityMismatch => Issue::Binding,
        NativeError::NotAuthorized => Issue::CompetingWriter,
        _ => Issue::Guard,
    }, e))?;
    permit.check(NativeTarget::Govee, cancelled).map_err(|e| pre_send(Issue::Permit, e))
}

fn operation<T>(
    result: io::Result<T>,
    denied: Option<NativeError>,
    otherwise: NativeError,
) -> Result<T, NativeError> {
    if let Some(e) = denied {
        return Err(e);
    }
    result.map_err(|_| otherwise)
}

fn discover_bound(
    approval: &AllowedId,
    mut authorize: impl FnMut() -> Result<(), NativeError>,
) -> Result<Lan, NativeError> {
    let mut denied = None;
    let result = Lan::discover_guarded(|| {
        if let Err(e) = authorize() {
            denied = Some(e);
            return Err(io::Error::other("Native discovery cancelled or locked"));
        }
        Ok(())
    });
    let mut lan = operation(result, denied, NativeError::Unavailable)?;
    authorize()?;
    lan.restrict(approval)
        .map_err(|_| NativeError::IdentityMismatch)?;
    let [desk] = lan.lamps.as_slice() else {
        return Err(NativeError::IdentityMismatch);
    };
    if !approval.matches(desk) {
        return Err(NativeError::IdentityMismatch);
    }
    Ok(lan)
}

fn read_bound(
    lan: &Lan,
    desk: &Lamp,
    mut authorize: impl FnMut() -> Result<(), NativeError>,
) -> Result<LampStatus, NativeError> {
    let mut denied = None;
    let result = lan.read_status_guarded(desk, || {
        if let Err(e) = authorize() {
            denied = Some(e);
            return Err(io::Error::other("Native status cancelled or locked"));
        }
        Ok(())
    });
    let snapshot = operation(result, denied, NativeError::Protocol)?;
    authorize()?;
    if !snapshot.is_fresh() {
        return Err(NativeError::Protocol);
    }
    Ok(snapshot.state)
}

// Called only by the explicit native-live Scan worker. No physical write
// permit is minted. Identity never leaves the worker; status only reaches UI.
pub(crate) fn scan_exact(cancelled: &dyn Fn() -> bool) -> Result<(Lamp, LampStatus), NativeError> {
    if cancelled() {
        return Err(NativeError::Cancelled);
    }
    if crate::backend::native_competing_writer() {
        return Err(NativeError::NotAuthorized);
    }
    let binding = BindingGuard::open(cancelled)?;
    common_guard(&binding, cancelled)?;
    let approval = AllowedId::load().map_err(|_| NativeError::IdentityMismatch)?;
    let lan = discover_bound(&approval, || common_guard(&binding, cancelled))?;
    let [desk] = lan.lamps.as_slice() else {
        return Err(NativeError::IdentityMismatch);
    };
    let status = read_bound(&lan, desk, || common_guard(&binding, cancelled))?;
    Ok((desk.clone(), status))
}

fn failure(issue: Issue, attempted: bool) -> NativeError {
    NativeError::GoveeApply { issue, attempted }
}

fn pre_send(issue: Issue, error: NativeError) -> NativeError {
    failure(match error {
        NativeError::GoveeApply { issue, .. } => issue,
        NativeError::Cancelled => Issue::SessionOrCancel,
        _ => issue,
    }, false)
}

fn classify_color(phase: ColorSendPhase, attempted: bool, denied: Option<NativeError>) -> NativeError {
    let issue = match (phase, denied) {
        (_, Some(NativeError::GoveeApply { issue, .. })) => issue,
        (_, Some(NativeError::Cancelled)) => Issue::SessionOrCancel,
        (_, Some(NativeError::IdentityMismatch)) => Issue::Identity,
        (_, Some(NativeError::NotAuthorized)) => Issue::Guard,
        (ColorSendPhase::Identity, _) => Issue::Identity,
        (ColorSendPhase::Status, _) => Issue::Status,
        (ColorSendPhase::Guard, _) => Issue::Guard,
        (ColorSendPhase::BrightnessAttempt, _) => Issue::BrightnessSocket,
        (ColorSendPhase::ColorAttempt, _) => Issue::ColorSocket,
    };
    failure(issue, attempted)
}

fn send_static(
    rgb: [u8; 3],
    brightness: u8,
    permit: &mut NativePermit,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), NativeError> {
    // Mock authority is denied before ANY private access, session or LAN.
    permit.allow_physical().map_err(|e| pre_send(Issue::Permit, e))?;
    permit.check(NativeTarget::Govee, cancelled).map_err(|e| pre_send(Issue::Permit, e))?;
    if crate::backend::native_competing_writer() {
        return Err(failure(Issue::CompetingWriter, false));
    }
    let binding = BindingGuard::open(cancelled).map_err(|e| pre_send(Issue::Binding, e))?;
    guard(permit, &binding, cancelled).map_err(|e| pre_send(Issue::Guard, e))?;
    let approval = AllowedId::load().map_err(|_| failure(Issue::Binding, false))?;
    let lan = discover_bound(&approval, || guard(permit, &binding, cancelled))
        .map_err(|e| pre_send(match e {
            NativeError::IdentityMismatch => Issue::Identity,
            NativeError::NotAuthorized => Issue::Guard,
            _ => Issue::Discovery,
        }, e))?;
    let [desk] = lan.lamps.as_slice() else {
        return Err(failure(Issue::Identity, false));
    };
    // Frozen Scan identity, command RGB/brightness and worker generation
    // must still match; new IP or changed binding requires new Scan/Apply.
    permit.check_govee_frame(desk, rgb, brightness).map_err(|e| pre_send(Issue::Identity, e))?;
    let status = read_bound(&lan, desk, || guard(permit, &binding, cancelled))
        .map_err(|e| pre_send(if e == NativeError::NotAuthorized { Issue::Guard } else { Issue::Status }, e))?;
    if !status.on {
        return Err(failure(Issue::Off, false));
    }
    let mut denied = None;
    let phase = std::cell::Cell::new(ColorSendPhase::Status);
    let attempted = std::cell::Cell::new(false);
    let result = lan.color_guarded_progress(desk, rgb, brightness, true, || {
        let result = guard(permit, &binding, cancelled)
            .and_then(|_| permit.check_govee_frame(desk, rgb, brightness));
        if let Err(e) = result {
            denied = Some(e);
            return Err(io::Error::other("Native desk authorization lost"));
        }
        Ok(())
    }, |next| {
        phase.set(next);
        if matches!(next, ColorSendPhase::BrightnessAttempt | ColorSendPhase::ColorAttempt) {
            attempted.set(true);
        }
    });
    // UDP success means both bounded datagrams were sent, not acknowledged.
    // Never retry or send a power-on command on partial/cancel/failure.
    result.map_err(|_| classify_color(phase.get(), attempted.get(), denied))
}

impl NativeDevice for NativeGovee {
    fn capabilities(&self) -> NativeCapabilities {
        NativeCapabilities {
            target: NativeTarget::Govee,
            leds: 1, // logical uniform output, NOT a physical LED count
            per_led: false,
            physical_verified: false, // this wrapper has not been accepted on hardware
        }
    }

    fn apply(
        &mut self,
        frame: NativeFrame<'_>,
        permit: &mut NativePermit,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError> {
        apply_checked(
            frame,
            cancelled,
            permit,
            |permit| permit.authorize(NativeTarget::Govee, cancelled),
            |permit, rgb, brightness| send_static(rgb, brightness, permit, cancelled),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn color_diagnostics_distinguish_no_attempt_from_possible_partial() {
        assert_eq!(classify_color(ColorSendPhase::Status, false, None),
            failure(Issue::Status, false));
        assert_eq!(classify_color(ColorSendPhase::Status, true, None),
            failure(Issue::Status, true));
        assert_eq!(classify_color(ColorSendPhase::ColorAttempt, true, None),
            failure(Issue::ColorSocket, true));
        assert_eq!(classify_color(ColorSendPhase::Guard, true, Some(NativeError::Cancelled)),
            failure(Issue::SessionOrCancel, true));
    }

    #[test]
    fn inert_capability_static_logical_only() {
        let driver = NativeGovee::new();
        let c = driver.capabilities();
        assert!(matches!(c.target, NativeTarget::Govee));
        assert_eq!(c.leds, 1);
        assert!(!c.per_led);
        assert!(!c.physical_verified);
    }

    #[test]
    fn malformed_and_dynamic_never_reach_transport() {
        let no_auth = |_: &mut ()| panic!("Invalid frame must not consume authorization");
        let no_write = |_: &mut (), _, _| panic!("No hardware or network");
        for brightness in [0, 101, 255] {
            let invalid = NativeFrame::Static {
                rgb: [11, 22, 33],
                brightness,
            };
            assert!(matches!(
                apply_checked(invalid, &|| false, &mut (), no_auth, no_write),
                Err(NativeError::InvalidFrame)
            ));
        }
        for pixels in [&[][..], &[[12, 40, 88]][..], &[[1, 2, 3], [4, 5, 6]][..]] {
            assert!(matches!(
                apply_checked(
                    NativeFrame::Pixels(pixels),
                    &|| false,
                    &mut (),
                    no_auth,
                    no_write
                ),
                Err(NativeError::Unsupported)
            ));
        }
    }

    #[test]
    fn denial_cancellation_and_one_shot_mock() {
        let frame = || NativeFrame::Static {
            rgb: [17, 99, 203],
            brightness: 54,
        };
        let writes = Cell::new(0);
        let mut used = false;
        let mock_authorize = |used: &mut bool| {
            if std::mem::replace(used, true) {
                Err(NativeError::NotAuthorized)
            } else {
                Ok(())
            }
        };
        let mock_transport = |_: &mut bool, rgb, level| {
            assert_eq!(rgb, [17, 99, 203]);
            assert_eq!(level, 54);
            writes.set(writes.get() + 1);
            Ok(())
        };

        assert!(matches!(
            apply_checked(frame(), &|| true, &mut used, mock_authorize, mock_transport),
            Err(NativeError::Cancelled)
        ));
        assert!(!used);
        assert_eq!(writes.get(), 0);

        assert!(matches!(
            apply_checked(
                frame(),
                &|| false,
                &mut used,
                |_| Err(NativeError::NotAuthorized),
                mock_transport
            ),
            Err(NativeError::NotAuthorized)
        ));
        assert_eq!(writes.get(), 0);

        let cancelled = Cell::new(false);
        assert!(matches!(
            apply_checked(
                frame(),
                &|| cancelled.get(),
                &mut used,
                |_| {
                    cancelled.set(true);
                    Ok(())
                },
                mock_transport
            ),
            Err(NativeError::Cancelled)
        ));
        assert_eq!(writes.get(), 0);

        assert!(
            apply_checked(
                frame(),
                &|| false,
                &mut used,
                mock_authorize,
                mock_transport
            )
            .is_ok()
        );
        assert_eq!(writes.get(), 1);
        assert!(matches!(
            apply_checked(
                frame(),
                &|| false,
                &mut used,
                mock_authorize,
                mock_transport
            ),
            Err(NativeError::NotAuthorized)
        ));
        assert_eq!(writes.get(), 1);
    }

    #[test]
    fn endpoint_brightness_and_transport_error_propagation() {
        for brightness in [1, 100] {
            let result = apply_checked(
                NativeFrame::Static {
                    rgb: [0, 255, 0],
                    brightness,
                },
                &|| false,
                &mut (),
                |_| Ok(()),
                |_, rgb, level| {
                    assert_eq!(rgb, [0, 255, 0]);
                    assert_eq!(level, brightness);
                    Err(NativeError::Protocol)
                },
            );
            assert!(matches!(result, Err(NativeError::Protocol)));
        }
    }
}
