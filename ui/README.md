# Odin product window

This directory contains the AppKit view for macOS 14 or later in Swift 5 language mode. The [Windows view](../winhost/src/product/mod.rs) uses Win32. Compile `ui/*.swift` with the lead's launcher, `shared/Browser.swift` and the chosen engine. This folder supplies no app entry point, package configuration, engine dependency or network service.

## Common shell behavior

The [Rust shell](../shell/src/lib.rs) handles workspace changes, group
moves, tab transfers, split geometry and titles, address classification,
provider selection rules and decisions about safe recovery. The AppKit
adapter in [SharedShell.swift](SharedShell.swift) sends a snapshot and
action through `odin_shell_call` in the existing Rust bridge. It reuses
the original page objects when projecting the result. Windows uses the
same crate directly. The views keep their own window controls, keyboard
handling, drawing, storage locations and Servo surfaces.

Keep shared behavior in the crate and exercise it through
[shell contracts](../shell/tests/contract.rs), [Swift models](tests/main.swift)
and [Windows controls](../checks/windows_ui.py). Run
[the same live workflow](../checks/native_workflow.py) and
[unclassified page checks](../checks/native_ordinary.py) on both
platforms. See the [shortcut guide](../scripts/windows.md#use-the-windows-workspace)
for native differences.

For a saved page that failed before a document loaded, Retry can issue a
safe GET on the same tab with the next navigation generation. A retry
with a live document or edits opens a separate tab and preserves the
original. Typing the address in a new tab skips failed attempts. Selecting
the link in Visit Later returns to the existing attempt.

If you follow a link after the page loads, Reload uses the new address
and leaves the original link in Visit Later. If an ordinary page fails
after it first loaded, Odin may be unable to tell a form submission from
a renderer failure, even at the same address. Reload prepares the address
in a new tab for review. Press Return or Enter to send a fresh GET.
The failed tab stays open.

After a failed session write, a later save can clear the page warning
only after verifying the same page, generation, URL and saved session.
The link stays in Visit Later.

A session save failure leaves recent changes pending. Both shells retry
with increasing delays up to eight seconds. Closing the regular window
during a failure offers a retry, a return to the open window or an
explicit choice to close without saving. Editing protection is separate
from this metadata check. Session saves never back up form contents.

## Compare recordings

Run the [Mac checks](../README.md#mac-native-build) and
[Windows checks](../scripts/windows.md#check-the-full-window) on the same
commit. With the two output folders available on one machine, pass the
matching trace files to the comparison tool. For example, with copies
under `mac` and `windows`, run the following from the project root.

```sh
python -m checks.compare_workspaces mac/workflow/workflow.jsonl windows/workflow/workflow.jsonl
python -m checks.compare_workspaces mac/workflow-drop/workflow.jsonl windows/workflow-drop/workflow.jsonl
python -m checks.compare_workspaces mac/ordinary/ordinary.jsonl windows/ordinary/ordinary.jsonl
```

The check requires two successful runs with the same revision and step
sequence. It compares tab identities across each run, URLs, load state,
failures, generations, edits, focus, visibility, split panes, overview,
keep settings and saved addresses. It ignores ephemeral ports, random
identifiers, platform-specific text and drawing. Each native test
separately checks its own documents, requests and stored data.

## Integration

- `ProductWindowController(engine: engine)` starts on a dashboard with a focused address field. The caller owns the controller. `openExternalURL(_:)` sends an HTTP(S) link to the last active regular workspace. Registration as a system browser is outside this shell.
- `ProductWindowController(engine: SimulatedBrowserEngine())` opts into synthetic pages, demo projects, a simulation badge and test controls. The private simulation runs a separate engine and window with its own ephemeral identity. No additional live profile or private browsing is enabled.
- `--bench` starts with zero pages and no library, history, samples or shell persistence. The runner calls `benchOpen(key:url:)` for each distinct test key and `benchSelect(key:)` to return. A same-generation unsolicited successful unload preserves the URL. Selecting it sends restore with the next generation, followed by select.
- Assign `confirmArchive` on the main actor to a synchronous throwing callback taking the source key, generation and URL. The shell commits a versioned link and checks the readback first. Only a positive confirmation for the still-current, unprotected source permits closing it. Nil, rejection, failed write, split or a concurrent state change keeps the original open. The shell never sends a live unload.
- Assign `confirmReopen` to verify the intended live document for the target key, generation and URL. A live session must also supply `confirmReopenSession`. Before consuming a temporary entry, both shells commit and verify the replacement session record for the same page key, generation and URL. A failed write leaves the saved link intact. Failed, ambiguous, stale, unexpected and unchecked results keep the record. Selecting an existing tab does not consume a link. Only the verified navigation for the saved entry can do that.
- `onKeepChange` receives the key, generation and one of `automatic`, `keep_loaded`, `keep_running`. The local indicator changes only on confirmation. Pinning is independent.
- The regular prototype stores link records in `Application Support/Odin/TestShell/test/library-v1.json`. The initializer accepting `libraryStore:` allows a test-specific implementation. Each simulation uses its own temporary directory. Private and benchmark modes do not instantiate the persistent library. Link records may include visited URLs, titles and navigation hints. Use synthetic data only.

## Checks on Jae

Run `sh ui/tests/run.sh` from the repository root with Swift and Cargo.
The runner accepts the folder containing a prebuilt `libodin_recovery` as its
first argument, or builds the Rust bridge offline with
`cargo build --locked --offline -p odin-recovery` (using
`MACOSX_DEPLOYMENT_TARGET=14.0` and `-target $(uname -m)-apple-macosx14.0` on
macOS). That offline fallback uses `CARGO_HOME` if set, `.local/cargo` when
`.local/cargo/registry` is present, or Cargo's default `~/.cargo` cache; seed a
cache beforehand with `cargo fetch --locked` (optionally with
`CARGO_HOME="$PWD/.local/cargo"`). On Jae, run `.\checks\portable.ps1` in
PowerShell. It supplies that library from the offline Rust container to the
Swift container.

The Swift model projects the current workspace into [odin-shell](../shell/src/lib.rs)
for tab actions, pane dimensions, linked titles and archive and replay decisions.
Group names are NFC-normalized, trimmed and bounded to 48 Unicode scalars so
Swift and Rust agree on group identity without extra dependencies. It applies a
validated reply to existing page objects so engines and drafts keep their
identity. Both simulation and the live build link the same bridge. A failed
safety decision leaves the page open and prevents automatic replay. Native
controls, window lifetimes, storage and engine requests stay in the platform
hosts.

The tests compile the production Foundation model, the simulated engine and
the ManagedEngine wrapper with a controlled recovery port. They exercise
command ordering, stale generations, failed writes and restores, saved links,
profile scoping, cleanup, overview, split visibility, layout and 24 and 38 tabs.
The Linux Swift parse cannot validate AppKit symbols, native input or live Servo.

## Checks for the lead's Mac tester

From the integrated checkout, run the existing simulation build command and use a fresh directory for optional content-view screenshots.

```sh
bash scripts/build-macos.sh simulation
if [ -f REVISION ]; then revision="$(cat REVISION)"; else revision="$(git rev-parse HEAD)"; fi
ODIN_EVIDENCE_DIR="$(mktemp -d)" "out/$revision/simulation/Odin.app/Contents/MacOS/Odin" --simulate --ui-smoke
```

The explicit smoke path prints a single `ODIN_UI_SMOKE` JSON result and leaves its synthetic window open. Require `passed: true` and inspect individual failures. When the environment variable is set to a fresh absolute directory, it also reports seven PNG paths for the dashboard, split, palette, failed restore, 24-tab overview and both narrow lanes. In `odin-narrow-24.png` and `odin-narrow-38.png` the last tab is selected. It renders the app content view only. Existing PNGs are never overwritten. The traffic lights and OS title-bar controls are outside these captures.

Use the Simulation menu for fresh 24/38-tab windows, a private simulation, ageing background pages, protected unload attempts and failure injection. Check ordinary controls with pointer and keyboard.

The smoke JSON includes `tabStrip` measurements for the initial dashboard and keyboard selection of the first and last tabs at 620 pt in both stress cases. A scrollable document alone is insufficient. Each selected title must have a visible text rectangle at least 14 pt high, at least 80% of its intended width, and light glyph pixels inside the tab row. The values include the effective clip bounds, inset, per-title frames and pixel counts. Inspect the PNGs as well.

At both tab counts the smoke run sends Control-Tab and Shift-Control-Tab across the list boundaries and ⌥⌘←/→ between adjacent tabs. The active tab, engine key and displayed address must agree. The `accessibility` object reports native AppKit roles and labels for the address, New tab, Back, Forward, Reload, the command field and Open library result, Visit Later, its search field and a saved page. Press checks use each mounted button’s own `accessibilityPerformPress()` and verify the resulting navigation, focus or library change. These checks stay inside the simulation process and require no assistive access. VoiceOver announcement and reading order still need manual inspection.

Inspect `accepted` and `effect` separately for each of the seven buttons. Both must be true. The `accessibilityProbe` section records stock AppKit controls for comparison and counts actions delivered by Odin’s button through an `NSButton` reference. One enabled press must dispatch exactly once. Disabled, hidden and detached buttons must reject the press and dispatch nothing. The stock results are diagnostic and never relax the checks on Odin’s controls.

The smoke run also creates a synthetic draft on an unconfirmed sign-in response. Selecting the same saved entry must focus that existing page without navigating. A deliberate retry must open a new key and preserve the original draft. A post-load renderer failure must replace the page with retry controls and then accept a higher-generation navigation. The portable suite also checks that failures for a different command or a superseded generation have no effect.

1. Use ⌘L and ⌘T to enter two test URLs. Type into each simulated draft field and click the test counter. Switch with Control-Tab or ⌥⌘←/→. Verify independent input. Exercise ⌘[ and ⌘], ⌘R, ⌘W, ⌘1 through ⌘9, drag reordering, group folding and the workspace strip.
2. Use ⇧⌘S to link two unpinned pages, ⌥⌘P to change the active pane and ⌥⌘D to focus the divider. Resize with arrows and centre with Return. Check the 320 pt library overlay below 1050 pt and the single-pane switcher below 730 pt. Widen again and verify the retained ratio.
3. Open ⇧⌘P for local commands and ⇧⌘O for overview. Switch layouts with ⌘1 through ⌘4, move with arrows and Return, then Escape back to the opener. A hidden or unloaded page must receive no surface lookup, select or restore. Only already-mounted ready views can be snapshotted.
4. Use ⇧⌘D to save a page, ⌥⌘S for the sidebar and ⌥⌘B for the library. Inject a failed save or unexpected sign-in and verify retention. Check temporary and permanent entries, pinning the sidebar, folders, tags, cleanup dismissal, exclusions and bulk link saving.
5. With VoiceOver, inspect button names, selected tabs, folded groups, focus, divider increment/decrement actions, failure diagnostics and non-focus-stealing notices. Inspect high-contrast appearance at narrow and wide sizes. No animation is required.
6. In a separate live integration run, verify two disposable Servo fixtures accept independent click, typing, scrolling and resize input. Verify the managed policy against its own durable store and real event ordering before drawing any memory or recovery conclusions.

## Scope and open choices

The compact dashboard, library, history timeline, Settings and command palette are native shell views. The default choices under review are expandable long URLs, one address following the active pane, in-window simulated profile switches and projects first. Settings can reverse URL wrapping, per-pane addresses and dashboard emphasis. Profile switching is isolated in the workspace routing method. A separate window per regular profile is not implemented.

The [three-launch Mac workflow](../evidence/mac/66b4445/work08.jsonl) used
the real AppKit window, Servo and an isolated library and recovery store.
It exercised failed 503 restores and a later successful launch, Keep running,
deferred Keep loaded, split focus, address editing, overview and bookmarks.
The [linked tab](../evidence/mac/66b4445/split08.png) leads with the active
page even when the second title is truncated.

The [ordinary-page check](../evidence/mac/66b4445/ordinary08.jsonl) pressed
**Review address** on a previous form response. This prepared a new tab
without contacting the site. Pressing Return there sent a fresh GET while
the original placeholder stayed unmounted. The POST count remained one.

The desktop layout is part of the verified session file. On restart the
shell reconciles projects, groups, pins, folds and panes against the
recoverable web pages. Old sessions fall back to individual tabs.
Search provider, title, width, split-heading and history preferences persist.
Recently closed pages and the timeline stay in memory for one session.
There is no draft backup or scroll/history replay. Uncertain requests keep
their addresses for review. Verified passive pages can be parked and
checked on return. Unverified saved links remain in the library.

The [page tools](../README.md#follow-links-and-search-the-page) use shared
scripts for link hit testing and single-document text search. Both shells
check the current page before acting on an asynchronous result.

Live site-data isolation remains unverified. The UI does not provide CPU/RAM
estimates, blocking, downloads, camera permissions, Reader, PDF handling,
import/export, a credential provider, updates or add-ons. Unsupported controls
say so.
