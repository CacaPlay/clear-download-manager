# Finite external output capture: isolated source candidate

Scope: timed preparation/analysis, preview, URL refresh, search, local-player ffprobe, and signed-component health probes. The former timed helper collected both child streams using unbounded read-to-end threads and joined them after parent termination. The candidate replaces that boundary with a finite, fair collector before metadata is parsed.

- Flattened playlist analysis: 64 MiB stdout. Single-media analysis/preview/refresh: 32 MiB stdout. Search and short tool probes: 8 MiB stdout. Each independently has a 2 MiB stderr budget. Crossing a budget is an explicit error (never partially valid output); errors from the collector don't embed raw output. Existing cancellation sentinels remain unchanged.
- Poll each OS pipe fairly and check the deadline, cancellation, and a two-second post-parent-exit drain grace. The caller has one reader per pipe, and no background reader thread is created or detached. All pipe handles close on error, even if a descendant retains its end.
- Unix: Linux uses process_group(0) and waitid(WNOWAIT) to keep its own unreaped group leader until it can safely signal that group. Other Unix builds do not send a group signal after reaping. Windows: std::process::Command piped parent handles are asynchronous in Rust 1.101.0 (see Rust upstream child_pipe.rs), so PeekNamedPipe returns available bytes on the sole read handle before requesting at most that count. An anonymous per-capture Job Object is configured to kill on close and assigned before capture starts; a running process whose assignment fails is not used. No user-supplied PID, named IPC endpoint, process-tree global policy, or shell is added. Job assignment follows Command::spawn and therefore is not a guarantee for an already-created descendant, nor a complete sandbox for arbitrary executables. Nested job compatibility and inherited-pipe cleanup need real Windows validation. An OS child that cannot be reaped within the two-second termination grace yields a failure, not usable output.
- No worker-job registry, worker supervised validator, streaming progress, download output, catalogue, release asset, or trust policy changed. The supervised finite validation and streaming stderr/progress paths remain a separate follow-up because their ExternalProcessRegistry guard also gates managed-file cleanup.

Verified independently by an isolated Rust harness: actual authored capture source compiled in release profile on Linux and passed 8/8 tests (12.41 seconds), including the inherited-pipe cleanup fixture. The same code completed cargo check --release --target x86_64-pc-windows-msvc --tests --locked; this establishes types/API only, not execution on Windows. The three formatted source files were checked against actual Rust 1.101 formatter output. A separate real Windows harness is still required. Tauri app compilation and installed application regression gates remain pending.

Remaining gates:

1. cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
2. cargo test --manifest-path src-tauri/Cargo.toml --locked --lib --features maintainer-tooling app::process::capture::tests -- --test-threads=1 (Windows and Debian)
3. The ordinary Windows/Debian suites for resolver, search, preparation, player, and runtime; existing signed-component and real application checks remain required.

Fixtures use only the current Rust test executable and authored metadata. They assert separate stdout/stderr failure on overflow, exact boundary acceptance, a 1000-entry synthetic ~12 MiB flat playlist accepted by its explicit budget, cancellation/timeout with idle pipes, and a child inheriting pipes after parent exit (must fail quickly rather than wait for the descendant's delayed marker, and clean up that fixture's child). The fixture self-terminates even if a test regresses. Linux execution is verified; Windows execution and app integration must still be verified.

Relevant upstream references:
- Rust stable 1.101.0 Windows child pipe implementation: https://github.com/rust-lang/rust/blob/1.101.0/library/std/src/sys/process/windows/child_pipe.rs
- Windows PeekNamedPipe asynchronous vs synchronous handle caveat: https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-peeknamedpipe
- Windows job assignment and nested jobs: https://learn.microsoft.com/en-us/windows/win32/api/jobapi2/nf-jobapi2-assignprocesstojobobject
- Linux waitid WNOWAIT semantics: https://man7.org/linux/man-pages/man2/waitpid.2.html
