//! QA-only acquisition recipe validation. No networking, production trust,
//! source approval, signing key persistence, executable launch or installer hook.
//! The already verified Python builder performs deterministic reconstruction;
//! the existing native Store validates and installs the final signed v3 package.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use ed25519_dalek::{Signer, SigningKey};

const DOMAIN: &str = "cdm-december-acquisition-recipe-qa-v1";
const RECIPE_KEY: &str = "december-acquisition-recipe-test-only";
const PROOF_KEY: &str = "december-acquisition-proof-test-only";
const REVIEW_LABEL: &[u8] = b"DECEMBER ACQUISITION QA FIXTURE ONLY; NOT A DISTRIBUTION REVIEW";
const PENDING: &str = "PENDING_DECEMBER_SOURCE_REVIEW";
const MAX_RECIPE: usize = 64 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InputPin {
    url: String,
    bytes: u64,
    sha256: String,
}

fn pin(url: &str, bytes: u64, sha256: &str) -> InputPin {
    InputPin {
        url: url.into(),
        bytes,
        sha256: sha256.into(),
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpstreamInputs {
    source_commit: String,
    folder: InputPin,
    checksum_manifest: InputPin,
    checksum_signature: InputPin,
    publisher_key: InputPin,
    publisher_fingerprint: String,
}

fn expected_upstream() -> UpstreamInputs {
    UpstreamInputs {
        source_commit: "86991dfea6bcfd83eb25c29579026f60460aed13".into(),
        folder: pin("https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp_win.zip",
                    23_971_608, "838224680e56894d2873fad6441c29a6f52641d96f7ecfd03dd3c799be53a9d7"),
        checksum_manifest: pin("https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/SHA2-256SUMS",
                    1595, "5c7f6f4e4a3be743b9e3bbf13f46a281e8441b8d921a4c4a55d639c0849b4949"),
        checksum_signature: pin("https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/SHA2-256SUMS.sig",
                    566, "eb756259fbea358bf5f61b47b812dc03c6f00e9ebc1127f46df57fbe4ba04548"),
        publisher_key: pin("https://raw.githubusercontent.com/yt-dlp/yt-dlp/86991dfea6bcfd83eb25c29579026f60460aed13/public.key",
                    1676, "45d6b415928b5f3e228b461fa9e6d7eb56a824931c785ece00279a06c7a6d6e5"),
        publisher_fingerprint: "AC0CBBE6848D6A873464AF4E57CF65933B5A7581".into(),
    }
}

fn expected_support() -> InputPin {
    pin("https://github.com/CacaPlay/clear-download-manager/releases/download/components-47742868613-1/media-tools-1.0.1.cdmcomponent",
        88_957_291, "179cb2578997240a8d4977a9880ec8d02a5ee5543fcd0381ad7fb9b42d78bf88")
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RecipePayload {
    schema_version: u32,
    domain: String,
    key_id: String,
    proof_key_id: String,
    candidate_only: bool,
    distribution_review: String,
    sequence: u64,
    issued_at: i64,
    expires_at: i64,
    generation: String,
    upstream: UpstreamInputs,
    support_package: InputPin,
    native_proof_sha256: String,
    manifest_sha256: String,
    package_sha256: String,
    package_bytes: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecipeEnvelope {
    payload: RecipePayload,
    signature: String,
}

struct ExpectedGeneration {
    version: &'static str,
    manifest_sha256: &'static str,
    package_sha256: &'static str,
    manifest: Manifest,
}

fn expected_generation(sequence: u64) -> io::Result<ExpectedGeneration> {
    let (version, manifest_sha256, package_sha256) = match sequence {
        1 => (
            "1.0.3-folder-refresh-qa.1",
            "99fe3a467542a05d4df37e6c024ce615aedaa53111cbba7a49c7328670944a0f",
            "7ce3b81886c7e3ebc6c1276acf2dd7e04222edc3edcd09d7cfa4562834b49521",
        ),
        2 => (
            "1.0.3-folder-refresh-qa.2",
            "99e8b5e4bf94267238ebc6926e3869c0192fd08ad87bdf7bc09d08f8cb69e6f5",
            "41b60281a8d273fceff7050fb8507a346f9aac1eaa5d9d870ce699de57850bad",
        ),
        _ => return Err(invalid("unsupported test sequence")),
    };
    let evidence: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../docs/audits/media-folder-candidate/runtime-refresh-v3-qa-evidence-20270102.json"
    )).map_err(|_| invalid("pinned QA evidence"))?;
    if evidence["status"] != "QA_UNSIGNED_MEMORY_ONLY_NOT_PRODUCTION_APPROVED"
        || evidence["sourceApproval"] != false
        || evidence["signaturesGenerated"] != false
    {
        return Err(invalid("unexpected QA evidence status"));
    }
    let row = &evidence["generations"][sequence as usize - 1];
    if row["generation"] != version
        || row["manifestSha256"] != manifest_sha256
        || row["packageSha256"] != package_sha256
        || row["packageBytes"] != 202_153_083u64
        || row["byteReproduced"] != true
    {
        return Err(invalid("pinned QA generation"));
    }
    let manifest: Manifest = serde_json::from_value(row["manifest"].clone())
        .map_err(|_| invalid("pinned manifest schema"))?;
    let inv = inventory(&manifest)?;
    if manifest.version != version
        || inv.files.len() != 146
        || manifest.files.iter().map(|p| p.size).sum::<u64>() != 202_104_092
    {
        return Err(invalid("pinned native inventory"));
    }
    Ok(ExpectedGeneration {
        version,
        manifest_sha256,
        package_sha256,
        manifest,
    })
}

fn recipe_message(p: &RecipePayload) -> io::Result<Vec<u8>> {
    let mut result = DOMAIN.as_bytes().to_vec();
    result.push(0);
    result.extend(serde_json::to_vec(p).map_err(|_| invalid("recipe encoding"))?);
    Ok(result)
}

fn test_trust_only(trust: &TrustedKeys) -> bool {
    let ids: BTreeSet<_> = trust.key_ids().collect();
    ids == BTreeSet::from([RECIPE_KEY, PROOF_KEY])
}

struct VerifiedRecipe {
    payload: RecipePayload,
    proof: Vec<u8>,
}

impl VerifiedRecipe {
    fn parse(
        bytes: &[u8],
        proof: &[u8],
        trust: &TrustedKeys,
        now: i64,
        previous_sequence: u64,
    ) -> io::Result<Self> {
        if bytes.len() > MAX_RECIPE || proof.len() as u64 > MAX_PROOF || !test_trust_only(trust) {
            return Err(invalid("recipe size or test trust domain"));
        }
        let envelope: RecipeEnvelope =
            serde_json::from_slice(bytes).map_err(|_| invalid("recipe schema"))?;
        let p = &envelope.payload;
        if p.schema_version != 1
            || p.domain != DOMAIN
            || p.key_id != RECIPE_KEY
            || p.proof_key_id != PROOF_KEY
            || !p.candidate_only
            || p.distribution_review != PENDING
            || previous_sequence.checked_add(1) != Some(p.sequence)
            || p.issued_at < 0
            || p.expires_at <= p.issued_at
            || p.expires_at.saturating_sub(p.issued_at) > 90 * 86400
            || now < p.issued_at
            || now > p.expires_at
            || p.upstream != expected_upstream()
            || p.support_package != expected_support()
            || p.native_proof_sha256 != digest(proof)
        {
            return Err(invalid("recipe policy"));
        }
        trust
            .verify(RECIPE_KEY, &recipe_message(p)?, &envelope.signature)
            .map_err(|_| invalid("recipe signature"))?;
        let expected = expected_generation(p.sequence)?;
        if p.generation != expected.version
            || p.manifest_sha256 != expected.manifest_sha256
            || p.package_sha256 != expected.package_sha256
            || p.package_bytes != 202_153_083
        {
            return Err(invalid("recipe generation pin"));
        }
        let native = Verified::parse(proof, trust, Some(now))?;
        let n = &native.payload;
        if n.key_id != PROOF_KEY
            || n.sequence != p.sequence
            || n.issued_at != p.issued_at
            || n.expires_at != p.expires_at
            || n.minimum_cdm_version != "1.1.6"
            || n.package_bytes != p.package_bytes
            || n.package_sha256 != p.package_sha256
            || n.manifest != expected.manifest
            || n.distribution_review_sha256 != digest(REVIEW_LABEL)
        {
            return Err(invalid("recipe and proof mismatch"));
        }
        Ok(Self {
            payload: envelope.payload,
            proof: proof.to_vec(),
        })
    }

    // Hash-check only. No download or OpenPGP verification performed here.
    // The actual upstream signature must be verified separately; these pins
    // bind the exact signature/key/manifest, never accept a caller truth flag.
    // The Python QA builder revalidates the official ZIP and legacy package
    // against the same pins, then verifies every member and exact final zip.
    fn verify_local_inputs<'a>(
        self,
        staging: &'a tempfile::TempDir,
    ) -> io::Result<VerifiedLocalRecipe<'a>> {
        let root = staging.path();
        check_dirs(root)?;
        let p = &self.payload;
        for (name, pin) in [
            ("yt-dlp_win.zip", &p.upstream.folder),
            ("SHA2-256SUMS", &p.upstream.checksum_manifest),
            ("SHA2-256SUMS.sig", &p.upstream.checksum_signature),
            ("public.key", &p.upstream.publisher_key),
            ("media-tools-1.0.1.cdmcomponent", &p.support_package),
        ] {
            verify_file(&root.join(name), pin.bytes, &pin.sha256)?;
        }
        Ok(VerifiedLocalRecipe {
            recipe: self,
            staging,
        })
    }
}

