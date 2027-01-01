use std::{io, path::Path};

/// Move a staged file without ever replacing an existing destination. Both
/// media and HTTP staging files are on the destination filesystem. Never
/// fall back to a replacing rename or copy if that filesystem refuses it.
#[cfg(target_os = "linux")]
pub(crate) fn move_file_no_replace(source: &Path, destination: &Path) -> io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    renameat_with(CWD, source, CWD, destination, RenameFlags::NOREPLACE).map_err(Into::into)
}

#[cfg(windows)]
pub(crate) fn move_file_no_replace(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, new_name: *const u16, flags: u32) -> i32;
    }
    // Canonical paths retain Windows' extended-length prefix. Do not
    // canonicalize the destination itself: it must not already exist.
    let source = source.canonicalize()?;
    let destination = destination
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing parent"))?
        .canonicalize()?
        .join(
            destination
                .file_name()
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing filename"))?,
        );
    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    // Both buffers are terminated and live for this call. In particular,
    // MOVEFILE_REPLACE_EXISTING and MOVEFILE_COPY_ALLOWED are NOT set.
    if unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn move_file_no_replace(_source: &Path, _destination: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "no atomic no-replace move is implemented for this platform",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn existing_destination_and_staged_bytes_are_preserved() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("stage");
        let destination = temp.path().join("output");
        fs::write(&source, b"new bytes").unwrap();
        fs::write(&destination, b"existing bytes").unwrap();
        assert!(move_file_no_replace(&source, &destination).is_err());
        assert_eq!(fs::read(source).unwrap(), b"new bytes");
        assert_eq!(fs::read(destination).unwrap(), b"existing bytes");
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn cross_device_move_fails_without_copying_or_removing_source() {
    use std::os::unix::fs::MetadataExt;
    let from = tempfile::tempdir().unwrap();
    // Linux CI generally has a separate tmpfs here. Where unavailable, the
    // same-volume no-replace tests still execute.
    let Ok(to) = tempfile::tempdir_in("/dev/shm") else {
        eprintln!("cross-device fixture unavailable");
        return;
    };
    if from.path().metadata().unwrap().dev() == to.path().metadata().unwrap().dev() {
        eprintln!("cross-device fixture requires two filesystems");
        return;
    }
    let source = from.path().join("source");
    let destination = to.path().join("destination");
    std::fs::write(&source, b"validated source").unwrap();
    assert!(move_file_no_replace(&source, &destination).is_err());
    assert_eq!(std::fs::read(source).unwrap(), b"validated source");
    assert!(!destination.exists());
}
