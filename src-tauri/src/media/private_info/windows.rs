//! Create the Windows metadata directory and file with explicit protected
//! DACLs. Do not rely on inherited ACLs in a redirected profile. All native
//! output pointers are kept alive or freed according to their Win32 contracts.
use super::{directory_name, unavailable, PrivateDirectory};
use std::ffi::{c_void, OsStr};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
    io::{AsRawHandle, FromRawHandle},
};
use std::path::{Component, Path, Prefix};
use std::ptr::null_mut;

type Handle = *mut c_void;
type Sid = *mut c_void;

const INVALID_HANDLE: Handle = -1isize as Handle;
const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_WRITE: u32 = 2;
const FILE_LIST_DIRECTORY: u32 = 1;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
const READ_CONTROL: u32 = 0x0002_0000;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    security_descriptor: *mut c_void,
    inherit_handle: i32,
}

#[repr(C)]
struct AclHeader {
    revision: u8,
    _reserved: u8,
    size: u16,
    ace_count: u16,
    _reserved2: u16,
}

#[repr(C)]
struct AceHeader {
    kind: u8,
    flags: u8,
    size: u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn CreateDirectoryW(path: *const u16, attributes: *const SecurityAttributes) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        attributes: *const SecurityAttributes,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        information_class: i32,
        buffer: *mut c_void,
        buffer_size: u32,
        required: *mut u32,
    ) -> i32;
    fn IsValidSid(sid: Sid) -> i32;
    fn EqualSid(first: Sid, second: Sid) -> i32;
    fn ConvertSidToStringSidW(sid: Sid, string: *mut *mut u16) -> i32;
    fn ConvertStringSidToSidW(string: *const u16, sid: *mut Sid) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        string: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
    fn GetSecurityInfo(
        handle: Handle,
        object_type: i32,
        information: u32,
        owner: *mut Sid,
        group: *mut Sid,
        dacl: *mut *mut AclHeader,
        sacl: *mut *mut AclHeader,
        descriptor: *mut *mut c_void,
    ) -> u32;
    fn GetSecurityDescriptorControl(
        descriptor: *mut c_void,
        control: *mut u16,
        revision: *mut u32,
    ) -> i32;
    fn GetAce(acl: *mut AclHeader, index: u32, ace: *mut *mut c_void) -> i32;
}

struct OwnedHandle(Handle);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

struct LocalAllocation(*mut c_void);
impl Drop for LocalAllocation {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { LocalFree(self.0) };
        }
    }
}

fn wide(text: &OsStr) -> io::Result<Vec<u16>> {
    let mut result: Vec<u16> = text.encode_wide().collect();
    if result.contains(&0) {
        return Err(unavailable());
    }
    result.push(0);
    Ok(result)
}

struct Principals {
    user_text: String,
    user_sid: LocalAllocation,
    system_sid: LocalAllocation,
}

fn sid_from_text(text: &str) -> io::Result<LocalAllocation> {
    let text = wide(OsStr::new(text))?;
    let mut sid = null_mut();
    if unsafe { ConvertStringSidToSidW(text.as_ptr(), &mut sid) } == 0 || sid.is_null() {
        return Err(unavailable());
    }
    Ok(LocalAllocation(sid))
}

fn principals() -> io::Result<Principals> {
    let mut raw_token = null_mut();
    // TOKEN_QUERY; the process user, not a guessed username/profile name.
    if unsafe { OpenProcessToken(GetCurrentProcess(), 0x0008, &mut raw_token) } == 0
        || raw_token.is_null()
    {
        return Err(unavailable());
    }
    let token = OwnedHandle(raw_token);
    let mut required = 0;
    // TokenUser=1. The sizing call is expected to report insufficient buffer.
    unsafe { GetTokenInformation(token.0, 1, null_mut(), 0, &mut required) };
    if required < std::mem::size_of::<usize>() as u32 || required > 65536 {
        return Err(unavailable());
    }
    // TOKEN_USER contains a pointer; allocate naturally aligned storage.
    let word = std::mem::size_of::<usize>();
    let mut buffer = vec![0usize; (required as usize + word - 1) / word];
    if unsafe {
        GetTokenInformation(
            token.0,
            1,
            buffer.as_mut_ptr().cast(),
            required,
            &mut required,
        )
    } == 0
    {
        return Err(unavailable());
    }
    let sid = unsafe { *buffer.as_ptr().cast::<Sid>() };
    if sid.is_null() || unsafe { IsValidSid(sid) } == 0 {
        return Err(unavailable());
    }
    let mut text_ptr = null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut text_ptr) } == 0 || text_ptr.is_null() {
        return Err(unavailable());
    }
    let _text = LocalAllocation(text_ptr.cast());
    // SID strings are short ASCII strings. Bound the length and ensure only
    // SID syntax enters the SDDL construction below.
    let mut length = 0;
    while length < 256 && unsafe { *text_ptr.add(length) } != 0 {
        length += 1;
    }
    if length == 256 {
        return Err(unavailable());
    }
    let text = String::from_utf16(unsafe { std::slice::from_raw_parts(text_ptr, length) })
        .map_err(|_| unavailable())?;
    if !text.starts_with("S-1-")
        || !text[2..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'-')
    {
        return Err(unavailable());
    }
    Ok(Principals {
        user_sid: sid_from_text(&text)?,
        system_sid: sid_from_text("S-1-5-18")?,
        user_text: text,
    })
}

