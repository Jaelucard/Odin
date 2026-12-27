# Compatibility and baseline status

On 27 December 2026 UTC, Jae ran Google Chrome 159.0.8154.60 headless on Windows
in new disposable profiles. All four local sessions passed. Seven of eight public
cases passed the final checks. The W3C accordion failed the load deadline. Servo
and macOS observations are pending.

## Local workload 1, fixture revision 2

Use local commit `8329cbb36b4742a279ec53cc7bfba0033baf68d5` for the frozen inputs.
The [driver contract](README.md) lists the exact input digest. The following counts
come from [619 raw rows](evidence/jae-chrome.jsonl) with Python 3.12.13. Each
return column counts complete tasks. Actions include setup and both returns.

| Tabs | Setup | Return 1 | Return 2 | Verified actions | Fresh dormant GETs | Servo on macOS |
| ---: | ---: | ---: | ---: | ---: | ---: | --- |
| 1 | 1/1 | 1/1 | 1/1 | 5 | 0 | Pending |
| 8 | 8/8 | 8/8 | 8/8 | 35 | 0 | Pending |
| 24 | 24/24 | 24/24 | 24/24 | 107 | 12 | Pending |
| 38 | 38/38 | 38/38 | 38/38 | 171 | 40 | Pending |

Chrome exercised 318 action observations, 13 additional controls and 134
[viewport checks](evidence/jae-layout.jsonl). Hidden timer, player and transfer
progress advanced on the same documents. No protected-state mismatch occurred
in the positive runs. Deliberate draft loss, stale or paused work, a missing
bridge, wrong identity, a skipped click and wrong navigation were rejected.
The controls also exercised keyboard text entry, HTTP 503 and recovery, and
a dropped connection. The [reproduction guide](REPRODUCTIONS.md) separates
these controls from the working sessions.

A separate [input check](evidence/jae-input-routing.jsonl) typed in t01, used
Space to toggle t14 twice, returned to the intact draft and clicked both
buttons by pointer coordinates. During [reproduction checks](evidence/jae-repro-steps.jsonl)
the four documented JS expressions passed in Chrome. A raw DevTools Enter
down/up pair failed to open t14. The [event trace](evidence/jae-keyboard.jsonl)
shows it emitted no keypress or click. Sending Enter with the carriage return
or using Space activated the control in both directions. This explains the
test input issue on Jae. Native input routing still needs its own check.

The dormant probe explicitly navigated each target away and back via a fresh GET.
Native restoration, automatic unloading, actual memory release and Chrome Memory
Saver behavior remain unverified. No RAM, latency or battery estimates come from
these runs. **The timed baseline is pending P4's paired Mac trials.** Use P4's
single collector, the exact same fixture digest and all task outcomes. A missing
task or lost protected state invalidates the comparison. Report the 38-tab
stress case separately.

## Public no-login set

[Public manifest v3](public.json) contains each URL, manual action, JS expression
and independently expected fields. An attempt requires a completed top-level
load within 20 seconds, HTTP 200, matching origin and path, all boolean probes
and zero observed uncaught JS exceptions. Each probe runs once on a fresh browser.
Timeout or an unexpected destination fails. These live pages can change. Keep
their results outside the frozen workload and report failures even if a later
attempt works.

| Site and check | Jae v1 | Jae v2 | Jae v3 | Servo on macOS |
| --- | --- | --- | --- | --- |
| [Example Domain](https://example.com/) title, SVG and information link | Heading failed | Pass | Pass | Pending |
| [Python tutorial](https://docs.python.org/3/tutorial/index.html) heading and link focus | Pass | Pass | Pass | Pending |
| [HTTP Semantics](https://www.rfc-editor.org/rfc/rfc9110.html) scroll to GET | Pass | Pass | Pass | Pending |
| [Wikipedia HTTP](https://en.wikipedia.org/wiki/HTTP) article and linked citation | Pass | Pass | Pass | Pending |
| [IANA status codes](https://www.iana.org/assignments/http-status-codes) table entries | Redirect failed | Pass | Pass | Pending |
| [MDN details](https://developer.mozilla.org/en-US/docs/Web/HTML/Reference/Elements/details) code sample and scroll | Scroll failed | Sample failed | Pass | Pending |
| [W3C accordion](https://www.w3.org/WAI/ARIA/apg/patterns/accordion/examples/accordion/) toggle and panel | Timeout | Timeout | Timeout | Pending |
| [W3C tabs](https://www.w3.org/WAI/ARIA/apg/patterns/tabs/examples/tabs-automatic/) selection and visible panel | Pass | Pass | Pass | Pending |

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
