# Phase 2a: exact-choice native contract (not enabled)

Base is phase 1, validated on Windows and Debian (53221992466 and 53221992392).
This milestone is deliberately test-only: the preparation UI is still read-only
until its final analysis snapshot. No new IPC, job writes, runtime override or
public catalog/signing change.

The native contract now accepts only numeric format IDs, exact height, supported
explicit FPS bands, and known video output modes. It constructs one selector
using exact format-ID filters, not a slash fallback. Video + audio must come
from one artifact, with compatible container; ambiguous/duplicate IDs, DRM or
non-public tracks are rejected. Unknown source formats or sessions use the
existing final-only path. No attempt to derive private cookie identity from
path fingerprint alone.

A bounded transient proof registry binds an option to native window, generation,
request, normalized-source digest, anonymous session and verified runtime
digest; TTL is capped at 120 s with the caller additionally required to apply
provider stream-expiry margin. Repeated publication of the same live choice
preserves token and never extends validity; other profiles remain distinct.
The caller must generate token from OS cryptographic randomness, revalidate
the current signed runtime, and check current native window operation under
the same authorization boundary before issuance/redemption. Wrong context,
expiry, replay and cancelled generation fail closed. Proofs remain memory-only.

Durable contract contains version, source/runtime digest and exact video choice
(no secret, ephemeral URL, cookie, header, window, token). Resume accepts only
the exact selector, current source/runtime and authorized profile + anonymous
session. Current worker does not yet honor this contract and it must not be
stored or accepted via IPC until its integration is verified.

## Remaining integration required (no premature enable)

1. Derive Track observations in native resolver from **actual successful**
   extraction artifact: explicit known codecs, no playlist/DRM, numeric IDs,
   public HTTP targets, exact dimensions, FPS, same source; bind actual
   verified immutable runtime generation and original source (not a new
   unverified path). Keep private and unsupported sessions final-only.
2. Return per-window opaque tokens via targeted event (no JSON secrets).
   Verify native operation identity rather than trusting JS request ID alone.
   Generate cryptographic random token, resolve bounded registry, enforce
   runtime + provider freshness and lock current request during redemption.
3. Versioned additive DB field + transaction, all-or-nothing job/metadata insert.
   Never persist ephemeral proof or URL. On restart force anonymous for these
   jobs, reverify runtime/source/profile/format and reject corruption or
   changed generation; require reanalysis rather than quietly downgrade.
4. Strict job worker path must disable profile iteration, info-json reuse,
   silent cookie fallback, TikTok/HLS alternatives, profile-less refresh and
   last-resort source fallback. A retry may only reextract same exact profile
   and contract; final ffprobe validates resolution/FPS/A/V/container. Legacy
   and playlist jobs keep existing behavior.
5. UI enables confirmation only for proven token; preserve selected token
   through enrichment (distinct profiles, no silent selection change). Cancel
   stale windows and do not cache provisional choices. Add tests for retry,
   restart, expired/tampered proof, late error, duplicate IDs, manual selection.
6. Real native installed synthetic fixture must verify queue -> dispatcher ->
   worker exact selection -> output validation -> DB 100%; no actual protected
   media or bypass. Only after this gate enable early confirm on QA build.

Local red/green standalone Rust tests for actual exact-choice contract (13/13).
This does not claim the worker persistence or early download integration is
implemented, nor that network provider selections succeed. Future integration
will use one combined Windows/Debian build rather than a build per primitive.
The production Windows signed v3 folder catalog approval, GPL corresponding
source/notices and installed Windows full E2E remain independent release gates.

## Phase 2b: dormant native receiver

The next source milestone implements the receiving side but still deliberately
does not create early jobs or expose an IPC command. Exact proof/track
construction remains test-only until the sending side is wired. SQL adds a
nullable `media_jobs.exact_choice` field (legacy = NULL). Non-NULL malformed
records fail closed. Strict job records must include the version, normalized
source digest, verified runtime identity and exact profile/selector contract;
unknown fields are rejected. No raw URL beyond the already-existing source URL
column, cookies, token or preparation data in this new field.

ComponentManager now produces all four executable paths + an identity from the
same full inventory verification. Folder v3 identity is domain-separated and
derived from the validated leased proof SHA; v1/v2 from the approved, fully
verified manifest inventory. Existing search path calls the same verification.
Exact worker jobs force anonymous mode (even after a global session preference
changes), use only that exact allowed profile and exact selector, revalidate
complete generation + paths before each spawn, use verified Deno, and skip
reuse, embed, HLS, profile-less refresh and final generic fallback branches.
The old path is unchanged for NULL rows. Existing ffprobe final A/V/container,
height and FPS validation remains mandatory.

Selector additionally pins MP4/WebM extensions; source JSON adapter rejects
DRM, playlist, private URL, ambiguous/malformed numeric IDs, unknown codecs and
non-direct protocols (HLS etc. remain final-only). Proof ledger activates only
monotonically increasing operation generation/request, tombstones consumed
and cancelled scopes, and invalidates *all* options on successful redemption,
including concurrent different-token confirmation. Tokens are still not
issued by production IPC; OS entropy and current native operation synchronization
are required at the next step.

Local tests: 21/21 passed in a small cargo crate importing actual CDM selector,
proof ledger, durable JSON decoder, artifact adapter and native network module
(15 choice tests, 1 durable JSON, 1 artifact, 4 existing network). Isolated
harness's dead-code warnings are expected because it does not import the rest
of CDM. Observed red→green for concurrent double-confirm (2 successful
redemptions reduced to 1), extension filters, and earlier contract tests.
SQLite exact repository CREATE/ALTER statements tested in memory: existing
job gets NULL, updated record persists. Added app-level migration,
ComponentManager identity/corruption and exact process-argument tests; full Tauri
compile and actual strict download worker fixture not yet run.

