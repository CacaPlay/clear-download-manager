# CDM media performance: measured rollout

Base: audited candidate `1a0a89abe22cb8457459c7c75140eb45de90ebcd`. Separate branch, no release or signed component changes during baseline.

## Phase A — packaging benchmark only

- Compare the two official 2026.08.19 Windows assets of the same upstream release. Cross-check the signed CDM catalog's existing executable digest; pin the ZIP digest from upstream release metadata and checksums. Download into a temporary directory and verify both hashes before executing. Do not install or update components.
- Record first invocation separately (not a guaranteed cold filesystem cache), 20 alternating subsequent `--version` calls and metadata-only search trials with identical query/flags and bounded retries. Report raw elapsed times, median, nearest-rank p95, errors and counts. The CI runner is not representative of a user's Defender policy; blocked network/search is a result, not zero latency. Use one diagnostic Windows job, not a full application build.
- This phase does not measure opening the Tauri preparation window or format rendering; require instrumented installed app measurements for those metrics before production rollout.
- If evidence supports folder packaging, design a new signed versioned MediaTools package with an explicit manifest covering every file/subdirectory. Verify all files and source/license notices before atomically switching the active version, retain previous valid version for rollback, and test interrupted install and concurrent use. Keep the single-executable runtime working for existing installations until migration is complete. No unverified component paths, forks or relaxed signatures.

## Phase B — search transport (separate commit after A)

Compare current two-process JSON pagination with a single 20-result extraction, and, separately, newline-delimited JSON (`-j --flat-playlist --lazy-playlist`) with incremental consumption. Use synthetic fixtures for line fragmentation, malformed lines, cancellation, duplicate IDs, provider errors, and partial output. Do not cache incomplete searches as complete. Terminate child process trees on cancellation. Stable visible order and stable source IDs; never replace a focused row with a different result. Keep pagination, error states, cache TTL and query identity correct. Only choose a progressive variant if first-result latency measurably improves without reducing actual results.

## Phase C — preparation responsiveness

Open with known metadata immediately on explicit selection. Show a loading indicator beside format controls, make first verified formats selectable, and merge subsequent qualities without changing a chosen option. Key each offered format to its extraction profile/session (not a bare format_id), preserve selector/quality constraints and validate freshness at download. If a profile is stopped early, disclose that discovery may be incomplete. Never bypass provider access restrictions. Cancel obsolete requests and cap any speculative work to one explicit intent at a time.

Measure installed-app cold/first and warm runs for engine startup, first visible search result, opening preparation UI, and first/final verified formats, with same authorized or synthetic inputs and same network; median/p95 and success rate separately. Require honest regression checks on Windows and Debian. Consider a separate search provider only if the measurements still identify search as the bottleneck.

## Analysis attempt trace (QA-only; independent of packaging and search changes)

Build with the `qa-media-performance` feature (debug builds are also supported). Set `CDM_MEDIA_ANALYSIS_TRACE_FILE` to a new local JSONL path in a disposable QA profile. Analyze authorized public media links or synthetic fixtures; do not download media. Close the preparation window, repeat with the same approved inputs, then compare runs between verified MediaTools versions. Unset the variable afterward.

Each **uncached analysis** writes a bounded aggregate record: provider enum, playlist flag, total resolver duration, first usable result time, attempt index, static profile, allotted budget, subprocess elapsed time, observed/new distinct format signatures, selection change, reason for continuing/stopping. It excludes input URLs, titles, raw format IDs, cookie details, stderr and signed URLs; no network telemetry. Cache hits and other consumers sharing the flight do not create extra attempt records. Format observations are diagnostic signatures with a nonempty URL and no explicit DRM flag, not proof of downloadability; signed URL renewals do not count as new formats. No profile policy or timing changes in this commit.

The JSONL is append-only, capped at 1 MiB, opt-in, and disabled in stable release builds unless the explicit QA feature was compiled. Write failures are nonfatal. Unit tests cover format gains, privacy, disabled mode and bounded writes. Real installed-window telemetry remains an acceptance task after the next combined QA build.

## Measured search decision — 2027-01-01

Windows benchmark [run 53145690748](https://github.com/CacaPlay/clear-download-manager/actions/runs/53145690748), six order-balanced metadata queries per variant using the verified ZIP: two-process median first 1.176 s / total 2.375 s, 4/6 complete; single JSON 1.182 s / 1.182 s, 6/6 complete; progressive JSONL first 1.116 s / total 1.195 s, 6/6 complete. Latency summaries include only complete 20-ID trials. One JSON request avoids the second process and has negligible first-result disadvantage in this sample. Keep the existing 120 ms debounce pending a separate typing benchmark. Do not claim these CLI measurements represent installed-app timing.

The unified input now sends exactly one 20-result request and deduplicates by source URL rather than title. It retains cancellation, exact-query cache, installation retry and submit-to-start behavior. The separate dedicated 30-result search window is unchanged pending its own measurement. Focused regression and frontend build passed; historical `npm run check` reports the same pre-existing failures on unchanged baseline and this branch.
