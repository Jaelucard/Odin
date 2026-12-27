# Odin test ledger

Development and integration are local to Jae. The Mac is a test destination only. No release or public distribution.

| Handoff | State |
| --- | --- |
| Shared interfaces | Local baseline `d798b65` from this project's `9fa2f61`. Five independent T3 worktrees started on Jae. |
| P1 | Servo 0.9.0 adapter through `5328b83`. The Mac passed the AppKit contract and the [native Servo release probe](evidence/mac/88d0fa9/probe-release.txt). The first minimal signed release at `954f766` is preserved. |
| P2 | Frozen workload 1, fixture revision 2 at `8329cbb`. Windows Chrome completed four sizes, 318 actions and 134 viewport checks. Public tests passed 7/8, with a W3C timeout. Matrix and raw evidence at `92e0762`. |
| P3 | Integrated `2ff6fc5`. 35 policy tests and a compiled documentation example passed on Jae. A verified page now survives a final sync error after atomic replacement. The previous entry may reappear after a power loss. Automatic unloading stays disabled by default. |
| P4 | `64ca217` checks inventory and protected state after the final sample. All five synthetic runs missing a tab failed replay, and a hidden draft cleared after 72 successful actions failed in disposable Chrome. No measured Mac result. |
| P5 | `bb74b1f` passed 32 AppKit simulation checks, yet screenshots showed clipped titles. `e200226` typechecked without the three actor warnings, passed 46 checks and displayed legible tab titles at 24 and 38 tabs. See [Mac evidence](evidence/mac/e200226). Integrated `0edc712` for draft protection and renderer failures. |

The independent review at `f3b0095` reproduced six issues. Fixes cover overlapping history requests, draft-preserving Visit Later, post-load errors, refusal before restore, failures after the recovery file was replaced and final benchmark inventory. The expanded Mac harness at `7878bb0` found 17 accessibility failures in 76 checks. Test evidence is in [the original failure log](evidence/mac/7878bb0/shell3-smoke.txt). Repair `f817774` is integrated. App-owned bitmap and accessibility checks do not establish a VoiceOver pass.

At `c4dce66` the Mac passed [all 80 AppKit simulation checks](evidence/mac/c4dce66/shell4-smoke.txt). The [minimal live run](evidence/mac/dde64ad/min01.jsonl) passed native input, resize, scroll and policy-off checks. The history check omitted a fragment required by the frozen manifest. The timer and transfer never saw a hidden document. Jae reproduced the visibility defect on Linux with real playback as well. The build now applies a checksum-bound, private Servo script override. The original Cargo cache and frozen workload stay unchanged.

On Jae, the Linux container built both Servo targets with GStreamer and Rust 1.101.0. The restart integration test passed with the real disk store and synthetic events. The Mac SDK passed plugin and silent playback checks. Both full app typechecks passed at `75a6911`. The [Mac collector probe](evidence/mac/dde64ad/probe01.txt) deferred trials under memory pressure.

The 25% RAM saving at 24 tabs remains a target. No comparison is valid without the complete workload, matched Mac trials, verified Chrome Memory Saver and zero protected state loss.
