//! A direct-acquisition contract, separate from the installed native proof.
//! Production wiring must supply an independently reviewed, compiled policy;
//! this module does not create trust roots or approve distribution.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

const DOMAIN: &[u8] = b"cdm-media-direct-acquisition-v1\0";
const MAX_RECIPE: usize = 16 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Asset {
    url: String,
    bytes: u64,
    sha256: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Inputs {
    source_commit: String,
    publisher_fingerprint: String,
    attestation_sha256: String,
    folder: Asset,
    support: Asset,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Recipe {
    schema_version: u32,
    key_id: String,
    native_proof_sha256: String,
    review_sha256: String,
    inputs: Inputs,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SignedRecipe {
    payload: Recipe,
    signature: String,
}

/// This is a release-engineering policy, never data parsed from the network
/// or selected in user preferences. No approved production policy exists yet.
struct ReviewedPolicy {
    recipe_key_id: String,
    native_key_id: String,
    review_sha256: String,
    inputs: Inputs,
}

fn production_policy() -> Option<ReviewedPolicy> {
    // Deliberately closed until source/notice and upstream signature
    // attestation review are approved, with the two public trust anchors.
    None
}

fn message(recipe: &Recipe) -> io::Result<Vec<u8>> {
    let mut bytes = DOMAIN.to_vec();
    bytes.extend(serde_json::to_vec(recipe).map_err(|_| invalid("recipe encoding"))?);
    Ok(bytes)
}
fn check_cancelled(cancelled: &AtomicBool) -> io::Result<()> {
    if cancelled.load(Ordering::Acquire) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "acquisition cancelled",
        ));
    }
    Ok(())
}

fn exact_file(path: &Path, asset: &Asset, cancelled: &AtomicBool) -> io::Result<File> {
    check_dirs(path.parent().ok_or_else(|| invalid("input parent"))?)?;
    if asset.bytes == 0
        || asset.bytes > MAX_PACKAGE
        || !valid_hash(&asset.sha256)
        || metadata(path, false)?.len() != asset.bytes
    {
        return Err(invalid("acquisition input size or pin"));
    }
    let mut file = File::open(path)?;
    if hash_reader(
        super::reconstruct::CheckedRead {
            inner: &mut file,
            check: || check_cancelled(cancelled),
        },
        asset.bytes,
        io::sink(),
    )? != (asset.bytes, asset.sha256.clone())
    {
        return Err(invalid("acquisition input digest"));
    }
    file.rewind()?;
    Ok(file)
}

/// The caller may fetch only these two reviewed software inputs. Network
/// callbacks must use fixed trusted endpoints, never recipe-provided URLs.
#[derive(Clone, Copy)]
pub(crate) enum DirectInput {
    PublisherFolder,
    LegacySupport,
}

impl Store {
    /// Future production entry point. No network request or local mutation is
    /// possible until a distribution-reviewed policy is embedded in the app.
    pub(crate) fn install_from_reviewed_direct_recipe(
        &self,
        recipe: &[u8],
        proof: &[u8],
        now: i64,
        cancelled: &AtomicBool,
        fetch: impl FnMut(DirectInput, &Path) -> io::Result<()>,
        health: impl FnOnce(&Paths, &str) -> io::Result<()>,
    ) -> io::Result<()> {
        let policy =
            production_policy().ok_or_else(|| invalid("direct distribution review pending"))?;
        Authorized::parse(recipe, proof, &policy, &self.trust, now)?
            .acquire(self, now, cancelled, fetch, health)
    }
}

