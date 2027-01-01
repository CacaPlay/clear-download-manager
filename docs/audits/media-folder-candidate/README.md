# MediaTools Windows onedir candidate — 2027-01-01

**QA-only, unsigned, distribution approval pending.** No application runtime
code or production catalog is modified. The package is a local engineering
artifact, deliberately absent from Git, releases and the source archive.

## Exact software inputs

| Input | Bytes | SHA-256 |
| --- | ---: | --- |
| [Official yt-dlp 2026.08.19 Windows x64 onedir](https://github.com/yt-dlp/yt-dlp/releases/download/2026.08.19/yt-dlp_win.zip) | 18,087,041 | `30b4c14aafab6082becff7881e41b76df46dc43ea7633479410a91e29da492bf` |
| [Existing MediaTools 1.0.1](https://github.com/CacaPlay/clear-download-manager/releases/download/components-47742868613-1/media-tools-1.0.1.cdmcomponent) | 88,957,291 | `179cb2578997240a8d4977a9880ec8d02a5ee5543fcd0381ad7fb9b42d78bf88` |
| Existing v2 catalog at benchmark base `a65954624d51b2aa4b0e1900def33950fca8ac4b` | — | `d77727f2317b0d6ee86676617b3c714f8d6c6d8591452f7cd91315558c7a2c05` |

The official ZIP has 140 files, three directory entries, and 31,081,723
uncompressed file bytes. Its entry point is a 7,266,348-byte executable;
the rest includes Python, DLL/PYD modules, certificates, JavaScript solver
and license/data files. Some support files are legitimately zero bytes.
Moving only the EXE would not work.

The candidate replaces the old 17,840,399-byte standalone extractor with the
**entire** official folder under `yt-dlp/`, keeping the official internal
relative layout. FFmpeg 9.0.2, FFprobe 9.0.2 and Deno 2.9.8 are copied
byte-for-byte from the SHA-256-verified existing package. Every file has a
size and SHA-256 pin.

| Metric | Existing MediaTools | Folder candidate |
| --- | ---: | ---: |
| Runtime files | 4 | 143 |
| Package bytes | 88,957,291 | 87,242,302 |
| Installed runtime bytes | 178,453,551 | 191,694,875 |
| Complete integrity verification median (Linux QA, 5 warm samples) | 169.57 ms | 203.25 ms |

The local candidate is 1,714,989 bytes smaller to download, but needs
13,241,324 additional installed bytes. Keeping both versions temporarily
needs approximately 370 MB of runtime storage, excluding manifests and
download staging. On a second independent assembly, complete verification medians were 212.20 ms
legacy and 211.90 ms folder, illustrating normal timing variability. These
are **not** Windows launch results. Do not skip checksums to claim a
performance gain.

The exact reproducible candidate package SHA-256 is
`2c34180c7c321aecac32ca7a61e889bf582e7457b475bd01a55a17a02cddd445`.
The canonical candidate manifest SHA-256 is
`e6350611b2c9eb05803b64db89aaa1f8787e5a6486d43bb02571b4ccbed651fa`.

Evidence: [full manifest](manifest.json),
[per-file checksums](files-sha256.txt), [proof receipt](proof.json), and
[repeat proof receipt](proof-repro.json). Two independent output directories
produced identical package and manifest bytes (verified with cmp). Ten
offline unit tests cover the integrity and activation scenarios. No
user data or downloaded media is needed.

## Safe offline exercise

Use Python 3.11+ and the two official software packages above, downloaded
separately and checked against the listed pins. The script itself has no
network client.

```sh
python -B scripts/validation/yt-dlp-folder-candidate.test.py -v
python -B scripts/prepare-ytdlp-folder-candidate.py \
  --official-zip /path/yt-dlp_win.zip \
  --legacy-package /path/media-tools-1.0.1.cdmcomponent \
  --output-directory /new/path/cdm-folder-qa
```

The output directory must be new and must not be an application's data
directory. The tool refuses archive/file aliases, traversal, encrypted or
special entries, unsupported Windows filenames, case collisions, duplicate
or unlisted files, hash/size mismatches, and excess expansion. It copies
verified input bytes into a deterministic candidate archive, verifies every
file during staging, and re-verifies the complete installed tree. Package and
manifest digests are supplied independently; a self-declared hash inside an
untrusted archive or activation pointer is not authority.

The proof creates its own private, disposable store, first activates the
legacy version, then stages the new one. An injected interruption just before
pointer replacement leaves the legacy version active. After a successful
switch, it mutates a single byte of an installed support DLL and verifies
that resolution fails; explicit rollback re-verifies the legacy version
and atomically restores its pointer. The old version is never deleted
during either switch. The QA store is removed on exit. The Python tool is
not a production updater or runtime trust implementation. Native Windows
durability, process leases, concurrent installer locking and long-path
behavior need the native integration below.

## Why this cannot be placed in the current signed catalog

The current component package schema 1 and catalog v1/v2 are deliberately
flat and strict:

- `RuntimePins::from_catalog_component`, `validate_manifest` and
  `distribution::validate_files` require exactly one pinned flat file
  for each of four media artifacts. `validate_archive_entries` rejects
  every nested path and directory entry; the installed verifier and
  managed cleanup also reject subdirectories. Support files cannot simply
  be appended or renamed to a DLL extension wildcard.
- `install_validated_package` already stages a version directory,
  syncs files and atomically writes `active.json` only after integrity
  checks. Reuse those guarantees, rather than write over the live folder.
  Existing component storage retains versions but lacks a verified
  MediaTools rollback pointer/operation for this new layout.
- Old apps consume the current signed catalog endpoints and reject
  incompatible files before applying `minimumCdmVersion`. In-place
  replacement would make the current media catalog unusable for 1.1.6.
  Old app binaries also reject a nested/schema-2 active version.
- The active independent yt-dlp updater/overlay formats pin a standalone
  executable; they cannot be used as an unsigned directory override.

## Production integration and acceptance — still required

1. Define a separate, versioned signed catalog contract (e.g. catalog v3),
   opt-in only by the new Windows build. Keep **both** current v1/v2
   catalogs byte-identical for existing clients. Retain Torrent Engine,
   FFmpeg, FFprobe and Deno identities, capabilities and source notices.
   New schema validates explicit entrypoints and the exact support inventory
   (not arbitrary files): canonical paths, per-member sizes/hashes, total
   expansion, zero-byte support records, parent/prefix/case conflicts,
   duplicate JSON keys, nested directory restrictions and reparse points.
2. Extend native `RuntimePins` with a strict signed path inventory alongside
   logical entrypoints. Sign the exact canonical manifest and complete
   component package hash; retain verified persisted catalog proof.
   Disallow any folder install or runtime resolution without verifiable
   signed evidence. Do not weaken legacy filename/schema checks.
3. Keep the legacy active pointer and storage namespace intact during the
   migration. Use a distinct folder-compatible storage namespace/pointer
   for the new build, or an equivalently proven downgrade-compatible
   design. Reuse the operation lock and **no-replace directory promotion**;
   stage beneath the same volume; sync every file and directory; verify
   the complete tree; run `yt-dlp --ignore-config --version` from its
   absolute entrypoint with the intact sibling `_internal` directory.
   Activate only on success. Do not switch while jobs use either runtime.
   Do not let the extractor self-update outside CDM's signed process.
4. Persist both active and previous **trusted** versions, not a mutable
   executable path. Startup recovery and explicit rollback must validate
   the previous signed proof and all of its hashes. Retain previous files
   while any process lease needs them. A failed update leaves the
   original ready; missing/tampered DLLs prevent invocation. Add typed
   UI states and strict cleanup only for declared managed files.
5. The existing source and license approval references the exact standalone
   EXE checksum, not Win onedir. Regenerate the corresponding-source
   metadata and archive description for the exact folder SHA and build
   command, recheck every native/library/source input and license, preserve
   embedded notices, and obtain the distributor's explicit approval of the
   new format before signing or redistribution. Do not fabricate an
   approval or call the build bit-identical.

## Source/notices evidence

The immutable upstream [Windows build workflow, lines 421–483](https://github.com/yt-dlp/yt-dlp/blob/3a08beaf031ab68f966401ead017ac81fe8486cf/.github/workflows/build.yml#L421-L483)
uses the same x64 Windows/Python 3.10 environment, hashed requirements
and prepared files, then runs the standard onefile build and
`python -m bundle.pyinstaller --onedir` consecutively before creating the
ZIP. The [bundle recipe](https://github.com/yt-dlp/yt-dlp/blob/3a08beaf031ab68f966401ead017ac81fe8486cf/bundle/pyinstaller.py#L22-L57)
includes the third-party notices in both layouts.

The bundled `_internal/THIRD_PARTY_LICENSES.txt` is 248,243 bytes with SHA-256
`5b7bc105c562b81b90d1a2cd5a8cc8b336ee107ae0ae81ce58450cd8b1bc2ad4`.
Its 4,693 CRLF line endings account for all differences from the pinned
243,550-byte LF source notice: canonical LF SHA-256
`472aefe951c7db35e1657c1d13fd337140511ed6f2b329205105ad441c5a02b7`.
The bundled bytes are retained unmodified. The curl_cffi and websockets
license files are also individually pinned. This is positive technical
evidence, **not** approval for redistributing the new format. The existing
[distributor review](../../../third-party-source/reviews/yt-dlp-2026.08.19-win64-distributor-review.md)
explicitly scopes the approved binary to the old standalone SHA-256;
the old source archive pin and license notices remain in the candidate
provenance as historical evidence only.

## Native tests before any publication

Use the combined diagnostics/repair/test branch and a fresh Windows Test
profile, never a user's real queue. Verify Windows x64 versions, extractor
startup/search/analysis/preview/download on permitted local fixtures,
FFmpeg and Deno, legacy-to-folder install, interrupted staging, tampered
DLL/data, failed health check, in-flight work, rollback and app downgrade
to current 1.1.6. Repeat the measured timings with complete native
integrity verification included. Debian and the existing signed
Windows catalogs remain unchanged. No full native compilation was run for
this proof; no production signing, release, or unsigned runtime override
was performed.