struct VerifiedLocalRecipe<'a> {
    recipe: VerifiedRecipe,
    staging: &'a tempfile::TempDir,
}

impl VerifiedLocalRecipe<'_> {
    // Test-only handoff to the existing native Store. The Store reopens the
    // package, verifies the same descriptor hash and every entry and enforces
    // its own state/lease/sequence/health/rollback gates. No new install path.
    // Only a dedicated ignored Windows QA test may run this with real software.
    fn install_verified_reconstruction(
        &self,
        store: &Store,
        now: i64,
        health: impl FnOnce(&Paths, &str) -> io::Result<()>,
    ) -> io::Result<()> {
        let p = &self.recipe.payload;
        let expected_store = self
            .staging
            .path()
            .join("component-store")
            .join("media-tools-v3");
        if store.root != expected_store {
            return Err(invalid("recipe store outside disposable fixture"));
        }
        let package = self.staging.path().join("candidate").join(format!(
            "media-tools-{}.unsigned.cdmcomponent",
            p.generation
        ));
        if !test_trust_only(&store.trust) || now < p.issued_at || now > p.expires_at {
            return Err(invalid("expired recipe or wrong test store"));
        }
        let mut package_file = open_verified_file(&package, p.package_bytes, &p.package_sha256)?;
        // Pin raw manifest bytes using the same hashed file descriptor.
        package_file.rewind()?;
        let mut zip =
            zip::ZipArchive::new(package_file).map_err(|_| invalid("recipe package archive"))?;
        let mut entry = zip
            .by_name(MANIFEST)
            .map_err(|_| invalid("recipe manifest absent"))?;
        if entry.size() > MAX_PROOF || entry.encrypted() || !entry.is_file() {
            return Err(invalid("recipe manifest bounds"));
        }
        let mut raw = Vec::new();
        entry.by_ref().take(MAX_PROOF + 1).read_to_end(&mut raw)?;
        if raw.len() as u64 > MAX_PROOF || digest(&raw) != p.manifest_sha256 {
            return Err(invalid("recipe manifest digest"));
        }
        drop(entry);
        drop(zip);
        store.install(&self.recipe.proof, &package, now, health)
    }
}

