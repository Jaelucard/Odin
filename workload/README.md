# Odin workload v1

See the [compatibility matrix and baseline status](COMPATIBILITY.md) for measured
outcomes, and the [minimal reproductions](REPRODUCTIONS.md) for manual and
native test steps. The public set is separate and opt-in.

Run from the repository root on Python 3.12 or newer. The driver, HTTP server and tests
use the standard library. On Jae replace `python` with `uv run --no-project --python 3.12 python`.

```sh
python -m unittest -v workload.test_workload workload.test_public
python -m workload.server
```

The server prints a fresh `http://127.0.0.1:<port>` origin. Append `/page/t01` for the
draft, for example. Stop with Ctrl+C. It serves only fixture routes, accepts a matching
loopback Host and sets no-store. Use one new instance per browser run. Every page GET
increments that page's document number. The number resets on a fresh server.

## Frozen workload

[manifest.json](manifest.json) is the executable task list. [freeze.json](freeze.json)
pins its SHA-256 and the driver, server and page sources with LF line endings.
Use **workload 1, fixture revision 2** for trials. The SHA-256 of the entire freeze
file is `132a9c1a3879c03128223e2db8ac20777296b0c9323841b148d0adcea0b3c797`.
Record this digest as well as the workload version. Change the workload version
and establish a new baseline if changing content, checks or scheduling. Keep
layout-only repairs in separate fixture revisions. Never pool different inputs.

| Session | Active | Background | Standby | Dormant | Purpose |
| --- | ---: | ---: | ---: | ---: | --- |
| 1 | 1 | 0 | 0 | 0 | Unsaved draft |
| 8 | 5 | 3 | 0 | 0 | All live work |
| 24 | 5 | 3 | 10 | 6 | Working comparison |
| 38 | 5 | 3 | 10 | 20 | Separate stress case |

Each session is an ordered prefix of the same tasks. IDs and roles never change on
selection or restore. P4 owns all timing and memory measurements. Use one fresh
test profile, tab and target mapping per trial. Open the pages in order, select
before setup and execute setup **once**. Select t01, settle 5000 ms and run two
identical cycles. In each cycle `at_ms` is relative to that cycle's start. Slots are
2000 ms apart. A cycle lasts `max(at_ms) + 2000` ms. The 5000 ms task deadline
includes selection, any restore, the first verified action and all remaining steps.
Report overruns, missing results, state failures and timeouts. A late or failed
action must never appear as an instant success.

Select foreground tasks and measure through the first successful action, including
reloads. The readiness probe alone does not count. Observe t06, t07 and t08 while
hidden, without selecting or restarting them. Monitor actual browser deactivations
separately. The dormant role alone proves nothing about resource release. The two
24-tab cycles produce 20 standby returns per trial, 100 in five trials.

`protected`, `protection` and `reload_safe` describe **only these fixture pages**.
A draft, exact unsaved scroll position, continuing timer, playing audio and ongoing
transfer must survive on the original document. Treat any mismatch as a failure.
An unprotected page is eligible only at a known task boundary, when the host confirms
a replayable GET from this run's exact origin and path. Retain ordinary policy checks
for foreground panes, pending work and uncertain state. Never trust page-authored
metadata to permit real-world unloading or replay.

## Chrome and Servo bridge

```python
from workload.driver import check, expression, load_manifest, session
from workload.server import serve

data = load_manifest()
tasks = session(data, 24)
with serve() as origin:
    task = tasks[0]
    print(origin + task["page"])
    print(expression())                   # read the loaded document
    print(expression(task["setup"][0]))   # set the draft once
    print(expression(task["actions"][0])) # review on each return
```

Evaluate each generated expression in the intended tab's current main world. It
returns a JSON **string**. Decode it once with `json.loads`. Match the engine's tab
key, generation and actual URL separately. Keep the last verified state per tab.

1. Wait for `expression()` to return a state that passes
   `check(task, None, state, origin=origin)`. A missing script returns JSON null.
2. For each setup or return step evaluate `expression(action)` **once**. Pass a
   real activation for media playback when the engine supports it. Never grant
   a permission or change autoplay settings to manufacture a pass.
3. Call `check(task, action, state, previous, origin=origin)`. An empty list
   passes. Only `poll: true` allows subsequent read-only probes until the same
   deadline. Never replace `previous` with an unverified probe. Preserve the
   verified setup or previous-cycle snapshot across preflight reads.
4. Keep each raw state and any errors. Advance `previous` only on success. On
   failure retain the task and evidence. Do not retry a mutating operation.

The read expression is `JSON.stringify(window.odin ? window.odin.read() : null)`.
An example command is `JSON.stringify(window.odin.step({"op":"click","target":"#review"}))`.
Only the command is sent to the page. The host checks the actual origin, path
including query and fragment, ID, widget, document continuity, script faults,
foreground visibility and typed DOM values. Each intermediate step has its own
`expected`. The last uses the task's `expected`. Operations are DOM click,
input value plus input event, absolute scroll in CSS pixels, and read-only
`progress`. These JS steps exercise page behavior. Native key and pointer routing
still need separate engine tests.

The three jobs count timer callbacks, decoded silent PCM frames and verified
4096-byte blocks fetched from the fixture origin. Each hidden count must exceed
the previous total on the same document. The media file contains only unsigned
8-bit PCM silence. The browser's media element runs normally without a synthetic
timer fallback. An unsupported decoder or rejected play request fails the task.

## Untimed Chrome functional run

The optional Jae harness uses a local Google Chrome installation and a WebSocket
client for the DevTools connection. It creates a disposable profile and an
ephemeral loopback debug port for each session. It never attaches to an existing
browser. Set `ODIN_TEST_CHROME` to an executable path only if discovery fails.

```sh
uv run --no-project --python 3.12 --with websockets==17.4 python -m workload.check_chrome --output workload/.local/chrome.jsonl
```

Choose a new output path on every run. Use `--sizes 1 8` for a subset or
`--sizes` alone for failure controls. The harness uses both return cycles,
allows background activity before each cycle and skips benchmark pacing.
It navigates dormant targets to `about:blank` between visits, then requests the
original GET in the same target and checks that a fresh document arrived.
This isolates reconstruction from automatic policy, Memory Saver, native restore
and memory accounting. P4's timed runner must let each browser manage its own
lifecycle. Only P4's native measurements can establish a baseline.

## Layout regression

```sh
uv run --no-project --python 3.12 --with websockets==17.4 python -m workload.check_layout --output workload/.local/layout.jsonl --screenshots workload/.local/screens
```

The layout check loads all 38 pages at 320, 390 and 1280 CSS pixels. It also
checks all journals at 360, 412, 480 and 640. At 390 px in fixture revision 1
the sticky toolbar wrapped when a mark appeared and moved the document from 960
to 986 px. Revision 2 reserves a column for the mark at narrow widths. See the
[original failure](evidence/jae-narrow-before.jsonl) and [revision 2 observations](evidence/jae-layout.jsonl).
The prior desktop results remain at local commit `6bb5945`. Exclude those results
and the earlier [muted player failures](evidence/jae-muted-candidate.jsonl) from
revision 2 comparisons. [Current Chrome observations](evidence/jae-chrome.jsonl)
include the complete freeze digest.
