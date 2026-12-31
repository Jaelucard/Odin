# Servo and the minimal test window

This module provides `ServoEngine() throws`, one AppKit surface per live
`PageKey`, and `MinimalWindowController(engine:)`. The app target supplies the
entry point, policy, disposable test directory, control pipe and bundle. The
product and minimal windows share the same adapter.

On Windows the [Win32 host](../winhost/src/main.rs) uses the same Rust
engine through [the C interface](include/odin_engine.h). Its
[build and checks](../scripts/windows.md#build-and-launch-the-native-browser)
use x64 MSVC and the GStreamer MSVC SDK. A media build initializes
GStreamer in `odin_create` before constructing Servo. Each ordinary minimal
launch creates a fresh disposable profile and empty GStreamer registry, so
plugin discovery adds scanner cost on every launch. Waiting for the scan to
finish keeps plugin discovery out of the ready signal and the measured
interval. Retain the writable exported GPU preference symbols. The WGL backend
writes to them at startup.

## Build identity and launch

The [Servo 0.9.0 crate](https://crates.io/crates/servo/0.9.0) is pinned exactly.
Its published source identifies commit
[`d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`](https://github.com/servo/servo/tree/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/servo)
and its crate SHA-256 is
`5de0c1cc3153484a47e50d950e9e03c2b9137e38bb18914005bdb0b141973e4f`.
Use the integration workspace's lockfile. Defaults are off. The base build
enables `aws-lc-rs`, `bundled`, `harfrust` and `js_jit`. It installs the TLS
provider before creating Servo, as in the [upstream embedding example](https://github.com/servo/servo/blob/d3c09dcb1e33f1106af961a2bb2e9db953b1edf8/components/servo/examples/winit_minimal.rs).
Without `servo/media-gstreamer` the [Servo backend](https://docs.rs/crate/servo/0.9.0/source/servo.rs)
uses dummy media. A silent PCM task still requires working decoding and playback.
Record the media variant and runtime separately from the base build.

The integrated build applies local Cargo path overrides. The
[preparation script](../tools/servo_visibility.py) checks the locked crate
archives and expected source text, creates private copies of `servo-script`
and `servo-script-bindings` and writes a configuration below the target
directory. This connects native visibility updates to the document and exposes
the navigation response status. Unmodified Servo did not advance the hidden
fixture counters on this host. Use the project build script for the tested
behavior. The registry cache is left intact.

The macOS and Windows builds pass `--shared-paint` to apply the
[viewport changes](../tools/servo_paint.py) to private copies of `servo`
and `servo-paint`. All four archives must match their lockfile checksums.
Both build scripts enable the matching `odin-engine/shared-paint` feature.
The standalone engine and the Linux fixture checks use the original
per-view renderers when built without that feature and those two overrides.

The [document.all override](../tools/servo_all.py) gives each document a live
[HTMLAllCollection](https://html.spec.whatwg.org/multipage/common-dom-interfaces.html#the-htmlallcollection-interface).
The collection is falsy but strictly distinct from undefined. YouTube uses
that distinction when it decides whether to hide search results. Only this
collection uses SpiderMonkey's undefined emulation flag and call trap.
The trap calls the generated `item` method so both paths use the same argument
conversion. Multiple matches return an ordinary live `HTMLCollection`. Both
collection types use length-aware property names, including embedded nulls,
and reject attempts to redefine indexed elements. The
[local check](../checks/document_all.py) covers these operations and tab
switches. Compare [Servo's proposal](https://github.com/servo/servo/pull/51246)
when updating the pinned crates. The modified Servo sources remain under
[MPL 2.0](https://mozilla.org/MPL/2.0/).

The Windows build passes `--media-source` to include the
[Media Source Extensions interfaces](../tools/servo_mse.py) and private
overrides for `servo-media-player` and `servo-media-gstreamer`. The window
owns its media object URLs. Attaching one checks the document's media policy
and uses the existing video renderer and playback controls. Revoking a URL
prevents a new attachment while the current player keeps its reference.
The [backend](../tools/servo_mse/backend/source.rs) uses one
[GStreamer MediaSource](https://gstreamer.freedesktop.org/documentation/mselib/gstmediasource.html)
per track in the same player. Sharing one native source across buffers can
stall in [GStreamer 1.28.10](https://github.com/GStreamer/gstreamer/blob/1.28.10/subprojects/gst-plugins-bad/gst-libs/gst/mse/gstmsesrc.c#L1249-L1280)
when the first initialization segment arrives before the second.
The native update signal can arrive while the parser is still registering
the first track. The buffer's event thread waits up to 50 ms for activation
before reporting that update. A partial segment may need another append
to finish initialization, so it must still complete its update. Only the
native track registration signal adds a buffer to the active list.

The player keeps incomplete MP4 input until it receives a complete movie
header or media payload. Aborting an append clears that input while retaining
the media already available for playback. The pending input limit matches
[GStreamer's 16 MiB buffer limit](https://github.com/GStreamer/gstreamer/blob/1.28.10/subprojects/gst-plugins-bad/gst-libs/gst/mse/gstsourcebuffer.c#L195).

This implementation targets on-demand fragmented MP4 with H.264 and AAC.
It does not provide encrypted playback, worker-based attachment, codec
changes, appending after end of stream, nonzero append window starts or
scripted removal of buffered ranges. It requires boxes with a declared size.
The [Windows media check](../scripts/windows.md#adaptive-playback) runs
without a public site.

From the integrated snapshot on the designated Mac, use the root build script
with the project Rust toolchain and Xcode command-line tools. The base example
assumes `ODIN_MEDIA_PREFIX` is unset. In a clean Git checkout use
`rev=$(git rev-parse HEAD)` in place of the snapshot revision.

```sh
rev=$(cat REVISION)
ODIN_TYPECHECK_ONLY=1 bash scripts/build-macos.sh minimal
bash scripts/build-macos.sh minimal
odin="$PWD/out/$rev/minimal/Odin.app/Contents/MacOS/Odin"
test "$("$odin" --version)" = "$rev"
```

The script targets macOS 14+ and Swift 5 language mode. It builds
`odin-engine` in release mode with the private Cargo configuration, installs
`libodin_engine.dylib` in `Contents/Frameworks` with install name
`@rpath/libodin_engine.dylib`, imports `engine/include/odin_engine.h`, and links
`engine/mac/*.swift` with AppKit, CoreGraphics, `-lodin_engine` and rpath
`@executable_path/../Frameworks`. The root integration can also enable the
`odin-engine/media` feature with its prepared GStreamer prefix. Use the
`minimal-media` output directory for that build.

In another terminal start `python3.12 -m workload.server` at the repository
root. Set `ORIGIN` to its printed loopback address. Start a fresh server and
process per run. Record the revision, variant, workload digest and policy.

```sh
"$odin" --minimal --policy off --url "$ORIGIN/page/t01" --url "$ORIGIN/page/t04"
```

For the fixture driver's stdin/stdout protocol, use a fresh empty directory.
Benchmark mode opens no implicit tab. The host validates the task and origin,
then calls `benchOpen(key:url:)` and `benchSelect(key:)` with the original key.

```sh
"$odin" --bench --window minimal --policy off --profile-dir "$(mktemp -d)"
```

## Adapter contract

All calls run on the main thread. The Rust waker coalesces worker notifications
and enqueues a main-queue pump. Each live key has its own Servo WebView,
viewport, document and event queue. Both desktop builds share a single
`SoftwareRenderingContext` and WebRender instance among its live views.
The engine holds a weak reference so closing the last page can release them.

Visible panes occupy adjacent rectangles at their own backing resolutions.
Each pane gets its own clip and local input coordinates. Hiding or resizing
a pane updates the shared frame without resizing other documents. After a
layout change the painter waits for the new scene before input or readback.
Both panes read from the same render during a pump unless the scene changes.
Odin reads only the requested pane in RGBA8. Core Graphics owns that buffer
until the image is released. A hidden view clears both the Swift image and
the backing layer before detachment. Otherwise the layer can hold the last
frame indefinitely. The [Mac regression](../evidence/mac/351e56b/profiling.md#appkit)
checks release counts and redraws. Windows keeps a bitmap only for each
displayed surface. It reuses the buffer for the same pixel count and
discards it on hide, close or replacement with a different pixel count.

A failure of the shared renderer can affect every pane in the engine.
Retrying a page while another view is live may reuse that renderer.

Run the [shared painting check](../checks/shared_paint.py) from the repo
root against the built library. It exercises unequal panes, input routing,
hidden work, rapid switching, closing and reopening.

```sh
python3.12 -B -m checks.shared_paint "$(dirname "$odin")/../Frameworks/libodin_engine.dylib"
```

| Operation | Observed boundary |
| --- | --- |
| Open, Navigate | Increase the generation. A superseding URL replaces an in-flight WebView to isolate untagged load notifications. That case loses the old WebView's history. A settled page normally keeps its history. |
| Back, Forward, Reload | Increase the generation. An overlapping history command waits for the same WebView. An unavailable direction retains the verified document and reports `unsupported`. A detected main-frame non-GET blocks replay and unload for the lifetime of the WebView. |
| Select, Hide, Resize | Use the current generation. Select changes focus without hiding another pane. Hide removes the displayed image but keeps the document live. AppKit bounds and backing-scale changes resize just that view. |
| Unload | The host must establish a safe page and durable save first. The adapter also requires a hidden, verified, replayable page. Success means it has dropped its WebView handle. Reclamation by Servo is asynchronous. |
| Restore | Increase the generation. A redirect, password prompt, incomplete document or recognized error retains the recovery record. If host confirmation fails, the host calls `rejectRestore(_:)` before emitting its failure. Only that live restore generation becomes retryable. |
| Close | Use the current generation. Release the page, cancel pending evaluations and retire the key permanently. |

Navigation reports `started`, live title and actual address `updated` events,
and a terminal result. Success requires Servo history, document completion, the
matching traversal token when applicable, and a JavaScript check of the active
location. Stale replies cannot confirm a newer command. A subsequent page-driven
load must verify again and produces an update on success. Same-document URL
changes can complete a script action without accepting a replaced document.
The private build detects HTTP errors through the navigation response status
and checks the bundled transport and certificate error pages. Missing status
or an unexpected HTTP 200 body can still be ambiguous. Check the returned DOM
independently before consuming recovery data.

The normal restart path also checks the exact committed URL against the
original browser GET intent. A possible edit, unsafe history, mismatched URL
or unconfirmed request prevents automatic replay. A failed restore keeps its
original address and generation history. This rule is separate from permission
to release a hidden view under pressure.

The driver can use `evaluate(_:for:completion:)` on a ready page. Return a
string from JavaScript, using `JSON.stringify` for structured values.
`click(at:for:)`, `scroll(by:at:for:)` and `typeText(_:for:)` send Servo input
events. They require a selected, visible, attached first responder. Coordinates
are top-left CSS pixels. Positive scroll reveals content below. They report
dispatch, so verify the effect in a subsequent document read.

Only the regular `test` profile is enabled. Native storage is temporary.
Permissions are denied. This adapter provides no private-profile isolation,
automatic safety classification, guaranteed suspension, full IME or accessible
web-content tree. Use synthetic data and disposable sessions only.

## Verification

Run the dependency-free navigation tests from the repository root. The Linux
adapter test compiles the real Swift adapter and C header against a queued C
double and minimal stand-in views. It exercises key isolation, protected input,
rejections, overlapping loads, cancellation and closing from an event callback.

```sh
rustfmt --edition 2021 --check engine/src/lib.rs
rustc --edition 2021 -D warnings --test engine/src/navigation.rs -o /tmp/odin-nav-tests
/tmp/odin-nav-tests
docker run --rm --network none -v "$PWD:/src:ro" -w /src swift:6.2.3-noble bash engine/tests/routing.sh
```

The designated Mac test is required for native evidence. On the same release
revision, exercise the following cases against the frozen workload.

1. Type into the draft on t01, select t04, filter its list and return to t01.
   Verify distinct values, focus and independent documents. Resize and repeat.
2. Use t02 for history and t03 for wheel input. Verify the URL, heading, scroll
   position and change in viewport. Exercise Back, Forward and Reload.
3. Verify a real transport failure on `/repro/disconnect` or a refused loopback
   connection. Exercise Retry in Servo. On `/repro/retry`, inspect the first
   rendered body, Reload and independently verify the recovered body.
4. Close the tab, confirm a late result cannot revive it and relaunch with a
   fresh profile. For policy-on testing, separately verify a hidden eligible
   unload, failed restore with the saved record intact and successful retry.

The [Mac adapter record](../evidence/mac/3cd58b1/dropabi10.jsonl) for
the [retained build](../evidence/mac/3cd58b1/identity10.txt) shows both
an ordinary visit and a restore failing before the first response byte.
Revisiting that same URL succeeded each time. The separate HTTP control
returned 503 and then 200. The [reproduction guide](../workload/REPRODUCTIONS.md#separate-mac-recovery-controls)
also exercises both windows and the restart path.

These checks distinguish input dispatch from document effects and native
rendering. The portable tests cannot establish macOS compatibility, media
playback, memory savings or benchmark validity.
