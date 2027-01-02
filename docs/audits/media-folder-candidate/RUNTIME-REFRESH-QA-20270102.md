# Upstream runtime refresh: isolated Windows QA staging

This is a source-only companion to [the distribution review](RUNTIME-REFRESH-20270102.md). It runs no app build and installs nothing. It can be added as a preliminary step in the consolidated Windows QA job; **do not create a parallel expensive CI job**. It must run only with maintainer-approved QA execution of the exact official inputs, not production distribution approval.

## Fast exact-runtime smoke (before app compilation)

Download the two assets from the exact immutable upstream stable release into runner temp; use the exact legacy MediaTools package from the existing integrated workflow solely for FFmpeg/FFprobe/Deno. Use an installed trusted GPG executable; the helper checks the exact key, signed checksum manifest and signature against pinned hashes, shows the exact publisher fingerprint and dearmors the key into a disposable explicit keyring without import/agent, then validates the signature with gpgv (or equivalent GPG using only that keyring) and compares both asset hashes. Independent publisher-key trust remains a separate maintainer gate. No binaries or test profiles should be uploaded as artifacts.

```powershell
$inputs = Join-Path $env:RUNNER_TEMP 'media-refresh-inputs'
New-Item -ItemType Directory $inputs -ErrorAction Stop
$exe = Join-Path $inputs 'yt-dlp.exe'
$zip = Join-Path $inputs 'yt-dlp_win.zip'
curl.exe --fail --location --retry 2 --max-time 180 --output $exe 'https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.exe'
if ($LASTEXITCODE -ne 0) { throw 'standalone fetch failed' }
curl.exe --fail --location --retry 2 --max-time 180 --output $zip 'https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp_win.zip'
if ($LASTEXITCODE -ne 0) { throw 'folder fetch failed' }
$key = Join-Path $inputs 'public.key'
$sums = Join-Path $inputs 'SHA2-256SUMS'
$sig = Join-Path $inputs 'SHA2-256SUMS.sig'
curl.exe --fail --location --retry 2 --max-time 180 --output $key 'https://raw.githubusercontent.com/yt-dlp/yt-dlp/86991dfea6bcfd83eb25c29579026f60460aed13/public.key'
if ($LASTEXITCODE -ne 0) { throw 'key fetch failed' }
curl.exe --fail --location --retry 2 --max-time 180 --output $sums 'https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/SHA2-256SUMS'
if ($LASTEXITCODE -ne 0) { throw 'checksums fetch failed' }
curl.exe --fail --location --retry 2 --max-time 180 --output $sig 'https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/SHA2-256SUMS.sig'
if ($LASTEXITCODE -ne 0) { throw 'signature fetch failed' }
$gpg = (Get-Command gpg.exe -ErrorAction Stop).Source
# Set $legacy using the existing integrated workflow's exact legacy download step.
python -B -W error::ResourceWarning scripts/validation/runtime-refresh-windows-qa.test.py -v
if ($LASTEXITCODE -ne 0) { throw 'runtime refresh source QA failed' }
python -B -W error::ResourceWarning scripts/validation/runtime-refresh-windows-qa.py --standalone $exe --official-zip $zip --legacy-package $legacy --publisher-key $key --checksum-manifest $sums --checksum-signature $sig --gpg $gpg --repetitions 5
if ($LASTEXITCODE -ne 0) { throw 'runtime refresh QA failed' }
```

