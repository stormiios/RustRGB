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
    govee::{AllowedId, Lan},
    native::{
        NativeCapabilities, NativeDevice, NativeError, NativeFrame, NativePermit, NativeTarget,
    },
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

fn guard(permit: &mut NativePermit, cancelled: &dyn Fn() -> bool) -> Result<(), NativeError> {
    permit.check(NativeTarget::Govee, cancelled)?;
    // Existing single-controller safety check: no SDK or OpenRGB connection.
    crate::free().map_err(|_| NativeError::NotAuthorized)?;
    permit.check(NativeTarget::Govee, cancelled)
}

fn send_static(
    rgb: [u8; 3],
    brightness: u8,
    permit: &mut NativePermit,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), NativeError> {
    // Authorization has been consumed before entering this function. Discovery
    // is not an apply, and failure at any stage never triggers a fallback.
    // Mock permits MUST fail before any private binding or hardware I/O.
    permit.allow_physical()?;
    guard(permit, cancelled)?;
    let approval = AllowedId::load().map_err(|_| NativeError::IdentityMismatch)?;
    guard(permit, cancelled)?;
    let mut lan = Lan::discover().map_err(|_| NativeError::Unavailable)?;
    guard(permit, cancelled)?;
    lan.restrict(&approval)
        .map_err(|_| NativeError::IdentityMismatch)?;
    let [desk] = lan.lamps.as_slice() else {
        return Err(NativeError::IdentityMismatch);
    };
    if !approval.matches(desk) {
        return Err(NativeError::IdentityMismatch);
    }
    guard(permit, cancelled)?;
    // Existing LAN driver checks the fresh observed exact ID/address against
    // disk approval again, rejects conflicting scans/status, requires on-state
    // and consumes a one-shot status permit before static writes.
    lan.check_status(desk).map_err(|_| NativeError::Protocol)?;
    guard(permit, cancelled)?;

    let mut guard_failure = None;
    let result = lan.color_guarded(desk, rgb, brightness, true, || {
        if let Err(e) = guard(permit, cancelled) {
            guard_failure = Some(e);
            return Err(io::Error::other("Native desk-light authorization lost"));
        }
        Ok(())
    });
    if let Some(e) = guard_failure {
        return Err(e);
    }
    // UDP success means the two bounded datagrams were sent, not confirmed
    // applied. A second-write failure may be partial; never retry automatically.
    result.map_err(|_| NativeError::Io)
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
