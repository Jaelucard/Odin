# Minimal reproductions

## Start locally

Run `python -m workload.server` on the test host from the repository root.
Use its printed loopback origin for the paths below. Start a fresh server
for each browser. Keep tests in disposable environments. The deterministic
pages make no external requests. The standalone pending-frame case uses its
own server. The public cases require ordinary Internet access.

For the retained Mac test snapshot, set `ORIGIN` to the printed address
and run the media-enabled bundle in minimal mode. Stop this app before
running the automated cases.

```sh
rev=66b44458cbb5723b1b4d075e1521e749c4b9f126
cd "/Users/eaj/.t3/projects/odin/native-test/snapshots/$rev"
odin="$PWD/out/$rev/full-media/Odin.app/Contents/MacOS/Odin"
test "$("$odin" --version)" = "$rev"
"$odin" --minimal --policy off --url "$ORIGIN/page/t01" --url "$ORIGIN/page/t02"
```

In a clean local Git checkout use `rev=$(git rev-parse HEAD)` and stay at
the checkout root after [building the bundle](../README.md#reproduce).

## Local cases

| Path | Reproduction | Required observation |
| --- | --- | --- |
| `/page/t01` | Focus the draft, type `Atlas plan`, switch to t02 and return. Click Review and then Edit. | Both the draft and the preview contain the text on review. Edit clears only the preview. No submission occurs. |
| `/page/t02` | Click View Summit. Click Back to index. | The URL ends in `?view=map#stop` and the heading becomes Summit. Both the original path and Index return on Back. |
| `/page/t03` | Scroll to 960 CSS px. Click Mark this position. Scroll on and remove the mark. Repeat at 390 px if possible. | The mark reads 960 and the page stays at 960 until the next scroll. The toolbar keeps its height. |
| `/page/t04` | Type `beac` into Find. Reset. | Only Beacon remains, then all four items return. Typing here leaves t01 untouched. |
| `/page/t05` | Click Check service. Wait for Maintenance, then Retry. | A real HTTP 503 precedes HTTP 200 and Gate 4. A never-failing stub must fail this check. |
| `/page/t06`, `/page/t07`, `/page/t08` | Start each in the foreground. Select t01. Read each hidden document twice across separate returns. | Running timer callbacks, silent PCM playhead frames and verified transfer bytes increase while hidden on the original documents. A stopped job or blocked decoder fails. |
| `/page/t09` | Scroll to 1480 px, mark, clear and return to the top. | The mark reads 1480. The 90 sections remain available and the page returns to zero. |
| `/page/t10` | Set Quantity to 4 and then Reset. | Price moves from 7 to 28 and back to 7. |
| `/page/t14` | Press Tab to focus Directions, then press Space twice. | Platform 5 opens and closes in a native details element. |
| `/page/t16` | Apply colour and clear. | The centre canvas pixel changes to RGBA 36,154,112,255 and back to transparent black. |
| `/page/t19` | Record the page, navigate away and reopen the original GET. Scroll to 2310, mark and clear. | A new document appears under the correct ID with all 90 sections. Its mark reads 2310. No draft or POST is replayed. |
| `/repro/retry` | Visit on a fresh server. Follow Retry or reload once. | The first document returns 503. The second returns 200 with Recovered. HTTP status and transport failure are separate checks. |
| `/repro/disconnect` | Navigate directly, then try a known-good fixture. | Chrome reports an empty response. The shell should expose failure and allow recovery without losing unrelated tabs. |
| `/repro/no-bridge` | Try the readiness expression from the driver. | Despite visible Ready text the result is JSON null. Never count it as a completed task. |

The [manifest](manifest.json) gives every step, expected value and selector.
For an exact interactive expression, run this on the test host.

```sh
python -c "from workload.driver import expression, load_manifest, session; t=session(load_manifest(),24)[2]; print(expression()); print(*map(expression,t['setup']+t['actions']),sep=chr(10))"
```

## Separate Mac recovery controls

The product and the latest test code have different revisions. The following
commands run the retained app with the newer harness. Each case uses a
temporary profile and a separate loopback server. Keep automatic pressure
injection out of the performance trials.

```sh
set -eu
root=/Users/eaj/.t3/projects/odin/native-test/snapshots
apprev=66b44458cbb5723b1b4d075e1521e749c4b9f126
harness=3cd58b1e40220c22658ecc2c28ca020d6c1df6e7
cd "$root/$harness"
test "$(cat REVISION)" = "$harness"
odin="$root/$apprev/out/$apprev/full-media/Odin.app/Contents/MacOS/Odin"
test "$("$odin" --version)" = "$apprev"
out=$(mktemp -d "$PWD/controls.XXXXXX")
printf '%s\n' "$out"
python3.12 -m checks.native_ordinary --odin "$odin" --revision "$apprev" --out "$out/forms"
for window in full minimal; do
  python3.12 -m checks.native_window --odin "$odin" --revision "$apprev" \
    --window "$window" --policy on --case recovery --disconnect --out "$out/drop-$window"
done
python3.12 -m checks.native_workflow --odin "$odin" --revision "$apprev" \
  --disconnect --out "$out/drop-restart"
```

The ordinary-page case submits both forms once and checks the request counts
through restart, address review and Return. In the other cases the server
closes a connection before sending a response. A failed t19 restore must
keep the record, a retry must load a new t19 document, and the live t01
draft must remain on its original document. The workflow separately checks
Visit Later and two failed t24 loads before the third launch. Remove
`--disconnect` and use new output paths to repeat the HTTP 503 control.

## Native control pipe example

For the integrated minimal app's isolated `--bench` mode, P4 controls the
profile, origin and runner. The following illustrates one exchange for a
fixture server on port 8000. Substitute the actual ephemeral port. Send a
single JSON line and wait for its matching successful response before the
next. The eval response's `value` is a JSON string. Decode it and run the
host's [independent checks](README.md#chrome-and-servo-bridge) after every step.

```jsonl
{"seq":1,"op":"open","id":"t01","role":"active","protection":["unsaved"],"reload_safe":false,"url":"http://127.0.0.1:8000/page/t01"}
{"seq":2,"op":"select","id":"t01"}
{"seq":3,"op":"eval","id":"t01","script":"JSON.stringify(window.odin ? window.odin.read() : null)"}
{"seq":4,"op":"eval","id":"t01","script":"JSON.stringify(window.odin.step({op:'input',target:'#draft',value:'Atlas plan'}))"}
{"seq":5,"op":"eval","id":"t01","script":"JSON.stringify(window.odin.step({op:'click',target:'#review'}))"}
{"seq":6,"op":"eval","id":"t01","script":"JSON.stringify(window.odin.step({op:'click',target:'#edit'}))"}
{"seq":7,"op":"quit"}
```

For asynchronous steps poll the read expression only. Keep the original
verified state until a step succeeds. Never rerun setup to hide a lost draft.
A failed t07 start should be checked again manually in a fresh window with
a real click to distinguish missing user activation from decoder support.
Record both results separately.

## Pending child document

Run `python -m workload.repro_pending` and open the printed origin.
A hidden iframe holds its response until Finish frame or a 60-second safety
limit. While the heading says Interactive, toggle the panel. It should
become visible with `aria-expanded=true`. Click Finish frame. The heading
changes to Loaded and the panel stays open. A shell waiting on load before
accepting all input may leave the control inaccessible. Keep that result
separate from a network timeout. Start a new process to repeat the case.

For the corresponding public check, open the
[W3C accordion example](https://www.w3.org/WAI/ARIA/apg/patterns/accordion/examples/accordion/)
in a clean regular test window. Record load completion independently of
whether the first example header can toggle its panel. Use
[public.json](public.json) for the other seven cases. Preserve every failed
attempt and keep live-site observations outside the performance trials.
