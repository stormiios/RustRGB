//! Native desk binding authorization. No device identity is stored or logged.
use crate::{govee::AllowedId, native::NativeError};
use std::{ffi::c_void, fs::{File, OpenOptions}, io::Read, mem::{size_of, zeroed}, os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle}, path::{Component, Path, PathBuf, Prefix}, ptr::{null_mut, addr_of}};
use windows_sys::Win32::{Foundation::{CloseHandle, LocalFree, HANDLE}, Security::{self as sec, Authorization::{GetSecurityInfo, SE_FILE_OBJECT}}, Storage::FileSystem as fs, System::Threading::{GetCurrentProcess, OpenProcessToken}};

const BINDING: &str = "govee-desk-device.txt";
const MAX_BYTES: usize = 80;
const DENIED: NativeError = NativeError::IdentityMismatch;

fn ready(cancelled: &dyn Fn() -> bool) -> Result<(), NativeError> {
    if cancelled() { Err(NativeError::Cancelled) } else { Ok(()) }
}

fn parse_shape(bytes: &[u8]) -> Result<(), NativeError> {
    if !(1..=MAX_BYTES).contains(&bytes.len()) || !bytes.is_ascii() { return Err(DENIED); }
    let text = std::str::from_utf8(bytes).map_err(|_| DENIED)?;
    AllowedId::parse(text).map(|_| ()).map_err(|_| DENIED)
}

fn valid_attributes(attributes: u32, directory: bool, binding: bool, links: u32, len: u64) -> bool {
    attributes & fs::FILE_ATTRIBUTE_REPARSE_POINT == 0
        && (attributes & fs::FILE_ATTRIBUTE_DIRECTORY != 0) == directory
        && (!binding || (links == 1 && (1..=MAX_BYTES as u64).contains(&len)))
}

fn valid_acl(owner: bool, protected: bool, has_dacl: bool, trusted_aces: bool, owner_ace: bool) -> bool {
    owner && protected && has_dacl && trusted_aces && owner_ace
}

fn raw(file: &File) -> HANDLE { file.as_raw_handle() as HANDLE }

fn info(file: &File) -> Result<fs::BY_HANDLE_FILE_INFORMATION, NativeError> {
    let mut data = unsafe { zeroed() };
    if unsafe { fs::GetFileType(raw(file)) } != fs::FILE_TYPE_DISK
        || unsafe { fs::GetFileInformationByHandle(raw(file), &mut data) } == 0 { return Err(DENIED); }
    Ok(data)
}

fn identity(data: &fs::BY_HANDLE_FILE_INFORMATION) -> (u32,u32,u32) {
    (data.dwVolumeSerialNumber,data.nFileIndexHigh,data.nFileIndexLow)
}

fn check_info(data: &fs::BY_HANDLE_FILE_INFORMATION, directory: bool, binding: bool) -> Result<(), NativeError> {
    let len = (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow);
    if valid_attributes(data.dwFileAttributes,directory,binding,data.nNumberOfLinks,len) { Ok(()) } else { Err(DENIED) }
}

// Hold open read-only handles denying share-write and share-delete. Ancestors
// are opened from the fixed drive outwards so a junction cannot silently
// redirect the final file. Reopen and compare file identities on every check.
struct LockedPath { path: PathBuf, file: File, id: (u32,u32,u32), directory: bool, binding: bool }
impl LockedPath {
    fn open(path: &Path, directory: bool, binding: bool) -> Result<Self, NativeError> {
        let file = open_locked(path, directory, binding)?;
        let data = info(&file)?;
        check_info(&data,directory,binding)?;
        Ok(Self { path:path.to_owned(), file,id:identity(&data),directory,binding })
    }
    fn check(&self) -> Result<File, NativeError> {
        let held = info(&self.file)?;
        check_info(&held,self.directory,self.binding)?;
        let reopened = open_locked(&self.path,self.directory,self.binding)?;
        let data = info(&reopened)?;
        check_info(&data,self.directory,self.binding)?;
        if identity(&held) != self.id || identity(&data) != self.id { return Err(DENIED); }
        Ok(reopened)
    }
}
fn open_locked(path: &Path, directory: bool, binding: bool) -> Result<File,NativeError> {
    let mut options = OpenOptions::new();
    options.read(true).share_mode(fs::FILE_SHARE_READ)
        .custom_flags(fs::FILE_FLAG_OPEN_REPARSE_POINT | if directory { fs::FILE_FLAG_BACKUP_SEMANTICS } else { 0 });
    // Require data/list-directory read sharing even for metadata-only locks;
    // attributes-only access is not subject to standard Windows share checks.
    if !binding { options.access_mode(fs::FILE_READ_DATA | fs::FILE_READ_ATTRIBUTES); }
    options.open(path).map_err(|_|DENIED)
}

