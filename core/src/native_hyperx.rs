//! Conditional, standards-only HyperX Alloy Origins Core lighting driver.
//! No actual HID implementation, descriptor probe, firmware/profile commands,
//! or proprietary vendor packet knowledge. Exact 0951:16E6 remains HOLD until
//! owner-present verified evidence establishes this standard lighting collection.
//! Source: USB-IF HID Lighting and Illumination Usage Page (0x59), sections
//! 3.4.1, 3.6.3 and example standard descriptor; see NATIVE-HYPERX.md.
use crate::native::{
    NativeCapabilities, NativeDevice, NativeError, NativeFrame, NativePermit, NativeTarget,
};
use std::time::{Duration, Instant};
pub(crate) const HYPERX_VID: u16 = 0x0951;
pub(crate) const HYPERX_PID: u16 = 0x16e6;
pub(crate) const HYPERX_LEDS: usize = 87;
const LIGHTING_PAGE: u16 = 0x59;
const LAMP_ARRAY: u16 = 0x01;
const MULTI_UPDATE: u16 = 0x50;
const KEYBOARD_KIND: u32 = 1;
const MAX_SLOTS: usize = 32;
const MIN_FRAME_INTERVAL: Duration = Duration::from_millis(200);

/// Only a standard Feature or Output report, never a keyboard Input report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LightingReportKind {
    Feature,
    Output,
}
/// Flattened field from an independently verified HID descriptor parser.
/// Bit offsets exclude the report-ID byte. Every field of this report must
/// be verified, not inferred from an example descriptor or feature length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LightingField {
    pub page: u16,
    pub usage: u16,
    pub bit: usize,
    pub size: u8,
    pub minimum: i32,
    pub maximum: i32,
    pub data_variable_absolute: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MultiUpdateLayout {
    pub report_id: u8,
    pub kind: LightingReportKind,
    pub collection_usage: u16,
    pub slots: usize,
    /// Exact actual transport report byte length including report ID; padding variants HOLD.
    pub report_len: usize,
    pub fields: Vec<LightingField>,
}
/// A supported lamp must be individually programmable at full RGBI resolution.
/// Actual reported key bindings are used, not a guessed keyboard layout or OpenRGB indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeyLamp {
    pub lamp_id: u16,
    pub keyboard_usage: u16,
    pub programmable: bool,
    pub levels: [u16; 4],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostMode {
    NoAutonomousField,
    AlreadyHostControlled,
    Autonomous,
    Unknown,
}
/// Evidence must come from a future read-only exact interface/descriptor/attribute
/// validator, reviewed with the owner. This module never manufactures evidence in
/// production. Exact device/version/control interface identity is rechecked per report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LampArrayEvidence {
    pub vid: u16,
    pub pid: u16,
    pub firmware_version: u16,
    pub interface_number: u8,
    pub collection_number: Option<u8>,
    pub identity_token: [u8; 32],
    pub usage_page: u16,
    pub usage: u16,
    pub lamp_array_kind: u32,
    pub lamp_count: usize,
    pub key_lamps: Vec<KeyLamp>,
    pub control_collection_only: bool,
    pub exact_descriptor_verified: bool,
    pub exact_attributes_verified: bool,
    pub sole_interface_verified: bool,
    pub owner_calibrated_key_order: bool,
    pub physical_verified: bool,
    pub host_mode: HostMode,
    pub min_update_us: u32,
    pub layout: MultiUpdateLayout,
}
/// Mock transport only at present. Future real implementation must revalidate the
/// exact pinned interface/report descriptor and perform ONLY this verified volatile
/// LampMultiUpdateReport. No generic arbitrary HID writes or mode/profile commands.
pub(crate) trait LampArrayTransport {
    fn evidence(&self) -> &LampArrayEvidence;
    fn verify_unchanged(
        &mut self,
        expected: &LampArrayEvidence,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError>;
    fn write_volatile_multi(
        &mut self,
        expected: &LampArrayEvidence,
        report: &[u8],
        authorize: &dyn Fn() -> Result<(), NativeError>,
    ) -> Result<(), NativeError>;
}
fn check(cancelled: &dyn Fn() -> bool) -> Result<(), NativeError> {
    if cancelled() {
        Err(NativeError::Cancelled)
    } else {
        Ok(())
    }
}
fn valid_field(
    f: &LightingField,
    usage: u16,
    bit: usize,
    size: u8,
    min_max: std::ops::RangeInclusive<i32>,
) -> bool {
    f.page == LIGHTING_PAGE
        && f.usage == usage
        && f.bit == bit
        && f.size == size
        && f.minimum == 0
        && min_max.contains(&f.maximum)
        && f.data_variable_absolute
}
fn validate_layout(l: &MultiUpdateLayout) -> Result<(), NativeError> {
    let n = l.slots;
    if l.report_id == 0
        || l.collection_usage != MULTI_UPDATE
        || !(1..=MAX_SLOTS).contains(&n)
        || l.report_len != 3 + 6 * n
        || l.fields.len() != 2 + 5 * n
    {
        return Err(NativeError::Unsupported);
    }
    if !valid_field(&l.fields[0], 0x03, 0, 8, n as i32..=n as i32)
        || !valid_field(&l.fields[1], 0x55, 8, 8, 1..=255)
    {
        return Err(NativeError::Protocol);
    }
    for i in 0..n {
        if !valid_field(
            &l.fields[2 + i],
            0x21,
            16 + 16 * i,
            16,
            (HYPERX_LEDS - 1) as i32..=65535,
        ) {
            return Err(NativeError::Protocol);
        }
    }
    for i in 0..n {
        for channel in 0..4 {
            if !valid_field(
                &l.fields[2 + n + 4 * i + channel],
                0x51 + channel as u16,
                (2 + 2 * n + 4 * i + channel) * 8,
                8,
                255..=255,
            ) {
                return Err(NativeError::Protocol);
            }
        }
    }
    Ok(())
}
fn validate_evidence(e: &LampArrayEvidence) -> Result<(), NativeError> {
    if (e.vid, e.pid) != (HYPERX_VID, HYPERX_PID) || e.identity_token == [0; 32] {
        return Err(NativeError::IdentityMismatch);
    }
    if (e.usage_page, e.usage, e.lamp_array_kind) != (LIGHTING_PAGE, LAMP_ARRAY, KEYBOARD_KIND)
        || !e.control_collection_only
        || !e.sole_interface_verified
        || !e.exact_descriptor_verified
        || !e.exact_attributes_verified
        || !e.owner_calibrated_key_order
    {
        return Err(NativeError::Unsupported);
    }
    if e.lamp_count != HYPERX_LEDS || e.key_lamps.len() != HYPERX_LEDS {
        return Err(NativeError::GeometryMismatch);
    }
    if !matches!(
        e.host_mode,
        HostMode::NoAutonomousField | HostMode::AlreadyHostControlled
    ) || e.min_update_us > 5_000_000
    {
        return Err(NativeError::Unsupported);
    }
    let mut ids = [false; HYPERX_LEDS];
    let mut usages = std::collections::BTreeSet::new();
    for lamp in &e.key_lamps {
        let id = usize::from(lamp.lamp_id);
        if id >= HYPERX_LEDS
            || ids[id]
            || lamp.keyboard_usage == 0
            || lamp.keyboard_usage > 255
            || !usages.insert(lamp.keyboard_usage)
            || !lamp.programmable
            || lamp.levels != [255; 4]
        {
            return Err(NativeError::GeometryMismatch);
        }
        ids[id] = true;
    }
    validate_layout(&e.layout)
}
/// Pure standard volatile encoder. Layout is the exact USB-IF MultiUpdate
/// canonical subset (count, flags, LampIds, then corresponding RGBI tuples).
/// All unused slots zero; completion set only for last report. Source key order
/// is the explicitly verified/key-calibrated `key_lamps` order, not a guessed physical map.
fn encode(e: &LampArrayEvidence, colors: &[[u8; 3]]) -> Result<Vec<Vec<u8>>, NativeError> {
    validate_evidence(e)?;
    if colors.len() != HYPERX_LEDS {
        return Err(NativeError::InvalidFrame);
    }
    let n = e.layout.slots;
    let batches = HYPERX_LEDS.div_ceil(n);
    let mut packets = Vec::with_capacity(batches);
    for (batch, chunk) in colors.chunks(n).enumerate() {
        let mut packet = vec![0u8; e.layout.report_len];
        packet[0] = e.layout.report_id;
        packet[1] = chunk.len() as u8;
        packet[2] = u8::from(batch + 1 == batches);
        for (i, &[r, g, b]) in chunk.iter().enumerate() {
            let key = e.key_lamps[batch * n + i];
            let id = 3 + 2 * i;
            packet[id..id + 2].copy_from_slice(&key.lamp_id.to_le_bytes());
            let offset = 3 + 2 * n + 4 * i;
            packet[offset..offset + 4].copy_from_slice(&[r, g, b, 255]);
        }
        packets.push(packet);
    }
    Ok(packets)
}
/// Conditionally verified design, with no real backend wired. In a normal build
/// the shared NativePermit has no real constructor; even a descriptor alone is
/// insufficient to mark physical capability true. A failed/interrupted frame
/// poisons this instance, requiring an explicit new approved session (no replay,
/// no completion packet after cancellation, no guessed rollback/force).
pub(crate) struct HyperXLampArray<T> {
    transport: T,
    evidence: LampArrayEvidence,
    last_attempt: Option<Instant>,
    poisoned: bool,
}
impl<T: LampArrayTransport> HyperXLampArray<T> {
    pub(crate) fn new(transport: T) -> Result<Self, NativeError> {
        let evidence = transport.evidence().clone();
        validate_evidence(&evidence)?;
        if !evidence.physical_verified && !cfg!(test) {
            return Err(NativeError::Unsupported);
        }
        Ok(Self {
            transport,
            evidence,
            last_attempt: None,
            poisoned: false,
        })
    }
    fn apply_inner(
        &mut self,
        frame: NativeFrame<'_>,
        permit: &mut NativePermit,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError> {
        check(cancelled)?;
        if self.poisoned {
            return Err(NativeError::Unavailable);
        }
        let interval = MIN_FRAME_INTERVAL.max(Duration::from_micros(u64::from(
            self.evidence.min_update_us,
        )));
        if self.last_attempt.is_some_and(|t| t.elapsed() < interval) {
            return Err(NativeError::Unavailable);
        }
        let uniform;
        let colors = match frame {
            NativeFrame::Static { rgb, brightness } => {
                if brightness > 100 {
                    return Err(NativeError::InvalidFrame);
                }
                let scaled = rgb.map(|v| ((u16::from(v) * u16::from(brightness) + 50) / 100) as u8);
                uniform = [scaled; HYPERX_LEDS];
                &uniform[..]
            }
            NativeFrame::Pixels(p) => p,
        };
        let packets = encode(&self.evidence, colors)?;
        permit.authorize(NativeTarget::HyperX, cancelled)?;
        if self.evidence.physical_verified {
            permit.allow_physical()?;
        }
        for packet in packets {
            let result = permit
                .check(NativeTarget::HyperX, cancelled)
                .and_then(|_| self.transport.verify_unchanged(&self.evidence, cancelled))
                .and_then(|_| permit.check(NativeTarget::HyperX, cancelled))
                .and_then(|_| {
                    self.transport
                        .write_volatile_multi(&self.evidence, &packet, &|| {
                            permit.check(NativeTarget::HyperX, cancelled)
                        })
                });
            if let Err(e) = result {
                self.poisoned = true;
                self.last_attempt = Some(Instant::now());
                return Err(e);
            }
        }
        self.last_attempt = Some(Instant::now());
        permit.check(NativeTarget::HyperX, cancelled).map_err(|e| {
            self.poisoned = true;
            e
        })
    }
}
impl<T: LampArrayTransport> NativeDevice for HyperXLampArray<T> {
    fn capabilities(&self) -> NativeCapabilities {
        NativeCapabilities {
            target: NativeTarget::HyperX,
            leds: HYPERX_LEDS,
            per_led: self.evidence.physical_verified && !self.poisoned,
            physical_verified: self.evidence.physical_verified && !self.poisoned,
        }
    }
    fn apply(
        &mut self,
        frame: NativeFrame<'_>,
        permit: &mut NativePermit,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError> {
        self.apply_inner(frame, permit, cancelled)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    fn field(usage: u16, bit: usize, size: u8, max: i32) -> LightingField {
        LightingField {
            page: LIGHTING_PAGE,
            usage,
            bit,
            size,
            minimum: 0,
            maximum: max,
            data_variable_absolute: true,
        }
    }
    fn evidence() -> LampArrayEvidence {
        let n = 8;
        let mut fields = vec![field(0x03, 0, 8, 8), field(0x55, 8, 8, 8)];
        for i in 0..n {
            fields.push(field(0x21, 16 + 16 * i, 16, 65535));
        }
        for i in 0..n {
            for ch in 0..4 {
                fields.push(field(
                    0x51 + ch as u16,
                    (2 + 2 * n + 4 * i + ch) * 8,
                    8,
                    255,
                ));
            }
        }
        LampArrayEvidence {
            vid: HYPERX_VID,
            pid: HYPERX_PID,
            firmware_version: 0x1234,
            interface_number: 3,
            collection_number: None,
            identity_token: [7; 32],
            usage_page: LIGHTING_PAGE,
            usage: LAMP_ARRAY,
            lamp_array_kind: KEYBOARD_KIND,
            lamp_count: HYPERX_LEDS,
            key_lamps: (0..HYPERX_LEDS)
                .map(|i| KeyLamp {
                    lamp_id: (HYPERX_LEDS - 1 - i) as u16,
                    keyboard_usage: (i + 4) as u16,
                    programmable: true,
                    levels: [255; 4],
                })
                .collect(),
            control_collection_only: true,
            exact_descriptor_verified: true,
            exact_attributes_verified: true,
            sole_interface_verified: true,
            owner_calibrated_key_order: true,
            physical_verified: false,
            host_mode: HostMode::NoAutonomousField,
            min_update_us: 10_000,
            layout: MultiUpdateLayout {
                report_id: 4,
                kind: LightingReportKind::Feature,
                collection_usage: MULTI_UPDATE,
                slots: n,
                report_len: 3 + 6 * n,
                fields,
            },
        }
    }
    struct Mock<'a> {
        e: LampArrayEvidence,
        reports: Vec<Vec<u8>>,
        checks: usize,
        fail_check: Option<usize>,
        cancel_after: Option<&'a Cell<bool>>,
    }
    impl LampArrayTransport for Mock<'_> {
        fn evidence(&self) -> &LampArrayEvidence {
            &self.e
        }
        fn verify_unchanged(
            &mut self,
            expected: &LampArrayEvidence,
            cancelled: &dyn Fn() -> bool,
        ) -> Result<(), NativeError> {
            check(cancelled)?;
            self.checks += 1;
            if &self.e != expected || self.fail_check == Some(self.checks) {
                return Err(NativeError::IdentityMismatch);
            }
            Ok(())
        }
        fn write_volatile_multi(
            &mut self,
            expected: &LampArrayEvidence,
            report: &[u8],
            authorize: &dyn Fn() -> Result<(), NativeError>,
        ) -> Result<(), NativeError> {
            authorize()?;
            assert_eq!(expected, &self.e);
            self.reports.push(report.to_vec());
            if let Some(c) = self.cancel_after {
                c.set(true);
            }
            Ok(())
        }
    }
    fn mock<'a>() -> Mock<'a> {
        Mock {
            e: evidence(),
            reports: Vec::new(),
            checks: 0,
            fail_check: None,
            cancel_after: None,
        }
    }
    #[test]
    fn report_vectors_keep_verified_order_and_complete_only_last() {
        let e = evidence();
        let colors: Vec<_> = (0..87).map(|i| [i as u8, 255 - i as u8, 17]).collect();
        let p = encode(&e, &colors).unwrap();
        assert_eq!(p.len(), 11);
        assert!(p.iter().all(|p| p.len() == 51 && p[0] == 4));
        for (batch, packet) in p.iter().enumerate() {
            let count = if batch == 10 { 7 } else { 8 };
            assert_eq!(packet[1], count);
            assert_eq!(packet[2], u8::from(batch == 10));
            for i in 0..usize::from(count) {
                assert_eq!(
                    u16::from_le_bytes([packet[3 + 2 * i], packet[4 + 2 * i]]),
                    (86 - batch * 8 - i) as u16
                );
                assert_eq!(
                    &packet[19 + 4 * i..23 + 4 * i],
                    &[colors[batch * 8 + i][0], colors[batch * 8 + i][1], 17, 255]
                );
            }
        }
        assert_eq!(&p[10][17..19], &[0, 0]);
        assert_eq!(&p[10][47..51], &[0, 0, 0, 0]);
    }
    #[test]
    fn exact_descriptor_and_key_only_shape_fail_closed() {
        for change in 0..12 {
            let mut e = evidence();
            match change {
                0 => e.pid = 0x16e5,
                1 => e.vid = 0x03f0,
                2 => e.lamp_count = 94,
                3 => e.usage_page = 7,
                4 => e.layout.report_len = 65,
                5 => e.layout.fields[3].bit += 1,
                6 => e.layout.fields[4].usage = 0x71,
                7 => e.key_lamps[1].lamp_id = e.key_lamps[0].lamp_id,
                8 => e.key_lamps[0].programmable = false,
                9 => e.host_mode = HostMode::Autonomous,
                10 => e.exact_descriptor_verified = false,
                _ => e.owner_calibrated_key_order = false,
            };
            assert!(encode(&e, &[[0, 0, 0]; 87]).is_err(), "change {change}");
        }
        assert!(encode(&evidence(), &[[1, 2, 3]; 86]).is_err());
    }
    #[test]
    fn permit_mismatch_and_bad_frame_never_write() {
        let mut driver = HyperXLampArray::new(mock()).unwrap();
        assert!(!driver.capabilities().physical_verified);
        let mut wrong = NativePermit::mock(NativeTarget::Msi);
        assert!(
            driver
                .apply(NativeFrame::Pixels(&[[1, 2, 3]; 87]), &mut wrong, &|| false)
                .is_err()
        );
        let mut p = NativePermit::mock(NativeTarget::HyperX);
        assert!(
            driver
                .apply(NativeFrame::Pixels(&[[1, 2, 3]; 86]), &mut p, &|| false)
                .is_err()
        );
        assert!(driver.transport.reports.is_empty());
    }
    #[test]
    fn partial_cancel_and_descriptor_change_never_send_completion() {
        let c = Cell::new(false);
        let mut m = mock();
        m.cancel_after = Some(&c);
        let mut d = HyperXLampArray::new(m).unwrap();
        let mut p = NativePermit::mock(NativeTarget::HyperX);
        assert!(
            d.apply(
                NativeFrame::Static {
                    rgb: [255, 40, 20],
                    brightness: 50
                },
                &mut p,
                &|| c.get()
            )
            .is_err()
        );
        assert_eq!(d.transport.reports.len(), 1);
        assert_eq!(d.transport.reports[0][2], 0);
        assert!(d.poisoned);
        let mut m = mock();
        m.fail_check = Some(2);
        let mut d = HyperXLampArray::new(m).unwrap();
        let mut p = NativePermit::mock(NativeTarget::HyperX);
        assert!(
            d.apply(NativeFrame::Pixels(&[[1, 2, 3]; 87]), &mut p, &|| false)
                .is_err()
        );
        assert_eq!(d.transport.reports.len(), 1);
        assert!(d.poisoned);
    }
    #[test]
    fn frame_one_shot_rate_and_brightness() {
        let mut d = HyperXLampArray::new(mock()).unwrap();
        let mut p = NativePermit::mock(NativeTarget::HyperX);
        d.apply(
            NativeFrame::Static {
                rgb: [255, 128, 0],
                brightness: 50,
            },
            &mut p,
            &|| false,
        )
        .unwrap();
        assert_eq!(d.transport.reports.len(), 11);
        assert_eq!(&d.transport.reports[0][19..23], &[128, 64, 0, 255]);
        assert_eq!(d.transport.checks, 11);
        let mut p = NativePermit::mock(NativeTarget::HyperX);
        assert!(
            d.apply(NativeFrame::Pixels(&[[0, 0, 0]; 87]), &mut p, &|| false)
                .is_err()
        );
        assert_eq!(d.transport.reports.len(), 11);
    }
}

// Exact-model vendor protocol *facts* independently documented from the public
// OpenRGB 1.1 source (fact sheet only; no GPL code or physical map copied).
// This is an isolated mock-only candidate, not a production transport. No
// brightness/query/mode/firmware/profile command is encoded here.
const VENDOR_SLOTS: usize = 94;
const VENDOR_FRAME_BYTES: usize = 380;
const VENDOR_REPORT_BYTES: usize = 65;
const VENDOR_CHUNK_BYTES: usize = 60;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VendorVariant {
    Ansi09,
    Unknown,
}
/// No implicit 87→94 mapping. The device-specific physical slot order must be
/// established independently for every physical slot. The protocol has no
/// documented preserve/no-op sentinel for unknown slots. Even an auxiliary lamp
/// may be explicitly left off ONLY if owner-confirmed lighting-only (not status,
/// input or indicator) classification proves doing so is safe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VendorSlot {
    Key(usize),
    LightingOnlyAuxiliaryOff,
    UnknownOrIndicator,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VendorEvidence {
    pub vid: u16,
    pub pid: u16,
    pub interface_number: u8,
    pub collection_number: Option<u8>,
    pub usage_page: u16,
    pub usage: u16,
    pub identity_token: [u8; 32],
    pub firmware: [u8; 2],
    pub variant: VendorVariant,
    pub exact_variant_reply_verified: bool,
    pub output_report_id: u8,
    pub output_report_len: usize,
    pub control_only: bool,
    pub exact_descriptor_verified: bool,
    pub sole_interface_verified: bool,
    pub owner_mapping_confirmed: bool,
    pub owner_auxiliary_off_confirmed: bool,
    pub slots: Vec<VendorSlot>,
}
fn validate_vendor(e: &VendorEvidence) -> Result<(), NativeError> {
    if (e.vid, e.pid) != (HYPERX_VID, HYPERX_PID)
        || e.interface_number != 2
        || e.identity_token == [0; 32]
    {
        return Err(NativeError::IdentityMismatch);
    }
    // Vendor-defined control collection only; actual page/usage, version and complete
    // report descriptor must be independently read-only validated, not inferred.
    if e.usage_page < 0xff00
        || e.usage == 0
        || e.firmware == [0, 0]
        || e.variant != VendorVariant::Ansi09
        || !e.exact_variant_reply_verified
        || e.output_report_id != 0
        || e.output_report_len != VENDOR_REPORT_BYTES
        || !e.control_only
        || !e.exact_descriptor_verified
        || !e.sole_interface_verified
        || !e.owner_mapping_confirmed
        || !e.owner_auxiliary_off_confirmed
    {
        return Err(NativeError::Unsupported);
    }
    if e.slots.len() != VENDOR_SLOTS {
        return Err(NativeError::GeometryMismatch);
    }
    let mut keys = [false; HYPERX_LEDS];
    let mut auxiliaries = 0;
    for slot in &e.slots {
        match *slot {
            VendorSlot::Key(i) => {
                if i >= HYPERX_LEDS || keys[i] {
                    return Err(NativeError::GeometryMismatch);
                }
                keys[i] = true;
            }
            VendorSlot::LightingOnlyAuxiliaryOff => auxiliaries += 1,
            VendorSlot::UnknownOrIndicator => return Err(NativeError::Unsupported),
        }
    }
    if auxiliaries != VENDOR_SLOTS - HYPERX_LEDS || !keys.into_iter().all(|v| v) {
        return Err(NativeError::GeometryMismatch);
    }
    Ok(())
}
/// Independent arithmetic packetizer for the documented/factually observed A2
/// volatile full-frame wire format. Each 12-slot segment has G, R, B planes of
/// 16 bytes, with two 6-value groups separated by two padding bytes. Last segment
/// has 10 valid slots; all unclassified slots are rejected *before* encoding.
/// Every report is the verified 65-byte Windows OUTPUT size, including the zero
/// report ID. Final short payload is zero-padded; length field stays 20.
fn encode_vendor(
    e: &VendorEvidence,
    colors: &[[u8; 3]],
) -> Result<Vec<[u8; VENDOR_REPORT_BYTES]>, NativeError> {
    validate_vendor(e)?;
    if colors.len() != HYPERX_LEDS {
        return Err(NativeError::InvalidFrame);
    }
    let mut payload = [0u8; VENDOR_FRAME_BYTES];
    for (physical, slot) in e.slots.iter().enumerate() {
        if let VendorSlot::Key(key) = *slot {
            let [r, g, b] = colors[key];
            let segment = physical / 12;
            let local = physical % 12;
            let lane = local + 2 * (local / 6);
            let base = 48 * segment + lane;
            payload[base] = g;
            payload[base + 16] = r;
            payload[base + 32] = b;
        }
    }
    let mut packets = Vec::with_capacity(VENDOR_FRAME_BYTES.div_ceil(VENDOR_CHUNK_BYTES));
    for (seq, chunk) in payload.chunks(VENDOR_CHUNK_BYTES).enumerate() {
        let mut report = [0u8; VENDOR_REPORT_BYTES];
        report[1] = 0xa2;
        report[2] = seq as u8;
        report[4] = chunk.len() as u8;
        report[5..5 + chunk.len()].copy_from_slice(chunk);
        packets.push(report);
    }
    Ok(packets)
}
/// Future adapter would use the exact verified OUTPUT WriteFile path, not
/// feature-report or SetOutputReport substitution. There is no real adapter,
/// variant query, hardware constructor or automatic vendor keepalive here.
#[cfg(test)]
trait VendorMockTransport {
    fn evidence(&self) -> &VendorEvidence;
    fn verify_unchanged(
        &mut self,
        e: &VendorEvidence,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError>;
    fn write_output(
        &mut self,
        e: &VendorEvidence,
        p: &[u8; VENDOR_REPORT_BYTES],
        authorize: &dyn Fn() -> Result<(), NativeError>,
    ) -> Result<(), NativeError>;
}
#[cfg(test)]
struct VendorMockDevice<T> {
    transport: T,
    evidence: VendorEvidence,
    poisoned: bool,
    last: Option<Instant>,
}
#[cfg(test)]
impl<T: VendorMockTransport> VendorMockDevice<T> {
    fn new(transport: T) -> Result<Self, NativeError> {
        let e = transport.evidence().clone();
        validate_vendor(&e)?;
        Ok(Self {
            transport,
            evidence: e,
            poisoned: false,
            last: None,
        })
    }
}
#[cfg(test)]
impl<T: VendorMockTransport> NativeDevice for VendorMockDevice<T> {
    fn capabilities(&self) -> NativeCapabilities {
        NativeCapabilities {
            target: NativeTarget::HyperX,
            leds: HYPERX_LEDS,
            per_led: false,
            physical_verified: false,
        }
    }
    fn apply(
        &mut self,
        frame: NativeFrame<'_>,
        permit: &mut NativePermit,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), NativeError> {
        check(cancelled)?;
        if self.poisoned || self.last.is_some_and(|t| t.elapsed() < MIN_FRAME_INTERVAL) {
            return Err(NativeError::Unavailable);
        }
        let uniform;
        let colors = match frame {
            NativeFrame::Static { rgb, brightness } => {
                if brightness > 100 {
                    return Err(NativeError::InvalidFrame);
                }
                uniform = [rgb.map(|v| ((u16::from(v) * u16::from(brightness) + 50) / 100) as u8);
                    HYPERX_LEDS];
                &uniform[..]
            }
            NativeFrame::Pixels(p) => p,
        };
        let packets = encode_vendor(&self.evidence, colors)?;
        permit.authorize(NativeTarget::HyperX, cancelled)?;
        for p in packets {
            let result = permit
                .check(NativeTarget::HyperX, cancelled)
                .and_then(|_| self.transport.verify_unchanged(&self.evidence, cancelled))
                .and_then(|_| permit.check(NativeTarget::HyperX, cancelled))
                .and_then(|_| {
                    self.transport.write_output(&self.evidence, &p, &|| {
                        permit.check(NativeTarget::HyperX, cancelled)
                    })
                });
            if let Err(e) = result {
                self.poisoned = true;
                self.last = Some(Instant::now());
                return Err(e);
            }
        }
        self.last = Some(Instant::now());
        permit.check(NativeTarget::HyperX, cancelled).map_err(|e| {
            self.poisoned = true;
            e
        })
    }
}
#[cfg(test)]
mod vendor_tests {
    use super::*;
    use std::cell::Cell;
    fn e() -> VendorEvidence {
        let mut slots: Vec<_> = (0..87).map(VendorSlot::Key).collect();
        slots.extend([VendorSlot::LightingOnlyAuxiliaryOff; 7]);
        slots.swap(0, 93);
        VendorEvidence {
            vid: HYPERX_VID,
            pid: HYPERX_PID,
            interface_number: 2,
            collection_number: None,
            usage_page: 0xffab,
            usage: 1,
            identity_token: [9; 32],
            firmware: [1, 2],
            variant: VendorVariant::Ansi09,
            exact_variant_reply_verified: true,
            output_report_id: 0,
            output_report_len: 65,
            control_only: true,
            exact_descriptor_verified: true,
            sole_interface_verified: true,
            owner_mapping_confirmed: true,
            owner_auxiliary_off_confirmed: true,
            slots,
        }
    }
    #[test]
    fn vendor_header_chunk_padding_and_planes() {
        let e = e();
        let colors: Vec<_> = (0..87)
            .map(|i| [i as u8 + 1, 100 + i as u8, 200 - i as u8])
            .collect();
        let packets = encode_vendor(&e, &colors).unwrap();
        assert_eq!(packets.len(), 7);
        let mut payload: Vec<u8> = Vec::new();
        for (i, p) in packets.iter().enumerate() {
            let size = if i == 6 { 20 } else { 60 };
            assert_eq!(&p[..5], &[0, 0xa2, i as u8, 0, size]);
            assert!(p[5 + usize::from(size)..].iter().all(|&b| b == 0));
            payload.extend(&p[5..5 + usize::from(size)]);
        }
        assert_eq!(payload.len(), 380);
        let mut expected = [0u8; 380];
        for (physical, slot) in e.slots.iter().enumerate() {
            if let VendorSlot::Key(k) = *slot {
                let local = physical % 12;
                let lane = local + if local >= 6 { 2 } else { 0 };
                let base = (physical / 12) * 48 + lane;
                let [r, g, b] = colors[k];
                expected[base] = g;
                expected[base + 16] = r;
                expected[base + 32] = b;
            }
        }
        assert_eq!(payload, expected);
        assert_eq!(payload[379], 200);
        assert_eq!(payload[0], 0);
    }
    #[test]
    fn no_guessed_variant_mapping_aux_or_descriptor() {
        for i in 0..12 {
            let mut e = e();
            match i {
                0 => e.pid = 0x098f,
                1 => e.interface_number = 3,
                2 => e.usage_page = 7,
                3 => e.variant = VendorVariant::Unknown,
                4 => e.exact_variant_reply_verified = false,
                5 => e.output_report_len = 64,
                6 => e.output_report_id = 1,
                7 => e.slots[0] = VendorSlot::UnknownOrIndicator,
                8 => e.owner_auxiliary_off_confirmed = false,
                9 => e.slots[1] = VendorSlot::Key(2),
                10 => e.owner_mapping_confirmed = false,
                _ => e.control_only = false,
            };
            assert!(encode_vendor(&e, &[[1, 2, 3]; 87]).is_err(), "change {i}");
        }
        assert!(encode_vendor(&e(), &[[1, 2, 3]; 86]).is_err());
    }
    struct Mock<'a> {
        e: VendorEvidence,
        packets: Vec<[u8; 65]>,
        checks: usize,
        cancel: Option<&'a Cell<bool>>,
        fail_on: Option<usize>,
    }
    impl VendorMockTransport for Mock<'_> {
        fn evidence(&self) -> &VendorEvidence {
            &self.e
        }
        fn verify_unchanged(
            &mut self,
            e: &VendorEvidence,
            cancelled: &dyn Fn() -> bool,
        ) -> Result<(), NativeError> {
            check(cancelled)?;
            self.checks += 1;
            if &self.e != e || self.fail_on == Some(self.checks) {
                return Err(NativeError::IdentityMismatch);
            }
            Ok(())
        }
        fn write_output(
            &mut self,
            e: &VendorEvidence,
            p: &[u8; 65],
            authorize: &dyn Fn() -> Result<(), NativeError>,
        ) -> Result<(), NativeError> {
            authorize()?;
            assert_eq!(&self.e, e);
            self.packets.push(*p);
            if let Some(c) = self.cancel {
                c.set(true);
            }
            Ok(())
        }
    }
    #[test]
    fn vendor_mock_per_report_guard_and_cancel_no_more_packets() {
        let c = Cell::new(false);
        let mut d = VendorMockDevice::new(Mock {
            e: e(),
            packets: vec![],
            checks: 0,
            cancel: Some(&c),
            fail_on: None,
        })
        .unwrap();
        let mut permit = NativePermit::mock(NativeTarget::HyperX);
        assert!(
            d.apply(
                NativeFrame::Pixels(&[[255, 0, 0]; 87]),
                &mut permit,
                &|| c.get()
            )
            .is_err()
        );
        assert_eq!(d.transport.packets.len(), 1);
        assert!(d.poisoned);
        let mut d = VendorMockDevice::new(Mock {
            e: e(),
            packets: vec![],
            checks: 0,
            cancel: None,
            fail_on: Some(3),
        })
        .unwrap();
        let mut permit = NativePermit::mock(NativeTarget::HyperX);
        assert!(
            d.apply(
                NativeFrame::Static {
                    rgb: [255, 0, 0],
                    brightness: 50
                },
                &mut permit,
                &|| false
            )
            .is_err()
        );
        assert_eq!(d.transport.packets.len(), 2);
        assert!(d.poisoned);
    }
}
