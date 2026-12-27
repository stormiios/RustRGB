//! MSI B760M Gaming Plus WiFi native-lighting preparation.
//! Logical RGB plans only. No HID report bytes are generated or sent until
//! the exact vendor protocol and device report descriptor are verified.
use std::io;

pub const VID: u16 = 0x1462;
pub const PID: u16 = 0x7D99;
pub const ZONE_LENGTHS: [usize; 3] = [1, 60, 60];
pub const LED_COUNT: usize = 121;
pub type Rgb = [u8; 3];

/// Known previous logical layout; the two 60-LED lengths are calibration,
/// not an assertion about the number of physical LEDs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MsiFrame {
    colors: [Rgb; LED_COUNT],
}

impl MsiFrame {
    pub fn from_colors(
        vid: u16,
        pid: u16,
        lengths: [usize; 3],
        colors: &[Rgb],
    ) -> io::Result<Self> {
        if (vid, pid) != (VID, PID) || lengths != ZONE_LENGTHS {
            return Err(io::Error::other(
                "MSI device identity or logical zone geometry does not match the verified prototype",
            ));
        }
        let colors = colors.try_into().map_err(|_| {
            io::Error::other("MSI frame must contain exactly 121 logical RGB values")
        })?;
        Ok(Self { colors })
    }

    pub fn uniform(color: Rgb) -> Self {
        Self {
            colors: [color; LED_COUNT],
        }
    }

    /// Ordered logical groups: single RGB header, first ARGB header, second ARGB
    /// header. This is not an on-wire order or calibrated physical LED map.
    pub fn zones(&self) -> [&[Rgb]; 3] {
        let (rgb, argb) = self.colors.split_at(ZONE_LENGTHS[0]);
        let (first, second) = argb.split_at(ZONE_LENGTHS[1]);
        [rgb, first, second]
    }
}

/// Native board output must remain disabled. A USB VID/PID, report lengths,
/// and successful logical frame planning are not vendor command semantics.
pub fn native_output_available() -> bool {
    false
}

pub fn send_native(_frame: &MsiFrame) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "MSI native lighting is unavailable: exact HID descriptor and documented volatile-only RGB command semantics are not verified",
    ))
}

use crate::native::{
    NativeCapabilities, NativeDevice, NativeError, NativeFrame, NativePermit, NativeTarget,
};

/// Native adapter has no hardware transport until exact protocol acceptance.
/// Existence of this type is not device availability.
pub struct MsiNative;
impl NativeDevice for MsiNative {
    fn capabilities(&self) -> NativeCapabilities {
        NativeCapabilities {
            target: NativeTarget::Msi,
            leds: LED_COUNT,
            per_led: false,
            physical_verified: false,
        }
    }
    fn apply(
        &mut self,
        _frame: NativeFrame<'_>,
        _permit: &mut NativePermit,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError> {
        if cancelled() {
            return Err(NativeError::Cancelled);
        }
        Err(NativeError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_logical_length_and_zones() {
        let mut colors = [[0, 0, 255]; LED_COUNT];
        colors[0] = [255, 0, 0];
        colors[1..61].fill([0, 255, 0]);
        let f = MsiFrame::from_colors(VID, PID, ZONE_LENGTHS, &colors).unwrap();
        assert_eq!(f.zones()[0], &[[255, 0, 0]]);
        assert_eq!(f.zones()[1], &[[0, 255, 0]; 60]);
        assert_eq!(f.zones()[2], &[[0, 0, 255]; 60]);
    }

    #[test]
    fn malformed_or_unverified_geometry_is_refused() {
        let colors = [[17, 32, 41]; LED_COUNT];
        assert!(MsiFrame::from_colors(0x0db0, PID, ZONE_LENGTHS, &colors).is_err());
        assert!(MsiFrame::from_colors(VID, 0xffff, ZONE_LENGTHS, &colors).is_err());
        assert!(MsiFrame::from_colors(VID, PID, [1, 59, 61], &colors).is_err());
        assert!(MsiFrame::from_colors(VID, PID, ZONE_LENGTHS, &colors[..120]).is_err());
        assert!(MsiFrame::from_colors(VID, PID, ZONE_LENGTHS, &[[0; 3]; 122]).is_err());
    }

    #[test]
    fn mock_only_uniform_and_physical_gate() {
        // Collect the logical frame in memory as a test double. No hardware API
        // exists in the transport at this stage.
        let frame = MsiFrame::uniform([32, 16, 8]);
        let mock: Vec<Rgb> = frame.zones().into_iter().flatten().copied().collect();
        assert_eq!(mock, vec![[32, 16, 8]; LED_COUNT]);
        assert!(!native_output_available());
        assert_eq!(
            send_native(&frame).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }
    #[test]
    fn native_adapter_does_not_advertise_or_consume_unverified_output() {
        let mut device = MsiNative;
        assert!(!device.capabilities().physical_verified);
        assert!(!device.capabilities().per_led);
        let mut permit = NativePermit::mock(NativeTarget::Msi);
        let no_cancel = || false;
        assert!(matches!(
            device.apply(
                NativeFrame::Static {
                    rgb: [32, 16, 8],
                    brightness: 10
                },
                &mut permit,
                &no_cancel
            ),
            Err(NativeError::Unsupported)
        ));
        let cancel = || true;
        assert!(matches!(
            device.apply(
                NativeFrame::Static {
                    rgb: [32, 16, 8],
                    brightness: 10
                },
                &mut permit,
                &cancel
            ),
            Err(NativeError::Cancelled)
        ));
    }
}