struct Authorized {
    native: Verified,
    inputs: Inputs,
}
impl Authorized {
    fn parse(
        recipe: &[u8],
        proof: &[u8],
        policy: &ReviewedPolicy,
        trust: &TrustedKeys,
        now: i64,
    ) -> io::Result<Self> {
        if recipe.len() > MAX_RECIPE
            || proof.len() as u64 > MAX_PROOF
            || policy.recipe_key_id == policy.native_key_id
            || !valid_hash(&policy.review_sha256)
            || !valid_hash(&policy.inputs.attestation_sha256)
        {
            return Err(invalid("direct acquisition policy"));
        }
        let signed: SignedRecipe =
            serde_json::from_slice(recipe).map_err(|_| invalid("recipe schema"))?;
        let p = signed.payload;
        if p.schema_version != 1
            || p.key_id != policy.recipe_key_id
            || p.native_proof_sha256 != digest(proof)
            || p.review_sha256 != policy.review_sha256
            || p.inputs != policy.inputs
        {
            return Err(invalid("recipe differs from reviewed policy"));
        }
        trust
            .verify(&p.key_id, &message(&p)?, &signed.signature)
            .map_err(|_| invalid("recipe signature"))?;
        let native = Verified::parse(proof, trust, Some(now))?;
        if native.payload.key_id != policy.native_key_id
            || native.payload.distribution_review_sha256 != p.review_sha256
        {
            return Err(invalid("acquisition native proof mismatch"));
        }
        Ok(Self {
            native,
            inputs: p.inputs,
        })
    }

    fn acquire(
        self,
        store: &Store,
        now: i64,
        cancelled: &AtomicBool,
        mut fetch: impl FnMut(DirectInput, &Path) -> io::Result<()>,
        health: impl FnOnce(&Paths, &str) -> io::Result<()>,
    ) -> io::Result<()> {
        check_cancelled(cancelled)?;
        self.preflight(store, true)?;
        let staging = tempfile::Builder::new()
            .prefix("direct-acquisition-")
            .tempdir_in(&store.root)?;
        let folder = staging.path().join("yt-dlp_win.zip");
        let support = staging.path().join("support.cdmcomponent");
        fetch(DirectInput::PublisherFolder, &folder)?;
        check_cancelled(cancelled)?;
        fetch(DirectInput::LegacySupport, &support)?;
        check_cancelled(cancelled)?;
        self.install(store, &folder, &support, now, cancelled, health)
    }

