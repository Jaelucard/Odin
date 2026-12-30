# Odin test ledger

Development and integration are local to Jae. The Mac is a test destination only.
All commits are local. No installer or public distribution was created.

## Current handoff

### Windows

The [current Windows workspace](README.md#open-on-windows) uses the same
executable as the minimal window. Select `--window full` for the workspace.
The minimal window remains the default and automatic unloading is off.
The [native checks](scripts/windows.md#check-the-full-window) cover
the workspace and recovery using disposable profiles and local pages.

#### Minimal release evidence

[Build 1de9e64](evidence/jae/1de9e64/build.json) predates the full Windows
window. Keep the original record separate from later builds.

[All 297 task attempts](evidence/jae/1de9e64/functional.jsonl) passed across
Chrome and both minimal policy settings at 1, 8 and 24 tabs. The 13
native window checks also passed across
[policy off](evidence/jae/1de9e64/window-off.jsonl),
[policy on](evidence/jae/1de9e64/window-on.jsonl) and a
[dropped connection during recovery](evidence/jae/1de9e64/window-drop.jsonl).
The [collector preflight](evidence/jae/1de9e64/probe.json) rejected this
session at 87% memory load before process scanning or child attribution.
Heavy memory use would distort a comparison.

See the [Windows measurement record](bench/REPORT.md#windows-readiness)
for the remaining gates. The current build supports `ui`, `final` and
`stress`. The functional records here do not establish RAM savings or return times.

### Mac

The signed [351e56b result](bench/REPORT.md#mac-result-for-351e56b) passed
the 25% RAM target on the M2 Pro Mac. Odin used 402.16 MiB against Chrome
Balanced's 856.06 MiB on the frozen 24-tab workload. All 100 standby
returns finished within 250 ms in each browser. All ten trials replayed
on Jae. The [profiles and regression checks](evidence/mac/351e56b/profiling.md)
cover shared rendering, hidden images and split-pane recovery.

#### Prior Mac comparison

The verified `af93164` snapshot passed the three native builds, strict
code-signing checks, 3,362 Swift model checks and 80 simulation checks
on the M2 Pro. All six live page cases passed in minimal mode with policy
off and full mode with policy on. The workspace passed normal and dropped
connections. The ordinary-page test retained links without replaying
submissions or drafts. Five app-generated images showed intact content.
The renderer still logged a texture warning also seen on earlier builds.
These are functional checks. The Mac keeps the logs in the test snapshot.

In a separate [five-pair Mac comparison](bench/REPORT.md#mac-result-for-af93164),
the same revision met the 250 ms standby return target and missed the 25%
memory-saving target. The Mac retains the full evidence for that revision.

#### Earlier signed release

Use the [Mac launch instructions](README.md#open-on-mac) with the matching release.
The archived [build and signature record](evidence/mac/66b4445/build08.txt) identifies
`66b44458cbb5723b1b4d075e1521e749c4b9f126` and the hashes of the executable,
both libraries and icon. Automatic unloading defaults to off. For the current
functional evidence, see [the compatibility matrix](workload/COMPATIBILITY.md).
For the exact test commands and the decision on RAM and responsiveness, see
[the measurement report](bench/REPORT.md).

The Mac completed [357/357 observations](evidence/jae/3cd58b1/replay-signed-66b4445.txt)
in six untimed runs covering 1, 8, 24 and 38 tabs. No protected loss or
deactivated return was observed in these runs. Separate tests with injected
pressure verified a release and retry in both windows. The
[public sample](evidence/mac/66b4445/public08.jsonl) passed 7/8. MDN
returned HTTP 200 and matched the expected page checks, but Servo reported
one JavaScript exception. Its cause remains unknown.

The [archived Mac preflight](evidence/mac/cc43dd7/probe11.txt) detected a competing
Chrome process. The [screen check](evidence/mac/cc43dd7/tests11-stdout.txt)
reported a locked session. The [runner](evidence/mac/cc43dd7/identity11.txt)
is `cc43dd7d918dcfca51b5a1f94a9cc6c8e5565581`.
That preflight produced no valid timed pairs. Do not use smoke records to estimate RAM or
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

The [signed `a274a48` build](evidence/mac/a274a48/build07.txt) passed all
[285 functional attempts](evidence/jae/5ee011a/mac-replay-07.txt).
The [Linux audio diagnostic](evidence/jae/a274a48/linux-audio-diagnostic.txt)
isolated a GStreamer bus warning to engine shutdown after the hidden media
playhead advanced. The process exited normally. The
[Mac media logs](evidence/mac/a274a48/media07.txt) show the texture warning
but no matching GStreamer diagnostic.

### Review and current release

The fourth review confirmed the three earlier repairs. It found that a
damaged trace could hide a lost draft or scroll position during selection,
claim an unsupported deactivation, or mix timed and untimed evidence.
At `3fcebed`, collection and replay check protected fields before any
mutating action and require a newer document after a reported release.
The [before and after controls](evidence/jae/66b4445/review-controls.txt)
rejected all ten altered cases after repair. They include synthetic trials
and copies of a real trace. [Replaying the 17 archived files](evidence/jae/66b4445/mac-replay-08.txt)
preserved the 15 successes, the one actual deactivated return and the two
failed Chrome runs. The frozen workload did not change.

The same review found that submitting the URL from **Review address** could
return to the placeholder instead of opening the page. The Jae disk test
reproduced the problem. At `66b4445`, the [native request log](evidence/mac/66b4445/ordinary08.jsonl)
shows one original POST, no request when preparing the address and exactly
one separate GET when the actual field editor received Return. The original
placeholder stayed unmounted. The [split window](evidence/mac/66b4445/split08.png)
shows the active page title first and the draft still in focus.

The [Windows suite](evidence/jae/66b4445/windows.txt), [Swift routing,
model and disk checks](evidence/jae/66b4445/swift-linux.txt) and all
[four Linux sessions](evidence/jae/servo/66b4445-sessions/adapter.jsonl) ran
on this revision. Jae also passed [all four Chrome sizes](evidence/jae/b993f43/chrome-functional.json)
using temporary profiles and Balanced verified before and after each session.
These are headless Windows checks.

On the Mac, the same signed executable ran minimal off at 1, 8 and 24
tabs, minimal on at 24, and full on at 24 and 38. The
[native full](evidence/mac/66b4445/full08.jsonl) and
[minimal](evidence/mac/66b4445/min08.jsonl) windows each passed six cases
with policy off, including real input and hidden timer, transfer and media
progress. With policy on, [full](evidence/mac/66b4445/rec08.jsonl) and
[minimal](evidence/mac/66b4445/minrec08.jsonl) retained a draft on its
original document through a 503 and a successful retry on another tab.
The [three-launch workflow](evidence/mac/66b4445/work08.jsonl) verified
both pane directions, the narrow layout, Visit Later, overview, bookmarks
and deferred activation. With controlled renderer events, the native
library passed [42 recovery checks](evidence/mac/66b4445/recovery08.txt)
and [nine disk checks](evidence/mac/66b4445/disk08.txt). The
[diagnostic logs](evidence/mac/66b4445/media08.txt) contain OpenGL texture
warnings, with no GStreamer critical error in the available output.

### Follow-up on the form test

The Linux adapter test [read a document during replacement](evidence/jae/servo/66b4445-fixtures/forms.log).
`b993f43` limited the retry to the read. One of
[ten fresh runs](evidence/jae/servo/b993f43-fixtures/ten-form-runs.jsonl)
then timed out awaiting GET navigation. Two of twelve
[instrumented attempts](evidence/jae/servo/b993f43-fixtures/mouse01.jsonl)
recorded no mouse event before timeout. The
[second control](evidence/jae/servo/b993f43-fixtures/mouse03.jsonl)
passed 12/12 without the change. Waiting until the dynamic button itself
was the centre-point target passed [20/20 diagnostics](evidence/jae/servo/b993f43-fixtures/mouse02.jsonl).
These observations suggest a timing issue. They do not establish its exact
cause inside Servo.

The test-only change at `c2c6762` passed [all eight direct checks](evidence/jae/servo/c2c6762-fixtures/adapter.jsonl)
and [20 fresh processes](evidence/jae/servo/c2c6762-fixtures/twenty-form-runs.jsonl).
Each process made exactly one GET and one POST submission. Neither was
eligible for automatic restart. The [Windows rerun](evidence/jae/c2c6762/windows.txt)
passed 69 Python tests with one Darwin-only skip, 10 navigation tests,
37 Rust unit and integration tests, the documentation example, formatting
and Clippy. The [corrected Mac driver](evidence/mac/c2c6762/identity09.txt)
then passed both the [app](evidence/mac/c2c6762/ordinary09.jsonl) and
[direct engine](evidence/mac/c2c6762/abi09.jsonl) checks on the first run.
The [request counts](evidence/mac/c2c6762/audit09.txt) stayed at one
submission per form.

### Transport failure and final evidence

The test harness at `3cd58b1` can close a local connection before sending
any status, headers or body. This exercises the transport error separately
from the 503 path. The [Windows run](evidence/jae/3cd58b1/windows.txt)
passed 70 Python tests with one Darwin-only skip, 10 navigation tests,
37 Rust tests, one documentation example, formatting and Clippy. All
[eight direct Linux checks](evidence/jae/servo/3cd58b1-fixtures/adapter.jsonl)
passed. The app, collector and frozen workload are unchanged since `66b4445`.

Using the [same signed app](evidence/mac/3cd58b1/identity10.txt), the
[full](evidence/mac/3cd58b1/dropfull10.jsonl) and
[minimal](evidence/mac/3cd58b1/dropmin10.jsonl) windows rejected the
disconnected restore. Each loaded a new t19 document on retry and retained
the draft on its original t01 document. The [workspace run](evidence/mac/3cd58b1/dropwork10.jsonl)
kept the saved link until its verified reopen. The selected page failed
on restart and Retry, then returned on the third launch at the same address.
Only the selected t24 and Keep running t21 started then. The
[direct engine test](evidence/mac/3cd58b1/dropabi10.jsonl) independently
rejected a dropped connection on both open and restore and recovered on
the same URL. [Reproduction commands](workload/REPRODUCTIONS.md#separate-mac-recovery-controls)
use separate harness and product revisions.

The [Jae audit](evidence/jae/3cd58b1/native-record-audit.txt) matched all
64 files in archives 08 to 10, the split screenshot, build
logs, executable and library identities. It checked the raw recovery,
submission and public-page outcomes separately from the functional replay.

### Runner identity checks

The [before and after tests](evidence/jae/cc43dd7/library-identity-controls.txt)
show why comparing every trial against the same incomplete component list
was insufficient. A synthetic final series passed with the engine or
recovery library missing from every record. The runner at `cc43dd7` now
requires an engine hash for every series and a recovery hash for any
policy-on series. It checks both before starting and on replay. Original
minimal builds without recovery can still run policy-off controls.

The [Windows checks](evidence/jae/cc43dd7/windows.txt) passed 72 Python
tests with one Darwin-only skip, all Rust tests, the example, formatting
and Clippy. [Replaying 23 archived Mac records](evidence/jae/cc43dd7/replay-all-mac-records.txt)
preserved 21 successes, the two Chrome failures and one deactivated return
on the earlier `8056c92` build. These are functional records only.

Jae checked each source file against its local Git blob, decoded transfer
packet and materialized snapshot. The SHA-256 lists cover the
[signed product](evidence/jae/cc43dd7/snapshot-66b4445.txt),
[form checks](evidence/jae/cc43dd7/snapshot-c2c6762.txt),
[connection failures](evidence/jae/cc43dd7/snapshot-3cd58b1.txt) and
[updated runner](evidence/jae/cc43dd7/snapshot-cc43dd7.txt). The browser
sources, build inputs and frozen workload match across all four snapshots.

The decoded runner snapshot passed [29 checks on Jae](evidence/jae/cc43dd7/runner-snapshot-tests.txt)
with the Darwin check skipped, then [all 30 on the Mac](evidence/mac/cc43dd7/tests11.txt).
The live API check accounted for two owned Python processes. The
[bundle controls](evidence/mac/cc43dd7/components11.txt) used the actual
app and library hashes in synthetic metadata. All four complete configurations
were accepted and all 11 missing required components rejected. The Mac
[remained locked](evidence/mac/cc43dd7/tests11-stdout.txt) with
[Chrome already running](evidence/mac/cc43dd7/probe11.txt) despite normal
[pressure](evidence/mac/cc43dd7/conditions11.txt). No trial started.
Jae verified all 17 files in the [runner archive](evidence/mac/cc43dd7/reports11.zip).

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
