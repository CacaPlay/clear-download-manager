// Shared by the Linux desktop process and the Chromium native host.
use std::{
    env,
    ffi::OsString,
    fs::{self, DirBuilder},
    io,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};

pub const TEST_PROFILE: &str = "lat.cacaplay.cacatools.downloadmanager.test";

pub fn path(xdg_data: Option<OsString>, home: Option<OsString>, profile: &str) -> Option<PathBuf> {
    let root = xdg_data
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|path| path.join(".local/share"))
        })?;
    Some(root.join(profile).join("ExtensionBridge"))
}

pub fn from_env(profile: &str) -> io::Result<PathBuf> {
    path(env::var_os("XDG_DATA_HOME"), env::var_os("HOME"), profile).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "Missing absolute XDG_DATA_HOME and HOME",
        )
    })
}

pub fn ensure_private(path: &Path) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "Missing CDM profile directory")
    })?;
    fs::create_dir_all(parent)?;
    match DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "CDM bridge must be a private directory",
        ));
    }
    Ok(())
}
