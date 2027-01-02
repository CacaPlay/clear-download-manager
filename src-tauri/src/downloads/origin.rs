//! Windows origin metadata, not an antivirus scan or verdict.
use std::path::Path;

/// Called on staged Internet downloads before the same-volume, no-clobber
/// publish operation. Never call this on an existing final pathname.
pub(crate) fn mark_staged_download(path: &Path) -> bool {
    #[cfg(windows)]
    {
        match windows::mark(path) {
            Ok(true) => true,
            Ok(false) | Err(_) => {
                // Do not log the path, origin URL, credentials or existing ADS.
                eprintln!("CDM: Windows Internet origin marker unavailable");
                false
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        true // Not applicable; no Windows origin status on this platform.
    }
}

/// On recovery, inspect only. The journal proves the bytes, not ownership of
/// the pathname; never create or repair an ADS on a recovered destination.
pub(crate) fn check_recovered_download(path: &Path) -> bool {
    #[cfg(windows)]
    {
        windows::check(path).unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        true
    }
}

pub(crate) fn completion_detail(detail: &str, origin_available: bool) -> String {
    if origin_available {
        detail.to_owned()
    } else {
        format!("{detail} · marca de origen de Windows no disponible")
    }
}

#[cfg(windows)]
mod windows {
    use std::{
        fs::{File, OpenOptions},
        io::{self, Read, Write},
        mem::MaybeUninit,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
        path::{Component, Path, PathBuf, Prefix},
    };

    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_WRITE: u32 = 2;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const DRIVE_FIXED: u32 = 3;
    const FILE_NAMED_STREAMS: u32 = 0x0004_0000;
    const MARKER: &[u8] = b"[ZoneTransfer]\r\nZoneId=3\r\n";
    const MAX_MARKER: u64 = 4096;

    #[repr(C)]
    struct FileInfo {
        attributes: u32,
        creation: [u32; 2],
        access: [u32; 2],
        write: [u32; 2],
        serial: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut std::ffi::c_void, info: *mut FileInfo) -> i32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeInformationW(
            root: *const u16,
            volume_name: *mut u16,
            volume_name_size: u32,
            serial: *mut u32,
            max_component: *mut u32,
            flags: *mut u32,
            filesystem_name: *mut u16,
            filesystem_name_size: u32,
        ) -> i32;
    }

    fn invalid() -> io::Error {
        io::Error::new(io::ErrorKind::InvalidInput, "unsafe origin-marker pathname")
    }

    fn local_ntfs_with_streams(drive_type: u32, filesystem: &str, flags: u32) -> bool {
        drive_type == DRIVE_FIXED
            && filesystem.eq_ignore_ascii_case("NTFS")
            && flags & FILE_NAMED_STREAMS != 0
    }

    fn drive_root(path: &Path) -> io::Result<[u16; 4]> {
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return Err(invalid());
        };
        let letter = match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => letter,
            _ => return Err(invalid()),
        };
        Ok([u16::from(letter), b':' as u16, b'\\' as u16, 0])
    }

    // Advertise a Windows Internet marker only on local fixed NTFS volumes.
    // FAT, removable/unknown devices and mapped/UNC shares are left untouched;
    // the valid download still completes with a marker-unavailable detail.
    fn require_local_ntfs(path: &Path) -> io::Result<()> {
        let root = drive_root(path)?;
        // SAFETY: root is a live, terminated drive root.
        let drive_type = unsafe { GetDriveTypeW(root.as_ptr()) };
        if drive_type != DRIVE_FIXED {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "non-fixed marker volume",
            ));
        }
        let mut filesystem = [0_u16; 32];
        let mut flags = 0_u32;
        // SAFETY: all supplied buffers are live and correctly sized; output
        // fields not required for marker classification are null.
        if unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut flags,
                filesystem.as_mut_ptr(),
                filesystem.len() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let length = filesystem
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(filesystem.len());
        if !local_ntfs_with_streams(
            drive_type,
            &String::from_utf16_lossy(&filesystem[..length]),
            flags,
        ) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "marker volume lacks verified NTFS streams",
            ));
        }
        Ok(())
    }

    fn inspect(file: &File, directory: bool) -> io::Result<()> {
        let mut info = MaybeUninit::<FileInfo>::uninit();
        // SAFETY: the file owns a live handle and the buffer has the layout
        // and size of BY_HANDLE_FILE_INFORMATION.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let info = unsafe { info.assume_init() };
        if info.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || (info.attributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
            || (!directory && info.links != 1)
        {
            return Err(invalid());
        }
        Ok(())
    }

    fn lock_path(path: &Path, directory: bool) -> io::Result<File> {
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            // Hold against rename/delete while the ADS is opened by pathname.
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        inspect(&file, directory)?;
        Ok(file)
    }

    /// Keep all ancestors and the main data file held against deletion or
    /// rename. Reject junctions/symlinks, alternate-stream input paths,
    /// hardlinks, and non-local volume aliases before opening any ADS.
    fn locked_stream(path: &Path) -> io::Result<(Vec<File>, PathBuf)> {
        let mut components = path.components();
        let Some(Component::Prefix(prefix)) = components.next() else {
            return Err(invalid());
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            || !matches!(components.next(), Some(Component::RootDir))
            || components.any(|c| match c {
                Component::Normal(name) => name.to_string_lossy().contains(':'),
                _ => true,
            })
            || path.file_name().is_none()
        {
            return Err(invalid());
        }
        require_local_ntfs(path)?;
        let mut parents: Vec<_> = path.parent().ok_or_else(invalid)?.ancestors().collect();
        parents.reverse();
        let mut locks = Vec::new();
        for parent in parents {
            if parent.has_root() {
                locks.push(lock_path(parent, true)?);
            }
        }
        locks.push(lock_path(path, false)?);
        // Convert only after locking/validating the original path, so that
        // long-path support does not conceal a junction in the supplied path.
        let canonical = path.canonicalize()?;
        require_local_ntfs(&canonical)?;
        let mut stream = canonical.into_os_string();
        stream.push(":Zone.Identifier");
        Ok((locks, stream.into()))
    }

    fn existing_is_internet(stream: &Path) -> io::Result<bool> {
        let file = File::open(stream)?;
        let mut data = Vec::new();
        file.take(MAX_MARKER + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_MARKER {
            return Ok(false);
        }
        let Ok(text) = std::str::from_utf8(&data) else {
            return Ok(false);
        };
        let mut in_zone = false;
        let mut zone = None;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_zone = line.eq_ignore_ascii_case("[ZoneTransfer]");
            } else if in_zone {
                if let Some((key, value)) = line.split_once('=') {
                    if key.trim().eq_ignore_ascii_case("ZoneId") {
                        if zone.is_some() {
                            return Ok(false);
                        }
                        zone = value.trim().parse::<u32>().ok();
                        if zone.is_none() {
                            return Ok(false);
                        }
                    }
                }
            }
        }
        Ok(matches!(zone, Some(3 | 4)))
    }

    pub(super) fn check(path: &Path) -> io::Result<bool> {
        let (_locks, stream) = locked_stream(path)?;
        existing_is_internet(&stream)
    }

    pub(super) fn mark(path: &Path) -> io::Result<bool> {
        let (_locks, stream) = locked_stream(path)?;
        // Exclusive creation, never truncate existing origin data. The
        // source URL is deliberately not accepted by this helper.
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&stream)
        {
            Ok(mut file) => {
                file.write_all(MARKER)?;
                file.sync_all()?;
                drop(file);
                existing_is_internet(&stream)
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                existing_is_internet(&stream)
            }
            Err(error) => Err(error),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::fs;

        fn stream(path: &Path) -> PathBuf {
            let mut name = path.as_os_str().to_os_string();
            name.push(":Zone.Identifier");
            name.into()
        }

        #[test]
        fn only_fixed_ntfs_with_named_streams_is_supported() {
            assert!(local_ntfs_with_streams(
                DRIVE_FIXED,
                "NTFS",
                FILE_NAMED_STREAMS
            ));
            assert!(!local_ntfs_with_streams(4, "NTFS", FILE_NAMED_STREAMS)); // mapped network drive
            assert!(!local_ntfs_with_streams(2, "NTFS", FILE_NAMED_STREAMS)); // removable
            assert!(!local_ntfs_with_streams(DRIVE_FIXED, "FAT32", 0));
            assert!(!local_ntfs_with_streams(DRIVE_FIXED, "exFAT", 0));
            assert!(!local_ntfs_with_streams(DRIVE_FIXED, "NTFS", 0));
            let root = tempfile::tempdir().unwrap();
            require_local_ntfs(root.path()).unwrap();
        }

        #[test]
        fn writes_minimal_marker_for_authored_bytes_and_keeps_it_after_move() {
            let root = tempfile::tempdir().unwrap();
            for (name, bytes) in [
                ("text.txt", &b"authored inert text"[..]),
                ("archive.zip", &b"PK\x03\x04fixture, not executable"[..]),
                ("program.exe", &b"MZfixture, not executable"[..]),
            ] {
                let staged = root.path().join(name);
                let published = root.path().join(format!("final-{name}"));
                fs::write(&staged, bytes).unwrap();
                assert!(mark(&staged).unwrap());
                assert_eq!(fs::read(stream(&staged)).unwrap(), MARKER);
                crate::downloads::move_file_no_replace(&staged, &published).unwrap();
                assert!(check(&published).unwrap());
                assert_eq!(fs::read(stream(&published)).unwrap(), MARKER);
                assert_eq!(fs::read(&published).unwrap(), bytes);
            }
        }

        #[test]
        fn no_replacement_of_existing_marker_or_unrelated_destination() {
            let root = tempfile::tempdir().unwrap();
            let staged = root.path().join("source");
            let existing = root.path().join("existing");
            fs::write(&staged, b"staging").unwrap();
            fs::write(&existing, b"unrelated").unwrap();
            let marker = b"[ZoneTransfer]\r\nZoneId=4\r\nCustom=retained\r\n";
            fs::write(stream(&staged), marker).unwrap();
            assert!(mark(&staged).unwrap());
            assert_eq!(fs::read(stream(&staged)).unwrap(), marker);
            assert!(crate::downloads::move_file_no_replace(&staged, &existing).is_err());
            assert_eq!(fs::read(&existing).unwrap(), b"unrelated");
            assert!(fs::read(stream(&existing)).is_err());
            fs::write(stream(&staged), b"[ZoneTransfer]\r\nZoneId=0\r\n").unwrap();
            assert!(!mark(&staged).unwrap());
            assert_eq!(
                fs::read(stream(&staged)).unwrap(),
                b"[ZoneTransfer]\r\nZoneId=0\r\n"
            );
        }

        #[test]
        fn rejects_hardlinks_and_junction_without_marking_target() {
            let root = tempfile::tempdir().unwrap();
            let target_dir = root.path().join("real");
            let junction = root.path().join("junction");
            fs::create_dir(&target_dir).unwrap();
            let target = target_dir.join("data");
            let alias = root.path().join("alias");
            fs::write(&target, b"untouched").unwrap();
            fs::hard_link(&target, &alias).unwrap();
            assert!(mark(&alias).is_err());
            assert!(fs::read(stream(&target)).is_err());
            fs::remove_file(alias).unwrap();
            let status = std::process::Command::new("cmd.exe")
                .args(["/D", "/C", "mklink", "/J"])
                .arg(&junction)
                .arg(&target_dir)
                .status()
                .unwrap();
            assert!(status.success(), "could not create synthetic junction");
            assert!(mark(&junction.join("data")).is_err());
            assert!(fs::read(stream(&target)).is_err());
            fs::remove_dir(junction).unwrap();
        }

        #[test]
        fn recovery_is_read_only_and_nonexistent_or_unsafe_path_is_unavailable() {
            let root = tempfile::tempdir().unwrap();
            let unmarked = root.path().join("unmarked");
            fs::write(&unmarked, b"unmarked").unwrap();
            assert!(check(&unmarked).is_err());
            assert!(fs::read(stream(&unmarked)).is_err());
            assert!(!super::super::mark_staged_download(
                &root.path().join("missing")
            ));
            assert!(super::super::completion_detail("Completada", false).contains("no disponible"));
            assert!(mark(&stream(&unmarked)).is_err());
            assert!(mark(Path::new(r"\\unavailable\share\file")).is_err());
        }
    }
}
