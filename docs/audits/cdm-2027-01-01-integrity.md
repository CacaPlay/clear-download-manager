# CDM 1.1.6 audit repair candidate

This isolated candidate starts at `test/next-preview` (6ee20a29, including the
published v1.1.6 changes) and joins the current main README history. It must
not replace the release tag or publish an installer.

## File integrity and restart behavior

- HTTP and multimedia publication use the same atomic no-replace move.
  Linux uses RENAME_NOREPLACE; Windows uses MoveFileExW without either
  replacement or copy flags. A newly occupied destination is never overwritten.
- Media staging is normally below the selected destination:
  `<destination>/.cdm-work/<job-id>`. The validated source must belong to
  this directory. A custom junction, mount, unsupported filesystem or
  cross-device move that cannot support this contract fails with the source
  preserved, rather than creating an incomplete visible file or blindly
  copying over an existing one.
- Before moving media, the app syncs the validated source and stores an intent
  with its paths, exact byte count and SHA-256 in SQLite. On collision it
  selects and records a new filename before retrying. It does not delete or
  replace unrelated files or claim one simply because it has the same name.
- The job, output path/bytes, playlist item, completed batch where applicable,
  recent-file index and removal of the intent are committed in one transaction
  after the move. A failed transaction leaves the intent available. At
  startup a moved artifact is recovered only if the staged path is absent
  and its size and digest match; a pending staged file can resume finalization
  before contacting the extractor again. Explicitly paused/cancelled jobs
  are not advanced at startup. If the evidence is ambiguous, retain the
  artifacts and journal rather than guessing or deleting data.
- Existing completed records that were already missing their output path
  before this change cannot be repaired by guessing filenames. Do not
  silently associate unrelated files with those records.
- New tests simulate a collision with four workers even when the same
  candidate had already been chosen, a pre-existing file, a collision with
  identical content, a corrupted same-length artifact, transaction failure
  during each of three dependent writes, repeated startup recovery, paused
  jobs, canonical paths and cross-device moves. They use temporary files and
  the actual schema/migration, not real user data.

## Security and native QA

The app Cargo lockfile updates zbus from 5.18.0 to 5.19.3 to address
RUSTSEC-2026-0724 and the newer RUSTSEC-2026-0740 (December 29) and
RUSTSEC-2026-0752 (December 31). Cargo also resolves its compatible transitive dependencies.
The separately locked browser native host also updates serde_json from
1.0.151 to 1.0.157 (RUSTSEC-2026-0649, 0650, 0659). The Security workflow
now audits both lockfiles, not just the desktop app.
Run the RustSec workflow before accepting this candidate.

The existing Windows installed-player harness has previously confirmed
native maximize/close and Escape but failed to establish the landscape and
portrait media duration (Actions runs 50922701208 and 50923047404). The
candidate includes the harness with physical cursor movement during the
duration/playhead checks so auto-hiding controls cannot by themselves
invalidate those measurements. The idle hide/return test still requires
physical movement and visual evidence; the duration, playback, work-area
and aspect-ratio checks are not relaxed. The current audit branch runs
against the exact new Windows Test installer and pinned synthetic videos
only. A failed duration check remains a failed test; do not assume playback
works until that gate passes. Debian's native installed WebKitGTK download/
playback, HTTP, Chromium capture and Torrent Engine tests remain in place.

Run Quality, Debian Test and Security once for the final audit branch SHA.
No release publishing workflow is enabled on this branch. Any failures
must be identified before integrating into main or making a release.
