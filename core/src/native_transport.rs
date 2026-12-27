//! Staged Windows HID descriptor-only transport. No ReadFile, WriteFile,
//! GetFeature/SetFeature, OutputReport, raw USB, kernel or driver I/O.
//! Even metadata entry is disabled until user-present exact interface approval.
//! Path/instance details stay private and are never logged or returned to UI.
#![allow(dead_code)]
use crate::native::{NativeError as E, NativePermit, NativeTarget};
use std::{
    mem::{offset_of, size_of, zeroed},
    ptr,
};
use windows_sys::Win32::{
    Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*},
    Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    },
};

const MAX_INTERFACES: u32 = 512;
const MAX_PATH_BYTES: usize = 8192;
const MAX_CAPS: u16 = 512;
const MAX_REPORT: u16 = 1024;
const MAX_IDS: usize = 64;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct InterfaceKey {
    pub target: NativeTarget,
    pub vid: u16,
    pub pid: u16,
    pub interface: Option<u8>,
    pub collection: Option<u8>,
}
fn target_for(vid: u16, pid: u16) -> Option<NativeTarget> {
    match (vid, pid) {
        (0x1462, 0x7d99) => Some(NativeTarget::Msi),
        (0x0951, 0x16e6) => Some(NativeTarget::HyperX),
        _ => None,
    }
}
fn hex4(s: &str) -> Option<u16> {
    if s.len() != 4 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(s, 16).ok()
}
fn hex2(s: &str) -> Option<u8> {
    if s.len() != 2 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u8::from_str_radix(s, 16).ok()
}

