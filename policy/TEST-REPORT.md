# P3 verification on Jae

The Windows run passed 32 behavior tests and one compile-only documentation example on 27 December 2026 UTC. Formatting, Clippy with warnings denied and Rust documentation with warnings denied also passed. The base was `d798b6536b64dd1d07d7606de578d197bc9aaa1c`. This report accompanies the tested policy sources.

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

The run used Rust and Cargo 1.101.0, `x86_64-pc-windows-gnu`, `serde` 1.0.230 and `serde_json` 1.0.157. A local copy under `policy/target/verify/policy` held the temporary Cargo lockfile. The copy included `Cargo.toml`, `README.md`, `src` and `tests`, with `shared/examples.json` at the same relative path as in the checkout. Test fixtures were disposable and synthetic. The Jae transcript is local at `policy/target/verify/checks.log`.

Run from the crate directory after resolving dependencies in the integration workspace or running `cargo fetch` in an isolated copy. Set `RUSTDOCFLAGS=-D warnings` for the documentation gate.

```text
cargo fmt --all -- --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline --all-targets
cargo test --locked --offline --doc
cargo doc --locked --offline --no-deps
```

## Native checks still required

No Servo view, macOS pressure signal, native disk barrier, hardware power cut or RAM measurement was exercised. Profile separation here covers recovery files only. The shared interface has no suspend command. Neither hiding a page nor a successful simulated release demonstrates reduced engine activity or footprint.

The integration owner should start with policy off in the regular `test` profile. Verify the engine can identify safe requests and protected state, then exercise one saved unload and a failed and retried restore against known content. Check matching events, actual view destruction, restored page state and both visible panes before enabling automatic unload. Treat unknown capabilities as unsupported and keep unsafe pages live. Leave timed memory comparison to P4.
