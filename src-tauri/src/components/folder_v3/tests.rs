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

// Dedicated Windows CI only. All functions live in this cfg(test) module.
fn windows_fixture_pins() -> Vec<Pin> {
    let expected: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../docs/audits/media-folder-candidate/manifest.json"
    ))
    .unwrap();
    expected["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| Pin {
            name: row["name"].as_str().unwrap().into(),
            version: row["version"].as_str().unwrap().into(),
            size: row["size"].as_u64().unwrap(),
            sha256: row["sha256"].as_str().unwrap().into(),
        })
        .collect()
}

const WINDOWS_FIXTURE_KEY_ID: &str = "native-folder-windows-fixture-only-20270101";
fn windows_fixture_keys() -> (SigningKey, TrustedKeys) {
    // Public test seed. Never the application's production or QA signing key.
    let key = SigningKey::from_bytes(&[0x91; 32]);
    let public = key.verifying_key().to_bytes();
    let encoded = STANDARD.encode(public);
    assert_ne!(encoded, "zysvJaYHVxSS5rFZ8FOdCM29HZVjmANqXE1wQG/RvcY=");
    assert_ne!(encoded, "VmFFlBFPcTFAsUDbjFQTDJA40vvEHMe9MWfmcCCB2fw=");
    let trust =
        TrustedKeys::from_public_key_bytes([(WINDOWS_FIXTURE_KEY_ID.into(), public)]).unwrap();
    (key, trust)
}

