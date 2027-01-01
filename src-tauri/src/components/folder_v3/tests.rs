use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey};
fn keys() -> (SigningKey, TrustedKeys) {
    let key = SigningKey::from_bytes(&[42; 32]);
    let trust =
        TrustedKeys::from_public_key_bytes([("fixture".into(), key.verifying_key().to_bytes())])
            .unwrap();
    (key, trust)
}
fn signed(payload: Payload, key: &SigningKey) -> Vec<u8> {
    let signature = STANDARD.encode(key.sign(&serde_json::to_vec(&payload).unwrap()).to_bytes());
    serde_json::to_vec(&Envelope { payload, signature }).unwrap()
}
fn fixture(ver: &str, sequence: u64) -> (Payload, Vec<u8>) {
    let data: Vec<(&str, &[u8])> = vec![
        ("deno.exe", b"deno"),
        ("ffmpeg.exe", b"ffmpeg"),
        ("ffprobe.exe", b"ffprobe"),
        ("yt-dlp/yt-dlp.exe", b"yt-dlp"),
        ("yt-dlp/_internal/lib.dll", b"library"),
        ("yt-dlp/_internal/empty", b""),
    ];
    let manifest = Manifest {
        schema_version: 2,
        layout: "yt-dlp-onedir".into(),
        version: ver.into(),
        files: data
            .iter()
            .map(|(name, b)| Pin {
                name: name.to_string(),
                version: "2026.08.19".into(),
                size: b.len() as u64,
                sha256: digest(b),
            })
            .collect(),
    };
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::<u8>::new()));
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("component.json", opts).unwrap();
    zip.write_all(&serde_json::to_vec(&manifest).unwrap())
        .unwrap();
    for (name, b) in data {
        zip.start_file(name, opts).unwrap();
        zip.write_all(b).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    (
        Payload {
            schema_version: 3,
            catalog_version: "3".into(),
            key_id: "fixture".into(),
            sequence,
            issued_at: 1000,
            expires_at: 2000,
            minimum_cdm_version: "1.1.6".into(),
            platform: "windows-x64".into(),
            package_bytes: bytes.len() as u64,
            package_sha256: digest(&bytes),
            folder_distribution_approval: "APPROVED".into(),
            distribution_review_sha256: "a".repeat(64),
            manifest,
        },
        bytes,
    )
}
#[test]
fn unsigned_expired_and_unapproved_fail() {
    let (key, trust) = keys();
    let (mut p, _) = fixture("1.0.2", 1);
    assert!(Verified::parse(&signed(p.clone(), &key), &TrustedKeys::empty(), Some(1500)).is_err());
    assert!(Verified::parse(&signed(p.clone(), &key), &trust, Some(3000)).is_err());
    p.folder_distribution_approval = "PENDING".into();
    assert!(Verified::parse(&signed(p, &key), &trust, Some(1500)).is_err());
}
#[test]
fn traversal_reserved_and_collisions_fail() {
    let (key, trust) = keys();
    for path in [
        "yt-dlp/_internal/../evil",
        "yt-dlp/_internal/CON.dll",
        "yt-dlp/_internal/evil:ads",
        "yt-dlp/_internal/evil.",
        "yt-dlp/_internal\\evil",
        "yt-dlp/_internal/LIB.DLL",
        "yt-dlp/_internal/lib.dll/child",
        "yt-dlp/_internal/NEW/a",
        "yt-dlp/_internal/new/b",
    ] {
        let (mut p, _) = fixture("1.0.2", 1);
        if path.contains("/NEW/") {
            continue;
        }
        if path.contains("/new/") {
            p.manifest.files.push(Pin {
                name: "yt-dlp/_internal/NEW/a".into(),
                version: "2026.08.19".into(),
                size: 0,
                sha256: digest(b""),
            });
        }
        p.manifest.files.push(Pin {
            name: path.into(),
            version: "2026.08.19".into(),
            size: 0,
            sha256: digest(b""),
        });
        assert!(
            Verified::parse(&signed(p, &key), &trust, Some(1500)).is_err(),
            "{path}"
        );
    }
}
#[test]
fn interrupted_install_and_verified_rollback() {
    let (key, trust) = keys();
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path(), trust).unwrap();
    let (first, b) = fixture("1.0.2", 1);
    let one = signed(first, &key);
    let package = root.path().join("package.zip");
    fs::write(&package, &b).unwrap();
    store.install(&one, &package, 1500, |_, _| Ok(())).unwrap();
    let initial = store.resolve().unwrap().unwrap();
    assert!(initial.yt_dlp.ends_with("yt-dlp/yt-dlp.exe"));
    let (second, b) = fixture("1.0.3", 2);
    let two = signed(second, &key);
    fs::write(&package, &b).unwrap();
    assert!(store
        .install(&two, &package, 1500, |_, _| Err(invalid("health failed")))
        .is_err());
    assert_eq!(store.resolve().unwrap().unwrap().yt_dlp, initial.yt_dlp);
    store.install(&two, &package, 1500, |_, _| Ok(())).unwrap();
    let current = store.resolve().unwrap().unwrap();
    assert_ne!(current.yt_dlp, initial.yt_dlp);
    fs::write(
        current.yt_dlp.parent().unwrap().join("_internal/lib.dll"),
        b"LIBRARY",
    )
    .unwrap();
    assert!(store.resolve().is_err());
    store.rollback().unwrap();
    assert_eq!(store.resolve().unwrap().unwrap().yt_dlp, initial.yt_dlp);
    let (_, oldbytes) = fixture("1.0.2", 1);
    fs::write(&package, oldbytes).unwrap();
    assert!(store.install(&one, &package, 1500, |_, _| Ok(())).is_err());
}
#[test]
fn extra_files_and_unsigned_manifest_rejected() {
    let (key, trust) = keys();
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path(), trust).unwrap();
    let (p, b) = fixture("1.0.2", 1);
    let proof = signed(p, &key);
    let package = root.path().join("package.zip");
    fs::write(&package, &b).unwrap();
    store
        .install(&proof, &package, 1500, |_, _| Ok(()))
        .unwrap();
    let paths = store.resolve().unwrap().unwrap();
    let lib = paths.yt_dlp.parent().unwrap().join("_internal/extra.dll");
    fs::write(&lib, b"foreign").unwrap();
    assert!(store.resolve().is_err());
    fs::remove_file(lib).unwrap();
    fs::write(paths.ffmpeg.parent().unwrap().join(MANIFEST), b"{}").unwrap();
    assert!(store.resolve().is_err());
}
#[test]
fn corrupted_package_and_mixed_runtime_version_rejected() {
    let (key, trust) = keys();
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path(), trust.clone()).unwrap();
    let (mut p, mut b) = fixture("1.0.2", 1);
    let proof = signed(p.clone(), &key);
    let package = root.path().join("package.zip");
    b[10] ^= 1;
    fs::write(&package, b).unwrap();
    assert!(store
        .install(&proof, &package, 1500, |_, _| Ok(()))
        .is_err());
    assert!(store.resolve().unwrap().is_none());
    p.manifest.files.last_mut().unwrap().version = "wrong".into();
    assert!(Verified::parse(&signed(p, &key), &trust, Some(1500)).is_err());
}
#[cfg(unix)]
#[test]
fn symlink_tree_rejected() {
    let (key, trust) = keys();
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path(), trust).unwrap();
    let (p, b) = fixture("1.0.2", 1);
    let proof = signed(p, &key);
    let package = root.path().join("package.zip");
    fs::write(&package, b).unwrap();
    store
        .install(&proof, &package, 1500, |_, _| Ok(()))
        .unwrap();
    let paths = store.resolve().unwrap().unwrap();
    fs::remove_file(&paths.deno).unwrap();
    let other = root.path().join("untouched");
    fs::write(&other, b"deno").unwrap();
    std::os::unix::fs::symlink(&other, &paths.deno).unwrap();
    assert!(store.resolve().is_err());
    assert_eq!(fs::read(other).unwrap(), b"deno");
}