// Only exact first hardware segment of a HID interface path; no substring
// matching against serial/instance strings, paths or unrelated bus devices.
fn parse_key(path: &[u16]) -> Option<InterfaceKey> {
    let prefix = path.iter().position(|&x| x == 0).unwrap_or(path.len());
    if prefix == 0 || prefix > MAX_PATH_BYTES / 2 {
        return None;
    }
    let text = String::from_utf16(&path[..prefix])
        .ok()?
        .to_ascii_lowercase();
    let mut parts = text.strip_prefix(r"\\?\hid#")?.split('#');
    let hw = parts.next()?;
    let _instance = parts.next().filter(|s| !s.is_empty())?;
    let _class = parts.next().filter(|s| !s.is_empty())?;
    if parts.next().is_some() {
        return None;
    }
    let mut tokens = hw.split('&');
    let vid = hex4(tokens.next()?.strip_prefix("vid_")?)?;
    let pid = hex4(tokens.next()?.strip_prefix("pid_")?)?;
    let target = target_for(vid, pid)?;
    let (mut interface, mut collection) = (None, None);
    for token in tokens {
        if let Some(x) = token.strip_prefix("mi_") {
            if interface.is_some() {
                return None;
            }
            interface = Some(hex2(x)?);
        } else if let Some(x) = token.strip_prefix("col") {
            if collection.is_some() {
                return None;
            }
            collection = Some(hex2(x)?);
        } else {
            return None;
        }
    }
    Some(InterfaceKey {
        target,
        vid,
        pid,
        interface,
        collection,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReportSet {
    /// Windows collection report length includes first report-ID byte.
    pub bytes: u16,
    /// Sorted unique exact report IDs, zero only for unnumbered report.
    pub ids: Vec<u8>,
}
impl ReportSet {
    fn valid(&self) -> bool {
        if self.bytes == 0 {
            return self.ids.is_empty();
        }
        self.bytes <= MAX_REPORT
            && !self.ids.is_empty()
            && self.ids.len() <= MAX_IDS
            && self.ids.windows(2).all(|x| x[0] < x[1])
            && (!self.ids.contains(&0) || self.ids == [0])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HidShape {
    pub version: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub input: ReportSet,
    pub output: ReportSet,
    pub feature: ReportSet,
}
impl HidShape {
    fn valid(&self) -> bool {
        self.usage_page != 0
            && self.usage != 0
            && self.input.valid()
            && self.output.valid()
            && self.feature.valid()
    }
}

/// Private fields intentionally have no live constructor. This shape proves
/// descriptor geometry only, never report semantic fields or volatile LED
/// protocol. Future owner-present exact descriptor authorization is separate.
pub(crate) struct HidApproval {
    key: InterfaceKey,
    shape: HidShape,
}
impl HidApproval {
    #[cfg(test)]
    fn mock(key: InterfaceKey, shape: HidShape) -> Self {
        Self { key, shape }
    }
}
fn approve_shape(expected: &HidApproval, key: InterfaceKey, actual: &HidShape) -> Result<(), E> {
    if target_for(key.vid, key.pid) != Some(key.target) || key != expected.key {
        return Err(E::IdentityMismatch);
    }
    if !expected.shape.valid() || !actual.valid() || *actual != expected.shape {
        return Err(E::Protocol);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReportKind {
    Input,
    Output,
    Feature,
}
fn checked_report(shape: &HidShape, kind: ReportKind, bytes: &[u8]) -> Result<(), E> {
    // Shape-only validator, useful to mocked protocol tests. This does not
    // assert that any byte sequence is a safe volatile lighting command.
    let set = match kind {
        ReportKind::Input => &shape.input,
        ReportKind::Output => &shape.output,
        ReportKind::Feature => &shape.feature,
    };
    if !set.valid()
        || bytes.len() != set.bytes as usize
        || bytes.first().is_none_or(|id| !set.ids.contains(id))
    {
        return Err(E::Protocol);
    }
    Ok(())
}

struct DevInfo(HDEVINFO);
impl Drop for DevInfo {
    fn drop(&mut self) {
        unsafe {
            SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}
struct MetadataHandle(HANDLE);
impl Drop for MetadataHandle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
struct Preparsed(PHIDP_PREPARSED_DATA);
impl Drop for Preparsed {
    fn drop(&mut self) {
        unsafe {
            HidD_FreePreparsedData(self.0);
        }
    }
}
fn check_cancel(cancelled: &dyn Fn() -> bool) -> Result<(), E> {
    if cancelled() {
        Err(E::Cancelled)
    } else {
        Ok(())
    }
}

// Use SetupAPI HID enumeration, but retain only explicitly approved matching
// interface; ambiguous duplicate physical devices fail closed. No OS call can
// be made in this build because no physical permit can be constructed.
fn find_exact(
    expected: &HidApproval,
    permit: &NativePermit,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<u16>, E> {
    permit.check(expected.key.target, cancelled)?;
    permit.allow_physical()?;
    if !expected.shape.valid()
        || target_for(expected.key.vid, expected.key.pid) != Some(expected.key.target)
    {
        return Err(E::NotAuthorized);
    }
    unsafe {
        let mut guid = zeroed();
        HidD_GetHidGuid(&mut guid);
        let info =
            SetupDiGetClassDevsW(&guid, ptr::null(), 0, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if info == INVALID_HANDLE_VALUE {
            return Err(E::Io);
        }
        let info = DevInfo(info);
        let mut match_path = None;
        for i in 0..MAX_INTERFACES {
            check_cancel(cancelled)?;
            let mut iface: SP_DEVICE_INTERFACE_DATA = zeroed();
            iface.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(info.0, ptr::null(), &guid, i, &mut iface) == 0 {
                if GetLastError() == ERROR_NO_MORE_ITEMS {
                    return match_path.ok_or(E::Unavailable);
                }
                return Err(E::Io);
            }
            let mut needed = 0;
            let first = SetupDiGetDeviceInterfaceDetailW(
                info.0,
                &iface,
                ptr::null_mut(),
                0,
                &mut needed,
                ptr::null_mut(),
            );
            if first != 0
                || GetLastError() != ERROR_INSUFFICIENT_BUFFER
                || needed as usize > MAX_PATH_BYTES
                || (needed as usize) < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>()
            {
                return Err(E::Io);
            }
            // Aligned buffer, C ABI size (x86 packed, x64 aligned) and bounds.
            let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            ptr::addr_of_mut!((*detail).cbSize)
                .write_unaligned(size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32);
            if SetupDiGetDeviceInterfaceDetailW(
                info.0,
                &iface,
                detail,
                needed,
                ptr::null_mut(),
                ptr::null_mut(),
            ) == 0
            {
                return Err(E::Io);
            }
            let offset = offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
            let path = std::slice::from_raw_parts(
                (buf.as_ptr().cast::<u8>()).add(offset).cast::<u16>(),
                (needed as usize - offset) / 2,
            );
            let Some(end) = path.iter().position(|&n| n == 0) else {
                return Err(E::Io);
            };
            if parse_key(&path[..=end]) == Some(expected.key) {
                if match_path.is_some() {
                    return Err(E::IdentityMismatch);
                }
                match_path = Some(path[..=end].to_vec());
            }
            // No unrelated interface paths retained past this iteration.
        }
        Err(E::Unavailable)
    }
}

fn report_set(
    pre: &Preparsed,
    kind: HIDP_REPORT_TYPE,
    len: u16,
    buttons: u16,
    values: u16,
) -> Result<ReportSet, E> {
    if len > MAX_REPORT || buttons > MAX_CAPS || values > MAX_CAPS {
        return Err(E::Protocol);
    }
    let mut ids = Vec::new();
    unsafe {
        if buttons > 0 {
            let mut caps = vec![zeroed::<HIDP_BUTTON_CAPS>(); buttons as usize];
            let mut count = buttons;
            if HidP_GetButtonCaps(kind, caps.as_mut_ptr(), &mut count, pre.0) != HIDP_STATUS_SUCCESS
                || count != buttons
            {
                return Err(E::Protocol);
            }
            ids.extend(caps.iter().map(|c| c.ReportID));
        }
        if values > 0 {
            let mut caps = vec![zeroed::<HIDP_VALUE_CAPS>(); values as usize];
            let mut count = values;
            if HidP_GetValueCaps(kind, caps.as_mut_ptr(), &mut count, pre.0) != HIDP_STATUS_SUCCESS
                || count != values
            {
                return Err(E::Protocol);
            }
            ids.extend(caps.iter().map(|c| c.ReportID));
        }
    }
    ids.sort_unstable();
    ids.dedup();
    let set = ReportSet { bytes: len, ids };
    if !set.valid() {
        return Err(E::Protocol);
    }
    Ok(set)
}

/// Metadata access only. Desired access=0; no read/write or feature calls.
/// Handle and descriptor memory destroyed before returning. Exact caller-
/// approved interface and report shape must match before result can be used.
/// No physical permit exists in this stage, so the OS entry is not callable.
pub(crate) fn inspect_exact(
    expected: &HidApproval,
    permit: &NativePermit,
    cancelled: &dyn Fn() -> bool,
) -> Result<HidShape, E> {
    let path = find_exact(expected, permit, cancelled)?;
    permit.check(expected.key.target, cancelled)?;
    permit.allow_physical()?;
    let key = parse_key(&path).ok_or(E::IdentityMismatch)?;
    if key != expected.key {
        return Err(E::IdentityMismatch);
    }
    unsafe {
        let handle = CreateFileW(
            path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            0,
        );
        if handle == INVALID_HANDLE_VALUE {
            return Err(E::Io);
        }
        let handle = MetadataHandle(handle);
        let mut attributes: HIDD_ATTRIBUTES = zeroed();
        attributes.Size = size_of::<HIDD_ATTRIBUTES>() as u32;
        check_cancel(cancelled)?;
        if HidD_GetAttributes(handle.0, &mut attributes) == 0 {
            return Err(E::Io);
        }
        if attributes.VendorID != key.vid
            || attributes.ProductID != key.pid
            || attributes.VersionNumber != expected.shape.version
        {
            return Err(E::IdentityMismatch);
        }
        let mut raw = 0;
        if HidD_GetPreparsedData(handle.0, &mut raw) == 0 || raw == 0 {
            return Err(E::Io);
        }
        let pre = Preparsed(raw);
        let mut caps: HIDP_CAPS = zeroed();
        if HidP_GetCaps(pre.0, &mut caps) != HIDP_STATUS_SUCCESS {
            return Err(E::Protocol);
        }
        check_cancel(cancelled)?;
        let shape = HidShape {
            version: attributes.VersionNumber,
            usage_page: caps.UsagePage,
            usage: caps.Usage,
            input: report_set(
                &pre,
                HidP_Input,
                caps.InputReportByteLength,
                caps.NumberInputButtonCaps,
                caps.NumberInputValueCaps,
            )?,
            output: report_set(
                &pre,
                HidP_Output,
                caps.OutputReportByteLength,
                caps.NumberOutputButtonCaps,
                caps.NumberOutputValueCaps,
            )?,
            feature: report_set(
                &pre,
                HidP_Feature,
                caps.FeatureReportByteLength,
                caps.NumberFeatureButtonCaps,
                caps.NumberFeatureValueCaps,
            )?,
        };
        approve_shape(expected, key, &shape)?;
        permit.check(expected.key.target, cancelled)?;
        Ok(shape)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn path(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    fn known() -> InterfaceKey {
        parse_key(&path(
            r"\\?\HID#VID_0951&PID_16E6&MI_02&COL01#synthetic#{class}",
        ))
        .unwrap()
    }
    fn shape() -> HidShape {
        HidShape {
            version: 1,
            usage_page: 0x59,
            usage: 1,
            input: ReportSet {
                bytes: 0,
                ids: vec![],
            },
            output: ReportSet {
                bytes: 9,
                ids: vec![8],
            },
            feature: ReportSet {
                bytes: 64,
                ids: vec![1, 2],
            },
        }
    }
    #[test]
    fn exact_hid_path_identity_no_substrings_or_unapproved_models() {
        assert_eq!(
            known(),
            InterfaceKey {
                target: NativeTarget::HyperX,
                vid: 0x0951,
                pid: 0x16e6,
                interface: Some(2),
                collection: Some(1)
            }
        );
        for bad in [
            r"\\?\hid#vid_0951&pid_16e60#synthetic#{class}",
            r"\\?\hid#vid_1111&pid_2222#vid_0951&pid_16e6#{class}",
            r"\\?\usb#vid_0951&pid_16e6#synthetic#{class}",
            r"\\?\hid#vid_0951&pid_16e6&mi_02&mi_03#synthetic#{class}",
            r"\\?\hid#vid_0951&pid_16e6&not_approved#synthetic#{class}",
        ] {
            assert!(parse_key(&path(bad)).is_none());
        }
    }
    #[test]
    fn exact_report_shapes_no_id_length_geometry_drift() {
        let key = known();
        let expected = HidApproval::mock(key, shape());
        assert!(approve_shape(&expected, key, &shape()).is_ok());
        let mut drift = shape();
        drift.feature.ids = vec![1, 3];
        assert_eq!(approve_shape(&expected, key, &drift), Err(E::Protocol));
        let mut drift = key;
        drift.interface = Some(3);
        assert_eq!(
            approve_shape(&expected, drift, &shape()),
            Err(E::IdentityMismatch)
        );
        let mut bytes = [0; 9];
        bytes[0] = 8;
        assert!(checked_report(&shape(), ReportKind::Output, &bytes).is_ok());
        bytes[0] = 9;
        assert_eq!(
            checked_report(&shape(), ReportKind::Output, &bytes),
            Err(E::Protocol)
        );
        assert_eq!(
            checked_report(&shape(), ReportKind::Feature, &[1; 63]),
            Err(E::Protocol)
        );
        let mut drift = shape();
        drift.feature.ids = vec![0, 1];
        assert!(!drift.valid());
    }
    #[test]
    fn even_mock_permit_cannot_call_windows_metadata() {
        let expected = HidApproval::mock(known(), shape());
        let mut permit = NativePermit::mock(NativeTarget::HyperX);
        permit.authorize(NativeTarget::HyperX, &|| false).unwrap();
        assert_eq!(
            inspect_exact(&expected, &permit, &|| false),
            Err(E::NotAuthorized)
        );
    }
}
