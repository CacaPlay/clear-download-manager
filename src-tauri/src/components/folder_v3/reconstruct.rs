//! Native, bounded reconstruction from the publisher folder and the immutable
//! legacy support archive. Never extracts the old yt-dlp entrypoint, and never
//! launches software. Callers must verify archive identities before assembly.
use super::*;

fn members<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    expected: &BTreeSet<String>,
    allowed_dirs: &BTreeSet<String>,
) -> io::Result<BTreeMap<String, usize>> {
    if archive.len() > 2048 || archive.has_duplicate_names() {
        return Err(invalid("input ZIP count or duplicate"));
    }
    archive
        .validate_header_consistency()
        .map_err(|_| invalid("input ZIP header"))?;
    let mut names = BTreeSet::new();
    let mut result = BTreeMap::new();
    let mut size = 0u64;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|_| invalid("input ZIP entry"))?;
        let name = entry.name().map_err(|_| invalid("input ZIP name"))?;
        let directory = entry.is_dir();
        let path = if directory {
            name.strip_suffix('/')
                .ok_or_else(|| invalid("input directory name"))?
        } else {
            name.as_ref()
        };
        if !valid_path(path)
            || entry.name_raw() != name.as_bytes()
            || entry.encrypted()
            || entry.external_attributes() & 0x400 != 0
            || entry.unix_mode().is_some_and(|mode| {
                !matches!(mode & 0o170000, 0)
                    && mode & 0o170000 != if directory { 0o040000 } else { 0o100000 }
            })
            || !names.insert(path.to_ascii_lowercase())
        {
            return Err(invalid("unsafe input ZIP member"));
        }
        if directory {
            if entry.size() != 0 || !allowed_dirs.contains(path) {
                return Err(invalid("unexpected input ZIP directory"));
            }
        } else {
            if !entry.is_file() || !expected.contains(path) || entry.size() > MAX_FILE {
                return Err(invalid("unexpected input ZIP file"));
            }
            size = size
                .checked_add(entry.size())
                .filter(|n| *n <= MAX_PACKAGE)
                .ok_or_else(|| invalid("input ZIP expanded size"))?;
            result.insert(path.to_owned(), i);
        }
    }
    if result.len() != expected.len() {
        return Err(invalid("incomplete input ZIP inventory"));
    }
    Ok(result)
}

/// Deterministic format for both the maintainer and the client, using the
/// locked zip crate and typed manifest. The signed native proof must bind the
/// exact resulting bytes, not a digest of merely equivalent archive contents.
pub(super) fn assemble(
    folder: &File,
    support: &File,
    manifest: &Manifest,
    destination: &mut File,
) -> io::Result<()> {
    assemble_with_cancel(folder, support, manifest, destination, || Ok(()))
}

