//! Short-lived yt-dlp metadata only. Neither a selected downloads directory
//! nor its .cdm-work tree is a safe place for signed stream URLs or headers.
use ring::rand::{SecureRandom, SystemRandom};
#[cfg(unix)]
use std::fs::OpenOptions;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

#[cfg(windows)]
mod windows;

const DIRECTORY_PREFIX: &str = ".cdm-private-info-";
const INFO_NAME: &str = "media.info.json";
const OWNER_MARKER: &str = ".cdm-owner-v1";
const STALE_AGE: Duration = Duration::from_secs(48 * 60 * 60);

fn unavailable() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "private media metadata location unavailable",
    )
}

fn absolute_parent(path: &Path) -> io::Result<()> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return Err(unavailable());
    }
    Ok(())
}

fn directory_name() -> io::Result<String> {
    let mut bytes = [0; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| unavailable())?;
    Ok(format!(
        "{DIRECTORY_PREFIX}{:032x}",
        u128::from_be_bytes(bytes)
    ))
}

fn is_owned_name(name: &str) -> bool {
    name.strip_prefix(DIRECTORY_PREFIX).is_some_and(|suffix| {
        suffix.len() == 32
            && suffix
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

// Each directory is newly allocated. On Windows keep non-delete-sharing
// handles to the entire pathname while the external child may consume it.
struct PrivateDirectory {
    path: PathBuf,
    owns_marker: bool,
    #[cfg(windows)]
    locks: Vec<File>,
}

impl Drop for PrivateDirectory {
    fn drop(&mut self) {
        if self.owns_marker {
            let _ = fs::remove_file(self.path.join(OWNER_MARKER));
        }
        #[cfg(windows)]
        self.locks.clear();
        // Never recurse into an unfamiliar directory or delete other files.
        let _ = fs::remove_dir(&self.path);
    }
}

pub(super) struct PrivateInfoArtifact {
    path: PathBuf,
    _directory: PrivateDirectory,
}

impl PrivateInfoArtifact {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PrivateInfoArtifact {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

// File closes before the artifact drops on errors. The command receives a
// pathname only after a completed write and close.
pub(super) struct PrivateInfoWriter {
    file: File,
    artifact: PrivateInfoArtifact,
}

impl PrivateInfoWriter {
    pub(super) fn create(app_data: &Path) -> io::Result<Self> {
        absolute_parent(app_data)?;
        let mut directory = create_directory(app_data)?;
        // A versioned exclusive ownership marker is required BEFORE any
        // metadata file; recovery never infers ownership from a prefix alone.
        create_owner_marker(&mut directory)?;
        let path = directory.path.join(INFO_NAME);
        let file = create_file(&path)?;
        // Only own paths successfully and exclusively created by this process.
        let writer = Self {
            file,
            artifact: PrivateInfoArtifact {
                path,
                _directory: directory,
            },
        };
        verify_file(&writer.file)?;
        Ok(writer)
    }

    pub(super) fn finish(mut self, bytes: &[u8]) -> io::Result<PrivateInfoArtifact> {
        self.file.write_all(bytes)?;
        self.file.flush()?;
        let Self { file, artifact } = self;
        drop(file);
        Ok(artifact)
    }
}

#[cfg(unix)]
fn validate_parent(parent: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    absolute_parent(parent)?;
    let uid = effective_uid();
    // A world-writable sticky root (e.g. /tmp) cannot rename our own directory;
    // every other ancestor must be owner/root-owned and not publicly writable.
    for ancestor in parent.ancestors() {
        let metadata = fs::symlink_metadata(ancestor)?;
        let mode = metadata.mode();
        if !metadata.is_dir()
            || (metadata.uid() != uid && metadata.uid() != 0)
            || (mode & 0o022 != 0 && !(metadata.uid() == 0 && mode & 0o1000 != 0))
        {
            return Err(unavailable());
        }
    }
    let metadata = fs::symlink_metadata(parent)?;
    if metadata.uid() != uid || metadata.mode() & 0o022 != 0 {
        return Err(unavailable());
    }
    Ok(())
}

#[cfg(unix)]
fn effective_uid() -> u32 {
    // uid_t is 32 bit on the supported Unix (Linux) target.
    extern "C" {
        fn geteuid() -> u32;
    }
    // No pointer arguments or mutable process state.
    unsafe { geteuid() }
}

#[cfg(unix)]
fn verify_directory(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.uid() != effective_uid() || metadata.mode() & 0o777 != 0o700 {
        return Err(unavailable());
    }
    Ok(())
}

#[cfg(unix)]
fn create_directory(parent: &Path) -> io::Result<PrivateDirectory> {
    use std::os::unix::fs::DirBuilderExt;
    validate_parent(parent)?;
    let path = parent.join(directory_name()?);
    fs::DirBuilder::new().mode(0o700).create(&path)?;
    // Never chmod an existing object.
    let directory = PrivateDirectory {
        path,
        owns_marker: false,
    };
    verify_directory(&directory.path)?;
    Ok(directory)
}

#[cfg(unix)]
fn create_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(unix)]
fn verify_file(file: &File) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.uid() != effective_uid()
        || metadata.mode() & 0o777 != 0o600
        || metadata.nlink() != 1
    {
        return Err(unavailable());
    }
    Ok(())
}

#[cfg(windows)]
fn create_directory(parent: &Path) -> io::Result<PrivateDirectory> {
    windows::create_private_directory(parent)
}
#[cfg(windows)]
fn create_file(path: &Path) -> io::Result<File> {
    windows::create_private_file(path)
}
#[cfg(windows)]
fn verify_file(file: &File) -> io::Result<()> {
    windows::verify_private_file(file)
}

#[cfg(not(any(unix, windows)))]
fn create_directory(_: &Path) -> io::Result<PrivateDirectory> {
    Err(unavailable())
}
#[cfg(not(any(unix, windows)))]
fn create_file(_: &Path) -> io::Result<File> {
    Err(unavailable())
}
#[cfg(not(any(unix, windows)))]
fn verify_file(_: &File) -> io::Result<()> {
    Err(unavailable())
}

fn marker_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| is_owned_name(name))
        .ok_or_else(unavailable)?;
    Ok(format!("CDM private media artifact v1\n{name}\n").into_bytes())
}

fn create_owner_marker(directory: &mut PrivateDirectory) -> io::Result<()> {
    let mut marker = create_file(&directory.path.join(OWNER_MARKER))?;
    directory.owns_marker = true;
    verify_file(&marker)?;
    marker.write_all(&marker_bytes(&directory.path)?)?;
    marker.flush()?;
    Ok(())
}

#[cfg(unix)]
fn open_existing_private_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::MetadataExt;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(unavailable());
    }
    let file = File::open(path)?;
    let opened = file.metadata()?;
    // Confirm the opened object is the owner-only, non-link file inspected
    // under this previously validated private directory.
    if metadata.dev() != opened.dev() || metadata.ino() != opened.ino() {
        return Err(unavailable());
    }
    verify_file(&file)?;
    Ok(file)
}

