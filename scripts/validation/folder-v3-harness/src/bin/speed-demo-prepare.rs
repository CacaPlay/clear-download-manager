//! Offline deterministic preparation of the exact 143 pinned runtime files.
//! No signing, key generation, network, application data or install logic.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    path::Path,
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

const FOLDER_SHA: &str = "30b4c14aafab6082becff7881e41b76df46dc43ea7633479410a91e29da492bf";
const LEGACY_SHA: &str = "179cb2578997240a8d4977a9880ec8d02a5ee5543fcd0381ad7fb9b42d78bf88";
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Pin {
    name: String,
    version: String,
    size: u64,
    sha256: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    schema_version: u32,
    layout: String,
    version: String,
    files: Vec<Pin>,
}

fn copy_hash(
    mut reader: impl Read,
    mut output: impl Write,
    limit: u64,
) -> io::Result<(u64, String)> {
    let mut hash = Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 65536];
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total = total
            .checked_add(n as u64)
            .filter(|x| *x <= limit)
            .ok_or_else(|| io::Error::other("input too large"))?;
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n])?;
    }
    Ok((total, format!("{:x}", hash.finalize())))
}
fn pinned_zip(path: &Path, size: u64, digest: &str) -> io::Result<ZipArchive<File>> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() || m.file_type().is_symlink() || m.len() != size {
        return Err(io::Error::other("invalid source file"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("source reparse point"));
        }
    }
    let mut file = File::open(path)?;
    if copy_hash(&mut file, io::sink(), size)? != (size, digest.into()) {
        return Err(io::Error::other("source checksum mismatch"));
    }
    file.rewind()?;
    ZipArchive::new(file).map_err(io::Error::other)
}
fn manifest() -> io::Result<Manifest> {
    let old: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../docs/audits/media-folder-candidate/manifest.json"
    ))
    .map_err(io::Error::other)?;
    let pins = old["files"]
        .as_array()
        .ok_or_else(|| io::Error::other("missing pins"))?
        .iter()
        .map(|row| {
            serde_json::from_value::<Pin>(serde_json::json!({
            "name":row["name"],"version":row["version"],"size":row["size"],"sha256":row["sha256"]
        })).map_err(io::Error::other)
        })
        .collect::<io::Result<Vec<_>>>()?;
    if pins.len() != 143 || pins.iter().map(|p| p.size).sum::<u64>() != 191_694_875 {
        return Err(io::Error::other("pin inventory mismatch"));
    }
    Ok(Manifest {
        schema_version: 2,
        layout: "yt-dlp-onedir".into(),
        version: "1.0.2-folder-qa.1".into(),
        files: pins,
    })
}
fn prepare(folder: &Path, legacy: &Path, output: &Path) -> io::Result<()> {
    let mut folder = pinned_zip(folder, 18_087_041, FOLDER_SHA)?;
    let mut legacy = pinned_zip(legacy, 88_957_291, LEGACY_SHA)?;
    let manifest = manifest()?;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    let mut writer = ZipWriter::new(file);
    // Stored entries + fixed metadata + the identical compiled tool in CI and
    // on the user's machine guarantee reproducibility without zlib variation.
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    writer
        .start_file("component.json", options)
        .map_err(io::Error::other)?;
    writer.write_all(&serde_json::to_vec(&manifest).map_err(io::Error::other)?)?;
    for pin in &manifest.files {
        let (source, name) = if let Some(name) = pin.name.strip_prefix("yt-dlp/") {
            (&mut folder, name)
        } else {
            (&mut legacy, pin.name.as_str())
        };
        let mut entry = source.by_name(name).map_err(io::Error::other)?;
        if !entry.is_file() || entry.encrypted() || entry.size() != pin.size {
            return Err(io::Error::other("unsafe or mismatched input entry"));
        }
        writer
            .start_file(&pin.name, options)
            .map_err(io::Error::other)?;
        if copy_hash(&mut entry, &mut writer, pin.size)? != (pin.size, pin.sha256.clone()) {
            return Err(io::Error::other("runtime file digest mismatch"));
        }
    }
    writer.finish().map_err(io::Error::other)?.sync_all()?;
    let (size, hash) = copy_hash(File::open(output)?, io::sink(), 512 * 1024 * 1024)?;
    println!("143 files, {size} package bytes, SHA256 {hash}");
    Ok(())
}
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 3 {
        return Err(io::Error::other("usage: speed-demo-prepare <official.zip> <legacy.cdmcomponent> <new-output.cdmcomponent>"));
    }
    prepare(
        Path::new(&args[0]),
        Path::new(&args[1]),
        Path::new(&args[2]),
    )
}
#[cfg(test)]
#[test]
fn exact_manifest_fixture_is_complete() {
    assert_eq!(manifest().unwrap().files.len(), 143);
}
