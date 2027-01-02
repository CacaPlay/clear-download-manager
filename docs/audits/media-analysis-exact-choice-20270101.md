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
