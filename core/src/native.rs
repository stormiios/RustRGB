//! Native-engine contract. Physical authority exists only for an explicitly
//! confirmed static Govee desk frame. USB model profiles remain unverified.
use std::{
    cell::Cell,
    error::Error,
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
#[path = "native_govee_live.rs"]
mod govee_live;
pub use govee_live::{NativeGoveeController, NativeGoveeSnapshot, NativeGoveeStatus};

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
pub enum GoveeApplyIssue {
    Permit,
    Binding,
    CompetingWriter,
    SessionOrCancel,
    Discovery,
    Identity,
    Status,
    Off,
    Guard,
    BrightnessSocket,
    ColorSocket,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeError {
    GoveeApply { issue: GoveeApplyIssue, attempted: bool },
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
            Self::GoveeApply { .. } => "Native Govee Apply failed; see fixed phase diagnostic",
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

/// A non-cloneable one-shot frame permit. Physical authority is only minted
/// by the independent Govee worker for a frozen, confirmed static frame.
/// No physical USB permit exists. A cancelled check irreversibly revokes it.
struct GoveeScope {
    desk: crate::govee::Lamp,
    rgb: [u8; 3],
    brightness: u8,
    generation: Arc<AtomicU64>,
    token: u64,
}
pub struct NativePermit {
    target: NativeTarget,
    armed: Cell<bool>,
    consumed: bool,
    scope: Option<GoveeScope>,
}
impl NativePermit {
    #[cfg(test)]
    pub(crate) fn mock(target: NativeTarget) -> Self {
        Self {
            target,
            armed: Cell::new(false),
            consumed: false,
            scope: None,
        }
    }

    // Private: only native's worker submodule can mint actual authority.
    fn physical_govee(
        desk: crate::govee::Lamp,
        rgb: [u8; 3],
        brightness: u8,
        generation: Arc<AtomicU64>,
        token: u64,
    ) -> Result<Self, NativeError> {
        if !(1..=100).contains(&brightness) || desk.sku != "H6047" {
            return Err(NativeError::NotAuthorized);
        }
        if generation.load(Ordering::Acquire) != token {
            return Err(NativeError::Cancelled);
        }
        Ok(Self {
            target: NativeTarget::Govee,
            armed: Cell::new(false),
            consumed: false,
            scope: Some(GoveeScope {
                desk,
                rgb,
                brightness,
                generation,
                token,
            }),
        })
    }

    fn generation_valid(&self) -> bool {
        self.scope
            .as_ref()
            .is_none_or(|s| s.generation.load(Ordering::Acquire) == s.token)
    }

    pub fn authorize(
        &mut self,
        target: NativeTarget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError> {
        if self.consumed {
            self.armed.set(false);
            return Err(NativeError::NotAuthorized);
        }
        self.consumed = true;
        if cancelled() || !self.generation_valid() {
            return Err(NativeError::Cancelled);
        }
        if target != self.target {
            return Err(NativeError::NotAuthorized);
        }
        self.armed.set(true);
        Ok(())
    }

    pub fn check(
        &self,
        target: NativeTarget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError> {
        if cancelled() || !self.generation_valid() {
            self.armed.set(false);
            return Err(NativeError::Cancelled);
        }
        if !self.armed.get() || !self.consumed || target != self.target {
            self.armed.set(false);
            return Err(NativeError::NotAuthorized);
        }
        Ok(())
    }

    /// Native physical scope is deliberately Govee-only. Mock and any USB
    /// permits remain impossible. No external constructor.
    pub fn allow_physical(&self) -> Result<(), NativeError> {
        if self.armed.get()
            && self.consumed
            && self.target == NativeTarget::Govee
            && self.scope.is_some()
            && self.generation_valid()
        {
            Ok(())
        } else {
            Err(NativeError::NotAuthorized)
        }
    }

    pub(crate) fn check_govee_frame(
        &self,
        desk: &crate::govee::Lamp,
        rgb: [u8; 3],
        brightness: u8,
    ) -> Result<(), NativeError> {
        self.allow_physical()?;
        let scope = self.scope.as_ref().ok_or(NativeError::NotAuthorized)?;
        if &scope.desk != desk || scope.rgb != rgb || scope.brightness != brightness {
            self.armed.set(false);
            return Err(NativeError::IdentityMismatch);
        }
        Ok(())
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
            p.check(NativeTarget::Msi, &|| true),
            Err(NativeError::Cancelled)
        );
        assert_eq!(
            p.check(NativeTarget::Msi, &|| false),
            Err(NativeError::NotAuthorized)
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
    fn govee_permit_binds_frozen_identity_frame_and_revocable_generation() {
        let desk = crate::govee::native_test_lamp(false);
        let different = crate::govee::native_test_lamp(true);
        let generation = Arc::new(AtomicU64::new(4));
        let mut p =
            NativePermit::physical_govee(desk.clone(), [2, 3, 4], 25, generation.clone(), 4)
                .unwrap();
        assert!(p.allow_physical().is_err());
        p.authorize(NativeTarget::Govee, &|| false).unwrap();
        assert!(p.check_govee_frame(&desk, [2, 3, 4], 25).is_ok());
        assert_eq!(
            p.check_govee_frame(&different, [2, 3, 4], 25),
            Err(NativeError::IdentityMismatch)
        );
        assert!(p.allow_physical().is_err());
        let mut p =
            NativePermit::physical_govee(desk.clone(), [2, 3, 4], 25, generation.clone(), 4)
                .unwrap();
        p.authorize(NativeTarget::Govee, &|| false).unwrap();
        assert_eq!(
            p.check_govee_frame(&desk, [2, 3, 5], 25),
            Err(NativeError::IdentityMismatch)
        );
        let mut p =
            NativePermit::physical_govee(desk.clone(), [2, 3, 4], 25, generation.clone(), 4)
                .unwrap();
        p.authorize(NativeTarget::Govee, &|| false).unwrap();
        generation.fetch_add(1, Ordering::AcqRel);
        assert_eq!(
            p.check(NativeTarget::Govee, &|| false),
            Err(NativeError::Cancelled)
        );
        assert!(p.allow_physical().is_err());
        // No transport, socket, Windows API or real session is touched.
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
