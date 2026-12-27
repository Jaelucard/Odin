# Odin test ledger

Development and integration are local to Jae. The Mac is a test destination only.
All commits are local. No installer or public distribution was created.

## Current handoff

**The [tested Mac app](README.md#open-the-tested-build) is available for disposable browsing.**
Its [build and signature record](evidence/mac/16be0dc/build06.txt) identifies
`16be0dcefc1b464b537623483a501e2496d64f34` and the hashes of the executable,
both libraries and icon. Automatic unloading defaults to off. For the current
functional evidence, see [the compatibility matrix](workload/COMPATIBILITY.md).
For the exact test commands and the decision on RAM and responsiveness, see
[the measurement report](bench/REPORT.md).

The Mac preflight detected a locked session and an existing Chrome process.
No valid timed pairs exist. Do not use smoke records to estimate RAM or
latency. Recheck Chrome's hidden timer on an unlocked Mac with a fresh
profile and normal pressure before any comparison.

## Integration history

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

The [29ddebe native run](evidence/mac/29ddebe) passed six checks each on the minimal and full windows, including real background playback, transfer and timer progress. Both policy-on recovery cases rejected a bad response, retained the record and restored the intended page on retry. Two other tests failed. A route change during a script evaluation stopped the eight-tab smoke. Visit Later stored its link but kept a verified source open. An isolated Mac disk test reproduced the second failure. Foundation refused to open the existing directory for synchronization. Opening its POSIX directory descriptor and calling `fsync` succeeded.

The [second independent review](evidence/jae/reviews/29ddebe-review.txt) reproduced interrupted restart, stale saved-link Retry, overlapping history and benchmark acceptance errors. The integrated fixes preserve the original confirmed GET, durably advance every retry and reconcile refused traversals with the visible document. P4 revision `c64d022` rejects policy-off releases and ineligible active-tab releases. All [eight invalid controls](evidence/jae/reviews/12998ec-replay.txt) now fail the comparison. `12998ec` protects possible page edits without storing entered text. `893c807` fixes the Mac directory operation.

At `8056c92` the Linux container on Jae passed the [seven direct adapter checks](evidence/jae/servo/8056c92-fixtures/adapter.jsonl) and [all four frozen sessions](evidence/jae/servo/8056c92-sessions/adapter.jsonl) with real Servo and media. `8a27a20` distinguishes same-document URL changes from document replacement. `254a566` adds response status and per-view script error diagnostics. The fixed public sample at `a2c133d` passed [six of eight](evidence/jae/servo/a2c133d-public/adapter.jsonl). The 85-file Mac snapshot at `8056c92` verified and typechecked. The standalone diagnostic using an older bridge is incompatible with the new generation argument. Only a build with the matching library can be assessed.

The [matched `8056c92` Mac build](evidence/mac/8056c92/build03.txt) then
passed all four functional workload sizes, 7 of 8 public cases, both window
recovery checks and a workflow with real disk state. The public MDN page passed
its DOM checks but emitted an exception. Its cause is unknown. One dormant
page returned from a real deactivation in a 24-tab run. The local tests
deliberately exercise failed loads separately from successful pages.

A third independent review found three defects at `702ff55`. Refused
history requests could hide intervening edits, a failed restore could retain
GET permission after editing, and activating the second split pane could
change the durable selection. The [portable regressions](evidence/jae/2b205c4/swift-linux.txt)
and [Windows checks](evidence/jae/2b205c4/windows.txt) passed after repair.
Both native windows passed [input](evidence/mac/2b205c4/full05.jsonl) and
[recovery](evidence/mac/2b205c4/rec05.jsonl) checks on `2b205c4`. The earlier
[formatting and runner failure](evidence/jae/9f8d0aa/windows.txt) remains in
the record alongside the [corrected run](evidence/jae/669c62e/windows.txt).

The [first split capture](evidence/mac/2b205c4/split05.png) showed the left
page first in the selected tab while the right page had focus. At `16be0dc`
the [actual button](evidence/mac/16be0dc/work06.jsonl) led with the active
page in both directions without swapping the panes. The
[corrected image](evidence/mac/16be0dc/split06.png) and
[72-attempt full run](evidence/mac/16be0dc/on06-24.json) are preserved.
The later [Darwin API test](evidence/mac/f926b76/collector-01.txt) checked
real process attribution using two owned Python processes. `ef38625` added
offline replay for functional records, including independent validation of
every action and the final inventories.

The [unclassified run](evidence/mac/a274a48/ordinary07.jsonl) at `a274a48`
then tested the normal GET rules against a local site without trusting
the fixture manifest for classification. Real form submission counts stayed
at one GET and one POST across restart even with Keep running. The edited
page, both form responses and the saved link remained available as addresses.
Only a verified GET selected at exit and a separate Keep running GET started
automatically. The deferred link waited for selection. Neither the typed
draft nor the POST value appeared in the two metadata files.

Jae retained [Windows tests](evidence/jae/a274a48/windows.txt),
[portable Swift checks](evidence/jae/a274a48/swift-linux.txt),
[the first 12 offline Mac replays](evidence/jae/a274a48/mac-replay-06.txt),
[eight real Linux adapter checks](evidence/jae/servo/a274a48-fixtures/adapter.jsonl)
and [four Linux sessions](evidence/jae/servo/a274a48-sessions/adapter.jsonl).
The Linux media runs advanced their playheads but reported ALSA and
GStreamer diagnostics. The [Mac ordinary-page run](evidence/mac/a274a48/ordinary07.txt)
reported an OpenGL texture warning. Keep these limitations with the results.

## Open boundaries

- The regular profile has local library and recovery files. No private or
  multi-profile live session is enabled. Simulation is labelled. The engine
  runs in process. Keep real credentials and sensitive work out of the app.
- Typed text is protected while a view is live. It is not backed up. Only
  confirmed browser GETs qualify for automatic restart. Unknown content cannot
  authorize pressure release or consumption of an unverified saved link.
- Native AppKit role and press checks passed in simulation. A later
  [foreground rerun](evidence/mac/2b205c4/smoke05-blocked.txt) could not
  acquire a key window while locked. Actual VoiceOver announcements and web
  content accessibility remain unverified. Follow the [manual checks](ui/README.md)
  in an interactive Mac session.
- The live adapter does not guarantee suspension or synchronous release of
  memory. macOS 14 and Intel compatibility were not tested. A texture warning
  occurred on the Mac and audio output was unavailable in the Linux container.
  Document and media progress checks do not establish visual fidelity or audible
  playback on every page.
- The reversible defaults are expandable long URLs, one address following
  the active pane, in-window simulated profile changes and projects first.
  The proposed 95 of 100 standby returns within 250 ms remains undecided.