struct Descriptor(*mut c_void);
impl Drop for Descriptor { fn drop(&mut self) { if !self.0.is_null() { unsafe { LocalFree(self.0); } } } }
struct Token(HANDLE);
impl Drop for Token { fn drop(&mut self) { unsafe { CloseHandle(self.0); } } }

fn check_acl(file:&File) -> Result<(),NativeError> {
    unsafe {
        let mut token = Token(0);
        if OpenProcessToken(GetCurrentProcess(),sec::TOKEN_QUERY,&mut token.0)==0 { return Err(DENIED); }
        // TOKEN_USER contains a pointer into this aligned buffer. SID length is
        // small and fixed by Windows; oversized output fails closed.
        let mut user_buf=[0usize;128];
        let mut used=0;
        if sec::GetTokenInformation(token.0,sec::TokenUser,user_buf.as_mut_ptr().cast(),size_of::<[usize;128]>() as u32,&mut used)==0 || used < size_of::<sec::TOKEN_USER>() as u32 { return Err(DENIED); }
        let user=(*(user_buf.as_ptr().cast::<sec::TOKEN_USER>())).User.Sid;
        let mut owner=null_mut();
        let mut dacl=null_mut();
        let mut descriptor=Descriptor(null_mut());
        if GetSecurityInfo(raw(file),SE_FILE_OBJECT,sec::OWNER_SECURITY_INFORMATION|sec::DACL_SECURITY_INFORMATION,&mut owner,null_mut(),&mut dacl,null_mut(),&mut descriptor.0)!=0
            || descriptor.0.is_null() || owner.is_null() || user.is_null() || dacl.is_null()
            || sec::IsValidSid(user)==0 || sec::IsValidSid(owner)==0 || sec::IsValidAcl(dacl)==0 { return Err(DENIED); }
        let is_owner = sec::EqualSid(owner,user)!=0;
        let mut control=0u16;
        let mut revision=0;
        if sec::GetSecurityDescriptorControl(descriptor.0,&mut control,&mut revision)==0 { return Err(DENIED); }
        // SE_DACL_PROTECTED / SE_DACL_PRESENT: inheritance may not re-enable access.
        let protected=control & 0x1000 != 0;
        let has_dacl=control & 0x0004 != 0;
        let mut size:sec::ACL_SIZE_INFORMATION=zeroed();
        if sec::GetAclInformation(dacl,(&mut size as *mut sec::ACL_SIZE_INFORMATION).cast(),size_of::<sec::ACL_SIZE_INFORMATION>() as u32,sec::AclSizeInformation)==0 || size.AceCount > 64 { return Err(DENIED); }
        let mut owner_ace=false;
        for index in 0..size.AceCount {
            let mut entry=null_mut();
            if sec::GetAce(dacl,index,&mut entry)==0 || entry.is_null() { return Err(DENIED); }
            let header=&*entry.cast::<sec::ACE_HEADER>();
            // Only non-inherited, ordinary access-allow ACEs for owner, SYSTEM,
            // or Administrators. Unknown/object/callback/deny ACEs fail closed.
            if header.AceType!=0 || header.AceFlags!=0 || header.AceSize<16 { return Err(DENIED); }
            let ace=&*entry.cast::<sec::ACCESS_ALLOWED_ACE>();
            let sid=addr_of!(ace.SidStart).cast_mut().cast();
            if sec::IsValidSid(sid)==0 || sec::GetLengthSid(sid)>u32::from(header.AceSize)-8 { return Err(DENIED); }
            let is_user=sec::EqualSid(sid,user)!=0;
            if !(is_user || sec::IsWellKnownSid(sid,sec::WinLocalSystemSid)!=0 || sec::IsWellKnownSid(sid,sec::WinBuiltinAdministratorsSid)!=0) { return Err(DENIED); }
            owner_ace|=is_user;
        }
        if !valid_acl(is_owner,protected,has_dacl,true,owner_ace) { return Err(DENIED); }
        Ok(())
    }
}

fn validate_file(file:&File) -> Result<(),NativeError> {
    check_acl(file)?;
    let mut bytes=Vec::with_capacity(MAX_BYTES+1);
    file.take((MAX_BYTES+1) as u64).read_to_end(&mut bytes).map_err(|_|DENIED)?;
    parse_shape(&bytes)
}

