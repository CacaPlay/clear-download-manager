# Release gates for folder MediaTools and exact selection

The current signed folder generation uses ephemeral QA trust; it is **not** a production package approval. Keep v1/v2 clients, current latest.json and the public Windows installer filename unchanged. No public release or production key action is part of this branch.

## Verified versus pending

- Native Windows proof 53148378810: exact pinned software inventory, real version check, signed installation, reopen, corruption detection and rollback, preserving the legacy namespace.
- Combined signed QA runtime, release-optimized performance kit and analysis gates: 53217498525, 53221992466, 53221992392, 53228824777, 53228824760. Phase 2 proves a strict 720p/30fps actual native worker and negative format/runtime/media-ID outcomes; mock frontend tests are not physical Windows UI evidence.
- Dedicated Windows desktop gate in this branch uses a real release-optimized QA webview, actual DOM control clicks, ordinary queue IPC, real dispatcher, durable DB and ffprobe on authored silent one-second video. It deliberately holds first projection for reproducibility, not a latency benchmark. It changes no stable routing or trust policy.
- Debian installed media/download/torrent checks passed on the previous exact candidate; repeat final platform checks if production changes.

## Before public activation

1. Review the exact upstream yt-dlp onedir ZIP (version 2026.08.19, pinned SHA-256) and all 143 runtime files in the candidate manifest. Inventory dependency versions/licenses, including embedded Python and native support libraries. Independently review complete corresponding source, build instructions, notices and license obligations for the actual onedir distribution, not merely the old standalone executable. Publish stable accessible source/notice references only with approval; bind reviewed artifacts/digests into the approval and catalog. No implicit inherited approval.
2. Implement and review the production v3 catalog endpoint and trust provisioning, URL constraints, artifact validation and explicit distribution review with current authorized catalog key, while preserving old v1/v2 support. Never accept the CI signer, fixture private seed, unsigned candidate, environment override or QA endpoint in a production binary. Current integration intentionally does not implement production catalog fetch/activation.
3. Verify production generation install/update from existing v1/v2, interruption before/after atomic pointer write, restart, explicit reverified rollback with monotonic sequence, corrupt or missing files fail closed, and no mixed generation. Preserve active process lease and prior approved generation; audit Windows reparse/hardlink, ACL and same-user mutation assumptions. Review bounded cleanup only when safe to prove generation is unused.
4. Run exact final signed Windows installer and Linux package in isolated fresh+upgrade profiles, including installed HTTP/video/torrent/preview and exact GUI→IPC→dispatcher SHA/ffprobe. Validate stale request, late enrichment preserves chosen proof and unavailable quality rejects. Tests use only authored or authorized media.
5. Keep Windows updater compatibility and stable download URL, explicit Linux beta status; do not move historical tags, remove required signed metadata/source artifacts, or publish a production catalog/release before maintainer review and approval. Validate actual unsigned/replay/tamper negatives on the release candidate and verify published digests after approval.

No production release is asserted by this document. The desktop proof requires a successful CI result for the exact source revision.
