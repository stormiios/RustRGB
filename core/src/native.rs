//! Native-engine staging contract. No physical authorization is mintable in
//! this version. Model profiles are expected geometry, not live inventory.
use std::{error::Error, fmt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeTarget {
    Msi,
    HyperX,
    Govee,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeCapabilities {
    pub target: NativeTarget,
    pub leds: usize,
    pub per_led: bool,
    pub physical_verified: bool,
}

/// Static model information only. No OS, network, SDK or process calls.
pub fn native_inventory() -> [NativeCapabilities; 3] {
    [
        NativeCapabilities {
            target: NativeTarget::Msi,
            leds: 121,
            per_led: false,
            physical_verified: false,
        },
        NativeCapabilities {
            target: NativeTarget::HyperX,
            leds: 87,
            per_led: false,
            physical_verified: false,
        },
        NativeCapabilities {
            target: NativeTarget::Govee,
            leds: 1,
            per_led: false,
            physical_verified: false,
        },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeError {
    NotAuthorized,
    Cancelled,
    Unsupported,
    IdentityMismatch,
    GeometryMismatch,
    InvalidFrame,
    Unavailable,
    Io,
    Protocol,
}
impl fmt::Display for NativeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAuthorized => "Native physical control has not been authorized or verified",
            Self::Cancelled => "Native operation cancelled",
            Self::Unsupported => "Native protocol or capability is not verified",
            Self::IdentityMismatch => "Exact device identity is missing, ambiguous or changed",
            Self::GeometryMismatch => "Exact LED or report geometry changed",
            Self::InvalidFrame => "Invalid bounded native lighting frame",
            Self::Unavailable => "Native device or metadata is unavailable",
            Self::Io => "Native metadata operation failed",
            Self::Protocol => "Native report protocol does not match approved shape",
        })
    }
}
impl Error for NativeError {}

/// Pre-scaled pixel vectors from the existing pure spatial/album algorithms.
/// Static brightness is 0..100; driver-specific minimums may be stricter.
#[derive(Clone, Copy)]
pub enum NativeFrame<'a> {
    Static { rgb: [u8; 3], brightness: u8 },
    Pixels(&'a [[u8; 3]]),
}

pub(crate) fn validate_frame(c: NativeCapabilities, f: NativeFrame<'_>) -> Result<(), NativeError> {
    if c.leds == 0 || c.leds > 256 {
        return Err(NativeError::GeometryMismatch);
    }
    match f {
        NativeFrame::Static { brightness, .. } if brightness <= 100 => Ok(()),
        NativeFrame::Static { .. } => Err(NativeError::InvalidFrame),
        NativeFrame::Pixels(_) if !c.per_led => Err(NativeError::Unsupported),
        NativeFrame::Pixels(p) if p.len() != c.leds => Err(NativeError::GeometryMismatch),
        NativeFrame::Pixels(_) => Ok(()),
    }
}

/// A non-cloneable one-shot frame permit. No external or production
/// constructor in this staging release; only in-crate tests can mint a mock.
/// A separate actual owner-present evidence/consent gate must be implemented
/// before any physical permit is introduced.
pub struct NativePermit {
    target: NativeTarget,
    armed: bool,
    consumed: bool,
    physical: bool,
}
impl NativePermit {
    #[cfg(test)]
    pub(crate) fn mock(target: NativeTarget) -> Self {
        Self {
            target,
            armed: false,
            consumed: false,
            physical: false,
        }
    }
    pub fn authorize(
        &mut self,
        target: NativeTarget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError> {
        if self.consumed {
            self.armed = false;
            return Err(NativeError::NotAuthorized);
        }
        self.consumed = true;
        if cancelled() {
            return Err(NativeError::Cancelled);
        }
        if target != self.target {
            return Err(NativeError::NotAuthorized);
        }
        self.armed = true;
        Ok(())
    }
    /// A frame can contain multiple bounded packets. Each must recheck the
    /// same consumed/armed target and cancellation immediately before sending.
    pub fn check(
        &self,
        target: NativeTarget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError> {
        if cancelled() {
            return Err(NativeError::Cancelled);
        }
        if !self.armed || !self.consumed || target != self.target {
            return Err(NativeError::NotAuthorized);
        }
        Ok(())
    }
    /// Mock permits can never open a device, invoke LAN discovery or write
    /// a physical report. No production permit can currently be constructed.
    pub fn allow_physical(&self) -> Result<(), NativeError> {
        if self.armed && self.consumed && self.physical {
            Ok(())
        } else {
            Err(NativeError::NotAuthorized)
        }
    }
}

pub trait NativeDevice {
    fn capabilities(&self) -> NativeCapabilities;
    fn apply(
        &mut self,
        frame: NativeFrame<'_>,
        permit: &mut NativePermit,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inventory_is_model_profile_never_hardware_ready() {
        let i = native_inventory();
        assert_eq!(i.map(|c| c.leds), [121, 87, 1]);
        assert!(i.iter().all(|c| !c.physical_verified && !c.per_led));
    }
    #[test]
    fn permit_is_target_bound_one_shot_and_never_physical() {
        let mut p = NativePermit::mock(NativeTarget::Msi);
        assert_eq!(
            p.check(NativeTarget::Msi, &|| false),
            Err(NativeError::NotAuthorized)
        );
        assert!(p.authorize(NativeTarget::Msi, &|| false).is_ok());
        assert!(p.check(NativeTarget::Msi, &|| false).is_ok());
        assert_eq!(
            p.check(NativeTarget::HyperX, &|| false),
            Err(NativeError::NotAuthorized)
        );
        assert_eq!(
            p.check(NativeTarget::Msi, &|| true),
            Err(NativeError::Cancelled)
        );
        assert_eq!(p.allow_physical(), Err(NativeError::NotAuthorized));
        assert_eq!(
            p.authorize(NativeTarget::Msi, &|| false),
            Err(NativeError::NotAuthorized)
        );
        assert_eq!(
            p.check(NativeTarget::Msi, &|| false),
            Err(NativeError::NotAuthorized)
        );
        let mut wrong = NativePermit::mock(NativeTarget::Msi);
        assert!(wrong.authorize(NativeTarget::HyperX, &|| false).is_err());
        assert!(wrong.authorize(NativeTarget::Msi, &|| false).is_err());
    }
    #[test]
    fn frames_validate_exact_length_and_brightness() {
        let caps = NativeCapabilities {
            target: NativeTarget::HyperX,
            leds: 87,
            per_led: true,
            physical_verified: false,
        };
        assert!(validate_frame(caps, NativeFrame::Pixels(&[[0; 3]; 87])).is_ok());
        assert_eq!(
            validate_frame(caps, NativeFrame::Pixels(&[[0; 3]; 86])),
            Err(NativeError::GeometryMismatch)
        );
        assert_eq!(
            validate_frame(
                caps,
                NativeFrame::Static {
                    rgb: [0; 3],
                    brightness: 101
                }
            ),
            Err(NativeError::InvalidFrame)
        );
        assert_eq!(
            validate_frame(native_inventory()[2], NativeFrame::Pixels(&[[0; 3]; 1])),
            Err(NativeError::Unsupported)
        );
    }
}