#[test]
fn independently_signed_bad_inner_digest_is_rejected() {
    let (key, trust) = keys();
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path(), trust).unwrap();
    let (mut payload, bytes) = fixture("1.0.2", 1);
    let mut input = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut output = zip::ZipWriter::new(std::io::Cursor::new(Vec::<u8>::new()));
    for index in 0..input.len() {
        let mut entry = input.by_index(index).unwrap();
        let name = entry.name().unwrap().into_owned();
        output
            .start_file(&name, zip::write::SimpleFileOptions::default())
            .unwrap();
        if name == "yt-dlp/_internal/lib.dll" {
            output.write_all(b"LIBRARY").unwrap();
        } else {
            std::io::copy(&mut entry, &mut output).unwrap();
        }
    }
    let bytes = output.finish().unwrap().into_inner();
    payload.package_bytes = bytes.len() as u64;
    payload.package_sha256 = digest(&bytes);
    let proof = signed(payload, &key);
    let package = root.path().join("package.zip");
    fs::write(&package, bytes).unwrap();
    assert!(store
        .install(&proof, &package, 1500, |_, _| panic!(
            "unverified bytes reached health check"
        ))
        .is_err());
    assert!(store.resolve().unwrap().is_none());
}

#[test]
fn independent_store_lock_and_legacy_directory_are_preserved() {
    let (key, trust) = keys();
    let root = tempfile::tempdir().unwrap();
    let legacy = root.path().join("media-tools");
    fs::create_dir(&legacy).unwrap();
    fs::write(legacy.join("active.json"), b"legacy untouched").unwrap();
    let first = Store::new(root.path(), trust.clone()).unwrap();
    let second = Store::new(root.path(), trust).unwrap();
    let lock = first.lock().unwrap();
    assert!(second.resolve().is_err());
    drop(lock);
    let (payload, bytes) = fixture("1.0.2", 1);
    let package = root.path().join("package.zip");
    fs::write(&package, bytes).unwrap();
    second
        .install(&signed(payload, &key), &package, 1500, |paths, expected| {
            assert!(paths.ffprobe.is_file());
            assert_eq!(expected, "2026.08.19");
            Ok(())
        })
        .unwrap();
    assert_eq!(
        fs::read(legacy.join("active.json")).unwrap(),
        b"legacy untouched"
    );
    assert!(first.resolve().unwrap().is_some());
}

