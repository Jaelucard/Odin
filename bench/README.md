# Odin measurements

Run from the repository root using Python 3.12 or newer. The benchmark and offline
tests use the standard library. The Windows and Darwin collectors keep separate
series. Functional smokes and synthetic traces do not measure performance.

## Verify on Jae

Use the integrated checkout containing [P2's frozen workload](../workload/README.md).
In a P4-only worktree put the P2 checkout root on `PYTHONPATH`, read-only, and
set `PYTHONDONTWRITEBYTECODE=1`. Workload v1 fixture revision 2 is pinned to
`8329cbb36b4742a279ec53cc7bfba0033baf68d5`. P4 checks `freeze.json` and the five
input file hashes before running or replaying. A changed release needs a new baseline.

```powershell
uv run --no-project --python 3.12 python -m unittest discover -s bench/tests -t . -v
uv run --no-project --python 3.12 python -m unittest -v workload.test_workload
uv run --no-project --python 3.12 python -m bench plan --system Darwin --suite final
uv run --no-project --python 3.12 python -m bench verify-smoke evidence/mac/66b4445/on08-24.json --tabs 24 --variant full-on --revision 66b44458cbb5723b1b4d075e1521e749c4b9f126 --system Darwin
```

`verify-smoke` replays a functional record on Jae without launching a browser.
It checks the expected variant, revision, tasks, polls, deactivations, two
inventories and final protected observations. Functional replay rejects
timing fields even inside attempts and final observations. `report` rejects
functional records, including ones with timing data added to them.

The tests use known process trees, byte counts, fake clocks, intentional failure
controls and P2's 318 recorded Chrome action states. The recorded Chrome tests
skip when their evidence files are absent. No unit test launches a browser.

This optional **untimed** check exercises P4's Chrome settings and tab adapter
through P2's disposable headless socket transport on Jae. Its only extra dependency
is P2's WebSocket client. The [original Windows observations](evidence/jae-chrome-controls.json)
record effective settings. The [repeat with final checks](evidence/jae-final-checks.json)
also preserves page inventories and fresh states alongside the prior observations.
A [late draft loss control](evidence/jae-late-draft.json) cleared the hidden
synthetic draft after 72 successful attempts. The final read caught the empty
value in the same document with all 24 tabs still present.
These runs do not test Darwin, the native pipe, AppKit or Servo.

```powershell
uv run --no-project --python 3.12 --with websockets==17.4 python -m bench.tests.chrome_control --out out/jae-final-checks.json
```

## Single Windows tester

Use the [x64 media build](../scripts/windows.md#build-and-launch-the-native-browser)
on one Windows 11 desktop. Use the same display, scaling, system boot, power
source, power plan and battery saver setting for a series. Allow an unobscured
1280 by 800 logical window. The timed collector needs Python 3.13 or newer
with a high-resolution monotonic performance counter. The environment helper
sets `ODIN_MEDIA_PREFIX` for SDK identity checks. Run each command separately.
Use a new output path on every attempt. Use the release built for the current
revision. For a previous build, set `$rev` to the revision printed when it
was built and use the matching source and test scripts.

```powershell
. .\scripts\windows-env.ps1
Set-OdinWindowsEnvironment
$rev = git rev-parse HEAD
$odin = Join-Path $PWD "out\$rev\minimal-media\odin.exe"
uv run --no-project --python 3.13 python -m bench plan --system Windows --suite minimal-final
uv run --no-project --python 3.13 python -m checks.chrome_visibility --balanced --out "out\$rev\visibility"
uv run --no-project --python 3.13 python -m bench smoke --browser chrome --tabs 24 --out "out\$rev\chrome-24"
uv run --no-project --python 3.13 python -m bench smoke --browser odin --odin $odin --revision $rev --window minimal --policy on --tabs 24 --out "out\$rev\minimal-on-24"
uv run --no-project --python 3.13 python -m bench verify-smoke "out\$rev\minimal-on-24\smoke.json" --system Windows --variant minimal-on --revision $rev --tabs 24
uv run --no-project --python 3.13 python -m bench probe
```

Repeat the smokes with 1 and 8 tabs, then check minimal policy off. A
functional pass tests the requested interactions and protected work. It
does not establish memory savings. The probe checks attribution with a real
child and grandchild. Defer timing whenever the probe or the visibility
diagnostic fails, a competing browser, build or test is running, the machine
is busy or the display is off. Leave personal profiles and sessions alone.

The Windows launcher assigns the suspended root process to a private Job
Object before allowing it to run. Each sample sums
[private working set](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex2)
once per live member, including helpers. The collector checks process
creation times, retries changed process sets for up to 60 ms, and records
the retry count on each sample.
A scored sample that still contains the GStreamer plugin scanner is invalid.
Private commit and shared commit stay separate. A fall in resident memory
without lower private commit makes the comparison inconclusive. Windows
bytes and Mac physical footprint use different accounting. Report each
system separately, even on identical workloads.

The collector rejects low-memory notifications, memory load above 80% or
less than 2 GiB of available physical memory. It checks the active session,
input desktop and screen saver and keeps the system and display awake
during a trial. A monitor that is already asleep can escape detection.
Only use `--quiet-confirmed` after personally verifying quiet conditions
and an active display. The policy retains tabs under normal pressure.
Injected recovery checks belong outside a measured series.

For the full window, repeat the smoke and replay commands with
`--window full` and `--variant full-on` or `--variant full-off` as
appropriate. The same Windows binary supports both windows. Run
`checks.native_workflow`, including its separate `--disconnect` case, and
`checks.native_ordinary` before measuring. Each uses disposable profiles
and the private fixture server. Verify both policy modes with
`checks.native_window` in each window. See the
[workspace checks](../scripts/windows.md#check-the-full-window).

After all gates pass, start with `scale-1`, then `scale-8`, `baseline`,
`policy` and `minimal-final`, checking each report before proceeding.
Then `ui` compares minimal and full, and `final` compares the full window
against Chrome Balanced. Keep timing deferred until all controls hold.
For example, in a verified quiet session run the following commands.

```powershell
$suite = 'scale-1'
uv run --no-project --python 3.13 python -m bench run --suite $suite --odin $odin --revision $rev --quiet-confirmed --out "out\$rev\$suite"
uv run --no-project --python 3.13 python -m bench report "out\$rev\$suite"
```

Windows `minimal-final` uses five pairs of Chrome Balanced and minimal
policy on at 24 tabs. This Windows-only suite describes the minimal
window. Only the full-window `final` comparison can decide the target.
Historical Mac records without an explicit platform replay as Darwin.

## Single Mac tester

Use the exact source snapshot and release bundle from the integration lead.
The [measurement report](REPORT.md) gives the run sequence and remaining gates.
Keep the original minimal release for historical inspection. Use the minimal
mode of the signed, media-enabled binary for the functional baseline.
Use one Mac, one browser at a time, a stable power source and mode, the same display, and room for a
1280 by 800 point window. Leave the test window frontmost and unobscured.
Pause project builds, other GUI automation and stress tests. Defer if the Mac
is busy or under pressure. Never close unrelated apps. An existing Chrome or
Odin session can block a timed trial. No special permissions are needed by design.

Run these checks from the snapshot root after the build has finished.
Use a Python 3.12+ executable in place of `python3.12` if needed. The build script
places the binaries under `out/<revision>/<variant>`. The snapshot contains
`REVISION`. In a clean Git checkout use `REV=$(git rev-parse HEAD)` instead.

```sh
REV=$(cat REVISION)
FULL="$PWD/out/$REV/full-media/Odin.app/Contents/MacOS/Odin"
python3.12 -m bench probe
python3.12 -m bench plan --suite baseline
python3.12 -m checks.chrome_visibility --balanced --out "out/$REV/check-visibility"
python3.12 -m bench smoke --browser chrome --tabs 1 --out "out/$REV/check-chrome-1"
python3.12 -m bench smoke --browser chrome --tabs 8 --out "out/$REV/check-chrome-8"
python3.12 -m bench smoke --browser chrome --tabs 24 --out "out/$REV/check-chrome-24"
python3.12 -m bench smoke --browser odin --odin "$FULL" --revision "$REV" --window minimal --policy off --tabs 1 --out "out/$REV/check-odin-1"
python3.12 -m bench smoke --browser odin --odin "$FULL" --revision "$REV" --window minimal --policy off --tabs 24 --out "out/$REV/check-odin-24"
```

The probe must identify exactly its own child and grandchild using actual
Darwin ledger data. Smoke opens a new profile and checks setup and two returns
without requiring Memory Saver. It writes only `smoke.json` with no timing or RAM
data. Use `--tabs 8` to isolate hidden timer, playback and transfer failures.
The Chrome default is `/Applications/Google Chrome.app/Contents/MacOS/Google Chrome`.
Override with `--chrome /absolute/path/to/executable` if needed. Profile paths
are never accepted. Every `--out` directory must be new.

Once the lead has verified functionality and quiet conditions, run the baseline.
`--quiet-confirmed` is the operator's confirmation of those conditions.
The runner also takes a local lock, checks for common competitors, checks
memory pressure and the Mac session at every sample and matches pre/post power
and boot identity. A lock, sleeping main display or missing graphical session
invalidates collection. The separate Python-only API test in `bench.tests.test_native`
checks the actual Darwin interfaces even if no comparison is eligible.

```sh
python3.12 -m bench run --suite scale-1 --odin "$FULL" --revision "$REV" --quiet-confirmed --out "out/$REV/scale-1"
python3.12 -m bench run --suite baseline --odin "$FULL" --revision "$REV" --quiet-confirmed --out "out/$REV/baseline"
python3.12 -m bench report "out/$REV/baseline"
```

For the later integrated release set `REV` again from its own snapshot. Require
verified native recovery first. If any protected work is lost, stop, disable
automatic unloading and send the failure evidence back to Jae for investigation.
Each command below is a separate series. Check its outcome before proceeding.

```sh
REV=$(cat REVISION)
FULL="$PWD/out/$REV/full-media/Odin.app/Contents/MacOS/Odin"
python3.12 -m bench smoke --browser odin --odin "$FULL" --revision "$REV" --window full --policy on --tabs 24 --out "out/$REV/check-full-24"
python3.12 -m bench run --suite policy --odin "$FULL" --revision "$REV" --quiet-confirmed --out "out/$REV/policy"
python3.12 -m bench run --suite ui --odin "$FULL" --revision "$REV" --quiet-confirmed --out "out/$REV/ui"
python3.12 -m bench run --suite final --odin "$FULL" --revision "$REV" --quiet-confirmed --out "out/$REV/final"
python3.12 -m bench report "out/$REV/final" --json
python3.12 -m bench run --suite stress --odin "$FULL" --revision "$REV" --quiet-confirmed --out "out/$REV/stress"
```

| Suite | Tabs | Pairs | Reference | Candidate | Platform |
| --- | ---: | ---: | --- | --- | --- |
| scale-1 | 1 | 1 | Chrome Balanced | Minimal, policy off | Mac, Windows |
| scale-8 | 8 | 1 | Chrome Balanced | Minimal, policy off | Mac, Windows |
| baseline | 24 | 2 | Chrome Balanced | Minimal, policy off | Mac, Windows |
| policy | 24 | 2 | Minimal, policy off | Minimal, policy on | Mac, Windows |
| minimal-final | 24 | 5 | Chrome Balanced | Minimal, policy on | Windows only (descriptive) |
| ui | 24 | 2 | Minimal, policy on | Full, policy on | Mac, Windows |
| final | 24 | 5 | Chrome Balanced | Full, policy on | Mac, Windows |
| stress | 38 | 1 | Chrome Balanced | Full, policy on | Mac, Windows |

The optional scale cases isolate collection and background behavior before the
baseline. Odd pairs start with the reference. Even pairs reverse the order. Policy and UI
checks run the same full binary with different launch switches. Windows
`minimal-final` is descriptive. The 38-tab
case stays separate. Only `final` can meet or miss the 25% target.

## What counts

- Each launch has an empty disposable profile, private temporary directory
  and new loopback fixture origin. Both browsers run identical no-store pages
  with one setup pass and no custom filtering. Chrome gets no extensions,
  sync or debugger socket. A private pipe uses CDP. An isolated Local State
  seeds [Chromium's enabled state 2 and Balanced level 1](https://chromium.googlesource.com/chromium/src/+/HEAD/components/performance_manager/public/user_tuning/prefs.h).
  The live settings page must return both values before and after work.
  Settings closes outside measurement. CDP detaches after each visit so an
  attached debugger does not keep inactive pages alive.
- Select t01, settle 5 seconds and run P2's two cycles in fixed 2-second slots.
  At 24 tabs this is `[0, 96000)` ms with 384 raw points, including all returns.
  At 38 tabs it is `[0, 152000)` ms with 608 points. A separate sampler uses
  absolute 250 ms deadlines. P4 allows up to 100 ms of scheduling lateness or
  enumeration time. Gaps, overruns and partial windows invalidate the series.
- The Mac collector uses [Darwin's per-process physical footprint](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/sys/resource.h)
  in bytes via `proc_pid_rusage`. It sums kernel ledger charges once per PID.
  There is no RSS fallback or additional shared-page deduction. This is a
  browser process total. It cannot identify every shared physical page.
  Capture the isolated root, group, recursive descendants, same-bundle helpers
  and tracked orphans. Check birth times for PID reuse. A disappearing helper
  permits one complete re-enumeration. Missing access, a reused root or Chrome
  without helpers blocks the comparison. Point sampling can miss very short
  processes and cannot attribute system services outside the browser tree.
- Time selection through the first verified **action**, including loading,
  restoring, attaching and checking readiness. A readiness read alone cannot
  finish the timer. Send each action once and only poll a declared asynchronous
  result. P2 checks the exact origin, identity, state and protected document.
  Background progress is read once while hidden against the previous verified
  snapshot. The 5-second task timeout includes every step. Keep initial roles.
- Check the protected draft and scroll position on the first ready read after
  selection, before an action could overwrite the evidence. A reported
  deactivation requires a newer server-issued document number than the
  previous visit. Both checks also run during offline replay.
- With Odin policy off, every return must report no deactivation and every
  final tab must be ready. With policy on, only hidden, unprotected, reload-safe
  standby or dormant tabs may unload. A restore must be reported by `select`.
  The same eligibility check applies to both final inventories.
- Chrome reports a discard via `document.wasDiscarded` once per document on
  the first ready read after selection. A hidden, unprotected, reload-safe
  foreground task may return this way, including an active-role task. Never
  force discards. Reject releases during setup, initial focus, background
  work, actions, polls and final reads. A document must remain stable during
  an attempt. Counts cover observed returns. A release after the last visit
  may appear only in Odin's inventory or go unobserved in Chrome.
- After the sampler stops, check the entire inventory twice, bracketing fresh
  read-only observations of the protected documents and last selected page.
  Require the exact tab IDs and URLs, continuous documents, preserved draft,
  scroll position and fresh hidden timer, media and transfer progress. No tab
  is selected for these checks. Chrome lists page targets through CDP and
  checks document visibility on read. Odin reports visibility and load state
  for every tab. Eligible hidden pages may remain unloaded. Smoke uses the
  same checks. Neither the sample window nor the return counts include them.
- Missing work, timeout, failure, mismatched controls or protected loss blocks
  a score. For valid trials take the median of sampled process totals, then the
  median of trial medians per browser. Savings are
  `100 × (1 − candidate / reference)`. Report each pair and the ranges.
  P4's predeclared volatility rule marks a series inconclusive if either
  browser's trial-median range exceeds 10% of its median or paired savings
  span more than 10 percentage points. These are conservative implementation
  choices. Each browser has 100 standby attempts in the final series.
  Count returns at or below 250 ms. The proposed 95/100 gate remains open.

Preserve the entire output directory on the test machine. Keep Mac evidence
private when returning it to Jae. `run.json` pins the schedule, host, build, library hashes and controls.
The engine hash is required for every suite. Every series with policy on
also requires the recovery library hash. Failing to record a library across
an entire series invalidates it even if every file agrees. Early policy-off
builds can omit the recovery library.
Each `trial-NN.json` contains raw process samples and per-task records, including
failed and pending observations, role, cycle and timing. Each observation
records its own deactivation signal, separate from the attempt total. The
`final` record includes inventories, document reads and post-sampling timestamps.
Replay rejects older trials without that evidence. Setup is outside the interval.
`report.json` and `report.md` preserve the reduction and failures.
`report` replays raw state and timing through the frozen checks, ignoring any
old summary. A failed trial stops the series. Keep it and start a new directory
after a fix. Exit 0 means a valid descriptive series or a passing final.
Exit 1 means invalid, inconclusive or missed. Exit 2 signals a command,
environment, smoke or evidence-loading failure.

## Odin control interface

Launch the real binary with `--bench --profile-dir <empty-path> --window minimal|full
--policy off|on --width 1280 --height 800` on either platform. Use UTF-8 JSON lines over
stdin/stdout, logs on stderr, one request at a time and increasing integer
`seq`. Reply with `{"seq":1,"ok":true,"value":null}` or
`{"seq":1,"ok":false,"error":"reason"}`. Startup allows 30 seconds, requests
share the task deadline and quit allows 5 seconds.

| `op` | Extra request fields | Successful `value` |
| --- | --- | --- |
| `info` | None | Object with full SHA `build`, `window`, `policy`, `width`, `height` |
| `open` | `id`, `url`, `role`, `protection`, `reload_safe` | Null after opening and selecting the test page |
| `select` | `id` | `{"deactivated":true}` if restoring, otherwise false |
| `eval` | `id`, `script` | JSON string from the fixture expression in that tab without selecting it |
| `inventory` | None | Array of all tabs with `id`, `url`, `load` and boolean `visible`, including unloaded tabs |
| `quit` | None | Null before normal exit |
