# Building on Windows

Use a dedicated x64 PowerShell process (`powershell.exe -NoProfile`) on Windows 11,
started from the repository root. `Set-OdinWindowsEnvironment` mutates only the
current process environment, so running checks and builds in a fresh child
process leaves your interactive shell untouched. Use separate PowerShell
processes for native MSVC builds here and for the MinGW portable crate checks
in [README.md](../README.md#reproduce) so `C:\msys64\mingw64\bin` and MSVC
toolchain or SDK variables do not mix in one shell. No build script downloads
or installs Visual Studio or modifies the system PATH.

## Prerequisites

1. Install the [Visual Studio 2022 C++ build tools](https://book.servo.org/building/windows.html)
   with x64 MSVC v143, ATL, and the Windows 11 SDK. On machines without the
   local `.local\win\vs` layout, enter an explicit x64 host and x64 target
   developer environment before calling `Set-OdinWindowsEnvironment` (plain
   Developer PowerShell defaults to x86):

   ```powershell
   $vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
   Import-Module "$vs\Common7\Tools\Microsoft.VisualStudio.DevShell.dll"
   Enter-VsDevShell -VsInstallPath $vs -SkipAutomaticLocation -DevCmdArguments '-arch=amd64 -host_arch=amd64'
   ```

2. Install [Rust](https://rustup.rs/) and run
   `rustup toolchain install stable-x86_64-pc-windows-msvc --profile minimal --component clippy,rustfmt`.
   No change to the default toolchain is needed. `windows-env.ps1` keeps the
   `stable-x86_64-pc-windows-msvc` selector, while `check-windows.ps1` checks
   for drift against the tested compiler baseline (`rustc 1.101.0`, commit
   `4fe83d837`, `x86_64-pc-windows-msvc`, LLVM `23.1.8`).
3. Put x64 Python 3.12 or newer, LLVM with `clang-cl.exe` and `libclang.dll`,
   CMake, Ninja and NASM on PATH. Set `LIBCLANG_PATH` to the directory holding
   `libclang.dll` if it is separate from clang.
4. Install [GStreamer MSVC x86_64 1.28.10](https://gstreamer.freedesktop.org/data/pkg/windows/1.28.10/msvc/)
   with the development headers. The combined installer supports
   `/CURRENTUSER /TYPE=devel`. Compare the download with its published SHA-256
   before running it. The MSVC and MinGW SDKs are incompatible.
   - The Inno Setup `/CURRENTUSER` installer writes per-user registry entries
     at:
     - `HKCU\SYSTEM\CurrentControlSet\Control\Session Manager\Environment\GSTREAMER_1_0_ROOT_MSVC_X86_64`
     - `HKCU\Software\GStreamer1.0\x86_64` (`InstallDir`, `Version`, `SdkVersion`)
     - `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\c20a66dc-b249-4e6d-a68a-d0f836b2b3cf_is1`
   - Because `/CURRENTUSER` writes `GSTREAMER_1_0_ROOT_MSVC_X86_64` under
     `HKCU\SYSTEM\...\Environment` rather than `HKCU\Environment`, normal
     Windows user shells do not inherit it automatically. Set
     `ODIN_MEDIA_PREFIX` explicitly to the installation root when not using
     `.local\win\gst-1.28.10`.
   - `windows-env.ps1` pins GStreamer plugin discovery and cache ownership to
     the project by setting `GST_REGISTRY_1_0` under `target\win\gst-registry.bin`,
     pointing `GST_PLUGIN_SYSTEM_PATH_1_0` and `GST_PLUGIN_SCANNER_1_0` into
     `ODIN_MEDIA_PREFIX`, and clearing `GST_PLUGIN_PATH_1_0`,
     `GST_PLUGIN_PATH`, `GST_PLUGIN_SYSTEM_PATH`, `GST_PLUGIN_SCANNER`, and
     `GST_REGISTRY`. SDK checks neither read nor mutate `%LOCALAPPDATA%\gstreamer-1.0`.

## Build and launch the native browser

Use the same x64 PowerShell environment for building and testing. Keep the
MSVC GStreamer SDK under its original prefix. The executable finds the DLLs
beside it and loads the SDK from the recorded path. An explicit
`ODIN_MEDIA_PREFIX` overrides that path for this process.

```powershell
powershell.exe -NoProfile -File .\scripts\check-windows.ps1
powershell.exe -NoProfile -File .\scripts\build-windows.ps1
$rev = git rev-parse HEAD
$odin = Join-Path $PWD "out\$rev\minimal-media\odin.exe"
& $odin --version | Out-String
& $odin --window minimal --policy off
```

The build requires committed inputs and refuses to overwrite an existing
release. `-Offline` uses cached dependencies. For local iteration, use
`-Development` and the path printed by the build. Development builds have a
`dev-` revision and cannot be scored. Keep `odin.exe`, `odin_engine.dll`,
`odin_recovery.dll`, `manifest.json` and `build.json` together. The JSON
build record contains component hashes and revision information.

Each ordinary minimal launch creates a fresh disposable profile with an empty
GStreamer registry, so GStreamer plugin discovery runs before showing the
browser on every launch. Because that scanner cost repeats each time, startup
can take several seconds before the window appears. Use Ctrl+L
to edit the address and Enter to navigate. Escape cancels an edit. Use
Ctrl+T and Ctrl+W to open and close tabs, Ctrl+Tab and Ctrl+Shift+Tab to
cycle, Alt+Left and Alt+Right for history and Ctrl+R to reload. Supplying
`--url` more than once opens multiple initial pages. Keep tests on the
loopback fixture server and use disposable data. There is no sandbox for web
content in this prototype.

### Native verification

Choose a new output folder each time. Use the release built for the current
revision. For a previous build, set `$rev` to the revision printed when it
was built and use the matching source and test scripts. The Win32 UI check
sends messages to its own test process. Keep its window available. It
uses the same local pages as the corresponding Mac checks.

```powershell
. .\scripts\windows-env.ps1
Set-OdinWindowsEnvironment
$rev = git rev-parse HEAD
$odin = Join-Path $PWD "out\$rev\minimal-media\odin.exe"
cargo fmt --manifest-path winhost/Cargo.toml -- --check
cargo test --manifest-path winhost/Cargo.toml --locked --offline
cargo clippy --manifest-path winhost/Cargo.toml --locked --offline --all-targets -- -D warnings
& $env:PYTHON -B -m checks.shared_paint (Join-Path (Split-Path -Parent $odin) 'odin_engine.dll')
& $env:PYTHON -m checks.windows_ui --odin $odin
& $env:PYTHON -m checks.native_window --odin $odin --revision $rev --window minimal --policy off --out "out\$rev\minimal-off"
& $env:PYTHON -m checks.native_window --odin $odin --revision $rev --window minimal --policy on --out "out\$rev\minimal-on"
& $env:PYTHON -m checks.native_window --odin $odin --revision $rev --window minimal --policy on --case recovery --disconnect --out "out\$rev\disconnect"
```

See [Windows measurements](../bench/README.md#single-windows-tester) for
the separate benchmark checks. Neither the native checks nor their startup
diagnostics yield a RAM comparison.

## Use the Windows workspace

The same executable runs either window. The default is the minimal window.
Start the workspace explicitly for disposable testing on local fixtures.

```powershell
$rev = git rev-parse HEAD
$odin = Join-Path $PWD "out\$rev\minimal-media\odin.exe"
& $odin --window full --policy off
```

The folder retains its original name so the benchmark commands keep working.
The full window starts on a dashboard or restores the regular test profile
under `%LOCALAPPDATA%\Odin\TestShell\test`. Only one full window may own
that profile. The executable rejects caller-chosen profile locations outside
its dedicated test modes. Minimal, benchmark and workflow sessions have
separate storage. The integration checks redirect the Windows profile root
into a fresh temporary folder.

Keep private data out of both prototypes. The test profile records saved
links, URLs, titles, pin and memory choices and recent session information.
Pausing history in Settings stops new timeline entries. It does not erase
previous visits, saved links or session recovery information. The timeline
and up to 25 eligible recently closed tabs are session-only. The browser
restores web workspaces, groups, pane layout, pins, search provider,
history preference and display choices. On restart it can load the
selected page, visible split peer and Keep running pages. A submitted form, possible edit or
uncertain request needs review. Odin cannot recover entered text.

| Action | Windows | Mac |
| --- | --- | --- |
| Edit the address | Ctrl+L | Command+L |
| New tab or close the whole tab | Ctrl+T or Ctrl+W | Command+T or Command+W |
| Reopen last eligible tab | Ctrl+Shift+T | Command+Shift+T |
| Find in active pane | Ctrl+F | Command+F |
| Next or previous match | Enter or Shift+Enter | Return or Shift+Return |
| Open a background link | Middle-click or Ctrl-click | Middle-click or Command-click |
| Next or previous tab | Ctrl+Tab or Ctrl+Shift+Tab | Control+Tab or Control+Shift+Tab |
| Select by position, 9 for last | Ctrl+1 through Ctrl+9 | Command+1 through Command+9 |
| Link or unlink panes | Ctrl+Shift+S | Command+Shift+S |
| Change active pane | Ctrl+Alt+P | Command+Option+P |
| Group a tab | Ctrl+Shift+G | Command+Shift+G |
| Commands or overview | Ctrl+Shift+P or Ctrl+Shift+O | Command+Shift+P or Command+Shift+O |
| Bookmark or save for later | Ctrl+D or Ctrl+Shift+D | Command+D or Command+Shift+D by default |
| Library sidebar | Ctrl+Alt+S | Command+Option+S |
| History | Ctrl+H | Command+Y |
| Resources or tab details | Ctrl+Alt+R or Ctrl+Alt+I | Command+Option+R or Command+Option+I |
| Settings | Ctrl+, | Command+, |

Use the Workspace button to switch projects and the More menu to pin,
move, fold or rename groups and tabs. Right-click a tab for its actions.
Drag tabs to reorder them. Number shortcuts count shared pins from other
workspaces first. A folded group counts as one position and expands when
selected. The overview filters across workspaces. In a linked pair,
drag the divider or use Ctrl+Alt+Left or Ctrl+Alt+Right.
Ctrl+Alt+0 resets the ratio. Below 730 logical pixels, select a pane from
its heading. Close active pane keeps its peer open. Closing the whole tab
checks both pages for edits.

The address field and Commands ask for a provider before the first web
search. Typing in Commands searches local tabs, bookmarks, saved links
and history. Select a web search to send it to a provider. Overview and
library filters stay local.

Right-click a web link to open it in a background tab, open beside an
unpinned page, or save the link without loading it. Find searches text
within the main document and selects the current result. Escape closes it.

Saving a verified passive page can close the source after the library
write is confirmed. Scripted, edited and uncertain pages stay open. A failed or
unverified reopen keeps its saved link. If the first request failed before
loading a document, Retry can open the same safe address in that tab.
For an unconfirmed saved page with a live document or edits, press F5,
use Reload or click the retry message to open a separate copy. The
original document stays open.

For an ordinary parked page the URL and native content fingerprint must
match before a temporary entry can be removed. Both shells save the replacement session
and verify that it contains the reopened tab before removing its link. If
the save fails, the link stays in the library. While changes are pending,
Odin retries the write. A failed save on quit lets you keep the window
open, retry the save or explicitly close without saving. Keep loaded and
Keep running are independent of pinning. Resources shows state and
protection choices. It has no per-tab RAM or CPU readings.

Resources shows **Interactive** when a foreground page accepts input while
the rest of its content is loading. An outstanding frame can keep a page in
that state past 30 seconds. A replacement document must qualify again.
The state does not authorize automatic unloading, replay or general script
evaluation. An HTTP 403 response has its own access-denied heading and
keeps the HTTP status and the ordinary retry rules.

### Check the full window

The Windows control checks exercise the app's own windows and synthetic
data. They cover a locked startup cache and an unavailable session file.
They verify keyboard focus after returning to a new tab, restoring a window
or cancelling a prompt. They also send session-end messages to the test
window while a menu or removal prompt is open. The tests never start a
system logoff.

The `restore_activation` field records whether Windows activated the window
or the test had to simulate activation. Only native entries count as
evidence that Windows restored focus. Use the environment from Native
verification and a new output folder for each command. Repeat the native
window cases above with `--window full`.

```powershell
& $env:PYTHON -m checks.windows_ui --odin $odin --window full
& $env:PYTHON -B -m checks.windows_early_input --odin $odin
& $env:PYTHON -B -m checks.windows_page_tools --odin $odin
& $env:PYTHON -B -m checks.windows_workspace_resume --odin $odin
$hostTests = cargo test --manifest-path winhost/Cargo.toml --locked --offline --no-run --message-format=json |
    ForEach-Object { $_ | ConvertFrom-Json } |
    Where-Object { $_.target.name -eq "odin" -and $_.profile.test -and $_.executable }
& $env:PYTHON -B -m checks.native_read_only --odin $odin --revision $rev --pressure-test $hostTests.executable
& $env:PYTHON -m checks.native_workflow --odin $odin --revision $rev --out "out\$rev\workflow"
& $env:PYTHON -m checks.native_workflow --odin $odin --revision $rev --disconnect --out "out\$rev\workflow-drop"
& $env:PYTHON -m checks.native_ordinary --odin $odin --revision $rev --out "out\$rev\ordinary"
```

The read-only check uses a real renderer and simulated pressure signals.
It verifies the checkpoint before release, protected pages, changed content
and successful retry. It does not measure memory savings.

[Compare the three recordings](../ui/README.md#compare-recordings) to
the Mac traces from the same commit.

AppKit retains its simulation, separate profile demos, expanded address
editors and additional appearance and shortcut settings. Windows uses
native controls and menus, has a smaller settings panel and can display
both addresses as pane labels. Test screen readers and OS-level focus on
each platform before drawing accessibility conclusions.

## YouTube search

Check the browser's `document.all` behavior locally, then run the original
live task in a disposable profile. It scrolls to the fourth visible result
and back to the first, checking which links receive pointer hits.

```powershell
$dll = Join-Path (Split-Path -Parent $odin) 'odin_engine.dll'
& $env:PYTHON -B -m checks.document_all $dll
& $env:PYTHON -B -m checks.public_sites $dll --version original --cases youtube
```

## Adaptive playback

Use the Windows media build and run the following check with the SDK on
PATH. It generates a moving test pattern and a silent track in a disposable
directory using `x264enc`, `avenc_aac` and `mp4mux`. It feeds both tracks
through the page's `MediaSource`. It checks empty buffer removal, cancellation,
decoded dimensions, repeated play, pause, seeking, natural completion,
detachment and object URL revocation.

```powershell
$dll = Join-Path (Split-Path -Parent $odin) 'odin_engine.dll'
& $env:PYTHON -B -m checks.media_source $dll
```

For a public check, open a signed-out video from search results and again
from its watch URL. Verify that the picture advances and the player pauses
and resumes in both cases. YouTube can offer a combined MP4 on one route
and separate audio and video tracks on the other.

## Page visibility and public browsing checks

Run these commands one at a time from the Windows environment above.
The first two use local fixtures. The last two visit 24 public pages
with a separate process and temporary profile for each task. They use
the engine directly. The native window and its controls have separate checks.

```powershell
$dll = Join-Path (Split-Path -Parent $odin) 'odin_engine.dll'
& $env:PYTHON -B -m checks.engine_visibility $dll
& $env:PYTHON -B -m unittest checks.test_public_sites
& $env:PYTHON -B -m checks.public_sites $dll --version original
& $env:PYTHON -B -m checks.public_sites $dll --version corrected
```

Use `--cases bbc reddit weather ikea youtube so` for a focused run. Save the
JSON lines with the engine hash, script hash and version. A nonzero exit
can mean that a public task failed. Check each outcome, including access
denials and verification pages. Live results vary by time and network.

The original version checks the frozen task scripts after full load.
The corrected version measures BBC headlines, selects distinct Reddit posts,
and requires a visible price on the selected IKEA card. It can retry stale
reads within a deadline. It never retries an action. For Singapore weather,
if the page is still loading after three seconds, a fixed inspection query
checks the fifth cell of each qualifying row. The driver scrolls to rows
10 and 3 using wheel events and verifies that each target receives a hit.
Task success and the 30-second load outcome are independent. Compare runs
of the same version and keep these checks separate from memory benchmarks.

## Preflight and engine-only build commands

Run Stage 0 preflight in a dedicated x64 PowerShell process:

```powershell
powershell.exe -NoProfile -File .\scripts\check-windows.ps1
```

The packaged build shares one renderer across live tabs. For an engine-only
build, use a dedicated process to prepare the private visibility, navigation
and painting overrides and enable the matching Cargo feature.

```powershell
powershell.exe -NoProfile -Command {
    $ErrorActionPreference = 'Stop'
    . .\scripts\windows-env.ps1
    Set-OdinWindowsEnvironment
    cargo fetch --locked --target x86_64-pc-windows-msvc
    $cache = if ($env:CARGO_HOME) { "$env:CARGO_HOME\registry\cache" } else { "$HOME\.cargo\registry\cache" }
    $override = python.exe tools\servo_visibility.py --shared-paint --cache $cache --target $env:CARGO_TARGET_DIR
    cargo --config $override build --release --locked -p odin-engine --features odin-engine/shared-paint
}
```

For a media-enabled engine build, include the two player overrides and the
recovery bridge in the same Windows environment.

```powershell
$override = python.exe tools\servo_visibility.py --shared-paint --media-source --cache $cache --target $env:CARGO_TARGET_DIR
cargo --config $override build --release --locked -p odin-engine --features 'odin-engine/media,odin-engine/shared-paint' -p odin-recovery
```

`scripts/check-windows.ps1` checks `cl.exe` (x64 C++17, `windows.h`, ATL),
`clang-cl.exe` (x64 C++20 STL + `windows.h` with `/EHsc /MD`, as used by
`mozjs`), `rustc` `1.101.0` MSVC host and drift detection plus compile/run,
`libclang.dll` loading from x64 Python 3.12+, `pkg-config` prefix isolation and
exact `1.28.10` versions for `gstreamer-1.0` and
`gstreamer-{app,audio,base,mse,play,sdp,video,webrtc}-1.0`, `gst-inspect-1.0 --exists`
for `playbin3`, `msesrc`, `qtdemux`, `h264parse`, `aacparse`,
`webrtcbin`, `appsrc`, `appsink`, `proxysrc`, `proxysink`,
`opusenc`, `vp8enc`, `autoaudiosink`, and `wasapi2sink`, and a silent pipeline
into `fakesink`. It runs inside a fresh `target\win\toolchain-<guid>` directory
with an isolated registry cache, removes only that validated directory on a
passing run, and leaves it intact on failure for inspection. This does not test
Servo, the graphics driver, or an actual audio device.

## Local layout on Jae

The existing local Rust homes are `.local/cargo` and `.local/rustup` (keeping
the `stable-x86_64-pc-windows-msvc` selector at `rustc 1.101.0`). The
environment helper also recognizes the following optional tools under
`.local/win`. Keep the media prefix in place when running the browser.

| Directory | Tested installation |
| --- | --- |
| vs/VC/Tools/MSVC/14.44.35207 | MSVC 19.44.35230, x64, CRT and ATL |
| sdk | Windows SDK 10.0.26100.0 (NuGet 10.0.26100.9457), x64 libs, headers and tools |
| llvm/bin | clang, clang-cl and libclang 20.1.8 |
| py/Scripts | uv 0.11.21 venv for CPython 3.12.13, CMake 3.31.10, Ninja 1.13.0 |
| bin | NASM 2.16.03 |
| gst-1.28.10 | GStreamer 1.28.10 MSVC x86_64 runtime and development files |
| downloads | Cached installers, packages, and optional [SpiderMonkey MSVC archive](https://github.com/servo/mozjs/releases/tag/mozjs-sys-v153.8.0-0) |

`.local/win/py` is a `uv` (`0.11.21`) virtual environment, not a standalone
Python copy. Its `pyvenv.cfg` points to the user-scoped uv-managed interpreter
at `%APPDATA%\uv\python\cpython-3.12-windows-x86_64-none` (`CPython 3.12.13`).
Removing or relocating that uv Python installation will break
`.local/win/py/Scripts/python.exe`.

The first engine build needs network access to fetch missing crates and
SpiderMonkey. The helper checks the SHA-256 of the optional local
`libmozjs-x86_64-pc-windows-msvc.tar.gz` before assigning it to
`MOZJS_ARCHIVE`. Review that pin when updating Servo. The pinned Rust
dependency graph uses the original root `Cargo.lock`.

## Reproduction package hashes

Cached reproduction artifacts under `.local/win/downloads`:

| Package / Artifact | Version | SHA-256 |
| --- | --- | --- |
| `Microsoft.VC.14.44.17.14.ATL.Headers.base.vsix` | 14.44.35208 | `f8d375a254b6cfdbe0e7dc4fe7342d6212052068eb6394070dd932c815adb500` |
| `Microsoft.VC.14.44.17.14.ATL.X64.base.vsix` | 14.44.35208 | `6dd0b7f8079c654db2b8fdaebc74900e8418b5204914a77bde93a5b01ac0998c` |
| `Microsoft.VC.14.44.17.14.CRT.Headers.base.vsix` | 14.44.35220 | `852382a9aa73502b7849c1bcadfb603ba7175c4e8b60e6aba03c7de711d4ece5` |
| `Microsoft.VC.14.44.17.14.CRT.Headers.Resources.base.vsix` | 14.44.35220 | `7b6ead51c6d5cf775acaf50df36e89486eeea6c805c37785db6a337da20ee340` |
| `Microsoft.VC.14.44.17.14.CRT.Redist.X64.base.vsix` | 14.44.35211 | `4aaf54db0bfc9435f7c3660e1a00237a4b556042bfeea64bde44c2e0194e6ee5` |
| `Microsoft.VC.14.44.17.14.CRT.x64.Desktop.base.vsix` | 14.44.35226 | `f01f701a7bcd9587a340898c851424f6a52bb913a70c185ff0d5bf0288c5831a` |
| `Microsoft.VC.14.44.17.14.CRT.x64.Store.base.vsix` | 14.44.35226 | `9135b03c0df53c7a0aa9bef7230a1c2ff4263a0ee7baa7e419d034f484f6bb56` |
| `Microsoft.VC.14.44.17.14.Premium.Tools.HostX64.TargetX64.base.vsix` | 14.44.35219 | `4988bf20f7d6bb0bd6b78cc7d7131e97c9f8fe5779a8a2ed20b7d5ebc8ff9cb8` |
| `Microsoft.VC.14.44.17.14.Tools.HostX64.TargetX64.base.vsix` | 14.44.35230 | `fb0eb9097fcac86ae264917fa543aecb6ab88c6656f29d912de56bfde802c541` |
| `Microsoft.VC.14.44.17.14.Tools.HostX64.TargetX64.Res.base.vsix` | 14.44.35230 | `aa79883c5534acad5f506f66a6e4f40c0a1f89b6867c3733d82583c34d7f0b30` |
| `Microsoft.Windows.SDK.CPP` (`cpp.nupkg`) | 10.0.26100.9457 | `1c8b332abba402808880ddba4d70e663f834ded44cf4771a2c191e9485e7cdcd` |
| `Microsoft.Windows.SDK.CPP.x64` (`cpp.x64.nupkg`) | 10.0.26100.9457 | `52bd17c63d3b6d268f385c358f34d0eb595b9c1deb3273855abd2ec5c095d132` |
| `Microsoft.Windows.SDK.BuildTools` (`buildtools.nupkg`) | 10.0.26100.9457 | `4c2e0d85f3490e7f7c065c35b4c47fe913b1bc9627e9711ae349b2cdc7edc791` |
| `LLVM-20.1.8-win64.exe` | 20.1.8 (`llvmorg-20.1.8`) | `3197846a2b19063687dd56e93e34cd941e3548d907f23a6131571321bdf9fe7b` |
| `nasm-2.16.03-win64.zip` (`nasm.zip`) | 2.16.03 | `3ee4782247bcb874378d02f7eab4e294a84d3d15f3f6ee2de2f47a46aa7226e6` |
| `gstreamer-1.0-msvc-x86_64-1.28.10.exe` (`gst.exe`) | 1.28.10 | `7c43ad886d746267f818e84aeaddafca1f7d41099a35ef0762b7bef181d3df11` |
| `libmozjs-x86_64-pc-windows-msvc.tar.gz` | 153.8.0-0 (`mozjs-sys-v153.8.0-0`) | `0c27eeb99fdf441f38c67f7eee84bbfc47ec095d2e52f0773ef8724571c182bd` |

Verification notes:

- The cached Visual Studio manifest (`vsfull.man` / `vs-curl.man`, Visual Studio
  `17.14.47+38010.16`, 17,957,851 bytes, SHA-256
  `bd78f6c7cb9edc1e9247ef071a42c47fb0a5fe5c5636a118744c8388d801dae1`) differed in
  size and SHA-256 from the `VisualStudio.vsman` entry in `channel.json`
  (30,443,625 bytes, SHA-256
  `f026598c793676fad0c8dfd413108f108123689687c6f04063d6d8119c11bcb4`). Instead of
  trusting the manifest digest alone, all 10 Microsoft VC `.vsix` packages, the
  Windows SDK NuGet `.nupkg` packages (signed with `.signature.p7s`), and the
  extracted Microsoft binaries (`cl.exe`, `link.exe`, `rc.exe`, `mt.exe`) were
  independently checked by package hashes and valid Microsoft signatures.
- `nasm-2.16.03-win64.zip` (`nasm.zip`, 513,543 bytes) matches the upstream
  HTTPS download at
  `https://www.nasm.us/pub/nasm/releasebuilds/2.16.03/win64/nasm-2.16.03-win64.zip`
  (`3ee4782247bcb874378d02f7eab4e294a84d3d15f3f6ee2de2f47a46aa7226e6`). Upstream
  publishes no separate checksum or signature file for `2.16.03/win64`, and
  `nasm.exe` is unsigned.
- `LLVM-20.1.8-win64.exe` and `libmozjs-x86_64-pc-windows-msvc.tar.gz` match
  their GitHub release asset SHA-256 digests (`llvmrel.json` and `mozrel.json`).
  `gstreamer-1.0-msvc-x86_64-1.28.10.exe` matches its published upstream
  `.sha256sum` (`gst.sha`); the installer executable itself is unsigned.