pub(crate) fn launch_folder_version(paths: &Paths, expected: &str) -> io::Result<()> {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let mut child = Command::new(&paths.yt_dlp)
        .args(["--ignore-config", "--no-plugin-dirs", "--version"])
        .current_dir(
            paths
                .yt_dlp
                .parent()
                .ok_or_else(|| invalid("entrypoint parent"))?,
        )
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let started = Instant::now();
    while child.try_wait()?.is_none() {
        if started.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(invalid("version probe timed out"));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let output = child.wait_with_output()?;
    if !output.status.success() || String::from_utf8_lossy(&output.stdout).trim() != expected {
        return Err(io::Error::other(format!(
            "version probe failed: exit={} stdout={:?} stderr={:?}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(())
}

fn reopen_fixture_process(root: &Path, path: &Path, version: &str) {
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "folder_v3::tests::windows_reopen_fixture_child",
            "--nocapture",
        ])
        .env("CDM_FOLDER_FIXTURE_REOPEN_ROOT", root)
        .env("CDM_FOLDER_FIXTURE_REOPEN_ENTRYPOINT", path)
        .env("CDM_FOLDER_FIXTURE_REOPEN_VERSION", version)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "child reopen failed: {} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("CDM_FOLDER_FIXTURE_CHILD_VERIFIED"));
}

#[test]
#[ignore = "called only by the real disposable Windows fixture test"]
fn windows_reopen_fixture_child() {
    assert!(cfg!(windows));
    let root = PathBuf::from(std::env::var_os("CDM_FOLDER_FIXTURE_REOPEN_ROOT").unwrap());
    assert!(root
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("cdm-real-folder-fixture-"));
    assert_eq!(
        fs::read(root.join("media-tools/active.json")).unwrap(),
        b"legacy namespace sentinel"
    );
    let expected_path =
        PathBuf::from(std::env::var_os("CDM_FOLDER_FIXTURE_REOPEN_ENTRYPOINT").unwrap());
    let expected_version = std::env::var("CDM_FOLDER_FIXTURE_REOPEN_VERSION").unwrap();
    assert!(matches!(
        expected_version.as_str(),
        "1.0.2-folder-qa.1" | "1.0.2-folder-qa.2"
    ));
    let (_, trust) = windows_fixture_keys();
    let store = Store::new(&root, trust).unwrap();
    let state = store.state().unwrap().unwrap();
    let (verified, paths) = store.open_ref(&state.active).unwrap();
    assert_eq!(verified.payload.manifest.files, windows_fixture_pins());
    assert_eq!(verified.payload.manifest.version, expected_version);
    assert_eq!(paths.yt_dlp, expected_path);
    assert_eq!(store.resolve().unwrap().unwrap().yt_dlp, expected_path);
    launch_folder_version(&paths, "2026.08.19").unwrap();
    println!("CDM_FOLDER_FIXTURE_CHILD_VERIFIED");
}

#[test]
#[ignore = "requires rebuilt pinned Windows software packages from the dedicated proof workflow"]
fn windows_real_folder_fixture_only() {
    assert!(cfg!(windows), "Windows runtime launch must run on Windows");
    let fixture_root = PathBuf::from(std::env::var_os("CDM_FOLDER_REAL_FIXTURE_DIR").unwrap());
    let report = PathBuf::from(std::env::var_os("CDM_FOLDER_REAL_FIXTURE_REPORT").unwrap());
    let (fixture_key, trust) = windows_fixture_keys();
    let expected_pins = windows_fixture_pins();
    assert_eq!(expected_pins.len(), 143);
    assert_eq!(
        expected_pins.iter().map(|p| p.size).sum::<u64>(),
        191_694_875
    );
    let prepare: serde_json::Value = serde_json::from_slice(
        &bounded(&fixture_root.join("prepare-report.json"), MAX_PROOF).unwrap(),
    )
    .unwrap();
    assert_eq!(
        prepare["manifestSha256"],
        "e6350611b2c9eb05803b64db89aaa1f8787e5a6486d43bb02571b4ccbed651fa"
    );
    assert_eq!(prepare["distributionApproval"], "PENDING_FOLDER_REVIEW");
    assert_eq!(
        prepare["originalZipSha256"],
        "30b4c14aafab6082becff7881e41b76df46dc43ea7633479410a91e29da492bf"
    );
    assert_eq!(
        prepare["legacyPackageSha256"],
        "179cb2578997240a8d4977a9880ec8d02a5ee5543fcd0381ad7fb9b42d78bf88"
    );

    let fixture = |sequence: u64, expected_version: &str| {
        let dir = fixture_root.join(format!("generation-{sequence}"));
        let envelope: Envelope = serde_json::from_slice(
            &bounded(&dir.join("catalog-v3.UNSIGNED-PENDING.json"), MAX_PROOF).unwrap(),
        )
        .unwrap();
        let mut payload = envelope.payload;
        assert!(envelope.signature.is_empty());
        assert!(payload.key_id.is_empty());
        assert_eq!(payload.sequence, 0);
        assert_eq!(
            payload.folder_distribution_approval,
            "PENDING_FOLDER_REVIEW"
        );
        assert!(payload.distribution_review_sha256.is_empty());
        assert_eq!(payload.manifest.version, expected_version);
        assert_eq!(payload.manifest.files, expected_pins);
        let package = dir.join("media-tools-folder-v3.unsigned.cdmcomponent");
        assert_eq!(
            hash_reader(File::open(&package).unwrap(), MAX_PACKAGE, io::sink()).unwrap(),
            (payload.package_bytes, payload.package_sha256.clone())
        );
        let package_sha256 = payload.package_sha256.clone();
        payload.key_id = WINDOWS_FIXTURE_KEY_ID.into();
        payload.sequence = sequence;
        payload.issued_at = 1000;
        payload.expires_at = 2000;
        // Exercise approval only inside the test trust domain; not an actual
        // distribution approval, and the signed proof is never exported.
        payload.folder_distribution_approval = "APPROVED".into();
        payload.distribution_review_sha256 =
            digest(b"TEST ONLY: NOT AN ACTUAL DISTRIBUTION REVIEW");
        let proof = signed(payload, &fixture_key);
        assert!(Verified::parse(&proof, &TrustedKeys::empty(), Some(1500)).is_err());
        assert!(Verified::parse(&proof, &trust, Some(1500)).is_ok());
        (proof, package, package_sha256)
    };

    let root = tempfile::Builder::new()
        .prefix("cdm-real-folder-fixture-")
        .tempdir()
        .unwrap();
    let legacy = root.path().join("media-tools");
    fs::create_dir(&legacy).unwrap();
    fs::write(legacy.join("active.json"), b"legacy namespace sentinel").unwrap();
    let (proof1, package1, hash1) = fixture(1, "1.0.2-folder-qa.1");
    let (proof2, package2, hash2) = fixture(2, "1.0.2-folder-qa.2");
    assert_ne!(hash1, hash2);
    let mut store = Store::new(root.path(), trust.clone()).unwrap();
    store
        .install(&proof1, &package1, 1500, launch_folder_version)
        .unwrap();
    let initial = store.resolve().unwrap().unwrap();
    assert!(initial.ffmpeg.is_file() && initial.ffprobe.is_file() && initial.deno.is_file());
    assert!(initial
        .yt_dlp
        .parent()
        .unwrap()
        .join("_internal/python310.dll")
        .is_file());
    drop(store);
    reopen_fixture_process(root.path(), &initial.yt_dlp, "1.0.2-folder-qa.1");
    store = Store::new(root.path(), trust.clone()).unwrap();
    assert_eq!(store.resolve().unwrap().unwrap().yt_dlp, initial.yt_dlp);
    assert!(store
        .install(&proof2, &package2, 1500, |_, _| Err(invalid(
            "injected health failure"
        )))
        .is_err());
    assert_eq!(store.resolve().unwrap().unwrap().yt_dlp, initial.yt_dlp);
    store
        .install(&proof2, &package2, 1500, launch_folder_version)
        .unwrap();
    let current = store.resolve().unwrap().unwrap();
    assert_ne!(current.yt_dlp, initial.yt_dlp);
    assert!(initial.yt_dlp.is_file());
    drop(store);
    reopen_fixture_process(root.path(), &current.yt_dlp, "1.0.2-folder-qa.2");
    store = Store::new(root.path(), trust.clone()).unwrap();
    let dll = current
        .yt_dlp
        .parent()
        .unwrap()
        .join("_internal/python310.dll");
    let mut changed = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&dll)
        .unwrap();
    let mut byte = [0u8; 1];
    changed.read_exact(&mut byte).unwrap();
    changed.rewind().unwrap();
    changed.write_all(&[byte[0] ^ 1]).unwrap();
    changed.sync_all().unwrap();
    drop(changed);
    assert!(store.resolve().is_err());
    store.rollback().unwrap();
    assert_eq!(store.resolve().unwrap().unwrap().yt_dlp, initial.yt_dlp);
    drop(store);
    reopen_fixture_process(root.path(), &initial.yt_dlp, "1.0.2-folder-qa.1");
    let store = Store::new(root.path(), trust).unwrap();
    assert_eq!(store.resolve().unwrap().unwrap().yt_dlp, initial.yt_dlp);
    assert!(store
        .install(&proof1, &package1, 1500, |_, _| panic!(
            "replayed package reached health"
        ))
        .is_err());
    assert_eq!(
        fs::read(legacy.join("active.json")).unwrap(),
        b"legacy namespace sentinel"
    );

    let receipt = serde_json::json!({
        "schemaVersion": 1, "candidateOnly": true, "productionDistributionApproved": false,
        "fixtureTrustDomain": WINDOWS_FIXTURE_KEY_ID, "fixturePublicKeySha256": digest(&fixture_key.verifying_key().to_bytes()),
        "platform": "windows-x64", "ytDlpVersion": "2026.08.19",
        "manifestSha256": prepare["manifestSha256"], "sourceZipSha256": prepare["originalZipSha256"],
        "legacyPackageSha256": prepare["legacyPackageSha256"], "generation1PackageSha256": hash1, "generation2PackageSha256": hash2,
        "filesVerified": 143, "installedBytesVerified": 191_694_875,
        "initialHealth": true, "independentProcessReopen": true, "failedHealthPreservedPrevious": true,
        "secondGenerationHealth": true, "secondGenerationProcessReopen": true,
        "sameSizeDllCorruptionRejected": true, "verifiedRollbackHealth": true,
        "rollbackPersistedInIndependentProcess": true, "sequenceReplayRejected": true,
        "legacyNamespacePreserved": true, "combinedApplicationBuild": false, "installedApplicationQA": false
    });
    write_new(&report, &serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
    println!("Verified real Windows folder runtime: 143 files, yt-dlp 2026.08.19, independent process reopen, rollback and replay rejection; fixture trust ONLY.");
}

// A synthetic signed package used by the actual ComponentManager tests. No
// fixture key is compiled into application binaries.
pub(crate) fn application_synthetic_fixture(
    root: &Path,
    sequence: u64,
    version: &str,
) -> (TrustedKeys, PathBuf, PathBuf) {
    let (key, trust) = keys();
    let (payload, bytes) = fixture(version, sequence);
    let package = root.join(format!("synthetic-folder-{sequence}.cdmcomponent"));
    let proof = root.join(format!("synthetic-folder-{sequence}.json"));
    fs::write(&package, bytes).unwrap();
    fs::write(&proof, signed(payload, &key)).unwrap();
    (trust, proof, package)
}

// Exact real fixture only. The public seed is present solely in cfg(test).
pub(crate) fn application_real_fixture(
    root: &Path,
    input: &Path,
    sequence: u64,
) -> (TrustedKeys, PathBuf, PathBuf) {
    let (key, trust) = windows_fixture_keys();
    let dir = input.join(format!("generation-{sequence}"));
    let envelope: Envelope = serde_json::from_slice(
        &bounded(&dir.join("catalog-v3.UNSIGNED-PENDING.json"), MAX_PROOF).unwrap(),
    )
    .unwrap();
    let mut payload = envelope.payload;
    assert!(envelope.signature.is_empty() && payload.key_id.is_empty());
    assert_eq!(payload.sequence, 0);
    assert_eq!(
        payload.folder_distribution_approval,
        "PENDING_FOLDER_REVIEW"
    );
    assert_eq!(payload.manifest.files, windows_fixture_pins());
    assert_eq!(
        payload.manifest.version,
        format!("1.0.2-folder-qa.{sequence}")
    );
    let package = dir.join("media-tools-folder-v3.unsigned.cdmcomponent");
    assert_eq!(
        hash_reader(File::open(&package).unwrap(), MAX_PACKAGE, io::sink()).unwrap(),
        (payload.package_bytes, payload.package_sha256.clone())
    );
    payload.key_id = WINDOWS_FIXTURE_KEY_ID.into();
    payload.sequence = sequence;
    payload.issued_at = 1000;
    payload.expires_at = 2000;
    payload.folder_distribution_approval = "APPROVED".into(); // fixture trust only
    payload.distribution_review_sha256 = digest(b"TEST ONLY: NOT AN ACTUAL DISTRIBUTION REVIEW");
    let proof = root.join(format!("real-folder-{sequence}.json"));
    fs::write(&proof, signed(payload, &key)).unwrap();
    (trust, proof, package)
}

#[test]
fn process_lifetime_session_lease_prevents_update_and_detects_tampered_support() {
    let root = tempfile::tempdir().unwrap();
    let (trust, proof, package) = application_synthetic_fixture(root.path(), 1, "1.0.2");
    let store = Store::new(root.path(), trust.clone()).unwrap();
    store
        .install_from_signed_paths(&proof, &package, 1500, |_, _| Ok(()))
        .unwrap();
    let session = store.open_session().unwrap().unwrap();
    let (paths, version) = session.verified().unwrap();
    assert_eq!(version, "1.0.2");
    let (_, next_proof, next_package) = application_synthetic_fixture(root.path(), 2, "1.0.3");
    let other = Store::new(root.path(), trust.clone()).unwrap();
    assert!(other
        .install_from_signed_paths(&next_proof, &next_package, 1500, |_, _| panic!(
            "leased install reached health"
        ))
        .is_err());
    assert!(other.rollback().is_err());
    fs::write(
        paths.yt_dlp.parent().unwrap().join("_internal/lib.dll"),
        b"LIBRARY",
    )
    .unwrap();
    assert!(session.verified().is_err());
    drop(session);
    // A new process can explicitly recover/rollback; no automatic fallback.
    assert!(other.resolve().is_err());
}

#[test]
#[ignore = "CI-only ephemeral benchmark signer; never compiled into a distributed binary"]
fn speed_demo_ephemeral_sign_and_verify() {
    let package = PathBuf::from(std::env::var_os("CDM_SPEED_SIGN_PACKAGE").unwrap());
    let seed_file = PathBuf::from(std::env::var_os("CDM_SPEED_SIGN_SEED_FILE").unwrap());
    let out = PathBuf::from(std::env::var_os("CDM_SPEED_SIGN_OUTPUT").unwrap());
    let seed: [u8; 32] = fs::read(&seed_file)
        .unwrap()
        .try_into()
        .unwrap_or_else(|_| panic!("invalid ephemeral seed length"));
    fs::remove_file(&seed_file).unwrap();
    let key = SigningKey::from_bytes(&seed);
    let public = key.verifying_key().to_bytes();
    assert_ne!(
        STANDARD.encode(public),
        "zysvJaYHVxSS5rFZ8FOdCM29HZVjmANqXE1wQG/RvcY="
    );
    assert_ne!(
        STANDARD.encode(public),
        "VmFFlBFPcTFAsUDbjFQTDJA40vvEHMe9MWfmcCCB2fw="
    );
    let key_id = "cdm-speed-demo-ephemeral";
    let trust = TrustedKeys::from_public_key_bytes([(key_id.into(), public)]).unwrap();
    let (package_bytes, package_sha256) =
        hash_reader(File::open(&package).unwrap(), MAX_PACKAGE, io::sink()).unwrap();
    let mut zip = zip::ZipArchive::new(File::open(&package).unwrap()).unwrap();
    let mut raw = Vec::new();
    zip.by_name(MANIFEST)
        .unwrap()
        .take(MAX_PROOF + 1)
        .read_to_end(&mut raw)
        .unwrap();
    assert!(raw.len() as u64 <= MAX_PROOF);
    let manifest: Manifest = serde_json::from_slice(&raw).unwrap();
    assert_eq!(manifest.files, windows_fixture_pins());
    assert_eq!(manifest.version, "1.0.2-folder-qa.1");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let payload = Payload {
        schema_version: 3,
        catalog_version: "3".into(),
        key_id: key_id.into(),
        sequence: 1,
        issued_at: now - 60,
        expires_at: now + 30 * 86400,
        minimum_cdm_version: "1.1.6".into(),
        platform: "windows-x64".into(),
        package_bytes,
        package_sha256: package_sha256.clone(),
        folder_distribution_approval: "APPROVED".into(), // BENCHMARK TEST TRUST ONLY
        distribution_review_sha256: digest(
            b"LOCAL SPEED TEST ONLY; NOT A PRODUCTION DISTRIBUTION REVIEW",
        ),
        manifest,
    };
    let proof = signed(payload, &key);
    let sandbox = tempfile::tempdir().unwrap();
    let store = Store::new(sandbox.path(), trust)
        .unwrap()
        .expect_speed_demo_inventory()
        .unwrap();
    store
        .install(&proof, &package, now, |paths, expected| {
            if cfg!(windows) {
                launch_folder_version(paths, expected)
            } else {
                Ok(())
            }
        })
        .unwrap();
    assert!(store.open_session().unwrap().unwrap().verified().is_ok());
    fs::create_dir_all(&out).unwrap();
    write_new(&out.join("speed-folder-proof.json"), &proof).unwrap();
    write_new(
        &out.join("speed-public-key.txt"),
        STANDARD.encode(public).as_bytes(),
    )
    .unwrap();
    let receipt = serde_json::json!({"benchmarkOnly":true,"productionDistributionApproved":false,
        "fixturePublicKeySha256":digest(&public),"packageSha256":package_sha256,"packageBytes":package_bytes,
        "files":143,"runtimeVersion":"2026.08.19"});
    write_new(
        &out.join("speed-proof-receipt.json"),
        &serde_json::to_vec_pretty(&receipt).unwrap(),
    )
    .unwrap();
}
