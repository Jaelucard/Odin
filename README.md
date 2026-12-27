<img src="evidence/mac/2b205c4/icon05.png" width="64" height="64" alt="">

# Odin

Odin is a local browser prototype for Apple Silicon. A Swift AppKit window hosts
Servo 0.9.0, with Rust handling tab release and recovery records. The same
executable can show the workspace window or a minimal comparison window.

**Use disposable test data.** The prototype runs web content in the app
process. Use the local fixtures and public pages without signing in. Leave
personal accounts, important drafts and private browsing to a production browser.

## Open the tested build

On the MacBook Pro, use the retained ad hoc signed bundle from `66b4445`.
The command opens the live workspace with automatic unloading off. The first
launch starts on the dashboard. Later launches can restore eligible tabs.

```sh
REV=66b44458cbb5723b1b4d075e1521e749c4b9f126
cd "/Users/eaj/.t3/projects/odin/native-test/snapshots/$REV"
ODIN="$PWD/out/$REV/full-media/Odin.app/Contents/MacOS/Odin"
"$ODIN" --policy off
```

Keep the local media SDK at its original path. The app links to that specific
GStreamer installation. The [build record](evidence/mac/66b4445/build08.txt)
includes the executable, library and icon hashes. The [source manifest](evidence/jae/cc43dd7/snapshot-66b4445.txt)
lists the 88 verified files from the local Git revision. The bundle targets macOS 14
or later. Native tests ran on macOS 27.2.1, M2 Pro, 16 GiB.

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
| Back, forward, cycle tabs | ⌘[, ⌘], Control-Tab |
| Commands, overview, settings | ⇧⌘P, ⇧⌘O, ⌘, |
| Bookmark, Visit Later, sidebar, library | ⌘D, ⇧⌘D, ⌥⌘S, ⌥⌘B |
| Link or unlink, switch panes, focus divider | ⇧⌘S, ⌥⌘P, ⌥⌘D |
| Tab information, resource controls | ⌥⌘I, ⌥⌘R |

### What survives a restart

The single regular `test` profile writes local metadata under
`~/Library/Application Support/Odin/TestShell/test/`. The library stores
links, titles and sometimes navigation hints. The recovery store tracks
addresses, titles, pin and keep choices, selection and navigation generations.
URLs may include query strings. There is no draft backup.

- Only the selection and Keep running pages can start automatically on restart,
  and only for requests the application can repeat. Other eligible pages wait
  for selection. **Review address** puts an uncertain or edited page’s URL in
  the address field of a new tab. Check it before pressing Return. Doing so
  requests the URL with a fresh GET. The original request and any POST body
  stay out of that navigation. Scroll positions and split layouts are lost.
- Ordinary web pages keep their source tab when saved to Visit Later. Reopening
  an unverified link keeps its entry. The isolated fixture workflow exercises
  closing a verified source and consuming its temporary entry after exact
  content confirmation. Only verified disposable workload pages can be
  automatically released under pressure, even with `--policy on`.
- `--minimal` opens the comparison window. `--simulate` opens a labelled
  interface demo with synthetic pages and profiles. Extra profiles and private
  windows remain simulation-only. Search asks for a provider on first use.

## Reproduce

The [native build script](scripts/build-macos.sh) needs Apple Silicon with
Xcode and its SDK, Rust/Cargo, Python 3.12 and the normal native Servo build
tools. The tested compiler versions are in the build record above. From a
clean local checkout or an intact verified source snapshot, build one release
at a time. The SDK preparation downloads a checksum-pinned micromamba and the
[locked media packages](scripts/media-osx-arm64.lock) under the chosen folder.
Use a new output directory when preserving an existing release.

```sh
export CARGO_BUILD_JOBS=1
export SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
export LIBCLANG_PATH="$(dirname "$(xcrun --find clang)")/../lib"
base="$PWD/out/media-tools"
bash scripts/prepare-media.sh "$base"
export ODIN_MEDIA_PREFIX="$base/gst-1.28.10"
if [ -f REVISION ]; then REV=$(cat REVISION); else REV=$(git rev-parse HEAD); fi
ODIN_TYPECHECK_ONLY=1 bash scripts/build-macos.sh full
bash scripts/build-macos.sh full
ODIN="$PWD/out/$REV/full-media/Odin.app/Contents/MacOS/Odin"
"$ODIN" --version
python3.12 -m checks.native_ordinary --odin "$ODIN" --revision "$REV" --out "out/$REV/ordinary"
python3.12 -m checks.native_workflow --odin "$ODIN" --revision "$REV" --out "out/$REV/workflow"
```

These two tests use separate disposable profiles. The first submits real
loopback forms and checks request counts across two launches. It disables
fixture recognition to exercise the same restart rules as ordinary browsing.
The second checks the workspace, Visit Later and recovery across three
launches. Use fresh output paths on repeat runs. The
[reproduction guide](workload/REPRODUCTIONS.md#separate-mac-recovery-controls)
also gives the commands for testing a real dropped connection against the
retained build.

The [engine notes](engine/README.md) cover the two private Cargo overrides for
document visibility and response status. The original registry sources stay
intact. Building without the media prefix omits native playback.

On Jae, run these commands from the project root in PowerShell. The first
three lines select the project-local Rust installation for this shell.
The [portable script](checks/portable.ps1) uses cached Docker images and
the local Cargo registry. The default Cargo workspace members are policy
and recovery.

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
with no observed protected-state loss. The [compatibility matrix](workload/COMPATIBILITY.md)
records seven of eight successful public checks. MDN produced one script
exception. The [measurement report](bench/REPORT.md) gives the next steps
for the blocked comparison. No RAM saving or return-time target is established.
The [integration ledger](STATUS.md) links the raw evidence and reviews.
The [interface notes](ui/README.md) distinguish AppKit checks from VoiceOver
and list incomplete controls. No installer, distribution signing or publishing
is part of this build.
