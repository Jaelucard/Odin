# P3 verification on Jae

The Windows run passed 35 behavior tests (2 unit and 33 integration) and one compile-only documentation example on 27 December 2026 UTC. Formatting, Clippy with warnings denied and Rust documentation with warnings denied also passed. The acknowledgment fix builds on `6c71502457775eb6d330028ebe2718bf06574eb9`.

## Acknowledgment failure during integration review

The original code could return an I/O error after replacing the snapshot and removing its recovery record. Swift would then reject the independently verified page. The regression reproduced that result with a test-only error injected at the final sync, after a real rename.

- [Final sync tests](src/store.rs) now verify the wire result `"consumed"` for both temporary and unloaded entries, absence on immediate reopen and rejection of duplicate events. The same injected error still prevents an unload command, a restore dispatch or a successful checkpoint.
- [Replacement failure tests](tests/cases/recovery.rs) exercise a blocked staging write and, on Windows, an open reader that prevents replacement. The original snapshot stayed byte-for-byte intact. Cancellation and restart left the entry available for a successful retry with a newer generation.

These checks cover the Rust return value and stored state. They do not exercise the Swift view. If the final sync fails after a confirmed removal, a power loss could bring the old entry back. The confirmed live view must remain open.

## What ran

| Evidence | Exercise and result |
| --- | --- |
| [Shared contract](tests/contract.rs) | The shared v1 recovery and restore command round-tripped through JSON. Missing provenance, unknown protection, form navigation, unsupported addresses and mismatched or ambiguous successful events failed closed. |
| [Fake clock](tests/cases/scheduler.rs) | Synthetic opens respected four concurrent starts, eight unseen slots, immediate selection, five-second critical rechecks and ten-minute expiry. Stale completions did not release slots. Disabling policy passed waiting opens through once. |
| [Simulated engine and pressure](tests/cases/pressure.rs) | The 24- and 38-page fixtures released the eligible dormant pages first and next proposed the oldest eligible standby. Resampling at normal pressure stopped release. Both visible panes, continuing work, uncertain state, drafts, calls, media, transfers and resource overrides were protected. An unsupported unload left the simulated view live. |
| [Recovery](tests/cases/recovery.rs) | Actual synthetic file writes, replacement and reopening preserved metadata and separated profiles. Blocking writes retained the previous snapshot. Simulated offline, sign-in, unsupported, cancelled and stale attempts retained entries. Only a confirmed matching event consumed a temporary entry. Permanent items survived. |
| [Restart](tests/cases/restart.rs) | A separate Windows test process reserved a restore generation and exited without running Rust destructors. Reopening acquired the lock, recovered the record and rejected the old generation. Partial staging was ignored. Invalid committed data was rejected without overwriting it. Only the selected page and safe Keep running pages started. Deferred activation preserved selection. |

During development, two failing tests exposed stale successes after a newer checkpoint or closure. Another exposed replacement of unresolved recovery data by a later sign-in page. The fixes invalidate superseded attempts on checkpoint and reject conflicting saves until the original recovery is resolved. All three regression tests passed in the final run.

## Reproduce

The run used Rust and Cargo 1.101.0, `x86_64-pc-windows-gnu`, `serde` 1.0.230 and `serde_json` 1.0.157. A local copy under `policy/target/verify/policy` held the temporary Cargo lockfile. The copy included `Cargo.toml`, `README.md`, `src` and `tests`, with `shared/examples.json` at the same relative path as in the checkout. Test fixtures were disposable and synthetic. The Jae transcripts are local at `policy/target/verify/ack-before.log` and `policy/target/verify/ack-checks.log`.

Run from the crate directory after resolving dependencies in the integration workspace or running `cargo fetch` in an isolated copy. Set `RUSTDOCFLAGS=-D warnings` for the documentation gate.

```text
cargo fmt --all -- --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline --all-targets
cargo test --locked --offline --doc
cargo doc --locked --offline --no-deps
```

## Integrated evidence

The preceding results describe the isolated P3 worktree. The combined
[Jae run](../evidence/jae/66b4445/windows.txt) uses the root lockfile.
The [42 native recovery checks](../evidence/mac/66b4445/recovery08.txt) and
[nine restart checks](../evidence/mac/66b4445/disk08.txt) ran with the real
macOS recovery library and controlled renderer events. The
[full](../evidence/mac/66b4445/rec08.jsonl) and
[minimal](../evidence/mac/66b4445/minrec08.jsonl) window tests ran Servo.
Each released a verified hidden t19 under injected pressure, kept the draft
on t01 and retained the failed restore through a 503 until a successful retry.

The [three-launch Mac workflow](../evidence/mac/66b4445/work08.jsonl)
demonstrates durable generations, failed and successful restarts, a protected
draft, Keep running and deferred Keep loaded activation. In the
[ordinary-page workflow](../evidence/mac/66b4445/ordinary08.jsonl),
restarting and reviewing an address did not resubmit either form.
Explicitly submitting the reviewed URL made a single new GET.

With the connection closed before any HTTP response,
[full](../evidence/mac/3cd58b1/dropfull10.jsonl) and
[minimal](../evidence/mac/3cd58b1/dropmin10.jsonl) each retained a t01 draft
in document 1 and recovered t19 in document 2. In the
[workspace test](../evidence/mac/3cd58b1/dropwork10.jsonl), Visit Later
retained its entry after failure and consumed it only on verification.
The selected t24 recorded generations 1 through 4 across the original
load, two failed attempts and the successful third launch. The URL stayed
unchanged and t20 waited for activation.

Only verified fixture content is eligible for automatic release. Profile tests cover records and
simulated pages. A physical power cut, live multi-profile isolation, suspension
and the amount of memory reclaimed remain unverified. See the
[measurement report](../bench/REPORT.md).