#[cfg(windows)]
fn open_existing_private_file(path: &Path) -> io::Result<File> {
    windows::open_existing_private_file(path)
}

#[cfg(not(any(unix, windows)))]
fn open_existing_private_file(_: &Path) -> io::Result<File> {
    Err(unavailable())
}

fn remove_owned_children(path: &Path) -> io::Result<()> {
    let mut has_marker = false;
    let mut has_info = false;
    for entry in fs::read_dir(path)? {
        match entry?.file_name().to_str() {
            Some(OWNER_MARKER) if !has_marker => has_marker = true,
            Some(INFO_NAME) if !has_info => has_info = true,
            _ => return Err(unavailable()),
        }
    }
    if !has_marker {
        return Err(unavailable());
    }
    let marker_path = path.join(OWNER_MARKER);
    let info_path = path.join(INFO_NAME);
    let expected = marker_bytes(path)?;
    let marker = open_existing_private_file(&marker_path)?;
    let mut contents = Vec::new();
    marker
        .take(expected.len() as u64 + 1)
        .read_to_end(&mut contents)?;
    if contents != expected {
        return Err(unavailable());
    }
    // Do not touch ANY files until all names, ownership, marker contents
    // and the optional metadata file's ACL/mode have been validated.
    if has_info {
        let info = open_existing_private_file(&info_path)?;
        drop(info);
        fs::remove_file(&info_path)?;
    }
    fs::remove_file(&marker_path)?;
    Ok(())
}

// Called only with the app instance lock held, before workers launch.
// Deliberately ignores foreign names, unfamiliar files, symlinks/reparse
// points, nonprivate directories, and recent/crash-active artifacts.
pub(crate) fn sweep_private_info_artifacts(app_data: &Path) {
    sweep_at(app_data, SystemTime::now());
}