fn descriptor_from_sddl(sddl: &str) -> io::Result<LocalAllocation> {
    let sddl = wide(OsStr::new(sddl))?;
    let mut descriptor = null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
        || descriptor.is_null()
    {
        return Err(unavailable());
    }
    Ok(LocalAllocation(descriptor))
}

fn private_descriptor(principals: &Principals) -> io::Result<LocalAllocation> {
    // O=current SID. D:P=protected DACL with NO inherited grants, even in
    // an elevated process. FA grants full access only to user and LocalSystem.
    // We explicitly secure the file as well; do not depend on inheritance.
    descriptor_from_sddl(&format!(
        "O:{}D:P(A;;FA;;;{})(A;;FA;;;SY)",
        principals.user_text, principals.user_text,
    ))
}

fn attributes(descriptor: &LocalAllocation) -> SecurityAttributes {
    SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as u32,
        security_descriptor: descriptor.0,
        inherit_handle: 0,
    }
}

fn has_private_dacl(file: &File, principals: &Principals) -> io::Result<()> {
    let mut owner = null_mut();
    let mut dacl = null_mut();
    let mut descriptor = null_mut();
    // SE_FILE_OBJECT=1; OWNER_SECURITY_INFORMATION|DACL_SECURITY_INFORMATION.
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            1,
            0x5,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        )
    };
    let _descriptor = LocalAllocation(descriptor);
    if status != 0
        || descriptor.is_null()
        || owner.is_null()
        || dacl.is_null()
        || unsafe { EqualSid(owner, principals.user_sid.0) } == 0
    {
        return Err(unavailable());
    }
    let mut control = 0u16;
    let mut revision = 0;
    if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0
        || control & 0x1000 == 0
    // SE_DACL_PROTECTED
    {
        return Err(unavailable());
    }
    let count = unsafe { (*dacl).ace_count };
    if count == 0 || count > 2 {
        return Err(unavailable());
    }
    let mut user_allowed = false;
    for index in 0..u32::from(count) {
        let mut raw_ace = null_mut();
        if unsafe { GetAce(dacl, index, &mut raw_ace) } == 0 || raw_ace.is_null() {
            return Err(unavailable());
        }
        let ace = unsafe { &*raw_ace.cast::<AceHeader>() };
        // ACCESS_ALLOWED_ACE_TYPE=0, no inherited or inheritance-only ACE.
        // ACCESS_ALLOWED_ACE is header + DWORD mask + SID.
        if ace.kind != 0 || ace.flags != 0 || ace.size < 16 {
            return Err(unavailable());
        }
        let sid = unsafe { raw_ace.cast::<u8>().add(8) };
        let subauthorities = unsafe { usize::from(*sid.add(1)) };
        if 16 + 4 * subauthorities > usize::from(ace.size) || unsafe { IsValidSid(sid.cast()) } == 0
        {
            return Err(unavailable());
        }
        let is_user = unsafe { EqualSid(sid.cast(), principals.user_sid.0) } != 0;
        let is_system = unsafe { EqualSid(sid.cast(), principals.system_sid.0) } != 0;
        if !is_user && !is_system {
            return Err(unavailable());
        }
        user_allowed |= is_user;
    }
    if !user_allowed {
        return Err(unavailable());
    }
    Ok(())
}

fn open_directory(path: &Path, read_security: bool) -> io::Result<File> {
    let handle = OpenOptions::new()
        .read(true)
        .access_mode(
            FILE_LIST_DIRECTORY
                | FILE_READ_ATTRIBUTES
                | if read_security { READ_CONTROL } else { 0 },
        )
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE) // deliberately NO DELETE sharing
        .open(path)?;
    let metadata = handle.metadata()?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(unavailable());
    }
    Ok(handle)
}

