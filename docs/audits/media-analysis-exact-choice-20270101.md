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