fn executable_paths(exe:&Path) -> Result<(PathBuf, Vec<PathBuf>),NativeError> {
    let mut components=exe.components();
    let letter=match components.next() {
        Some(Component::Prefix(p))=>match p.kind(){Prefix::Disk(c)|Prefix::VerbatimDisk(c)=>c,_=>return Err(DENIED)},
        _=>return Err(DENIED),
    };
    if !matches!(components.next(),Some(Component::RootDir)) { return Err(DENIED); }
    let root=PathBuf::from(format!("{}:\\",char::from(letter)));
    let mut path=root.clone();
    let mut paths=Vec::new();
    for part in components {
        let Component::Normal(part)=part else{return Err(DENIED);};
        if part.encode_wide().any(|c| c==u16::from(b':'))
            || part.encode_wide().last().is_some_and(|c| matches!(c,32|46)) { return Err(DENIED); }
        path.push(part);
        paths.push(path.clone());
    }
    if paths.is_empty() { return Err(DENIED); }
    Ok((root,paths))
}

/// Operation-scoped guard. Retain it for the entire scan/status/apply; no
/// physical permit can be inferred from the file alone. Existing driver must
/// independently apply its exact AllowedId + recent device identity checks.
pub(crate) struct BindingGuard { paths: Vec<LockedPath>, file: LockedPath }
impl BindingGuard {
    pub(crate) fn open(cancelled:&dyn Fn()->bool)->Result<Self,NativeError> {
        ready(cancelled)?;
        let exe=std::env::current_exe().map_err(|_|DENIED)?;
        let (root,paths)=executable_paths(&exe)?;
        let root_wide:Vec<_>=root.as_os_str().encode_wide().chain([0]).collect();
        // DRIVE_FIXED = 3 (GetDriveTypeW). No UNC/removable/network drives.
        if unsafe {fs::GetDriveTypeW(root_wide.as_ptr())} != 3 { return Err(DENIED); }
        let mut locks=vec![LockedPath::open(&root,true,false)?];
        let count=paths.len();
        for (index,path) in paths.iter().enumerate() {
            ready(cancelled)?;
            locks.push(LockedPath::open(path,index+1<count,false)?);
        }
        let path=paths.last().ok_or(DENIED)?.with_file_name(BINDING);
        let file=LockedPath::open(&path,false,true)?;
        let guard=Self{paths:locks,file};
        guard.check(cancelled)?;
        Ok(guard)
    }
    pub(crate) fn check(&self,cancelled:&dyn Fn()->bool)->Result<(),NativeError> {
        ready(cancelled)?;
        for path in &self.paths { ready(cancelled)?; path.check()?; }
        let reopened=self.file.check()?;
        // Security descriptor is queried again because share-mode locking does
        // not itself make DACL changes impossible for a privileged owner.
        validate_file(&reopened)?;
        ready(cancelled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn bounded_ascii_binding() {
        assert!(parse_shape(b"02:00:00:00:00:03\r\n").is_ok());
        assert!(parse_shape(b"02:00:00:00:00:00:00:04").is_ok());
        for bad in [&b""[..],&b"invalid"[..],&b"02:00:00:00:00:03\n02:00:00:00:00:04"[..],&[0xff],&[b'0';81]] { assert!(parse_shape(bad).is_err()); }
    }
    #[test] fn file_kind_reparse_and_links() {
        assert!(valid_attributes(0,false,true,1,17));
        assert!(!valid_attributes(fs::FILE_ATTRIBUTE_REPARSE_POINT,false,true,1,17));
        assert!(!valid_attributes(fs::FILE_ATTRIBUTE_DIRECTORY,false,true,1,17));
        assert!(!valid_attributes(0,false,true,2,17));
        assert!(!valid_attributes(0,false,true,1,81));
        assert!(!valid_attributes(fs::FILE_ATTRIBUTE_DIRECTORY|fs::FILE_ATTRIBUTE_REPARSE_POINT,true,false,1,0));
    }
    #[test] fn acl_fails_closed() {
        assert!(valid_acl(true,true,true,true,true));
        for rejected in [(false,true,true,true,true),(true,false,true,true,true),(true,true,false,true,true),(true,true,true,false,true),(true,true,true,true,false)] { assert!(!valid_acl(rejected.0,rejected.1,rejected.2,rejected.3,rejected.4)); }
    }
    #[test] fn local_paths_and_cancellation() {
        assert!(executable_paths(Path::new(r"D:\RGB\app.exe")).is_ok());
        assert!(executable_paths(Path::new(r"\\server\share\app.exe")).is_err());
        assert!(executable_paths(Path::new(r"D:\RGB\app.exe:stream")).is_err());
        assert!(matches!(BindingGuard::open(&||true),Err(NativeError::Cancelled)));
    }
}