fn verify_file(path: &Path, bytes: u64, sha256: &str) -> io::Result<()> {
    open_verified_file(path, bytes, sha256).map(|_| ())
}

fn open_verified_file(path: &Path, bytes: u64, sha256: &str) -> io::Result<File> {
    if !path.is_absolute() || bytes == 0 || bytes > MAX_PACKAGE || !valid_hash(sha256) {
        return Err(invalid("recipe file bounds"));
    }
    check_dirs(path.parent().ok_or_else(|| invalid("recipe file parent"))?)?;
    if metadata(path, false)?.len() != bytes {
        return Err(invalid("recipe file size"));
    }
    let mut file = File::open(path)?;
    if hash_reader(&mut file, bytes, io::sink())? != (bytes, sha256.into()) {
        return Err(invalid("recipe file digest"));
    }
    Ok(file)
}

fn test_keys() -> (SigningKey, SigningKey, TrustedKeys) {
    // Public fixture seeds used only by pure unit tests, never persisted or
    // accepted by the application. Real ignored QA uses fresh ephemeral keys.
    let recipe = SigningKey::from_bytes(&[0x63; 32]);
    let proof = SigningKey::from_bytes(&[0x64; 32]);
    let trust = TrustedKeys::from_public_key_bytes([
        (RECIPE_KEY.into(), recipe.verifying_key().to_bytes()),
        (PROOF_KEY.into(), proof.verifying_key().to_bytes()),
    ])
    .unwrap();
    (recipe, proof, trust)
}

