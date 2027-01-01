<img src="evidence/mac/2b205c4/icon05.png" width="64" height="64" alt="">

# Odin

Odin is a local browser prototype for Apple Silicon and x64 Windows 11.
Both native windows use Servo 0.9.0 and Rust for tab release and recovery.
AppKit on Mac and Win32 on Windows both provide a workspace and a
minimal window. The [shared Rust shell](ui/README.md#common-shell-behavior)
keeps tabs, groups, navigation choices and recovery rules aligned.

**Use disposable test data.** The prototype runs web content in the app
process. Use the local fixtures and public pages without signing in. Leave
personal accounts, important drafts and private browsing to a production browser.

## Open on Windows

The workspace is opt-in while controlled RAM testing remains open. From
the project root, use the committed x64 media build for the current
revision. Build once if its output directory is missing.

```powershell
$rev = git rev-parse HEAD
$odin = Join-Path $PWD "out\$rev\minimal-media\odin.exe"
if (!(Test-Path -LiteralPath $odin)) {
    powershell.exe -NoProfile -File .\scripts\build-windows.ps1
}
& $odin --window full --policy off
```

Use `--window minimal` for the disposable comparison window. The full
window keeps a test profile across launches. Neither window is suitable
for personal accounts or sensitive data. See the [workspace shortcuts and
profile details](scripts/windows.md#use-the-windows-workspace) and
[Windows build guide](scripts/windows.md#build-and-launch-the-native-browser).

For a local page, run `uv run --no-project --python 3.12 python -m workload.server`
in a second terminal and append `/page/t01` to the printed address.

## Open on Mac

On the Apple Silicon Mac, start in the root of a verified snapshot or
a local checkout with a full media build. Keep the matching media SDK
installed at its build path. For Windows, use [Open on Windows](#open-on-windows).

The command opens the live workspace with automatic unloading off. The first
launch starts on the dashboard. Later launches can restore eligible tabs.

```sh
if [ -f REVISION ]; then REV=$(cat REVISION); else REV=$(git rev-parse HEAD); fi
ODIN="$PWD/out/$REV/full-media/Odin.app/Contents/MacOS/Odin"
"$ODIN" --policy off
```

The app targets macOS 14 or later. On the M2 Pro test Mac, the shared
shell at `af93164` passed the full, minimal and simulation builds, native
window tests, the workspace workflow and ordinary-page recovery. The
[earlier Mac build record](evidence/mac/66b4445/build08.txt) and
[source manifest](evidence/jae/cc43dd7/snapshot-66b4445.txt) identify
the `66b4445` release used for the historical functional checks and images.

For a local trial, run `python3.12 -m workload.server` in another terminal in
the same snapshot. Append `/page/t01` and `/page/t04` to the printed loopback
address and open each in its own tab. Type a disposable draft on the first
page and filter the list on the second. Press ⇧⌘S and choose the other page
from **Compare with**. Use ⌥⌘P to switch panes. The address, tab title and
keyboard target follow the active pane. Unlink before saving an individual
page to Visit Later. Stop the server with Control-C after the trial.

![Two live Servo panes with the draft selected](evidence/mac/66b4445/split08.png)

| Task | Shortcut |
| --- | --- |
| Focus address, new tab, close tab, reload | ⌘L, ⌘T, ⌘W, ⌘R |
| Find in page, reopen closed tab | ⌘F, ⇧⌘T |
| Back, forward, cycle tabs | ⌘[, ⌘], Control-Tab |
| Commands, overview, settings | ⇧⌘P, ⇧⌘O, ⌘, |
| Bookmark, Visit Later, sidebar, library | ⌘D, ⇧⌘D, ⌥⌘S, ⌥⌘B |
| Link or unlink, switch panes, focus divider | ⇧⌘S, ⌥⌘P, ⌥⌘D |
| Tab information, resource controls | ⌥⌘I, ⌥⌘R |

### Follow links and search the page

In the full window, middle-click a link or use Command-click on Mac or
Ctrl-click on Windows to open it in the background. Right-click a link to
open it beside the current page or save it to Visit Later without fetching
the target. Open beside works with a single unpinned source tab.

Use Command-F or Ctrl+F to search the active pane. Enter and Shift-Enter
move between matches and wrap around. Escape closes Find. The current
match uses the page selection. Find scans individual text nodes in the
loaded main document. It skips hidden elements, text areas and select
controls. It does not search inside frames, across element boundaries or
through shadow roots. Page scripts can observe the selection. Keep search
terms nonsensitive in this prototype.

Typing, clicking and scrolling can start on an interactive, focused page
while resources are still loading. Find, link actions and confirmation of
a successful restore wait for the final load.

### What survives a restart

The single regular `test` profile writes local metadata under
`~/Library/Application Support/Odin/TestShell/test/`. The library stores
links, titles and sometimes navigation hints. The recovery store tracks
addresses, titles, pin and keep choices, selection and navigation generations.
URLs may include query strings. There is no draft backup.

- Odin saves workspace names, web tab order, groups, folds, pins, split
  panes and their proportions, the active pane, the search provider and
  selected display and history settings. A previous session without layout
  metadata opens as individual pages. Use a disposable profile for testing.
  Older builds may reject the updated session format.
- The selected page, visible split peer and Keep running pages can start on restart,
  and only for requests the application can repeat. Other eligible pages wait
  for selection. **Review address** puts an uncertain or edited page’s URL in
  the address field of a new tab. Check it before pressing Return. Doing so
  requests the URL with a fresh GET. The original request and any POST body
  stay out of that navigation. Scroll positions and drafts are not restored.
- Reopen a recently closed tab with Shift-Command-T or Ctrl+Shift+T,
  or search Commands for recently closed pages. Each regular profile
  remembers up to 25 eligible addresses for this session. Clearing history
  clears the list. Turning history off stops recording new entries.
- Visit Later can park a verified, passive HTML page after a successful
  library save. The engine checks for a repeatable GET, a complete 200
  response and readable content. Scripts, forms, media, frames, edits and
  uncertain state prevent automatic closure. Reopening a parked page must
  match its saved URL, title and body text fingerprint and pass a session
  save before Odin removes the temporary entry. Plain links remain saved.
- Automatic unloading stays off by default. With `--policy on`, memory
  pressure can release eligible hidden reading pages, dormant first and
  then least recently used standby pages. Selecting a released tab
  requests it again. Keep loaded, Keep running and split panes are protected.
- `--minimal` opens the comparison window. `--simulate` opens a labelled
  interface demo with synthetic pages and profiles. Extra profiles and private
  windows remain simulation-only. Search asks for a provider on first use.

## Reproduce

This section covers the Apple Silicon Mac native build and the portable and
Linux container checks on Jae. For native Windows MSVC builds and checks, see
the [Windows build and test guide](scripts/windows.md#build-and-launch-the-native-browser).

### Mac native build

The [native build script](scripts/build-macos.sh) needs Apple Silicon with
Xcode and its SDK, Rust/Cargo, Python 3.12 and the normal native Servo build
tools. The tested compiler versions are in the build record above. From a
clean local checkout or an intact verified source snapshot, build one release
at a time. The SDK preparation downloads a checksum-pinned micromamba and the
[locked media packages](scripts/media-osx-arm64.lock) under the chosen folder.
Use a new output directory when preserving an existing release.
As a development and test observation on the macOS 27 host, the media build
needed Homebrew's existing zlib metadata. The conditional below supplies it
for this shell session when the SDK cannot resolve zlib on its own.

```sh
export CARGO_BUILD_JOBS=1
export SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
export LIBCLANG_PATH="$(dirname "$(xcrun --find clang)")/../lib"
base="$PWD/out/media-tools"
bash scripts/prepare-media.sh "$base"
export ODIN_MEDIA_PREFIX="$base/gst-1.28.10"
sdk_pc="$ODIN_MEDIA_PREFIX/lib/pkgconfig:$ODIN_MEDIA_PREFIX/share/pkgconfig"
system_pc="/opt/homebrew/Library/Homebrew/os/mac/pkgconfig/$(sw_vers -productVersion | cut -d. -f1)"
if [ -f "$system_pc/zlib.pc" ] && ! PKG_CONFIG_PATH="$sdk_pc" "$ODIN_MEDIA_PREFIX/bin/pkg-config" --exists zlib; then
    export PKG_CONFIG_LIBDIR="$system_pc:$sdk_pc"
fi
if [ -f REVISION ]; then REV=$(cat REVISION); else REV=$(git rev-parse HEAD); fi
ODIN_TYPECHECK_ONLY=1 bash scripts/build-macos.sh full
bash scripts/build-macos.sh full
ODIN="$PWD/out/$REV/full-media/Odin.app/Contents/MacOS/Odin"
"$ODIN" --version
python3.12 -m checks.native_ordinary --odin "$ODIN" --revision "$REV" --out "out/$REV/ordinary"
python3.12 -m checks.native_workflow --odin "$ODIN" --revision "$REV" --out "out/$REV/workflow"
python3.12 -m checks.native_workflow --odin "$ODIN" --revision "$REV" --disconnect --out "out/$REV/workflow-drop"
```

Each test uses disposable profiles. The ordinary-page test submits real
loopback forms, checks request counts across a restart and exercises Reload
with an edited draft. It disables fixture recognition to use the ordinary
browsing rules. The workspace test covers Visit Later, recovery after a
failed session save and two tabs with the same address. The last command
tests a dropped connection in place of an HTTP error. Use fresh output
paths on repeat runs. [Compare the recordings](ui/README.md#compare-recordings)
from the same revision on both systems.

The [engine notes](engine/README.md) cover the private Cargo overrides for
document visibility, response status, `document.all` and shared painting.
The Windows media build also supports separate H.264 video and AAC audio
tracks in fragmented MP4. The [YouTube checks](scripts/windows.md#youtube-search)
cover live result links and [local playback](scripts/windows.md#adaptive-playback).
The original registry sources stay intact. Building without the media prefix
omits native playback.

### Portable and Linux checks on Jae

On Jae, run these commands from the project root in PowerShell. Use a separate
PowerShell process for these MinGW portable crate checks
(`C:\msys64\mingw64\bin`) and for native MSVC Windows builds and checks
(`scripts/windows-env.ps1`) so the two toolchains and SDK environments do not
mix in one shell. The first three lines select the project-local Rust
installation for this shell. The [portable script](checks/portable.ps1) uses
cached Docker images and the local Cargo registry. The default Cargo workspace
members are policy and recovery.

```powershell
$env:CARGO_HOME = Join-Path $PWD '.local\cargo'
$env:RUSTUP_HOME = Join-Path $PWD '.local\rustup'
$env:Path = "$env:CARGO_HOME\bin;C:\msys64\mingw64\bin;$env:Path"
cargo fmt --all -- --check
cargo test --locked --offline
cargo clippy --locked --offline --all-targets -- -D warnings
uv run --no-project --python 3.12 python -m unittest discover -v
.\checks\portable.ps1
```

The separate [Linux Servo check](checks/servo-linux.ps1) runs the engine
in a container on Jae. The [image](checks/servo-linux.Dockerfile) and
registry volumes used for the tested build are cached locally. Run one
build at a time from a committed checkout. The two functional suites use
only loopback fixtures and save new logs under `out/servo-linux`.

```powershell
.\checks\servo-linux.ps1 -Action Build -Offline
.\checks\servo-linux.ps1 -Action Fixtures -Offline
.\checks\servo-linux.ps1 -Action Sessions -Offline
```

## Evidence and limits

The Mac completed [357 functional observations in six runs](evidence/jae/3cd58b1/replay-signed-66b4445.txt)
with no observed protected-state loss. Windows release `1de9e64` completed
[297 functional observations](evidence/jae/1de9e64/functional.jsonl) in
Chrome and the minimal window. Its [preflight](evidence/jae/1de9e64/probe.json)
deferred timing under memory pressure. This release predates the Windows
workspace. The [compatibility matrix](workload/COMPATIBILITY.md)
records seven of eight successful public checks. MDN produced one script
exception. In the [24-tab Mac comparison](bench/REPORT.md#mac-result-for-351e56b),
`351e56b` used 53.02% less RAM than Chrome Balanced. All 100 Odin standby
returns finished within 250 ms. No tabs were unloaded during the comparison.
The Windows comparison still needs a quiet desktop with normal memory pressure.
The [integration ledger](STATUS.md) links the raw evidence and reviews.
The [interface notes](ui/README.md) distinguish AppKit checks from VoiceOver
and list incomplete controls. No installer, distribution signing or publishing
is part of this build.

## License

Odin’s original code, documentation and assets are licensed under the
[MIT License](LICENSE). Third-party components, including Servo, retain
their own licenses.