Still required before any early confirm button or real record: native
request ledger synchronized with cancellation/retry/close, tie artifact to
actual verified generation and media identity, separately issue tokens to
shared-flight consumers, atomic job + metadata insertion, strict queue
redemption after destination selection, and output evidence. Verify older app
downgrade behavior: an old version does not understand the new column and must
not resume strict jobs using its legacy fallback policy. Keep early creation
QA-only and isolated until a safe compatibility strategy is implemented.

## Phase 2c: QA-only end-to-end candidate

The isolated component-QA desktop now requires an explicit `CDM_QA_EARLY_CHOICE=1` and the
`qa-media-performance` + folder QA features, with the **verified signed folder generation**
active, before native evidence can be emitted/redeemed. No public build,
legacy standalone component, authenticated session, Linux package, playlist
or unsupported format enables early confirmation. The previous final-only
route remains available; production/catalog/release are not changed.

At analysis start a native preparation registry records owner window,
native generation, monotonic request ID and normalized source digest.
Starting a later request invalidates the preceding proof before the new
metadata exists. Only a successful contemporaneous anonymous extraction
can attach evidence to the first usable projection; it binds the actual
profile, verified generation, media ID, capture time and expiry. The evidence
is skipped by serialization. Each eligible window observer issues independent
OS CSPRNG tokens (ring), not shared-flight tokens. The frontend accepts only
matching request/generation and syntactically valid token options, requires
explicit selection, and retains that selection if a richer final result
arrives; choosing “Show all qualities” explicitly abandons it. No raw format
IDs, provider URLs, profiles or session material reach the renderer via
this event. Expiry and cancellation are rechecked by native authority.

Token redemption verifies the runtime again after destination prompt, validates
the current context and consumes all tokens for that request exactly once.
The receiver serializes the durable record from native proof, not renderer
selector/profile, atomically inserts job and media rows in one SQLite transaction,
and uses the existing dispatcher/worker. Strict worker reextracts the original
profile and literal format IDs, passes a literal media-ID match filter, and
checks reported ID before accepting output. It does not substitute other
quality/profile/session/source, and still validates output A/V/container,
height/FPS and minimum size. Previous legacy records remain NULL. Older
binary downgrade is still a compatibility constraint: early jobs are restricted
to isolated test edition; never downgrade a QA exact-job profile into the
stable application.

### Actual software evidence before desktop compilation

Using official yt-dlp 2026.08.19 Python wheel and synthetic format JSON, a
real defect was discovered: unquoted numeric `format_id=136` yields zero
matches (numeric comparison). Quoted literal `format_id='136'` selects
exactly 136, paired only with 140; absent ID, changed extension/FPS, changed
content ID, and numeric ID with a different leading zero all reject. The
corrected actual yt-dlp + local HTTP MPD + FFmpeg downloaded authored one-second
720p/30fps test-pattern video and silent AAC, merged an MP4 of 63,691 bytes,
and ffprobe confirmed video/audio. Negative wrong-ID and wrong-format
paths produced no file. The fixture is original generated test pattern and
silence, SHA-pinned as tiny text base64 sources, no external media.
Local regressions: 65/65 frontend; 26/26 small Rust cargo harness importing
actual selector/proof/JSON/evidence and network module with QA feature; web
build. Added full desktop test filters for strict contract, component identity,
DB migration/transaction rollback, process args, QA IPC token syntax,
and signed real worker fixture.

The combined Windows gate will reconstruct exact signed component software,
decode the authored local fixture, extract native metadata, issue/redeem proof,
write durable job through actual transaction helper, run real worker and check
database status=completed/progress=100, ffprobe height/FPS and audio; negative
wrong content ID, missing format and mismatched verified runtime must reject.
This tests the native queue persistence + worker, not a fully installed
Windows UI click. Debian gate will exercise actual rendered frontend with
mock IPC, both early click and preserved token after final result, plus
complete native library tests and existing packaging smoke. The native
dispatcher/IPC-installed end-to-end QA and release-optimized latency comparison
are still separate gates, as are production v3 distribution approval/signing
and source/notices review. No final performance improvement claimed yet; a
single observed first-usable trace motivates the feature, not a distribution.

## Activation and Windows source-gate correction

The ordinary CDM `.test` edition flag is not the identity of the component QA
app. Startup now enables early choices only after validating the existing
component QA configuration (exact `.qa` or `.qa.speed` identity, fixed QA
catalog/key and no updater), the signed leased folder snapshot/Deno, and
explicit flag. A startup marker `CDM_QA_EARLY_CHOICES_ENABLED` is emitted only
after these gates, and the real signed-worker fixture asserts that activation.
Pure tests reject ordinary .test, production, missing flag, non-QA build and
legacy component combinations. No stable behavior or trust setting changes.

Initial Windows CI stopped at manifest check: exactly the three new base64
fixture text files were checked out with CRLF. Their source bytes are fixed
to LF by scoped .gitattributes entries; decoded payload hashes remain exactly
the same. This corrects a verified cross-platform source gate, not a bypass.

The signed native fixture also calls the actual QA issuance/redemption boundary
after activation: serialize preview without private evidence, issue a genuine
OS-random option for request 1, begin request 2 and reject its obsolete token,
issue a distinct fresh token, redeem exactly once, then use the native durable
record for SQLite and real worker validation. This verifies the actual sender
and receipt, not only a deterministic ledger test. The full desktop UI/dispatcher
workflow remains a separate gate.