pub(super) fn lock_ancestors(parent: &Path) -> io::Result<Vec<File>> {
    super::absolute_parent(parent)?;
    let mut components = parent.components();
    let drive = match components.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
            _ => return Err(unavailable()),
        },
        _ => return Err(unavailable()),
    };
    if components.next() != Some(Component::RootDir) {
        return Err(unavailable());
    }
    let mut ancestors: Vec<&Path> = parent.ancestors().collect();
    ancestors.reverse();
    // GetDriveTypeW expects an ordinary drive root even for a verbatim path.
    let root = format!("{}:\\", char::from(drive));
    let root_wide = wide(OsStr::new(&root))?;
    // DRIVE_FIXED=3. Reject network, removable, and ambiguous profile filesystems.
    if unsafe { GetDriveTypeW(root_wide.as_ptr()) } != 3 {
        return Err(unavailable());
    }
    let mut handles = Vec::with_capacity(ancestors.len());
    for ancestor in ancestors {
        // Open each path segment without following its last reparse point.
        // Holding the preceding handles prevents pathname replacement while
        // this artifact or startup sweep is active.
        handles.push(open_directory(ancestor, false)?);
    }
    Ok(handles)
}

pub(super) fn lock_private_directory(path: &Path) -> io::Result<File> {
    let handle = open_directory(path, true)?;
    has_private_dacl(&handle, &principals()?)?;
    Ok(handle)
}

pub(super) fn create_private_directory(parent: &Path) -> io::Result<PrivateDirectory> {
    let mut locks = lock_ancestors(parent)?;
    let path = parent.join(directory_name()?);
    let principals = principals()?;
    let descriptor = private_descriptor(&principals)?;
    let attrs = attributes(&descriptor);
    let path_wide = wide(path.as_os_str())?;
    // Atomic ACL assignment; no after-the-fact chmod on a public directory.
    if unsafe { CreateDirectoryW(path_wide.as_ptr(), &attrs) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let handle = open_directory(&path, true)?;
    // If anything was replaced or security is unsupported, do not write a file
    // or remove an unverified path. The empty directory contains no metadata.
    has_private_dacl(&handle, &principals)?;
    locks.push(handle);
    Ok(PrivateDirectory {
        path,
        locks,
        owns_marker: false,
    })
}

pub(super) fn create_private_file(path: &Path) -> io::Result<File> {
    let descriptor = private_descriptor(&principals()?)?;
    let attrs = attributes(&descriptor);
    let path_wide = wide(path.as_os_str())?;
    let handle = unsafe {
        CreateFileW(
            path_wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            &attrs,
            1, // CREATE_NEW: never overwrite a preexisting path.
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE || handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // Transfer ownership of exactly the newly created handle to std.
    Ok(unsafe { File::from_raw_handle(handle) })
}

pub(super) fn verify_private_file(file: &File) -> io::Result<()> {
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(unavailable());
    }
    has_private_dacl(file, &principals()?)
}

pub(super) fn open_existing_private_file(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .access_mode(GENERIC_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(path)?;
    verify_private_file(&file)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_externally_readable_directory() {
        let parent = tempfile::tempdir().unwrap();
        let locks = lock_ancestors(parent.path()).unwrap();
        let path = parent.path().join(directory_name().unwrap());
        let owner = principals().unwrap();
        let descriptor =
            descriptor_from_sddl(&format!("O:{}D:P(A;;FA;;;WD)", owner.user_text)).unwrap();
        let attrs = attributes(&descriptor);
        let path_wide = wide(path.as_os_str()).unwrap();
        assert_ne!(unsafe { CreateDirectoryW(path_wide.as_ptr(), &attrs) }, 0);
        assert!(lock_private_directory(&path).is_err());
        drop(locks);
        std::fs::remove_dir(path).unwrap();
    }
    #[test]
    fn rejects_directory_junction_even_inside_local_profile() {
        let parent = tempfile::tempdir().unwrap();
        let target = parent.path().join("target");
        let link = parent.path().join("junction");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("resume.part"), b"keep").unwrap();
        // Test-created local directories only. Junction creation doesn't
        // depend on the symlink privilege; never create links in user data.
        let status = std::process::Command::new("cmd.exe")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target)
            .status()
            .unwrap();
        assert!(status.success(), "could not create synthetic junction");
        let rejected = lock_ancestors(&link).is_err();
        std::fs::remove_dir(&link).unwrap();
        assert!(rejected);
        assert_eq!(std::fs::read(target.join("resume.part")).unwrap(), b"keep");
    }

    #[test]
    fn rejects_broad_file_dacl_before_metadata_write() {
        let parent = tempfile::tempdir().unwrap();
        let directory = create_private_directory(parent.path()).unwrap();
        let path = directory.path.join("insecure.info.json");
        let path_wide = wide(path.as_os_str()).unwrap();
        let owner = principals().unwrap();
        let descriptor =
            descriptor_from_sddl(&format!("O:{}D:P(A;;FA;;;WD)", owner.user_text)).unwrap();
        let attrs = attributes(&descriptor);
        let raw = unsafe {
            CreateFileW(
                path_wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                &attrs,
                1,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        assert!(!raw.is_null() && raw != INVALID_HANDLE);
        let file = unsafe { File::from_raw_handle(raw) };
        assert!(verify_private_file(&file).is_err());
        assert_eq!(file.metadata().unwrap().len(), 0);
        drop(file);
        std::fs::remove_file(path).unwrap();
    }
}
