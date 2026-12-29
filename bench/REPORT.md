# Working memory and return times

**No valid comparison yet.** On 27 December 2026 UTC, the MacBook Pro was
unable to provide a controlled comparison window. There are zero timed pairs.
Savings, trial medians, ranges and the number of standby returns within 250 ms
are unmeasured. The 25% target is undecided. Neither profiling iteration has
been used.

## Windows readiness

The Windows build at [1de9e64](../evidence/jae/1de9e64/build.json)
is a native x64 Win32 host using the same frozen pages and Servo adapter
as the Mac. All Windows evidence below is functional. There are zero
valid Windows timing pairs. Windows private working set and Mac physical
footprint are separate metrics.

[Nine functional runs](../evidence/jae/1de9e64/functional.jsonl) covered
Chrome and minimal Odin with policy off and on. Each passed 3, 24 and 72
actions at 1, 8 and 24 tabs respectively. All 297 actions replayed
successfully. These Chrome smokes do not set or verify Memory Saver.
A [separate diagnostic](../evidence/jae/1de9e64/visibility.json) confirmed
Balanced settings, a single visible page and progress in the hidden timer.

The [native window tests](../evidence/jae/1de9e64/window-off.jsonl) passed
input, history, recovery, timer, transfer and media cases with policy off
and [with policy on](../evidence/jae/1de9e64/window-on.jsonl). A
[disconnected retry](../evidence/jae/1de9e64/window-drop.jsonl) also passed.
The same release DLL passed [eight direct engine tests](../evidence/jae/1de9e64/adapter-fixtures.jsonl)
and [three session sizes](../evidence/jae/1de9e64/adapter-sessions.jsonl).

[Preflight](../evidence/jae/1de9e64/probe.json) exited 2 on memory pressure
at 87% load (2,096,996,352 bytes available, low-memory notification 0),
before reaching the process scan or child attribution. Neither the process
scan nor child attribution was verified by that record. Across the nine runs
in [functional.jsonl](../evidence/jae/1de9e64/functional.jsonl), ambient
system-wide peak load reached 95%, minimum available physical memory fell to
815,837,184 bytes (below 1 GiB), and the low-memory notification stayed false.
Use these figures only to assess machine conditions. They cannot measure
browser RAM, policy savings or return times.

The [cold launch check](../evidence/jae/1de9e64/controls.json) starts with an
empty GStreamer registry and passed with one live process when `info` returned
(4.265 s). The host finishes media initialization before acknowledging its
first control request. As development and test observations outside the
retained `1de9e64` records, earlier runs reported readiness while a plugin
scanner was active and hit transient graphics-cache locks at shutdown. The
host retries transient cleanup lock errors for up to ten seconds and surfaces
any remaining failure, and the tests verify removal of disposable profiles.

