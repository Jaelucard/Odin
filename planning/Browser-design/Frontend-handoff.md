# Odin frontend handoff

Jarrod Low · Design decisions through Q62 · 25 December 2026

Odin is the browser and repository name. We are planning the macOS frontend for a lightweight, open-source Servo browser. This folder contains design references, confirmed preferences and a questionnaire. The work in scope is visual planning. The mockups do not establish engine support or measured memory savings.

## How to use these files

Start with [Jarrod’s answers to Q31–62](Browser-answers.md), including the free-text notes. The [questionnaire](Questionnaire.html), [illustrated PDF](Questions.pdf) and [option index](Options.md) show the alternatives. Their suggestions and example values are not decisions. The answers take precedence over earlier examples. Use [the starter prompt](Start-frontend.txt) for the planning brief.

### Confirmed direction for Q31–62

- **Q31–38**. Use macOS window controls and Command shortcuts, compact graphite surfaces and mint accents. Show protection, downloads and the full URL including scheme, path and query. New tabs show a workspace dashboard with projects and saved pages. Ask for a search provider on first use. Settings opens in a categorised tab.
- **Q39–46**. Pins start in their workspace and can be shared individually. External links open in the last active regular workspace. For duplicate URLs within a workspace, switch to the existing tab and offer a copy. Include two resizable panes, a downloads popover, history by day, PDF tabs and reader mode on demand.
- **Q47–54**. Profiles control site-data sharing. Use a purple frame and badge in private windows. Strict adjustable blocking includes ads, trackers and third-party scripts. Show an immediate camera prompt with a one-time allow action. Keep history and site data until cleared or expired. Transfer bookmarks and settings manually. Automatic crash reporting requires explicit opt-in and an off switch.
- **Q55–62**. Show a resource summary in a toolbar popover, briefly offer to reload unloaded tabs and lead failed pages with retry in Servo and local diagnostics. Start with built-in utilities and keep an experimental add-on API for later. Skip setup import and offer it in Settings. Download routine updates in the background and apply on next normal launch. The 24-tab target is 25% lower median RAM than Chrome with Memory Saver enabled. Test comparable working pages, resume cost and state preservation before claiming savings.

### Interpretations to check during planning

- **Q49**. Treat AdGuard as a reference for usable adjustable blocking. Explore global controls, per-site exceptions and recovery when a page breaks. A specific filtering library, licence and integration are still to be evaluated.
- **Q52**. The selected option was A and the note adds B and C. Explore external password managers and local saving. Investigate supported macOS access to Apple Passwords and Google Password Manager separately. Keep manual entry available. A first-release built-in vault remains unresolved. Do not promise a provider integration, collect real credentials or treat local saving as approved for release.
- **Q62**. Jarrod selected all three audiences. Treat personal testing, invited testing and a public preview as a proposed sequence. No distribution or invitations are authorised.

### Integration evidence for the sketches