The helper pins the entire research evidence file and both official software assets, reuses existing archive path/type/size/hash validation, and validates the prior legacy catalog/package before copying only three supporting tools. It extracts into a new temporary private profile, executes both layouts with sanitized environment and no plugins/config/cache/remote components, serves the existing small repository-authored silent test-pattern MP4 over loopback, pinned to its exact SHA-256 as in prepare-exact-media-fixture.py, checks metadata, downloads the fixture and compares its bytes, runs FFprobe and verifies Deno/FFmpeg version strings. Alternating order, five paired launches provide descriptive medians for startup and metadata only. This is not a real YouTube/search benchmark, an OS cold boot measurement, an actual CDM runtime integration test or proof of new backend security. The helper does not trust a self-declared runtime by itself, install, repack, sign or publish. The Windows execution is not yet done; treat failures as failures. Six mock-only tests (invocation flags, correct and wrong file digests, signed-checksum manifest matching, exact VALIDSIG status, loopback bind) passed in an in-memory source harness; syntax compiled and the exact repository fixture decoded as a 62,101-byte MP4. The first [Windows QA run](https://github.com/CacaPlay/clear-download-manager/actions/runs/53237874970) passed all seven initial checkout unit tests and validated all six exact downloaded inputs, but failed at GPG import (exit 2) before executing any runtime. It did not produce a smoke receipt. This targeted revision avoids the import/agent dependency, adds an exact VALIDSIG status test and preserves cryptographic verification. The follow-up Windows gate passed all eight checkout tests and the six exact input hashes, but still stopped before runtime execution when Git for Windows MSYS GPG rejected native Windows drive-letter file operands. The helper now uses relative operands in the dedicated QA working directory and places its explicit keyring inside its isolated homedir; the executable path and all key/hash/VALIDSIG checks are unchanged. A ninth offline regression reproduces the old absolute-operand invocation and verifies the corrected one. The exact pinned official key, checksum manifest and detached signature also validated with actual Linux GnuPG 2.4.7 using the relative-operand fallback and an isolated Linux environment; no runtime binaries were downloaded or executed for this check. This does not establish Windows GPG compatibility. Run all nine tests and the isolated smoke; do not substitute successful input checks for a runtime receipt.

## Native v3 follow-up: exact mapping

Do not overwrite August benchmark records or historical trusted fixtures. The new verified upstream folder has 143 files, 41,490,940 expanded bytes; including the three legacy support tools gives **146 files / 202,104,092 bytes**. New standalone and folder source identity is 2026.12.12 / 86991dfea6bcfd83eb25c29579026f60460aed13. The previous v3 143-file / 191,694,875-byte proof applied to August's 140-file folder, not this one.

| Path | New QA-only work |
| --- | --- |
| `scripts/prepare-ytdlp-folder-candidate.py` | Existing secure ZIP reader/legacy pinning can be reused. Parameterize an explicit typed, reviewed-identity QA spec or separate December builder; use the research JSON's exact per-file pins and compare complete externally pinned inventory; keep legacy support pins and historical spec immutable. Choose new non-shipping component IDs/versions. |
| `scripts/prepare-ytdlp-folder-v3-qa.py` | Preserve August `PINNED_SHA256`, `PINNED_BYTES`, `PINNED_MANIFEST` and second-generation restriction. Add explicit December QA identity and independently verified manifest digest for two generations. Repack deterministically and verify same-run reproducibility; don't predict compressed size/hash across zlib builds. Pending unsigned payload remains unable to activate under production trust. |
| `scripts/validation/prepare-folder-v3-windows-proof.py` | New December prepare report, input hashes, full manifest, 146 / 202104092 checks, two disposable generations. Never rewrite or reuse previous evidence. |
| `scripts/validation/folder-v3-harness/src/bin/speed-demo-prepare.rs` | Existing hardcoded source inventory and deterministic preparation are August-only. Add explicit December mode using exact file pins including support files, verify independent reproduction. |
| `src-tauri/src/components/folder_v3/tests.rs`, `src-tauri/src/components/tests.rs` | Explicitly select December fixture identity, verify runtime version, counts, sizes, process leases, upgrade/downgrade rollback, replay rejection, and full actual application metadata / exact worker path. Keep August tests as regression coverage. Ephemeral QA keys only; no production signer. |
| `.github/workflows/media-folder-windows-proof.yml`, `media-integrated-qa.yml`, `media-speed-ab.yml` | Do not modify historical workflow trigger/inputs blindly. In the consolidated workflow, first run this isolated smoke, then one exact app QA build with explicit December test fixture and all security fixes. Preserve public-CDM A/B comparator integrity and report real search/source/authorized media timings separately. |
| `docs/audits/media-folder-candidate/`, `MANIFEST.sha256` | Store only new source/evidence and receipts, not runtime binaries or source archives. Update source checksum manifest as usual. |
| `distribution/components/component-catalog-v2.json`, production trust / release workflows | **Out of scope: no changes.** A refreshed production catalog needs independent source/license/provenance and publication approval; no old review digest or key may be relabelled. |

No app source, runtime package, release or catalog was modified for this staging. The native proof is deliberately not fabricated; the new runtime must be evaluated before binding it into an approved release.