Use the [Windows protocol](README.md#single-windows-tester) for controlled
collection. Keep the desktop quiet and unlocked. Do not close personal
applications on someone else's behalf. Record pressure, the power plan,
the session and the boot identity throughout each series. A smaller
resident set with no reduction in private commit is inconclusive.
The minimal window can run `scale-1`, `scale-8`, `baseline`, `policy` and the
descriptive Windows-only `minimal-final`. The `ui`, `final` and `stress` suites
require `--window full` and are unavailable for this minimal Windows build.
Only a controlled full-window `final` result can settle the target.

## What stopped collection on the Mac

| Check on the same M2 Pro | Result |
| --- | --- |
| [First collector probe](../evidence/mac/dde64ad/probe01.txt) | Darwin reported elevated memory pressure. |
| [Chrome, one tab](../evidence/mac/8056c92/chrome03-1.json) | Functional setup and two returns passed in a disposable profile. |
| [Chrome, eight tabs](../evidence/mac/8056c92/chrome03-8.json) and [24 tabs](../evidence/mac/8056c92/chrome03-24.json) | The timer task t06 reported visible with zero hidden progress on the first return. Both runs are invalid. |
| [Fresh Chrome diagnostic](../evidence/mac/90dd1b2/visibility-a.json) and [Balanced diagnostic](../evidence/mac/90dd1b2/visibility-b.json) | Each saw all eight documents visible in one normal window, even after settling. Only the selected document had focus. The second verified Memory Saver state 2, aggressiveness 1. No visibility override was used. |
| [Foreground check](../evidence/mac/2b205c4/smoke05-blocked.txt) | macOS reported the screen locked. The app remained inactive. Whether the lock explains the Chrome observations is unknown. |
| [Darwin collector tests](../evidence/mac/f926b76/collector-01.txt) | All 11 native tests passed, including one actual footprint read on two owned Python processes. |
| [Signed app preflight](../evidence/mac/66b4445/probe08.txt) and [screen check](../evidence/mac/66b4445/screen08.txt) | A running Chrome process blocked the probe. The Mac was still locked. [Pressure samples](../evidence/mac/66b4445/conditions08.txt) also moved between normal and warning during functional testing. |
| [Updated runner](../evidence/mac/cc43dd7/tests11.txt) and [bundle checks](../evidence/mac/cc43dd7/components11.txt) | All 30 tests passed. Four synthetic configurations with the actual bundle hashes passed and all 11 required omissions failed. These exercises used no browser memory samples. |
| [Latest probe](../evidence/mac/cc43dd7/probe11.txt) and [live API check](../evidence/mac/cc43dd7/tests11-stdout.txt) | [Pressure was normal](../evidence/mac/cc43dd7/conditions11.txt). Chrome was still present and the screen was still locked. The probe exited 2. No visibility or timed run followed. |

The foreground test, diagnostic and preflight have different acceptance criteria.
The two Python processes validate the accounting interface only. The
[Windows headless check](../evidence/jae/90dd1b2/visibility.json) saw the correct
visibility transitions. Windows and Linux results stay outside the Mac series.
No unrelated apps were closed to obtain a quiet machine.

## Browser evidence

- The [first minimal release](../STATUS.md) is retained at `954f766`. It lacks
  the native media path and later inventory checks, so it cannot establish a
  valid historical baseline for this workload. The reproducible comparison
  baseline uses the media-enabled app in minimal mode with policy off.
- At `8056c92`, [minimal off](../evidence/mac/8056c92/off03-24.json) and
  [full on](../evidence/mac/8056c92/on03-24.json) completed 72 attempts each.
  One dormant page, t23, returned from deactivation on the first cycle in the
  full run. The [38-tab case](../evidence/mac/8056c92/full03-38.json) completed
  114 attempts without a deactivated return.
- At `2b205c4`, [minimal off](../evidence/mac/2b205c4/off05-24.json),
  [full on](../evidence/mac/2b205c4/on05-24.json) and
  [38 full on](../evidence/mac/2b205c4/full05-38.json) completed all attempts.
  The [signed build at `16be0dc`](../evidence/mac/16be0dc/build06.txt)
  passed [72/72 with 24 tabs](../evidence/mac/16be0dc/on06-24.json) in full
  mode with policy enabled. These later runs observed no deactivated returns.
  None of these successful runs reported protected state loss.
- The [signed release at `66b4445`](../evidence/mac/66b4445/build08.txt)
  passed all 72 observations in each 24-tab configuration, including
  [minimal off](../evidence/mac/66b4445/off08-24.json),
  [minimal on](../evidence/mac/66b4445/minon08-24.json) and
  [full on](../evidence/mac/66b4445/on08-24.json).
  [Independent replay on Jae](../evidence/jae/3cd58b1/replay-signed-66b4445.txt)
  verified all 357 observations across six runs covering 1, 8, 24 and 38
  tabs. No protected loss or deactivated return was observed in that set.
  [Ten damaged controls](../evidence/jae/66b4445/review-controls.txt) were
  rejected, including a cleared draft, lost scroll position and a claimed
  restore without a new document.
- These functional records deliberately omit timings and process samples.
  Releasing a view does not establish how many bytes Servo reclaimed. Automatic
  release responds to actual pressure signals. A quiet run may have no releases.

## Exact next run (Mac)

This section covers the next timed run on the Apple Silicon MacBook Pro (for
Windows, see [Windows readiness](#windows-readiness) and the
[Windows protocol](README.md#single-windows-tester)). Use the same test-only
Mac after its owner has unlocked the session and
finished with Chrome. Leave other apps alone. Wait for normal memory pressure,
a stable power source and an unobscured 1280 × 800 point window. Stop project
builds, stress and other UI automation on this Mac during collection. Use
the [updated runner](../evidence/jae/cc43dd7/snapshot-cc43dd7.txt)
at `cc43dd7` with the [signed app](../evidence/mac/66b4445/build08.txt)
at `66b4445`. The same executable and both libraries are used for all
Odin variants. The runner checks library identities before launching either
browser and again on replay.

```sh
set -eu
ROOT=/Users/eaj/.t3/projects/odin/native-test
REV=66b44458cbb5723b1b4d075e1521e749c4b9f126
RUNNER=cc43dd7d918dcfca51b5a1f94a9cc6c8e5565581
ODIN="$ROOT/snapshots/$REV/out/$REV/full-media/Odin.app/Contents/MacOS/Odin"
cd "$ROOT/snapshots/$RUNNER"
test "$(cat REVISION)" = "$RUNNER"
test "$("$ODIN" --version)" = "$REV"
codesign --verify --deep --strict "$ROOT/snapshots/$REV/out/$REV/full-media/Odin.app"
mkdir -p "out/$RUNNER"
OUT=$(mktemp -d "$PWD/out/$RUNNER/series.XXXXXX")
printf '%s\n' "$OUT"
python3.12 -m bench probe >"$OUT/probe.txt" 2>&1 || { cat "$OUT/probe.txt"; exit 2; }
python3.12 -m checks.chrome_visibility --balanced --out "$OUT/visibility"
python3.12 -m bench smoke --browser chrome --tabs 8 --out "$OUT/chrome-8"
python3.12 -m bench smoke --browser chrome --tabs 24 --out "$OUT/chrome-24"
for config in minimal-off minimal-on full-on; do
  python3.12 -m bench smoke --browser odin --odin "$ODIN" --revision "$REV" \
    --window "${config%-*}" --policy "${config#*-}" --tabs 24 --out "$OUT/$config-24"
done
```

The visibility diagnostic verifies Balanced in its own disposable profile.
The functional smoke checks exercise page behaviour with fresh profiles.
Each measured Chrome trial verifies Balanced again before and after the work.
If any command fails, preserve the entire folder and return the failure to Jae.
In particular, stop if any hidden page reports visible, any task is missing, or
any protected page changes unexpectedly. Recheck the quiet conditions before
the next commands. The operator must be able to confirm them.

```sh
for suite in baseline policy ui final; do
  python3.12 -m bench run --suite "$suite" --odin "$ODIN" --revision "$REV" \
    --quiet-confirmed --out "$OUT/$suite" || break
  python3.12 -m bench report "$OUT/$suite" || break
done
```

Run stress separately only when the previous results have been examined and
pressure is normal. The stress comparison cannot replace the 24-tab series.

```sh
python3.12 -m bench smoke --browser chrome --tabs 38 --out "$OUT/chrome-38"
python3.12 -m bench smoke --browser odin --odin "$ODIN" --revision "$REV" \
  --window full --policy on --tabs 38 --out "$OUT/full-on-38"
python3.12 -m bench run --suite stress --odin "$ODIN" --revision "$REV" \
  --quiet-confirmed --out "$OUT/stress"
python3.12 -m bench report "$OUT/stress"
```

Keep every `run.json`, `trial-NN.json` and report for private, checksum-verified
return to Jae. Replay from the raw files on Jae with `python -m bench report
<series-directory>`. Never select only successful trials from different series.

## Decision rule (Mac)

This section summarizes the MacBook Pro decision rule. Windows uses its own
separate series with private working set plus the private-commit
non-regression rule in [Single Windows tester](README.md#single-windows-tester).
The [protocol](README.md) uses one fresh browser at a time. Two pairs each
compare the baseline, policy switch and product window. Five final pairs
alternate order between Chrome Balanced and Odin full on. Count all helpers
and sum Darwin `ri_phys_footprint` once per PID, retaining the kernel’s
shared-page accounting. Record 384 samples at 250 ms intervals over both
working cycles, including returns. The 38-tab run uses 608 samples separately.

Require all 24 tasks and zero protected loss. Take each trial’s median and
then each browser’s median across the five trials. Report the individual pairs,
ranges, timeouts and `100 × (1 − Odin / Chrome)`. A relative spread over 10%
or paired savings spread over 10 percentage points is inconclusive. Only a
valid, stable result of at least 25% meets the RAM target. No speculative tuning
is justified before measurement.

Return latency runs from selecting the original tab to its first successful
page action, including reload. Count 10 standby pages × 2 cycles × 5 trials
for each browser. The proposed 95 of 100 within 250 ms is still open.
