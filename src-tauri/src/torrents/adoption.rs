use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

fn plain_adoption_entry(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return false; // Includes junctions, and not just symbolic links.
        }
    }
    !metadata.file_type().is_symlink()
}

fn locate_adoption_file(root: &Path, relative: &Path) -> Result<Option<std::fs::Metadata>, String> {
    use std::path::Component;
    let mut path = root.to_path_buf();
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Err("torrent_adopt_unsafe_path".into());
        };
        path.push(name);
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if !plain_adoption_entry(&metadata) => {
                return Err("torrent_adopt_unsafe_path".into());
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("torrent_adopt_unreadable".into()),
        }
    }
    let metadata = std::fs::symlink_metadata(&path).map_err(|_| "torrent_adopt_unreadable")?;
    if path == root
        || !plain_adoption_entry(&metadata)
        || !metadata.is_file()
        || !path
            .canonicalize()
            .is_ok_and(|canonical| canonical.starts_with(root))
    {
        return Err("torrent_adopt_unsafe_path".into());
    }
    Ok(Some(metadata))
}

pub(super) fn stage_adoption_files(
    root: &Path,
    destination: &Path,
    files: impl IntoIterator<Item = (String, u64)>,
    cancelled: impl Fn() -> bool,
) -> Result<(), String> {
    if !root.is_absolute()
        || !std::fs::symlink_metadata(root).is_ok_and(|m| plain_adoption_entry(&m) && m.is_dir())
    {
        return Err("torrent_adopt_unsafe_path".into());
    }
    let root = root
        .canonicalize()
        .map_err(|_| "torrent_adopt_unreadable")?;
    let destination = destination
        .canonicalize()
        .map_err(|_| "torrent_adopt_unreadable")?;
    if root == destination || root.starts_with(&destination) {
        return Err("torrent_adopt_unsafe_path".into());
    }
    let mut total = 0_u64;
    let mut found = Vec::new();
    for (path, size) in files {
        if cancelled() {
            return Err("torrent_adopt_cancelled".into());
        }
        let relative = Path::new(&path);
        let Some(metadata) = locate_adoption_file(&root, relative)? else {
            continue;
        };
        if metadata.len() > size {
            return Err("torrent_adopt_wrong_folder".into());
        }
        if metadata.len() == 0 && size != 0 {
            continue;
        }
        total = total
            .checked_add(metadata.len())
            .ok_or("torrent_adopt_unreadable")?;
        found.push((path, metadata.len()));
    }
    if found.is_empty() {
        return Err("torrent_adopt_no_files".into());
    }
    if fs2::available_space(&destination).map_err(|_| "torrent_adopt_unreadable")? < total {
        return Err("torrent_adopt_space".into());
    }
    let mut buffer = vec![0u8; 256 * 1024];
    for (relative, length) in found {
        if cancelled() {
            return Err("torrent_adopt_cancelled".into());
        }
        let relative = Path::new(&relative);
        // Only read the folder the user chose. Copy, never move or hard-link.
        let actual = locate_adoption_file(&root, relative)?.ok_or("torrent_adopt_unreadable")?;
        if actual.len() != length {
            return Err("torrent_adopt_unreadable".into());
        }
        let input = File::open(root.join(relative)).map_err(|_| "torrent_adopt_unreadable")?;
        let output = destination.join(relative);
        let parent = output.parent().ok_or("torrent_adopt_unsafe_path")?;
        std::fs::create_dir_all(parent).map_err(|_| "torrent_adopt_unreadable")?;
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)
            .map_err(|_| "torrent_adopt_unreadable")?;
        let mut input = input.take(length);
        let mut remaining = length;
        while remaining != 0 {
            if cancelled() {
                return Err("torrent_adopt_cancelled".into());
            }
            let count = input
                .read(&mut buffer)
                .map_err(|_| "torrent_adopt_unreadable")?;
            if count == 0 {
                return Err("torrent_adopt_unreadable".into());
            }
            output
                .write_all(&buffer[..count])
                .map_err(|_| "torrent_adopt_unreadable")?;
            remaining -= count as u64;
        }
    }
    Ok(())
}

#[cfg(test)]
mod adoption_tests {
    use super::*;

    fn entry(path: &str, bytes: u64) -> (String, u64) {
        (path.to_owned(), bytes)
    }

    #[test]
    fn adoption_copies_only_matching_candidates_and_keeps_originals() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        std::fs::create_dir(from.path().join("release")).unwrap();
        let payload = from.path().join("release/video.bin");
        std::fs::write(&payload, b"part").unwrap();
        std::fs::write(from.path().join("unrelated"), b"keep").unwrap();
        stage_adoption_files(
            from.path(),
            to.path(),
            [
                entry("release/video.bin", 64),
                entry("release/missing.bin", 9),
            ],
            || false,
        )
        .unwrap();
        let staged = to.path().join("release/video.bin");
        assert_eq!(std::fs::read(&staged).unwrap(), b"part");
        assert!(!to.path().join("unrelated").exists());
        std::fs::write(staged, b"completed download").unwrap();
        assert_eq!(std::fs::read(payload).unwrap(), b"part");
    }

    #[test]
    fn adoption_rejects_wrong_and_malformed_folders_without_writes() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        assert_eq!(
            stage_adoption_files(from.path(), to.path(), [entry("../escape", 10)], || {
                false
            })
            .unwrap_err(),
            "torrent_adopt_unsafe_path"
        );
        assert_eq!(
            stage_adoption_files(from.path(), to.path(), [entry("missing", 10)], || false)
                .unwrap_err(),
            "torrent_adopt_no_files"
        );
        std::fs::write(from.path().join("file"), b"larger").unwrap();
        assert_eq!(
            stage_adoption_files(from.path(), to.path(), [entry("file", 2)], || false).unwrap_err(),
            "torrent_adopt_wrong_folder"
        );
        assert_eq!(std::fs::read_dir(to.path()).unwrap().count(), 0);
    }

    #[test]
    fn cancellation_stops_copying_without_changing_the_source() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        let bytes = vec![42; 512 * 1024];
        let original = from.path().join("file");
        std::fs::write(&original, &bytes).unwrap();
        let checks = std::cell::Cell::new(0);
        assert_eq!(
            stage_adoption_files(
                from.path(),
                to.path(),
                [entry("file", bytes.len() as u64)],
                || {
                    checks.set(checks.get() + 1);
                    checks.get() == 4
                }
            )
            .unwrap_err(),
            "torrent_adopt_cancelled",
        );
        assert_eq!(std::fs::read(original).unwrap(), bytes);
        assert_eq!(
            std::fs::metadata(to.path().join("file")).unwrap().len(),
            256 * 1024
        );
    }

    #[cfg(unix)]
    #[test]
    fn adoption_does_not_follow_source_links() {
        let from = tempfile::tempdir().unwrap();
        let to = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(to.path(), from.path().join("linked")).unwrap();
        assert_eq!(
            stage_adoption_files(
                from.path(),
                to.path(),
                [entry("linked/payload", 10)],
                || false
            )
            .unwrap_err(),
            "torrent_adopt_unsafe_path"
        );
    }
}