fn sign_recipe(p: RecipePayload, key: &SigningKey) -> Vec<u8> {
    let signature = STANDARD.encode(key.sign(&recipe_message(&p).unwrap()).to_bytes());
    serde_json::to_vec(&RecipeEnvelope {
        payload: p,
        signature,
    })
    .unwrap()
}

fn sign_proof(p: Payload, key: &SigningKey) -> Vec<u8> {
    let signature = STANDARD.encode(key.sign(&serde_json::to_vec(&p).unwrap()).to_bytes());
    serde_json::to_vec(&Envelope {
        payload: p,
        signature,
    })
    .unwrap()
}

fn fixture(sequence: u64, proof_key: &SigningKey) -> (RecipePayload, Vec<u8>) {
    let e = expected_generation(sequence).unwrap();
    let proof = sign_proof(
        Payload {
            schema_version: 3,
            catalog_version: "3".into(),
            key_id: PROOF_KEY.into(),
            sequence,
            issued_at: 1000,
            expires_at: 2000,
            minimum_cdm_version: "1.1.6".into(),
            platform: "windows-x64".into(),
            package_bytes: 202_153_083,
            package_sha256: e.package_sha256.into(),
            folder_distribution_approval: "APPROVED".into(),
            distribution_review_sha256: digest(REVIEW_LABEL),
            manifest: e.manifest,
        },
        proof_key,
    );
    let recipe = RecipePayload {
        schema_version: 1,
        domain: DOMAIN.into(),
        key_id: RECIPE_KEY.into(),
        proof_key_id: PROOF_KEY.into(),
        candidate_only: true,
        distribution_review: PENDING.into(),
        sequence,
        issued_at: 1000,
        expires_at: 2000,
        generation: e.version.into(),
        upstream: expected_upstream(),
        support_package: expected_support(),
        native_proof_sha256: digest(&proof),
        manifest_sha256: e.manifest_sha256.into(),
        package_sha256: e.package_sha256.into(),
        package_bytes: 202_153_083,
    };
    (recipe, proof)
}

#[test]
fn signed_exact_two_generation_recipe_accepts_only_qa_domain() {
    let (rk, pk, trust) = test_keys();
    for sequence in [1, 2] {
        let (p, proof) = fixture(sequence, &pk);
        let raw = sign_recipe(p, &rk);
        let recipe = VerifiedRecipe::parse(&raw, &proof, &trust, 1500, sequence - 1).unwrap();
        assert_eq!(recipe.payload.sequence, sequence);
        assert!(
            VerifiedRecipe::parse(&raw, &proof, &TrustedKeys::empty(), 1500, sequence - 1).is_err()
        );
        assert!(VerifiedRecipe::parse(&raw, &proof, &trust, 1500, sequence).is_err());
        assert!(VerifiedRecipe::parse(&raw, &proof, &trust, 999, sequence - 1).is_err());
        assert!(VerifiedRecipe::parse(&raw, &proof, &trust, 2001, sequence - 1).is_err());
    }
}

