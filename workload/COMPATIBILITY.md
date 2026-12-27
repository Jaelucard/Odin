# Compatibility and baseline status

On 27 December 2026 UTC, the [signed Apple Silicon release](../evidence/mac/66b4445/build08.txt)
`66b4445` passed **357 of 357 functional observations** and seven of eight
public checks. The 24-tab runs used a single media build with two window
choices and both policy settings in the minimal window.
The [measurement report](../bench/REPORT.md) covers the separate RAM target.

## Local workload 1, fixture revision 2

Use local commit `8329cbb36b4742a279ec53cc7bfba0033baf68d5` for the frozen inputs.
The [driver contract](README.md) lists the exact input digest. The Windows counts
come from [619 raw rows](evidence/jae-chrome.jsonl) with Python 3.12.13. Each
return column counts complete tasks. Actions include setup and both returns.

### MacBook Pro, Apple Silicon

Each record covers one complete task at setup or in one of two return cycles.
The following six runs on `66b4445` were untimed. [Replay on Jae](../evidence/jae/3cd58b1/replay-signed-66b4445.txt)
confirmed every observation, with zero protected-state failures and zero
returns from deactivation. A dash means that configuration was not run.

| Tabs | Minimal off | Minimal on | Full on |
| ---: | --- | --- | --- |
| 1 | [3/3](../evidence/mac/66b4445/off08-1.json) | - | - |
| 8 | [24/24](../evidence/mac/66b4445/off08-8.json) | - | - |
| 24 | [72/72](../evidence/mac/66b4445/off08-24.json) | [72/72](../evidence/mac/66b4445/minon08-24.json) | [72/72](../evidence/mac/66b4445/on08-24.json) |
| 38 | - | - | [114/114](../evidence/mac/66b4445/on08-38.json) |

The [full](../evidence/mac/66b4445/full08.jsonl) and
[minimal](../evidence/mac/66b4445/min08.jsonl) windows each passed six
checks with policy off, covering keyboard and pointer input, resize, scroll,
history, recovery and three continuing background tasks. With pressure
injected and policy on, [full](../evidence/mac/66b4445/rec08.jsonl) and
[minimal](../evidence/mac/66b4445/minrec08.jsonl) released the eligible t19,
retained a t01 draft and recovered t19 after a failed HTTP 503 restore.

The [three-launch workflow](../evidence/mac/66b4445/work08.jsonl) verified
both split-pane focus directions, typed text, shortcut handling, an archived
link, failed and successful restarts and deferred activation. The
[window capture](../evidence/mac/66b4445/split08.png) shows both live
pages and the focused title first. In [ordinary-page mode](../evidence/mac/66b4445/ordinary08.jsonl),
one GET form and one POST form were submitted. Neither was resubmitted on
restart. Reviewing the address and pressing Return made a fresh GET. The
[updated test driver](../evidence/mac/c2c6762/audit09.txt) confirmed the
same counts on this app and checked the engine directly.