    fn preflight(&self, store: &Store, include_downloads: bool) -> io::Result<()> {
        // Reject stale/downgraded proof before doing work. Store::install
        // independently checks again under its process-wide exclusive lock.
        {
            let _lock = store.lock()?;
            if let Some(old) = store.state()? {
                if digest(&self.native.proof) == old.active.proof_sha256 {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "acquisition already active",
                    ));
                }
                if self.native.payload.sequence < old.sequence
                    || (self.native.payload.sequence == old.sequence
                        && digest(&self.native.proof) != old.highest_proof_sha256)
                    || version(&self.native.payload.manifest.version)?
                        < version(&old.highest_version)?
                {
                    return Err(invalid("acquisition replay or downgrade"));
                }
            }
        }
        let expanded = self
            .native
            .payload
            .manifest
            .files
            .iter()
            .map(|p| p.size)
            .sum::<u64>();
        let input_bytes = if include_downloads {
            self.inputs
                .folder
                .bytes
                .checked_add(self.inputs.support.bytes)
                .ok_or_else(|| invalid("acquisition download size"))?
        } else {
            0
        };
        let needed = expanded
            .checked_add(self.native.payload.package_bytes)
            .and_then(|v| v.checked_add(input_bytes))
            .and_then(|v| v.checked_add(4 * 1024 * 1024))
            .ok_or_else(|| invalid("acquisition disk size"))?;
        if fs2::available_space(&store.root)? < needed {
            return Err(io::Error::other("insufficient disk space for acquisition"));
        }
        Ok(())
    }

    fn install(
        self,
        store: &Store,
        folder: &Path,
        support: &Path,
        now: i64,
        cancelled: &AtomicBool,
        health: impl FnOnce(&Paths, &str) -> io::Result<()>,
    ) -> io::Result<()> {
        check_cancelled(cancelled)?;
        self.preflight(store, false)?;
        let folder = exact_file(folder, &self.inputs.folder, cancelled)?;
        let support = exact_file(support, &self.inputs.support, cancelled)?;
        let mut package = tempfile::NamedTempFile::new_in(&store.root)?;
        super::reconstruct::assemble_with_cancel(
            &folder,
            &support,
            &self.native.payload.manifest,
            package.as_file_mut(),
            || check_cancelled(cancelled),
        )?;
        check_cancelled(cancelled)?;
        // Close the write handle before Store opens the same private path,
        // especially on Windows. TempPath owns cleanup on all exit paths.
        let package = package.into_temp_path();
        store.install_with_commit_guard(
            &self.native.proof,
            &package,
            now,
            |paths, expected| {
                check_cancelled(cancelled)?;
                health(paths, expected)
            },
            || {
                check_cancelled(cancelled)?;
                if store
                    .state()?
                    .is_some_and(|s| s.active.proof_sha256 == digest(&self.native.proof))
                {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "acquisition already active",
                    ));
                }
                Ok(())
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use ed25519_dalek::{Signer, SigningKey};

    struct Fixture {
        root: tempfile::TempDir,
        folder: PathBuf,
        support: PathBuf,
        manifest: Manifest,
        policy: ReviewedPolicy,
        trust: TrustedKeys,
        recipe_key: SigningKey,
        native_key: SigningKey,
    }
    fn archive(path: &Path, entries: &[(&str, &[u8])]) -> Asset {
        let mut z = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, data) in entries {
            z.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
        let bytes = fs::read(path).unwrap();
        Asset {
            url: "https://example.invalid/test-only".into(),
            bytes: bytes.len() as u64,
            sha256: digest(&bytes),
        }
    }
    fn trust() -> (SigningKey, SigningKey, TrustedKeys) {
        // Isolated synthetic fixture key material; never a production key.
        let r = SigningKey::from_bytes(&[0x81; 32]);
        let n = SigningKey::from_bytes(&[0x82; 32]);
        let t = TrustedKeys::from_public_key_bytes([
            ("test-recipe".into(), r.verifying_key().to_bytes()),
            ("test-native".into(), n.verifying_key().to_bytes()),
        ])
        .unwrap();
        (r, n, t)
    }
    fn sign(p: Recipe, key: &SigningKey) -> Vec<u8> {
        let signature = STANDARD.encode(key.sign(&message(&p).unwrap()).to_bytes());
        serde_json::to_vec(&SignedRecipe {
            payload: p,
            signature,
        })
        .unwrap()
    }
    fn fixture() -> Fixture {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("folder.zip");
        let support = root.path().join("support.zip");
        let new = [
            ("yt-dlp.exe", b"new".as_slice()),
            ("_internal/lib.dll", b"lib".as_slice()),
        ];
        let old = [
            ("deno.exe", b"deno".as_slice()),
            ("ffmpeg.exe", b"ffmpeg".as_slice()),
            ("ffprobe.exe", b"ffprobe".as_slice()),
            ("yt-dlp.exe", b"old".as_slice()),
            ("component.json", b"{}".as_slice()),
        ];
        let inputs = Inputs {
            source_commit: "1".repeat(40),
            publisher_fingerprint: "2".repeat(40),
            attestation_sha256: "3".repeat(64),
            folder: archive(&folder, &new),
            support: archive(&support, &old),
        };
        let pins = new
            .iter()
            .map(|(n, b)| (format!("yt-dlp/{n}"), *b))
            .chain(old[..3].iter().map(|(n, b)| (n.to_string(), *b)))
            .map(|(name, b)| Pin {
                name,
                version: "2026.12.12".into(),
                size: b.len() as u64,
                sha256: digest(b),
            })
            .collect();
        let manifest = Manifest {
            schema_version: 2,
            layout: "yt-dlp-onedir".into(),
            version: "1.0.3".into(),
            files: pins,
        };
        let (recipe_key, native_key, trust) = trust();
        let policy = ReviewedPolicy {
            recipe_key_id: "test-recipe".into(),
            native_key_id: "test-native".into(),
            review_sha256: digest(b"fixture review, NOT production approval"),
            inputs,
        };
        Fixture {
            root,
            folder,
            support,
            manifest,
            policy,
            trust,
            recipe_key,
            native_key,
        }
    }
    impl Fixture {
        fn proof(&self, sequence: u64) -> (Recipe, Vec<u8>) {
            let mut manifest = self.manifest.clone();
            manifest.version = format!("1.0.{sequence}");
            let mut f = tempfile::tempfile().unwrap();
            super::super::reconstruct::assemble(
                &File::open(&self.folder).unwrap(),
                &File::open(&self.support).unwrap(),
                &manifest,
                &mut f,
            )
            .unwrap();
            f.rewind().unwrap();
            let (package_bytes, package_sha256) = hash_reader(f, MAX_PACKAGE, io::sink()).unwrap();
            let payload = Payload {
                schema_version: 3,
                catalog_version: "3".into(),
                key_id: self.policy.native_key_id.clone(),
                sequence,
                issued_at: 1000,
                expires_at: 2000,
                minimum_cdm_version: "1.1.6".into(),
                platform: "windows-x64".into(),
                package_bytes,
                package_sha256,
                folder_distribution_approval: "APPROVED".into(),
                distribution_review_sha256: self.policy.review_sha256.clone(),
                manifest,
            };
            let signature = STANDARD.encode(
                self.native_key
                    .sign(&serde_json::to_vec(&payload).unwrap())
                    .to_bytes(),
            );
            let proof = serde_json::to_vec(&Envelope { payload, signature }).unwrap();
            let recipe = Recipe {
                schema_version: 1,
                key_id: self.policy.recipe_key_id.clone(),
                native_proof_sha256: digest(&proof),
                review_sha256: self.policy.review_sha256.clone(),
                inputs: self.policy.inputs.clone(),
            };
            (recipe, proof)
        }
        fn install(
            &self,
            seq: u64,
            store: &Store,
            cancelled: &AtomicBool,
            health: impl FnOnce(&Paths, &str) -> io::Result<()>,
        ) -> io::Result<()> {
            let (recipe, proof) = self.proof(seq);
            Authorized::parse(
                &sign(recipe, &self.recipe_key),
                &proof,
                &self.policy,
                &self.trust,
                1500,
            )?
            .install(store, &self.folder, &self.support, 1500, cancelled, health)
        }
    }
    #[test]
    fn late_cancellation_keeps_existing_generation() {
        let f = fixture();
        let store = Store::new(f.root.path(), f.trust.clone()).unwrap();
        let cancel = AtomicBool::new(false);
        f.install(1, &store, &cancel, |_, _| Ok(())).unwrap();
        let before = store.state().unwrap().unwrap();
        assert!(f
            .install(2, &store, &cancel, |_, _| {
                cancel.store(true, Ordering::Release);
                Ok(())
            })
            .is_err());
        assert!(store.state().unwrap().unwrap() == before);
    }
    #[test]
    fn signed_contract_and_activation_fail_closed() {
        assert!(production_policy().is_none());
        let f = fixture();
        let (recipe, proof) = f.proof(1);
        let mut modified = recipe.clone();
        modified.inputs.folder.url = "https://other.invalid/asset".into();
        assert!(Authorized::parse(
            &sign(modified, &f.recipe_key),
            &proof,
            &f.policy,
            &f.trust,
            1500
        )
        .is_err());
        assert!(Authorized::parse(
            &sign(recipe.clone(), &f.native_key),
            &proof,
            &f.policy,
            &f.trust,
            1500
        )
        .is_err());
        assert!(Authorized::parse(
            &sign(recipe.clone(), &f.recipe_key),
            &proof,
            &f.policy,
            &f.trust,
            2001
        )
        .is_err());
        let (_, different) = f.proof(2);
        assert!(Authorized::parse(
            &sign(recipe.clone(), &f.recipe_key),
            &different,
            &f.policy,
            &f.trust,
            1500
        )
        .is_err());
        let store = Store::new(f.root.path(), f.trust.clone()).unwrap();
        let cancel = AtomicBool::new(false);
        assert!(store
            .install_from_reviewed_direct_recipe(
                &sign(recipe.clone(), &f.recipe_key),
                &proof,
                1500,
                &cancel,
                |_, _| panic!("unapproved production acquisition attempted network"),
                |_, _| panic!("unapproved production acquisition attempted execution")
            )
            .is_err());
        let direct = Authorized::parse(
            &sign(recipe.clone(), &f.recipe_key),
            &proof,
            &f.policy,
            &f.trust,
            1500,
        )
        .unwrap();
        direct
            .acquire(
                &store,
                1500,
                &cancel,
                |kind, dst| {
                    let source = match kind {
                        DirectInput::PublisherFolder => &f.folder,
                        DirectInput::LegacySupport => &f.support,
                    };
                    fs::copy(source, dst)?;
                    Ok(())
                },
                |paths, expected| {
                    assert_eq!(fs::read(&paths.yt_dlp).unwrap(), b"new");
                    assert_eq!(expected, "2026.12.12");
                    Ok(())
                },
            )
            .unwrap();
        assert!(!fs::read_dir(&store.root).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("direct-acquisition-")));

        assert!(f
            .install(1, &store, &cancel, |_, _| panic!(
                "must not reinstall active proof"
            ))
            .is_err());
        let before = store.state().unwrap().unwrap();
        assert!(f
            .install(2, &store, &cancel, |_, _| Err(invalid("health rejected")))
            .is_err());
        assert!(store.state().unwrap().unwrap() == before);
        let (recipe, proof) = f.proof(2);
        let mut corrupted = fs::read(&f.folder).unwrap();
        corrupted[0] ^= 1;
        fs::write(&f.folder, corrupted).unwrap();
        let verified = Authorized::parse(
            &sign(recipe, &f.recipe_key),
            &proof,
            &f.policy,
            &f.trust,
            1500,
        )
        .unwrap();
        assert!(verified
            .install(&store, &f.folder, &f.support, 1500, &cancel, |_, _| panic!(
                "must not execute altered archive"
            ))
            .is_err());
        assert!(store.state().unwrap().unwrap() == before);
    }
}