#[test]
fn independently_signed_bad_urls_hashes_versions_reviews_and_sequence_fail() {
    let (rk, pk, trust) = test_keys();
    let (p, proof) = fixture(1, &pk);
    let mut bad = Vec::new();
    let mut v = p.clone();
    v.upstream.folder.url = "https://github.com.evil.invalid/yt-dlp_win.zip".into();
    bad.push(v);
    let mut v = p.clone();
    v.upstream.folder.url += "?changed=1";
    bad.push(v);
    let mut v = p.clone();
    v.upstream.folder.sha256 = "0".repeat(64);
    bad.push(v);
    let mut v = p.clone();
    v.upstream.folder.bytes += 1;
    bad.push(v);
    let mut v = p.clone();
    v.upstream.checksum_signature.sha256 = "0".repeat(64);
    bad.push(v);
    let mut v = p.clone();
    v.upstream.publisher_fingerprint = "0".repeat(40);
    bad.push(v);
    let mut v = p.clone();
    v.support_package.sha256 = "0".repeat(64);
    bad.push(v);
    let mut v = p.clone();
    v.distribution_review = "APPROVED".into();
    bad.push(v);
    let mut v = p.clone();
    v.candidate_only = false;
    bad.push(v);
    let mut v = p.clone();
    v.sequence = 2;
    bad.push(v);
    let mut v = p.clone();
    v.generation = "1.0.3-folder-refresh-qa.2".into();
    bad.push(v);
    let mut v = p.clone();
    v.package_sha256 = "0".repeat(64);
    bad.push(v);
    let mut v = p.clone();
    v.manifest_sha256 = "0".repeat(64);
    bad.push(v);
    for v in bad {
        assert!(VerifiedRecipe::parse(&sign_recipe(v, &rk), &proof, &trust, 1500, 0).is_err());
    }
}

#[test]
fn proof_swap_wrong_signers_and_wrong_native_manifest_fail_even_when_signed() {
    let (rk, pk, trust) = test_keys();
    let (p, proof) = fixture(1, &pk);
    let (_, other_proof) = fixture(2, &pk);
    assert!(
        VerifiedRecipe::parse(&sign_recipe(p.clone(), &rk), &other_proof, &trust, 1500, 0).is_err()
    );
    assert!(VerifiedRecipe::parse(&sign_recipe(p.clone(), &pk), &proof, &trust, 1500, 0).is_err());
    let mut n: Envelope = serde_json::from_slice(&proof).unwrap();
    n.payload.manifest.files[0].sha256 = "0".repeat(64);
    let wrong = sign_proof(n.payload, &pk);
    let mut r = p;
    r.native_proof_sha256 = digest(&wrong);
    assert!(VerifiedRecipe::parse(&sign_recipe(r, &rk), &wrong, &trust, 1500, 0).is_err());
    let (p, proof) = fixture(1, &pk);
    let mut n: Envelope = serde_json::from_slice(&proof).unwrap();
    n.payload.distribution_review_sha256 = "a".repeat(64);
    let wrong = sign_proof(n.payload, &pk);
    let mut r = p;
    r.native_proof_sha256 = digest(&wrong);
    assert!(VerifiedRecipe::parse(&sign_recipe(r, &rk), &wrong, &trust, 1500, 0).is_err());
}

#[test]
fn ambiguous_json_oversized_recipe_and_missing_or_wrong_file_are_rejected() {
    let (rk, pk, trust) = test_keys();
    let (p, proof) = fixture(1, &pk);
    let raw = String::from_utf8(sign_recipe(p, &rk)).unwrap();
    let duplicate = raw.replace(
        "\"schemaVersion\":1",
        "\"schemaVersion\":1,\"schemaVersion\":1",
    );
    assert!(VerifiedRecipe::parse(duplicate.as_bytes(), &proof, &trust, 1500, 0).is_err());
    assert!(VerifiedRecipe::parse(&vec![b'x'; MAX_RECIPE + 1], &proof, &trust, 1500, 0).is_err());
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("synthetic");
    fs::write(&path, b"test").unwrap();
    assert!(verify_file(&path, 4, &digest(b"test")).is_ok());
    assert!(verify_file(&path, 4, &digest(b"xxxx")).is_err());
    assert!(verify_file(&path, 3, &digest(b"test")).is_err());
    assert!(verify_file(&temp.path().join("missing"), 4, &digest(b"test")).is_err());
    assert!(verify_file(Path::new("relative"), 4, &digest(b"test")).is_err());
    let (p, proof) = fixture(1, &pk);
    let recipe = VerifiedRecipe::parse(&sign_recipe(p, &rk), &proof, &trust, 1500, 0).unwrap();
    assert!(recipe.verify_local_inputs(&temp).is_err());
}
