#[cfg(test)]
use std::process::Child;
use std::{
    fs, io,
    mem::{size_of, zeroed},
    os::windows::{
        ffi::OsStringExt,
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::Command,
};
use windows_sys::Win32::{
    Foundation::*,
    NetworkManagement::IpHelper::*,
    System::{Diagnostics::ToolHelp::*, Threading::*},
    UI::WindowsAndMessaging::*,
};
pub const PORT: u16 = 6742;
const HASH: &str = "E26AE71162795A8ABCFB90C05C1572A00BA06CA63B886ACA57392A0138963B1E";
type R<T> = io::Result<T>;
fn error(s: &str) -> io::Error {
    io::Error::other(s)
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Proc {
    pid: u32,
    exe: String,
}
fn processes() -> R<Vec<Proc>> {
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let result = (|| {
            let mut entry: PROCESSENTRY32W = zeroed();
            entry.dwSize = size_of::<PROCESSENTRY32W>() as _;
            if Process32FirstW(h, &mut entry) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut list = Vec::new();
            loop {
                let exe = String::from_utf16_lossy(&entry.szExeFile)
                    .trim_end_matches('\0')
                    .to_ascii_lowercase();
                list.push(Proc {
                    pid: entry.th32ProcessID,
                    exe,
                });
                if Process32NextW(h, &mut entry) == 0 {
                    return if GetLastError() == ERROR_NO_MORE_FILES {
                        Ok(list)
                    } else {
                        Err(io::Error::last_os_error())
                    };
                }
            }
        })();
        CloseHandle(h);
        result
    }
}
fn conflicts(list: &[Proc]) -> bool {
    list.iter().any(|p| {
        let n = p.exe.as_str();
        // Background SignalRgbService.exe is intentionally not stopped; actual interactive
        // app/launcher is blocked. New RGB controllers can be added when identified.
        n.starts_with("signalrgb") && n != "signalrgbservice.exe"
            || [
                "ledkeeper",
                "lightkeeper",
                "mysticlight",
                "lightingservice",
                "auracreator",
                "aurasync",
                "icue",
                "ngenuity",
                "rgbfusion",
                "polychrome",
                "razer synapse",
            ]
            .iter()
            .any(|prefix| n.starts_with(prefix))
    })
}
pub fn competing_writer() -> bool {
    processes().map_or(true, |p| conflicts(&p))
}

// Native-only guard: inspect process *names*, never connect to, start, stop,
// query package/config of, or use an OpenRGB backend. A known external writer
// is not adopted in this mode. Keep the previously reviewed idle service
// exception; exclusive UDP additionally blocks any active same-port writer.
#[cfg(feature = "native-engine")]
fn native_conflicts(list: &[Proc]) -> bool {
    conflicts(list) || list.iter().any(|p| p.exe == "openrgb.exe")
}
#[cfg(feature = "native-engine")]
pub(crate) fn native_competing_writer() -> bool {
    processes().map_or(true, |p| native_conflicts(&p))
}
#[cfg(all(test, feature = "native-engine"))]
#[test]
fn native_writer_never_adopts_openrgb_or_signalrgb() {
    assert!(native_conflicts(&[Proc {
        pid: 1,
        exe: "openrgb.exe".into()
    }]));
    assert!(native_conflicts(&[Proc {
        pid: 1,
        exe: "signalrgb.exe".into()
    }]));
    assert!(!native_conflicts(&[Proc {
        pid: 1,
        exe: "ordinary-game.exe".into()
    }]));
}

#[derive(Debug, PartialEq, Eq)]
struct Listener {
    pid: u32,
    loopback4: bool,
}
fn table<T: Copy>(family: u32) -> R<Vec<T>> {
    unsafe {
        let mut n = 0;
        let mut result = GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut n,
            0,
            family,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        for _ in 0..3 {
            if result != ERROR_INSUFFICIENT_BUFFER || !(4..=16_777_216).contains(&n) {
                break;
            }
            let mut buf = vec![0u32; (n as usize).div_ceil(4)];
            result = GetExtendedTcpTable(
                buf.as_mut_ptr().cast(),
                &mut n,
                0,
                family,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            );
            if result == 0 {
                let count = buf[0] as usize;
                if n < 4 || count > (n as usize - 4) / size_of::<T>() {
                    return Err(error("Malformed TCP listener table"));
                }
                let rows = buf.as_ptr().add(1).cast::<T>();
                return Ok((0..count).map(|i| rows.add(i).read_unaligned()).collect());
            }
        }
        Err(io::Error::from_raw_os_error(result as i32))
    }
}
fn port(n: u32) -> u16 {
    u16::from_be(n as u16)
}
fn listeners_at(wanted: u16) -> R<Vec<Listener>> {
    let v4 = table::<MIB_TCPROW_OWNER_PID>(2)?;
    let v6 = table::<MIB_TCP6ROW_OWNER_PID>(23)?;
    let mut out: Vec<_> = v4
        .into_iter()
        .filter(|r| port(r.dwLocalPort) == wanted)
        .map(|r| Listener {
            pid: r.dwOwningPid,
            loopback4: r.dwLocalAddr.to_ne_bytes() == [127, 0, 0, 1],
        })
        .collect();
    out.extend(
        v6.into_iter()
            .filter(|r| port(r.dwLocalPort) == wanted)
            .map(|r| Listener {
                pid: r.dwOwningPid,
                loopback4: false,
            }),
    );
    Ok(out)
}
fn listeners() -> R<Vec<Listener>> {
    listeners_at(PORT)
}
fn listener_owner(rows: &[Listener]) -> R<Option<u32>> {
    match rows {
        [] => Ok(None),
        [only] if only.loopback4 && only.pid != 0 => Ok(Some(only.pid)),
        _ => Err(error(
            "SDK port must have exactly one IPv4 loopback listener",
        )),
    }
}
/// A query/synchronize-only OS process handle. Keeps the exact process object
/// alive even after exit, preventing PID-reuse from becoming a trusted session.
pub struct ProcessIdentity {
    pid: u32,
    handle: OwnedHandle,
}
impl ProcessIdentity {
    fn pin(pid: u32) -> R<Self> {
        unsafe {
            let h = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            );
            if h == 0 {
                return Err(io::Error::last_os_error());
            }
            let p = Self {
                pid,
                handle: OwnedHandle::from_raw_handle(h as _),
            };
            p.check_alive()?;
            Ok(p)
        }
    }
    fn raw(&self) -> HANDLE {
        self.handle.as_raw_handle() as HANDLE
    }
    fn check_alive(&self) -> R<()> {
        unsafe {
            if GetProcessId(self.raw()) != self.pid
                || WaitForSingleObject(self.raw(), 0) != WAIT_TIMEOUT
            {
                return Err(error("Original OpenRGB process exited; reconnect manually"));
            }
        }
        Ok(())
    }
    fn reported_image(&self) -> R<PathBuf> {
        self.check_alive()?;
        unsafe {
            let mut buf = vec![0u16; 32768];
            let mut n = buf.len() as u32;
            if QueryFullProcessImageNameW(self.raw(), 0, buf.as_mut_ptr(), &mut n) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(PathBuf::from(std::ffi::OsString::from_wide(
                &buf[..n as usize],
            )))
        }
    }
    fn image(&self) -> R<PathBuf> {
        fs::canonicalize(self.reported_image()?)
    }
}
fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .eq_ignore_ascii_case(&b.to_string_lossy())
}
fn no_reparse(path: &Path) -> R<()> {
    // Reject junctions/symlinks at every ancestor, before resolving the path.
    if !path.is_absolute() {
        return Err(error("Select an absolute portable package path"));
    }
    for parent in path.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        if fs::symlink_metadata(parent)?.file_attributes() & 0x400 != 0 {
            return Err(error("Portable package path contains a reparse point"));
        }
    }
    Ok(())
}
// Auto-discovery may only adopt a genuinely local fixed-volume executable path.
// Query the exact process image, not guessed installation paths or PATH search.
fn fixed_volume_path(path: &Path) -> R<()> {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const DRIVE_FIXED: u32 = 3;
    let letter = match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
            _ => return Err(error("OpenRGB package must reside on a local fixed drive")),
        },
        _ => return Err(error("OpenRGB executable path is not absolute")),
    };
    if !path.is_absolute() {
        return Err(error("OpenRGB executable path is not absolute"));
    }
    let root = [u16::from(letter), b':' as u16, b'\\' as u16, 0];
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return Err(error("OpenRGB package must reside on a local fixed drive"));
    }
    Ok(())
}
fn manifest() -> R<std::collections::BTreeMap<String, String>> {
    serde_json::from_slice(include_bytes!("backend-package-sha256.json")).map_err(io::Error::other)
}
fn inventory(root: &Path) -> R<Vec<String>> {
    let mut todo = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(dir) = todo.pop() {
        for e in fs::read_dir(dir)? {
            let p = e?.path();
            let meta = fs::symlink_metadata(&p)?;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(error("Portable package contains a reparse point"));
            }
            let rel = p
                .strip_prefix(root)
                .map_err(io::Error::other)?
                .to_str()
                .ok_or_else(|| error("Invalid package filename"))?
                .replace('\\', "/");
            if meta.is_dir() {
                if !["imageformats", "platforms", "styles"].contains(&rel.as_str()) {
                    return Err(error("Unexpected portable package directory"));
                }
                todo.push(p);
            } else if meta.is_file() {
                files.push(rel);
            } else {
                return Err(error("Unexpected portable package file type"));
            }
            if files.len() > 22 {
                return Err(error("Unexpected extra portable package files"));
            }
        }
    }
    files.sort();
    Ok(files)
}
fn check_exe(path: &Path) -> R<PathBuf> {
    no_reparse(path)?;
    let p = fs::canonicalize(path)?;
    if !p.is_file()
        || !p
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("OpenRGB.exe"))
    {
        return Err(error("Select the official OpenRGB 1.1 portable executable"));
    }
    let root = path
        .parent()
        .ok_or_else(|| error("Missing package directory"))?;
    let expected = manifest()?;
    if inventory(root)? != expected.keys().cloned().collect::<Vec<_>>()
        || expected.get("OpenRGB.exe").map(String::as_str) != Some(HASH)
    {
        return Err(error(
            "Portable package does not match the complete vetted release",
        ));
    }
    // Precisely the 22 vetted files, no other DLL/plugin/config side-load content.
    // Script is constant, root passed as data via environment. No device action.
    let system =
        std::env::var_os("SystemRoot").ok_or_else(|| error("Windows system directory missing"))?;
    let out=Command::new(PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .creation_flags(0x08000000) // no console window, not the backend
        .args(["-NoProfile","-NonInteractive","-Command",r#"$ErrorActionPreference='Stop'; $p=(Get-Item -LiteralPath $env:RUSTRGB_VERIFY).FullName.TrimEnd('\'); Get-ChildItem -LiteralPath $p -File -Recurse -Force | ForEach-Object { $n=$_.FullName.Substring($p.Length+1).Replace('\','/'); $f=[System.IO.File]::OpenRead($_.FullName); $sha=[System.Security.Cryptography.SHA256]::Create(); try { $n+[char]9+[BitConverter]::ToString($sha.ComputeHash($f)).Replace('-','') } finally { $f.Dispose(); $sha.Dispose() } }"#])
        .env("RUSTRGB_VERIFY",root).output()?;
    let actual = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|line| {
            line.trim_end_matches('\r')
                .split_once('\t')
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .ok_or_else(|| error("Invalid package digest output"))
        })
        .collect::<R<std::collections::BTreeMap<_, _>>>()?;
    if !out.status.success()
        || actual != expected
        || inventory(root)? != expected.keys().cloned().collect::<Vec<_>>()
    {
        return Err(error(
            "Portable package file hashes do not match the vetted release",
        ));
    }
    Ok(p)
}
fn check_processes(list: &[Proc], expected: Option<u32>) -> R<()> {
    if conflicts(list) {
        return Err(error("Another lighting program is active; close it first"));
    }
    let actual = list
        .iter()
        .filter(|p| p.exe == "openrgb.exe")
        .map(|p| p.pid)
        .collect::<Vec<_>>();
    if actual.as_slice() != expected.as_slice() {
        return Err(error("Another OpenRGB instance has been detected"));
    }
    Ok(())
}
// Fail closed before querying an arbitrary process path. Pure inventory gate also
// tells users why an existing OpenRGB is not eligible without opening its socket.
fn eligible_owner(list: &[Proc], rows: &[Listener]) -> R<u32> {
    if conflicts(list) {
        return Err(error("Another lighting program is active; close it first."));
    }
    let owner = listener_owner(rows)?;
    let Some(pid) = owner else {
        if list.iter().any(|p| p.exe == "openrgb.exe") {
            return Err(error(
                "OpenRGB is running but no SDK listener on 127.0.0.1:6742. Enable the local-only SDK server, then retry.",
            ));
        }
        return Err(error(
            "No running OpenRGB with local SDK. Start the official portable OpenRGB manually with SDK bound to 127.0.0.1:6742, then retry.",
        ));
    };
    check_processes(list,Some(pid)).map_err(|_|error("SDK listener owner is not the sole OpenRGB process; close other instances or conflicting listeners."))?;
    Ok(pid)
}
pub enum Backend {
    Off,
    External {
        identity: ProcessIdentity,
        path: PathBuf,
    },
    #[cfg(test)]
    Owned {
        child: Child,
        path: PathBuf,
        stopping: bool,
    },
}
impl Default for Backend {
    fn default() -> Self {
        Self::Off
    }
}
impl Backend {
    // Caller must explicitly confirm user downloaded/extracted the official whole ZIP,
    // and permits its isolated lighting-only hardware scan. No downloads, no autostart.
    pub fn start_or_adopt(&mut self, selected: &Path, _config_dir: &Path) -> R<()> {
        self.connect_existing(Some(selected)).map(|_| ())
    }
    /// Explicit user-initiated adoption only. Empty selection derives the exact
    /// image from the sole approved local SDK listener process. No startup scan,
    /// process launch, driver action, PATH search or SDK color command.
    pub(crate) fn connect_existing(&mut self, selected: Option<&Path>) -> R<PathBuf> {
        if !matches!(self, Self::Off) {
            return Err(error("Backend already attached; disconnect or scan again"));
        }
        let pid = eligible_owner(&processes()?, &listeners()?)?;
        let identity = ProcessIdentity::pin(pid)?;
        let image = identity.reported_image()?;
        fixed_volume_path(&image)?;
        no_reparse(&image)?;
        let candidate = selected.unwrap_or(&image);
        fixed_volume_path(candidate)?;
        let path = check_exe(candidate)?;
        if !same_path(&path, &identity.image()?) {
            return Err(error(
                "Selected portable package does not belong to the actual SDK listener process",
            ));
        }
        check_processes(&processes()?, Some(pid))?;
        if listener_owner(&listeners()?)? != Some(pid) {
            return Err(error("SDK listener changed during validation"));
        }
        identity.check_alive()?;
        // Repeat exact process path and no-reparse check after package verification.
        let final_image = identity.reported_image()?;
        fixed_volume_path(&final_image)?;
        no_reparse(&final_image)?;
        if !same_path(&path, &fs::canonicalize(final_image)?) {
            return Err(error("SDK process image changed during verification"));
        }
        *self = Self::External {
            identity,
            path: path.clone(),
        };
        Ok(path)
    }
    // Run at startup, before SDK open/send and on a low-frequency idle timer;
    // any failure must disable Rust writes. No wait/automatic retry on conflicts.
    pub fn ready(&mut self) -> R<bool> {
        let (pid, path, starting) = match self {
            Self::Off => return Ok(false),
            Self::External { identity, path } => (identity.pid, path.clone(), false),
            #[cfg(test)]
            Self::Owned {
                child,
                path,
                stopping,
            } => {
                if child.try_wait()?.is_some() {
                    *self = Self::Off;
                    return Ok(false);
                }
                if *stopping {
                    return Ok(false);
                }
                (child.id(), path.clone(), true)
            }
        };
        let result = (|| {
            check_processes(&processes()?, Some(pid))?;
            if let Self::External { identity, .. } = self {
                if !same_path(&path, &identity.image()?) {
                    return Err(error("SDK process image changed"));
                }
            }
            match listener_owner(&listeners()?)? {
                Some(p) if p == pid => {
                    if let Self::External { identity, .. } = self {
                        identity.check_alive()?;
                    }
                    Ok(true)
                }
                None if starting => Ok(false),
                _ => Err(error("SDK listener changed")),
            }
        })();
        if result.is_err() {
            // Only our own child may receive normal close. External processes are never stopped.
            let _ = self.request_stop();
        }
        result
    }
    pub fn request_stop(&mut self) -> R<bool> {
        match self {
            Self::Off => Ok(true),
            Self::External { .. } => {
                *self = Self::Off;
                Ok(true)
            }
            #[cfg(test)]
            Self::Owned {
                child, stopping, ..
            } => {
                if child.try_wait()?.is_some() {
                    *self = Self::Off;
                    return Ok(true);
                }
                if !*stopping {
                    *stopping = true;
                    unsafe {
                        EnumWindows(Some(close_window), child.id() as isize);
                    }
                }
                // A WM_CLOSE may only hide to tray, depending on user's native settings.
                // Keep ownership; ask user to Quit from the OpenRGB tray; never force by default.
                Ok(false)
            }
        }
    }
    // Call only from a separately labelled, explicitly user-confirmed emergency action.
    pub fn emergency_stop_owned(&mut self) -> R<()> {
        match self {
            #[cfg(test)]
            Self::Owned { child, .. } => {
                if child.try_wait()?.is_none() {
                    child.kill()?;
                }
                child.wait()?;
                *self = Self::Off;
                Ok(())
            }
            _ => Err(error(
                "Only a backend launched by this RustRGB session may be stopped",
            )),
        }
    }
}
#[cfg(test)]
unsafe extern "system" fn close_window(hwnd: HWND, child_pid: LPARAM) -> BOOL {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == child_pid as u32 && IsWindowVisible(hwnd) != 0 {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
    1
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_listeners() {
        assert_eq!(listener_owner(&[]).unwrap(), None);
        assert_eq!(
            listener_owner(&[Listener {
                pid: 9,
                loopback4: true
            }])
            .unwrap(),
            Some(9)
        );
        assert!(
            listener_owner(&[Listener {
                pid: 9,
                loopback4: false
            }])
            .is_err()
        );
        assert!(
            listener_owner(&[
                Listener {
                    pid: 9,
                    loopback4: true
                },
                Listener {
                    pid: 9,
                    loopback4: false
                }
            ])
            .is_err()
        );
        assert_eq!(port((6742u16.to_be()) as u32), 6742);
    }
    #[test]
    fn conflicts_and_ownership() {
        let p = |pid, exe: &str| Proc {
            pid,
            exe: exe.into(),
        };
        assert!(conflicts(&[p(1, "signalrgblauncher.exe")]));
        assert!(!conflicts(&[
            p(1, "signalrgbservice.exe"),
            p(2, "openrgb.exe")
        ]));
        assert!(check_processes(&[p(1, "signalrgb.exe")], None).is_err());
        assert!(check_processes(&[p(2, "openrgb.exe"), p(3, "openrgb.exe")], Some(2)).is_err());
        assert!(check_processes(&[p(2, "openrgb.exe")], Some(2)).is_ok());
        let mut external = Backend::External {
            identity: ProcessIdentity::pin(std::process::id()).unwrap(),
            path: PathBuf::new(),
        };
        assert!(external.emergency_stop_owned().is_err());
        assert!(external.request_stop().unwrap());
    }
    #[test]
    fn native_listener_mock() {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let rows = listeners_at(l.local_addr().unwrap().port()).unwrap();
        assert_eq!(listener_owner(&rows).unwrap(), Some(std::process::id()));
    }
    #[test]
    fn mock_child_wait() {
        if std::env::var_os("RUSTRGB_MOCK_CHILD").is_some() {
            std::thread::sleep(std::time::Duration::from_secs(20));
        }
    }
    #[test]
    fn only_owned_mock_stop() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("backend::tests::mock_child_wait")
            .env("RUSTRGB_MOCK_CHILD", "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        assert!(child.try_wait().unwrap().is_none());
        let mut own = Backend::Owned {
            child,
            path: std::env::current_exe().unwrap(),
            stopping: false,
        };
        assert!(!own.request_stop().unwrap());
        assert!(matches!(own, Backend::Owned { stopping: true, .. }));
        own.emergency_stop_owned().unwrap();
        assert!(matches!(own, Backend::Off));
    }
    #[test]
    fn exited_handle_stays_untrusted() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("backend::tests::mock_child_wait")
            .env("RUSTRGB_MOCK_CHILD", "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let identity = ProcessIdentity::pin(child.id()).unwrap();
        assert!(identity.check_alive().is_ok());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(identity.check_alive().is_err());
        assert!(identity.image().is_err());
    }
    #[test]
    fn mock_package_rejects_extra() {
        let root =
            std::env::temp_dir().join(format!("RustRGB-inventory-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let extra = root.join("unapproved-plugins");
        fs::create_dir(&extra).unwrap();
        assert!(inventory(&root).is_err());
        fs::remove_dir(&extra).unwrap();
        let file = root.join("extra.dll");
        fs::write(&file, b"not a dll").unwrap();
        assert_ne!(
            inventory(&root).unwrap(),
            manifest().unwrap().keys().cloned().collect::<Vec<_>>()
        );
        fs::remove_file(&file).unwrap();
        fs::remove_dir(&root).unwrap();
    }
    #[test]
    fn complete_package_manifest() {
        let map = manifest().unwrap();
        assert_eq!(map.len(), 22);
        assert_eq!(map.get("OpenRGB.exe").unwrap(), HASH);
        assert!(map.keys().any(|k| k == "platforms/qwindows.dll"));
        assert!(
            map.values()
                .all(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        );
    }
    #[test]
    #[ignore = "read-only digest check of user-selected official extraction"]
    fn verified_package_readonly() {
        let p = PathBuf::from(std::env::var_os("RGB_TEST_VERIFIED_PACKAGE").unwrap());
        check_exe(&p).unwrap();
    }
    #[test]
    #[ignore = "manual check of local OpenRGB detector configuration; not distributed"]
    fn isolated_manifest() {
        let cfg: serde_json::Value = serde_json::from_slice(
            &std::fs::read(
                std::env::var_os("RGB_TEST_DETECTOR_CONFIG").expect("local test fixture"),
            )
            .unwrap(),
        )
        .unwrap();
        let d = cfg["Detectors"]["detectors"].as_object().unwrap();
        assert_eq!(d.len(), 1924);
        let enabled = d
            .iter()
            .filter(|(_, v)| v.as_bool() == Some(true))
            .map(|(k, _)| k.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            enabled,
            ["HyperX Alloy Origins Core", "MSI Mystic Light MS_7D99"]
        );
    }
}

#[test]
fn explicit_auto_attach_inventory_rejects_ambiguous_or_unapproved_owner() {
    let approved = Proc {
        pid: 17,
        exe: "openrgb.exe".into(),
    };
    let other = Proc {
        pid: 18,
        exe: "other.exe".into(),
    };
    let conflict = Proc {
        pid: 19,
        exe: "signalrgb.exe".into(),
    };
    assert_eq!(
        eligible_owner(
            &[approved.clone()],
            &[Listener {
                pid: 17,
                loopback4: true
            }]
        )
        .unwrap(),
        17
    );
    assert!(eligible_owner(&[approved.clone()], &[]).is_err());
    assert!(
        eligible_owner(
            &[other.clone()],
            &[Listener {
                pid: 18,
                loopback4: true
            }]
        )
        .is_err()
    );
    assert!(
        eligible_owner(
            &[approved.clone(), conflict],
            &[Listener {
                pid: 17,
                loopback4: true
            }]
        )
        .is_err()
    );
    assert!(
        eligible_owner(
            &[approved.clone()],
            &[Listener {
                pid: 17,
                loopback4: false
            }]
        )
        .is_err()
    );
    assert!(
        eligible_owner(
            &[approved.clone()],
            &[
                Listener {
                    pid: 17,
                    loopback4: true
                },
                Listener {
                    pid: 18,
                    loopback4: true
                }
            ]
        )
        .is_err()
    );
}
