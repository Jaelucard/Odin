<img src="evidence/mac/2b205c4/icon05.png" width="64" height="64" alt="">

# Odin

Odin is a local browser prototype for Apple Silicon. A Swift AppKit window hosts
Servo 0.9.0, with Rust handling tab release and recovery records. The same
executable can show the workspace window or a minimal comparison window.

**Use disposable test data.** The prototype runs web content in the app
process. Use the local fixtures and public pages without signing in. Leave
personal accounts, important drafts and private browsing to a production browser.

## Open the tested build

On the MacBook Pro, use the retained ad hoc signed bundle from `16be0dc`.
The command opens the live dashboard with automatic unloading off.

```sh
REV=16be0dcefc1b464b537623483a501e2496d64f34
cd "/Users/eaj/.t3/projects/odin/native-test/snapshots/$REV"
ODIN="$PWD/out/$REV/full-media/Odin.app/Contents/MacOS/Odin"
"$ODIN" --policy off
```

Keep the local media SDK at its original path. The app links to that specific
GStreamer installation. The [build record](evidence/mac/16be0dc/build06.txt)
includes the executable, library and icon hashes. The bundle targets macOS 14
or later. Native tests ran on macOS 27.2.1, M2 Pro, 16 GiB.

For a local trial, run `python3.12 -m workload.server` in another terminal in
the same snapshot. Append `/page/t01` and `/page/t04` to the printed loopback
address and open each in its own tab. Type a disposable draft on the first
page and filter the list on the second. Use ⇧⌘S to link them, then ⌥⌘P to
switch panes. The address, tab title and keyboard target follow the active
pane. Unlink before saving an individual page to Visit Later. Stop the server
with Control-C after the trial.

![Two live Servo panes with the draft selected](evidence/mac/16be0dc/split06.png)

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
  for selection. An uncertain or edited page offers address review. There is no
  form submission replay, scroll restoration or restoration of split layouts.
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
python3.12 -m checks.native_workflow --odin "$ODIN" --revision "$REV" --out "out/$REV/workflow"
```

The [engine notes](engine/README.md) cover the two private Cargo overrides for
document visibility and response status. The original registry sources stay
intact. Building without the media prefix omits native playback.

On Jae, from the root with the local Rust and Python toolchains available,
run the portable checks. The Docker script expects the cached images and
Cargo registry described inside it. The [Linux Servo test](checks/servo-linux.ps1)
is a separate, heavier check of the live engine.

```powershell
cargo fmt --all -- --check
cargo test --locked --offline
cargo clippy --locked --offline --all-targets -- -D warnings
uv run --no-project --python 3.12 python -m unittest discover -v
.\checks\portable.ps1
```

## Evidence and limits

The [integration ledger](STATUS.md) links the functional runs, reviews and
reproductions. See the [compatibility matrix](workload/COMPATIBILITY.md) for
the public-page exception and the [measurement report](bench/REPORT.md) for
the blocked comparison. No RAM saving or return-time target is established.
The [interface notes](ui/README.md) distinguish AppKit checks from VoiceOver
and list incomplete controls. No installer, distribution signing or publishing
is part of this build.