fn sweep_at(app_data: &Path, now: SystemTime) {
    if absolute_parent(app_data).is_err() {
        return;
    }
    #[cfg(unix)]
    if validate_parent(app_data).is_err() {
        return;
    }
    #[cfg(windows)]
    let Ok(_parent_locks) = windows::lock_ancestors(app_data) else {
        return;
    };
    #[cfg(not(any(unix, windows)))]
    return;
    let Ok(entries) = fs::read_dir(app_data) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_str().is_some_and(is_owned_name) {
            continue;
        }
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !metadata.is_dir()
            || !metadata
                .modified()
                .ok()
                .and_then(|modified| now.duration_since(modified).ok())
                .is_some_and(|age| age >= STALE_AGE)
        {
            continue;
        }
        #[cfg(unix)]
        if verify_directory(&path).is_err() {
            continue;
        }
        #[cfg(windows)]
        let Ok(dir_lock) = windows::lock_private_directory(&path) else {
            continue;
        };
        if remove_owned_children(&path).is_err() {
            continue;
        }
        #[cfg(windows)]
        drop(dir_lock);
        let _ = fs::remove_dir(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_artifact_exclusive_and_cleans_up_without_touching_destination() {
        let fixture = tempfile::tempdir().unwrap();
        let app_data = fixture.path().join("app-data");
        let destination = fixture.path().join("downloads");
        fs::create_dir(&app_data).unwrap();
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("resume.part"), b"partial").unwrap();
        let dummy = br#"{"http_headers":{"Authorization":"dummy-token"},"url":"https://example.test/signed?token=dummy"}"#;
        let first = PrivateInfoWriter::create(&app_data)
            .unwrap()
            .finish(dummy)
            .unwrap();
        let second = PrivateInfoWriter::create(&app_data)
            .unwrap()
            .finish(dummy)
            .unwrap();
        assert_ne!(first.path(), second.path());
        assert!(first.path().starts_with(&app_data));
        assert_eq!(fs::read(first.path()).unwrap(), dummy);
        verify_file(&File::open(first.path()).unwrap()).unwrap();
        let first_path = first.path().to_owned();
        let first_dir = first_path.parent().unwrap().to_owned();
        drop(first);
        assert!(!first_path.exists());
        assert!(!first_dir.exists());
        assert!(second.path().exists());
        drop(second);
        assert_eq!(
            fs::read(destination.join("resume.part")).unwrap(),
            b"partial"
        );
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
        let writer = PrivateInfoWriter::create(&app_data).unwrap();
        let path = writer.artifact.path().to_owned();
        drop(writer); // cancellation / extraction failure before write
        assert!(!path.exists());
        assert_eq!(fs::read_dir(&app_data).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_link_and_publicly_writable_profile() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let fixture = tempfile::tempdir().unwrap();
        let public = fixture.path().join("public");
        fs::create_dir(&public).unwrap();
        fs::set_permissions(&public, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(PrivateInfoWriter::create(&public).is_err());
        assert_eq!(fs::read_dir(&public).unwrap().count(), 0);
        let linked = fixture.path().join("linked");
        symlink(fixture.path(), &linked).unwrap();
        assert!(PrivateInfoWriter::create(&linked).is_err());
    }

    #[test]
    fn startup_sweep_only_aged_private_info_and_preserves_unknown_files() {
        let fixture = tempfile::tempdir().unwrap();
        let app_data = fixture.path();
        let old = PrivateInfoWriter::create(app_data)
            .unwrap()
            .finish(b"dummy-token")
            .unwrap();
        let old_path = old.path().to_owned();
        // Simulate a crash rather than a normal Drop. Release any held
        // handles first so the next independent startup may inspect it.
        #[cfg(windows)]
        let mut old = old;
        #[cfg(windows)]
        old._directory.locks.clear();
        std::mem::forget(old);
        let foreign = app_data.join("resume.part");
        fs::write(&foreign, b"keep").unwrap();
        let malformed = app_data.join(".cdm-private-info-foo");
        fs::create_dir(&malformed).unwrap();
        let mut suspicious = create_directory(app_data).unwrap();
        create_owner_marker(&mut suspicious).unwrap();
        let unrelated = suspicious.path.join("unrelated.txt");
        let mut file = create_file(&unrelated).unwrap();
        file.write_all(b"keep").unwrap();
        drop(file);
        #[cfg(windows)]
        let mut suspicious = suspicious;
        #[cfg(windows)]
        suspicious.locks.clear();
        let suspicious_path = suspicious.path.clone();
        std::mem::forget(suspicious);

        // An exact random-looking prefix and owner-only mode are NOT proof
        // that a user-created directory belongs to CDM. Missing or malformed
        // markers must preserve its otherwise identical file.
        let mut impostor_paths = Vec::new();
        for malformed in [false, true] {
            let impostor = create_directory(app_data).unwrap();
            let info_path = impostor.path.join(INFO_NAME);
            let mut info = create_file(&info_path).unwrap();
            info.write_all(b"foreign-data").unwrap();
            drop(info);
            if malformed {
                let mut marker = create_file(&impostor.path.join(OWNER_MARKER)).unwrap();
                marker.write_all(b"foreign-marker").unwrap();
                drop(marker);
            }
            impostor_paths.push(info_path);
            #[cfg(windows)]
            let mut impostor = impostor;
            #[cfg(windows)]
            impostor.locks.clear();
            std::mem::forget(impostor);
        }
        sweep_at(app_data, SystemTime::now());
        assert!(old_path.exists());
        sweep_at(
            app_data,
            SystemTime::now() + STALE_AGE + Duration::from_secs(60),
        );
        assert!(!old_path.exists());
        assert_eq!(fs::read(foreign).unwrap(), b"keep");
        assert!(malformed.exists());
        assert!(suspicious_path.join("unrelated.txt").exists());
        for path in impostor_paths {
            assert_eq!(fs::read(path).unwrap(), b"foreign-data");
        }
    }
}