- [Apple’s browser authentication guidance](https://developer.apple.com/documentation/authenticationservices/password-use-in-web-browsers) describes a system authorisation path for WebAuthentication challenges with alternative engines. [Apple’s Mac guide](https://support.apple.com/guide/passwords/get-extensions-mchlf7ac261e/mac) also describes extensions for AutoFill. Neither establishes that a Servo-based macOS app can fill arbitrary password forms. Investigate WebAuthn and ordinary username/password filling separately before exposing a working provider toggle.
- [Google’s desktop guide](https://support.google.com/chrome/answer/95606?hl=en-GB) supports managing Google Account passwords in a browser at passwords.google.com. I found no confirmed public interface for automatic filling in Odin. An explicit link to open the manager is a candidate for the first version. Verify compatibility on macOS before promising it.
- [AdGuard’s filtering library](https://github.com/AdguardTeam/tsurlfilter) is a candidate to evaluate independently of the design. Compare the request types it covers, licensing, compatibility with Servo and memory overhead. The proposed shield menu should let someone adjust protection for one broken site while preserving the strict default elsewhere.

## First frontend slice

Plan the shell around the horizontal tab bar, inline groups, workspaces, dashboard, library and keyboard switcher. Use sample page content and resource states. Keep engine actions separate from UI state. Servo is the chosen engine. The macOS UI toolkit and precise visual tokens remain open.

[Workspace menu with inline groups](References/Workspaces-Menu.png) · [Menu expanded](References/Workspaces-Menu-open.png) · [Same groups with the strip](References/Workspaces-Strip.png)

These three pictures combine the group and workspace choices. Italy is a workspace. Trails and Tickets are groups inside it. Switching between menu and strip preserves tabs, groups, selections and order. The strip is optional and the extra row is absent by default. Adapt older references to the compact macOS layout with graphite and mint. The landscape article, domains, counts and sample values are illustrative.

## Confirmed decisions

### Product and workload · Q1–5

- Build for personal use first, aiming for a competitive open-source, privacy-conscious alternative for a broad audience. Avoid Chromium. Servo is the chosen engine. A custom engine is a future possibility only.
- Priorities in order are memory scaling with many tabs, baseline RAM, responsiveness, CPU, battery life and installation size.
- Use a typical session of 5 active, 3 actively running in the background, 10 standby and 5–20 dormant tabs. That gives 23–38 tabs. The visual overview uses 24 illustrative tabs.
- No memory advantage has been demonstrated. Compare equivalent working sites against Chrome with Memory Saver enabled. Measure time to resume and data loss as well as memory. Treat this as a proposed test approach.

### Resource rules · Q6–13

- Use a local hybrid of inactivity, system memory pressure, usage patterns and explicit overrides. Provide automatic, soft-budget, hard-limit and adaptive modes, with adaptive proposed as the default. Hard limits are experimental until enforcement and failure handling are validated.
- Recover from pressure by unloading eligible dormant tabs first, then least recently used standby tabs. Stop when pressure eases. Protect unsaved work, calls, media and transfers. Where safe restoration is uncertain, warn or skip unloading.
- Pinning is an organisational action. Resource controls are independent. Automatic follows the browser policy. Keep loaded prevents automatic unloading and allows suspension. Keep running protects against both. Override priority is tab, then persistent site rule, then global setting.
- Session restore recreates all tab entries and loads only the selected tab and Keep running entries initially.
- For newly opened ordinary background links, follow [Ladybird’s queue](https://github.com/LadybirdBrowser/ladybird/blob/89a3c77f7c03da8f2f4e641ebeb2a1108ce95737/UI/Qt/BackgroundTabLoader.cpp#L15-L108). Target four concurrent starts, eight unseen tabs ahead including loads in progress. Start a selected queued tab immediately. Pause new automatic starts at critical memory pressure and recheck every five seconds. An unseen entry stops holding a place after ten minutes. These are scheduling targets. Do not queue non-repeatable form submissions. Session restore is a separate path.
- Subtle visual state indicators and a detailed hover card. Show state, last interaction and protection, and CPU and RAM estimates where reliable. Keep the same detail available by keyboard. Never present fabricated metrics as engine observations.

### Tab bar, Visit Later and library · Q14–25

- Keep ordinary tabs horizontal. Shrink to a configurable readable minimum, then scroll horizontally. Support mouse-wheel scrolling over the strip and a searchable overview.
- Visit Later is a collapsible control on the left of the bar. It opens a sidebar alongside the page. It auto-closes after opening a saved entry unless the sidebar is pinned. Pinning this panel is separate from tab pinning. Open full library launches a dedicated library tab.
- The unified library contains Visit Later, Bookmarks and Suggested cleanup. Include search, nested folders and tags. Support alphabetical and visit-frequency sorts. Allow for rule-based collections later.
- Saving a tab stores its title, URL, icon, last visit, visit frequency and recoverable state, including scroll position and history when possible. Release page memory safely. Full restoration, form drafts and live application state are not guaranteed.
- Reopening a temporary entry returns it to the live tab bar and removes it from Visit Later. A permanent entry stays in the library. As a failure safeguard, retain a temporary entry until the reopen succeeds.
- Provide tab context menu, drag to Visit Later, customisable shortcut and optional address-bar button. Include Save link to Visit Later for links without opening them first.
- After three days of inactivity by default, suggest cleanup. Update the subtle numerical badge on Visit Later. It counts suggestions, not all stored entries. Allow individual or bulk review, dismissal and exclusions. Manual only, automatic by time and automatic by tab count are optional alternatives. No automatic archiving by default.

[Sidebar](References/Library-sidebar.png) · [Full library in a list](References/Library-list.png) · [Full library in a grid](References/Library-grid.png)

### Switching, groups and workspaces · Q26–30

- Default to the keyboard command palette. Before typing show pinned shortcuts and recent tabs. Both sections can be customised or hidden. Search tabs, bookmarks, Visit Later and history, offer explicit web search and browser actions, and support custom commands, source toggles and ranking. Process locally by default, with external suggestions off unless enabled.
- Provide a separate shortcut for visual overview. Default to recent previews plus compact titles. The other selectable layouts are large paginated previews, compact grid and site stacks. Create previews on demand. Unloaded tabs use title and favicon without waking the page.
- Use collapsible inline groups inside workspaces. Default to the workspace dropdown and allow switching to a persistent horizontal workspace strip. Workspaces organise projects. Profile and cookie boundaries remain a separate decision.

[Palette at rest](References/Palette-start.png) · [Results](References/Palette-search.png) · [Customisation](References/Palette-customise.png) · [Default overview](References/Overview-default.png) · [All overview layouts](References/Overview-layouts.png)

## Suggested checks for a frontend prototype

1. At 24 and 38 tabs, navigate, reorder and collapse groups without losing selection. Switch the workspace menu to the strip and back with no state loss.
2. Send a tab to Visit Later. Restore temporary and permanent entries, test reopen failure and verify sidebar pin behaviour.
3. Simulate three days of inactivity and verify that a suggestion appears without moving the tab. Test dismiss, exclusion and bulk review.
4. Open the palette and overview from the keyboard. Search, switch layouts, then close with Escape and restore focus. Unloaded tabs stay unloaded during preview.
5. Check narrow and wide desktop windows, keyboard access and error states. Keep engine compatibility, security updates, real resource accounting and performance testing as explicit separate work.

All 32 follow-up questions have answers. Preserve notes and conflicting choices for review. This brief covers planning only.