#[cfg(test)]
#[test]
#[ignore = "real official software QA only; never exports signing keys or binaries"]
fn real_december_direct_install() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use ed25519_dalek::{Signer, SigningKey};
    fn ephemeral(name: &str) -> SigningKey {
        let raw = STANDARD
            .decode(std::env::var(name).expect("ephemeral QA seed"))
            .unwrap();
        SigningKey::from_bytes(&raw.try_into().expect("32-byte ephemeral QA seed"))
    }
    let folder =
        PathBuf::from(std::env::var_os("CDM_DIRECT_FOLDER").expect("official pinned folder"));
    let support =
        PathBuf::from(std::env::var_os("CDM_DIRECT_SUPPORT").expect("official pinned support"));
    let root = tempfile::tempdir().unwrap();
    let recipe_key = ephemeral("CDM_DIRECT_QA_RECIPE_SEED");
    let native_key = ephemeral("CDM_DIRECT_QA_NATIVE_SEED");
    assert_ne!(recipe_key.verifying_key(), native_key.verifying_key());
    let trust = TrustedKeys::from_public_key_bytes([
        (
            "direct-real-qa-recipe".into(),
            recipe_key.verifying_key().to_bytes(),
        ),
        (
            "direct-real-qa-native".into(),
            native_key.verifying_key().to_bytes(),
        ),
    ])
    .unwrap();
    let evidence:serde_json::Value=serde_json::from_str(include_str!("../../../../docs/audits/media-folder-candidate/runtime-refresh-v3-qa-evidence-20270102.json")).unwrap();
    let manifest: Manifest =
        serde_json::from_value(evidence["generations"][0]["manifest"].clone()).unwrap();
    let policy=ReviewedPolicy{
        recipe_key_id:"direct-real-qa-recipe".into(),
        native_key_id:"direct-real-qa-native".into(),
        review_sha256:digest(b"QA isolated only; NOT A DISTRIBUTION REVIEW"),
        inputs:Inputs {
            source_commit:"86991dfea6bcfd83eb25c29579026f60460aed13".into(),
            publisher_fingerprint:"AC0CBBE6848D6A873464AF4E57CF65933B5A7581".into(),
            attestation_sha256:digest(b"QA fixture attestation only; actual GPG evidence remains independent"),
            folder:Asset{url:"https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp_win.zip".into(),bytes:23_971_608,sha256:"838224680e56894d2873fad6441c29a6f52641d96f7ecfd03dd3c799be53a9d7".into()},
            support:Asset{url:"https://github.com/CacaPlay/clear-download-manager/releases/download/components-47742868613-1/media-tools-1.0.1.cdmcomponent".into(),bytes:88_957_291,sha256:"179cb2578997240a8d4977a9880ec8d02a5ee5543fcd0381ad7fb9b42d78bf88".into()}
        }
    };
    // Hash computed by native reconstruction from the exact immutable inputs
    // twice on Linux, not the different Python fixture format.
    let native = Payload {
        schema_version: 3,
        catalog_version: "3".into(),
        key_id: policy.native_key_id.clone(),
        sequence: 1,
        issued_at: 1000,
        expires_at: 2000,
        minimum_cdm_version: "1.1.6".into(),
        platform: "windows-x64".into(),
        package_bytes: 202_153_083,
        package_sha256: "d5c323b1f01bbbd9aa8e65cfd80baf18a06ebf1e66dd3861457fab1c4d8d8512".into(),
        folder_distribution_approval: "APPROVED".into(),
        distribution_review_sha256: policy.review_sha256.clone(),
        manifest,
    };
    let signature = STANDARD.encode(
        native_key
            .sign(&serde_json::to_vec(&native).unwrap())
            .to_bytes(),
    );
    let proof = serde_json::to_vec(&Envelope {
        payload: native,
        signature,
    })
    .unwrap();
    let recipe = Recipe {
        schema_version: 1,
        key_id: policy.recipe_key_id.clone(),
        native_proof_sha256: digest(&proof),
        review_sha256: policy.review_sha256.clone(),
        inputs: policy.inputs.clone(),
    };
    let signature = STANDARD.encode(recipe_key.sign(&message(&recipe).unwrap()).to_bytes());
    let recipe = serde_json::to_vec(&SignedRecipe {
        payload: recipe,
        signature,
    })
    .unwrap();
    let store = Store::new(root.path(), trust.clone()).unwrap();
    Authorized::parse(&recipe, &proof, &policy, &trust, 1500)
        .unwrap()
        .install(
            &store,
            &folder,
            &support,
            1500,
            &AtomicBool::new(false),
            |paths, expected| {
                assert_eq!(expected, "2026.12.12");
                #[cfg(windows)]
                {
                    let output = std::process::Command::new(&paths.yt_dlp)
                        .args(["--ignore-config", "--no-plugin-dirs", "--version"])
                        .current_dir(root.path())
                        .env_remove("PYTHONPATH")
                        .env_remove("PYTHONHOME")
                        .output()?;
                    if !output.status.success()
                        || String::from_utf8_lossy(&output.stdout).trim() != expected
                    {
                        return Err(invalid("actual December yt-dlp version"));
                    }
                }
                assert!(paths.ffmpeg.is_file() && paths.ffprobe.is_file() && paths.deno.is_file());
                Ok(())
            },
        )
        .unwrap();
    let session = Store::new(root.path(), trust)
        .unwrap()
        .open_session()
        .unwrap()
        .unwrap();
    let (paths, generation) = session.verified().unwrap();
    assert!(paths.yt_dlp.is_file());
    assert_eq!(generation, "1.0.3-folder-refresh-qa.1");
    assert!(production_policy().is_none());
    println!("DIRECT_ACQUISITION_REAL_QA_VERIFIED: exact signed native reconstruction, file inventory and reopen; windowsVersionExecuted={}; candidateOnly=true productionDistributionApproved=false",cfg!(windows));
}