The [separate transport control](../evidence/mac/3cd58b1/audit10.txt)
closed the connection before an HTTP response. Both windows recovered
the hidden page on retry without changing the live draft. Visit Later
retained the link through failure. The selected page survived two failed
attempts and reopened on the next launch. The [harness identity](../evidence/mac/3cd58b1/identity10.txt)
ties these checks to the same signed product. See the
[commands](REPRODUCTIONS.md#separate-mac-recovery-controls).

### Earlier Mac controls and failures

This table uses `8056c92`. These runs have no RAM samples.

| Tabs | Odin minimal, policy off | Odin full, policy on | Chrome 159.0.8154.113, first disposable run |
| ---: | --- | --- | --- |
| 1 | [3/3](../evidence/mac/8056c92/off03-1.json) | No run | [3/3](../evidence/mac/8056c92/chrome03-1.json) |
| 8 | [24/24](../evidence/mac/8056c92/off03-8.json) | No run | [Stopped at t06, cycle 1](../evidence/mac/8056c92/chrome03-8.json) |
| 24 | [72/72](../evidence/mac/8056c92/off03-24.json) | [72/72](../evidence/mac/8056c92/on03-24.json) | [Stopped at t06, cycle 1](../evidence/mac/8056c92/chrome03-24.json) |
| 38 | No run | [114/114](../evidence/mac/8056c92/full03-38.json) | No run |

The minimal window recorded zero deactivations at 24 tabs. The full window
restored one dormant tab, t23, on the first return and ended with all 24 ready.
The 38-tab run recorded zero deactivations. No Odin run above reported a
protected-state failure. In the two failed Chrome cases the timer advanced
but still reported a visible document and zero hidden progress. The later
tasks were never attempted. The driver left the expected hidden state intact.

Subsequent [ordinary](../evidence/mac/90dd1b2/visibility-a.json) and
[Balanced](../evidence/mac/90dd1b2/visibility-b.json) probes each observed one
Chrome window. All eight pages reported visible even after focus changed.
Only the selected page had focus. The Mac was later confirmed locked. Repeat
on the unlocked Mac before drawing a conclusion about the browser.

| Later Mac build | Minimal off, 24 | Full on, 24 | Full on, 38 | Deactivated returns |
| --- | --- | --- | --- | ---: |
| `2b205c4` | [72/72](../evidence/mac/2b205c4/off05-24.json) | [72/72](../evidence/mac/2b205c4/on05-24.json) | [114/114](../evidence/mac/2b205c4/full05-38.json) | 0 |
| `16be0dc` | No run | [72/72](../evidence/mac/16be0dc/on06-24.json) | No run | 0 |

The earlier [Odin eight-tab failure](../evidence/mac/29ddebe/minsmoke8.json)
rejected a script result when the current document changed its own URL.
Separating document identity from URL verification fixed both t02 cycles.
The [full window](../evidence/mac/8056c92/full03.jsonl) and
[minimal window](../evidence/mac/8056c92/min03.jsonl) passed input, resize,
scrolling, history and three continuing background tasks. The
[full-window recovery control](../evidence/mac/8056c92/rec03.jsonl)
retained a draft through a failed HTTP 503 restore and a verified retry.
The [live product workflow](../evidence/mac/8056c92/work03.jsonl)
exercised split focus, Visit Later, restart and lazy activation.

### Jae, Windows and isolated Linux development checks

The following setup, return, action and forced GET counts are for Chrome
159.0.8154.60 headless on Windows. The separate
[Linux Servo runs](../evidence/jae/servo/66b4445-sessions/adapter.jsonl)
used the C interface, GStreamer backend and P4 functional runner without AppKit.

| Tabs | Setup | Return 1 | Return 2 | Verified actions | Fresh dormant GETs | Linux Servo records |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 1/1 | 1/1 | 1/1 | 5 | 0 | 3/3 |
| 8 | 8/8 | 8/8 | 8/8 | 35 | 0 | 24/24 |
| 24 | 24/24 | 24/24 | 24/24 | 107 | 12 | 72/72 |
| 38 | 38/38 | 38/38 | 38/38 | 171 | 40 | 114/114 |

Chrome exercised 318 action observations, 13 additional controls and 134
[viewport checks](evidence/jae-layout.jsonl). Hidden timer, player and transfer
progress advanced on the same documents. No protected-state mismatch occurred
in the positive runs. Deliberate draft loss, stale or paused work, a missing
bridge, wrong identity, a skipped click and wrong navigation were rejected.
The controls also exercised keyboard text entry, HTTP 503 and recovery, and
a dropped connection. The [reproduction guide](REPRODUCTIONS.md) separates
these controls from the working sessions.

The [repeat Windows run](../evidence/jae/b993f43/chrome-functional.json)
checked Chrome Balanced before and after each disposable session. All
213 setup and return observations passed. The [Linux adapter suite](../evidence/jae/servo/3cd58b1-fixtures/adapter.jsonl)
also rejected genuine connection drops on an ordinary visit and a restore,
then successfully revisited the same URL in each case.

A separate [input check](evidence/jae-input-routing.jsonl) typed in t01, used
Space to toggle t14 twice, returned to the intact draft and clicked both
buttons by pointer coordinates. During [reproduction checks](evidence/jae-repro-steps.jsonl)
the four documented JS expressions passed in Chrome. A raw DevTools Enter
down/up pair failed to open t14. The [event trace](evidence/jae-keyboard.jsonl)
shows it emitted no keypress or click. Sending Enter with the carriage return
or using Space activated the control in both directions. This explains the
test input issue on Jae. The Mac window checks above tested native input routing independently.

The Windows dormant probe explicitly navigated each target away and back
via a fresh GET. It cannot establish memory reclamation or Chrome Memory Saver
behaviour. No RAM, latency or battery estimates come from these runs.

## Public no-login set

[Public manifest v3](public.json) contains each URL, manual action, JS expression
and independently expected fields. An attempt requires a completed top-level
load within 20 seconds, HTTP 200, matching origin and path, all boolean probes
and zero observed uncaught JS exceptions. Each probe runs once on a fresh browser.
Timeout or an unexpected destination fails. These live pages can change. Keep
their results outside the frozen workload and report failures even if a later
attempt works.

The first three columns use Windows Chrome. Both Servo columns use the same
v3 probes in separate processes via the native library. See the
[current Mac evidence](../evidence/mac/66b4445/public08.jsonl),
[earlier Mac evidence](../evidence/mac/8056c92/public03.jsonl) and
[Linux evidence](../evidence/jae/servo/a2c133d-public/adapter.jsonl).

| Site and check | Chrome v1 | Chrome v2 | Chrome v3 | Linux Servo | Mac Servo |
| --- | --- | --- | --- | --- | --- |
| [Example Domain](https://example.com/) title, SVG and information link | Heading failed | Pass | Pass | Pass | Pass |
| [Python tutorial](https://docs.python.org/3/tutorial/index.html) heading and link focus | Pass | Pass | Pass | Pass | Pass |
| [HTTP Semantics](https://www.rfc-editor.org/rfc/rfc9110.html) scroll to GET | Pass | Pass | Pass | Pass | Pass |
| [Wikipedia HTTP](https://en.wikipedia.org/wiki/HTTP) article and linked citation | Pass | Pass | Pass | Pass | Pass |
| [IANA status codes](https://www.iana.org/assignments/http-status-codes) table entries | Redirect failed | Pass | Pass | Pass | Pass |
| [MDN details](https://developer.mozilla.org/en-US/docs/Web/HTML/Reference/Elements/details) code sample and scroll | Scroll failed | Sample failed | Pass | One exception | One exception |
| [W3C accordion](https://www.w3.org/WAI/ARIA/apg/patterns/accordion/examples/accordion/) toggle and panel | Timeout | Timeout | Timeout | Timeout | Pass |
| [W3C tabs](https://www.w3.org/WAI/ARIA/apg/patterns/tabs/examples/tabs-automatic/) selection and visible panel | Pass | Pass | Pass | Pass | Pass |

MDN returned HTTP 200 and the expected destination, heading, sample and scroll
results on both Servo hosts. Each view also reported one exception, so the
case failed. Only counts were retained. The underlying cause is unknown.
The [earlier Linux run](../evidence/jae/servo/254a566-public/adapter.jsonl)
also failed Wikipedia and W3C tabs when Servo reported completion before
the DOM was ready. The later build waits for the same document to complete.

**Why the probes changed.** The [first run](evidence/jae-public.jsonl) used
[these expressions](evidence/public-v1.json). The Example page returned a title
and SVG with no h1. IANA redirected to the canonical registry path. MDN's
smooth scrolling did not synchronously place its target. The [diagnostic
observations](evidence/jae-public-diagnostics.jsonl) and [layout check](evidence/jae-public-layout.jsonl)
show the differences. Version 2 checks the current title and rendered graphic,
requests the canonical path directly and scrolls instantly to a fully visible heading.

The [second run](evidence/jae-public-v2.jsonl) with [v2 probes](evidence/public-v2.json)
missed MDN's example. A [follow-up observation](evidence/jae-mdn-diagnostic.jsonl)
found eight light-DOM pre elements at load and none after the site updated.
Its [custom elements](evidence/jae-mdn-elements.jsonl) then contained the pre
elements in shadow roots. Version 3 requires the same code sample in either
location. The [third run](evidence/jae-public-v3.jsonl) retains the accordion
timeout.

**Open failure.** The [accordion diagnostic](evidence/jae-accordion-diagnostic.jsonl)
showed one pending document request, an interactive DOM, no completed load
event and a working toggle. Its cause is unresolved. The separate
[local reproduction](repro_pending.py) demonstrates how a pending child
document can produce those symptoms. It does not establish the site's cause.
[Chrome observations](evidence/jae-pending-frame.jsonl) show the panel opened
before load and stayed open after the frame finished.

## Repeat a check

```sh
uv run --no-project --python 3.12 --with websockets==17.4 python -m workload.check_public --output workload/.local/public.jsonl
uv run --no-project --python 3.12 --with websockets==17.4 python -m workload.check_public --case accordion --output workload/.local/accordion.jsonl
python -m unittest -v workload.test_workload workload.test_public
```

Only the first two commands visit public sites. Use new output paths. A nonzero
public run leaves a row for each site including failures. The harness retains
observed booleans, counts, public case URLs and error categories. It saves no
profile directories, page text, session tokens, cookies or raw network traffic.
Use the public manifest's manual steps in a clean native window. Keep the
native benchmark control pipe restricted to loopback fixtures.
