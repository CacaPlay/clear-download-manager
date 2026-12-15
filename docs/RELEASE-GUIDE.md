# Prepare a Clear Download Manager release

Use a clean, dedicated checkout for a release build. Build scripts clear their
configured output directories; see [`BUILD-AND-PACKAGING.md`](BUILD-AND-PACKAGING.md)
before running them in a directory that contains files to keep.

## Preflight

Install the locked dependencies and run the source, rights, licensing, and
runtime checks before packaging:

```powershell
npm.cmd ci --no-audit --no-fund
npm.cmd run prepare:windows-binaries
npm.cmd run prepare:third-party-notices
npm.cmd run check:manifest
npm.cmd run version:check
npm.cmd run check:release
npm.cmd run check:licenses
npm.cmd run verify:binaries
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo check --locked --manifest-path src-tauri/Cargo.toml
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib
```

Review `MANIFEST.sha256`, generated third-party notices, the SBOM, Cargo
inventory, package contents, and the corresponding-source archives or written
offers. A passing source registry does not prove that the exact materials were
uploaded with a particular release; verify the published asset names, sizes,
hashes, and signatures.

## Publish and verify

Only an authorized maintainer should start a release. The `Release Windows`
workflow accepts version tags and a manual dispatch for the existing release
tag. Tag creation and immutability are protected by the active `v*` rulesets;
the signing job waits on the `release` environment's reviewer gate. Current
environment settings allow self-review, so request a separate reviewer when
independent approval is required. See [`GITHUB-RELEASE-SETUP.md`](GITHUB-RELEASE-SETUP.md)
for the controls and signing-secret names.

After a successful workflow, verify the GitHub Release has exactly one installer
executable named ClearDownloadManagerSetup.exe. It must also contain the
versioned updater artifacts (*.nsis.zip and *.nsis.zip.sig), latest.json,
checksums, and the exact corresponding-source materials. No versioned setup EXE
is published.

A website download button that should always serve the latest Windows installer
must use this URL:

https://github.com/CacaPlay/clear-download-manager/releases/latest/download/ClearDownloadManagerSetup.exe

The README download button opens the latest release page, where users can view
the release and download the fixed-name installer:

https://github.com/CacaPlay/clear-download-manager/releases/latest

Some earlier installations use a legacy updater endpoint. See
[`UPDATER-MIGRATION.md`](UPDATER-MIGRATION.md) for the exact compatibility
boundary and bridge-release procedure. Current release assets remain in the
main `clear-download-manager` repository.

## Shared release page, independent builds

The app and runtime components already have separate release workflows.
Continue shipping MediaTools and Torrent Engine through the signed catalog;
do not attach their installers to the app release when the catalog already
points to the verified component release.

Use one app release page for Windows stable and a clearly labeled **Debian 13
x86-64 beta** package, after each package is approved. Store a short set of
handwritten notes in `docs/releases/<tag>.md` before publication. Follow the
format of v1.1.0: a single heading and grouped bullets with visible changes.
Keep Windows and Linux versions explicit when they differ. Flag unverified
features; do not mark Linux beta as stable or claim complete language coverage
until the exact packages have been checked. Review the GitHub release body
before making the draft public; the current workflow's generated notes are not
a substitute for the user-facing notes.

For a Linux-only update, prefer a **non-Latest GitHub prerelease** with the
new beta package and a link back to the unchanged Windows installer. Add a
link to that beta in the Windows release notes so both downloads are easy to
find from the same page. If a single new GitHub release page must physically
contain both packages, attach the original Windows assets and metadata without
rebuilding or relabeling Windows. The GitHub tag can change; the Windows version,
installer bytes, and updater version must not. Verify the signed payload URL in
`latest.json` still resolves. Do not mark a Linux-only release as **Latest**:
the website's Windows button and existing Windows clients use that GitHub
alias. Do not rely on replacing published assets (immutable releases prevent it).

### Keep the visible app downloads simple

| Public asset | Purpose |
| --- | --- |
| `ClearDownloadManagerSetup.exe` | Fixed name for the Windows installer and website download button. |
| Debian beta `.deb` or one Linux beta bundle | Only when approved, with the matching install instructions and required materials. Do not post both if the bundle is the supported install path. |
| `latest.json`, signed NSIS updater ZIP and its signature | Existing Windows auto-updates and verified updater payload; not a duplicate manual installer. |
| `SHA256SUMS.txt` | Integrity verification of the uploaded assets. |
| Corresponding source and third-party notices | Keep the exact verified materials and links for what is distributed. |

Put two clear download links at the top of the release body. GitHub cannot hide
individual release assets, and it adds source-code archives to releases.
Consolidate notices or move runtime source materials to the matching component
release only after verifying that the package, license and source references,
and release checks agree with the new inventory. Do not remove source evidence
from prior releases or remove any asset an updater or the signed catalog still
uses. Verify the website link, Windows updater metadata, hashes, and component
URLs again before marking a new app release **Latest**.