#[test]
fn duplicate_signed_fields_and_malformed_proofs_fail_closed() {
    let (key, trust) = keys();
    let (payload, _) = fixture("1.0.2", 1);
    let proof = String::from_utf8(signed(payload, &key)).unwrap();
    let duplicate = proof.replace(
        "\"schemaVersion\":3",
        "\"schemaVersion\":3,\"schemaVersion\":3",
    );
    assert_ne!(proof, duplicate);
    assert!(Verified::parse(duplicate.as_bytes(), &trust, Some(1500)).is_err());
    let unsigned = proof.replace("\"catalogVersion\":\"3\"", "\"catalogVersion\":\"2\"");
    assert!(Verified::parse(unsigned.as_bytes(), &trust, Some(1500)).is_err());
}

#[test]
fn actual_official_folder_pin_inventory_matches_native_schema() {
    let value: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../docs/audits/media-folder-candidate/manifest.json"
    ))
    .unwrap();
    let pins = value["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| Pin {
            name: row["name"].as_str().unwrap().into(),
            version: row["version"].as_str().unwrap().into(),
            size: row["size"].as_u64().unwrap(),
            sha256: row["sha256"].as_str().unwrap().into(),
        })
        .collect();
    let manifest = Manifest {
        schema_version: 2,
        layout: "yt-dlp-onedir".into(),
        version: "1.0.2-folder-qa.1".into(),
        files: pins,
    };
    let verified = inventory(&manifest).unwrap();
    assert_eq!(verified.files.len(), 143);
    assert_eq!(
        verified.files.values().map(|p| p.size).sum::<u64>(),
        191_694_875
    );
}