pub(super) fn assemble_with_cancel(
    mut folder: &File,
    mut support: &File,
    manifest: &Manifest,
    destination: &mut File,
    check: impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    check()?;
    let inv = inventory(manifest)?;
    folder.rewind()?;
    support.rewind()?;
    if destination.metadata()?.len() != 0 {
        return Err(invalid("reconstruction destination is not empty"));
    }
    destination.rewind()?;
    let mut folder = zip::ZipArchive::new(folder).map_err(|_| invalid("publisher ZIP"))?;
    let mut support = zip::ZipArchive::new(support).map_err(|_| invalid("support ZIP"))?;
    let folder_names = inv
        .files
        .keys()
        .filter_map(|n| n.strip_prefix("yt-dlp/").map(str::to_owned))
        .collect();
    let folder_dirs = inv
        .dirs
        .iter()
        .filter_map(|n| n.strip_prefix("yt-dlp/").map(str::to_owned))
        .collect();
    let support_names = [
        "component.json",
        "yt-dlp.exe",
        "deno.exe",
        "ffmpeg.exe",
        "ffprobe.exe",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let folder_members = members(&mut folder, &folder_names, &folder_dirs)?;
    let support_members = members(&mut support, &support_names, &BTreeSet::new())?;

    let opts = zip::write::SimpleFileOptions::default()
        // ZIP central-directory platform defaults to DOS on Windows and
        // Unix on Linux in zip 9.9.0. Pin this byte just like the timestamp
        // so the same signed package digest is valid on both platforms.
        .system(zip::System::Unix)
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(
            zip::DateTime::from_date_and_time(2020, 1, 1, 0, 0, 0)
                .map_err(|_| invalid("fixed ZIP timestamp"))?,
        )
        .unix_permissions(0o644);
    let mut out = zip::ZipWriter::new(destination);
    out.start_file(MANIFEST, opts)
        .map_err(|_| invalid("write manifest member"))?;
    out.write_all(&serde_json::to_vec(manifest).map_err(|_| invalid("manifest encoding"))?)?;
    for (name, pin) in inv.files {
        check()?;
        let entry = if let Some(name) = name.strip_prefix("yt-dlp/") {
            folder.by_index(folder_members[name])
        } else {
            support.by_index(support_members[name])
        }
        .map_err(|_| invalid("read pinned ZIP member"))?;
        if entry.size() != pin.size {
            return Err(invalid("input member size"));
        }
        out.start_file(name, opts)
            .map_err(|_| invalid("write pinned ZIP member"))?;
        if hash_reader(
            CheckedRead {
                inner: entry,
                check: &check,
            },
            pin.size,
            &mut out,
        )? != (pin.size, pin.sha256.clone())
        {
            return Err(invalid("input member digest"));
        }
    }
    check()?;
    out.finish()
        .map_err(|_| invalid("finish reconstructed ZIP"))?
        .sync_all()
}

pub(super) struct CheckedRead<R, F> {
    pub(super) inner: R,
    pub(super) check: F,
}
impl<R: Read, F: Fn() -> io::Result<()>> Read for CheckedRead<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (self.check)()?;
        self.inner.read(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn write_zip(entries: &[(&str, &[u8])]) -> File {
        let mut temp = tempfile::tempfile().unwrap();
        let mut writer = zip::ZipWriter::new(&mut temp);
        for (name, bytes) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
        temp.rewind().unwrap();
        temp
    }
    fn fixture() -> (File, File, Manifest) {
        let folder: &[(&str, &[u8])] = &[("yt-dlp.exe", b"new"), ("_internal/lib.dll", b"lib")];
        let support: &[(&str, &[u8])] = &[
            ("deno.exe", b"deno"),
            ("ffmpeg.exe", b"ffmpeg"),
            ("ffprobe.exe", b"ffprobe"),
            ("yt-dlp.exe", b"old"),
            ("component.json", b"{}"),
        ];
        let files = folder
            .iter()
            .map(|(n, b)| (format!("yt-dlp/{n}"), *b))
            .chain(support[..3].iter().map(|(n, b)| (n.to_string(), *b)))
            .map(|(name, b)| Pin {
                name,
                version: "2026.12.12".into(),
                size: b.len() as u64,
                sha256: digest(b),
            })
            .collect();
        (
            write_zip(folder),
            write_zip(support),
            Manifest {
                schema_version: 2,
                layout: "yt-dlp-onedir".into(),
                version: "1.0.3".into(),
                files,
            },
        )
    }
    #[test]
    fn rejects_changed_missing_and_extra_members() {
        let (folder, support, mut manifest) = fixture();
        manifest.files[0].sha256 = "0".repeat(64);
        assert!(assemble(
            &folder,
            &support,
            &manifest,
            &mut tempfile::tempfile().unwrap()
        )
        .is_err());
        let (_, support, manifest) = fixture();
        for entries in [
            vec![("yt-dlp.exe", b"new".as_slice())],
            vec![
                ("yt-dlp.exe", b"new".as_slice()),
                ("_internal/lib.dll", b"lib"),
                ("extra.dll", b"x"),
            ],
            vec![
                ("yt-dlp.exe", b"new".as_slice()),
                ("_internal/lib.dll", b"lib"),
                ("_internal/LIB.DLL", b"lib"),
            ],
        ] {
            assert!(assemble(
                &write_zip(&entries),
                &support,
                &manifest,
                &mut tempfile::tempfile().unwrap()
            )
            .is_err());
        }
    }
    #[test]
    fn produces_deterministic_native_archive_from_two_inputs() {
        let (folder, support, manifest) = fixture();
        let mut first = tempfile::tempfile().unwrap();
        let mut second = tempfile::tempfile().unwrap();
        assemble(&folder, &support, &manifest, &mut first).unwrap();
        assemble(&folder, &support, &manifest, &mut second).unwrap();
        first.rewind().unwrap();
        second.rewind().unwrap();
        let mut a = Vec::new();
        let mut b = Vec::new();
        first.read_to_end(&mut a).unwrap();
        second.read_to_end(&mut b).unwrap();
        assert_eq!(a, b);
        let mut archive = zip::ZipArchive::new(Cursor::new(a)).unwrap();
        assert_eq!(archive.len(), manifest.files.len() + 1);
        for i in 0..archive.len() {
            assert_eq!(archive.by_index(i).unwrap().system(), zip::System::Unix);
        }
        for pin in manifest.files {
            let mut bytes = Vec::new();
            archive
                .by_name(&pin.name)
                .unwrap()
                .read_to_end(&mut bytes)
                .unwrap();
            assert_eq!(digest(&bytes), pin.sha256);
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires verified official software inputs; never uploads the reconstructed package"]
fn real_december_native_reconstruction() {
    let folder = std::env::var_os("CDM_DIRECT_FOLDER").expect("official pinned folder");
    let support = std::env::var_os("CDM_DIRECT_SUPPORT").expect("official pinned support");
    let evidence:serde_json::Value=serde_json::from_str(include_str!("../../../../docs/audits/media-folder-candidate/runtime-refresh-v3-qa-evidence-20270102.json")).unwrap();
    let manifest: Manifest =
        serde_json::from_value(evidence["generations"][0]["manifest"].clone()).unwrap();
    let mut f = File::open(folder).unwrap();
    let mut s = File::open(support).unwrap();
    assert_eq!(
        hash_reader(&mut f, 23_971_608, io::sink()).unwrap(),
        (
            23_971_608,
            "838224680e56894d2873fad6441c29a6f52641d96f7ecfd03dd3c799be53a9d7".into()
        )
    );
    assert_eq!(
        hash_reader(&mut s, 88_957_291, io::sink()).unwrap(),
        (
            88_957_291,
            "179cb2578997240a8d4977a9880ec8d02a5ee5543fcd0381ad7fb9b42d78bf88".into()
        )
    );
    let mut a = tempfile::tempfile().unwrap();
    let mut b = tempfile::tempfile().unwrap();
    assemble(&f, &s, &manifest, &mut a).unwrap();
    assemble(&f, &s, &manifest, &mut b).unwrap();
    a.rewind().unwrap();
    b.rewind().unwrap();
    let actual = hash_reader(a, MAX_PACKAGE, io::sink()).unwrap();
    assert_eq!(actual, hash_reader(b, MAX_PACKAGE, io::sink()).unwrap());
    println!(
        "DIRECT_NATIVE_REPRODUCTION: bytes={} sha256={} files={}",
        actual.0,
        actual.1,
        manifest.files.len()
    );
}
