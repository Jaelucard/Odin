# Odin for macOS

**Design proposal · 25 December 2026**  
[Review the windows and answer Q63–66](Odin-review.html) · [Printable plates](Odin-plates.pdf) · [Original handoff](../Browser-design/Frontend-handoff.md) · [Answers and notes](../Browser-design/Browser-answers.md)

Use two compact rows for everyday browsing. Put the project beside its profile so you can check which sign-in applies before switching. Odin is the browser and repository name. Servo stays. The Mac toolkit is open. All measurements and shortcuts are proposals.

## The window

| Area | Proposed behaviour |
| --- | --- |
| Top 40 pt | Leave 84 pt for the Mac window buttons and clearance. Then Visit Later, Italy · Personal, inline Trails and Tickets, new tab and overview. The optional 28 pt workspace strip takes the window buttons and replaces the menu. Keep group state, order, focused tab and scroll position. |
| Next 40 pt | Back, Forward, Reload, then a 28 pt address field with Protection, full URL, Reader when eligible and bookmark. Downloads and Resources open toolbar panels. Put optional tools in More. Keep space between interactive targets and reserve a draggable area. |
| When space runs out | Fold Visit Later to icon and suggestion count. Shorten the profile to a named accessible control. Keep the workspace name. Shrink tabs to a configurable 120 pt minimum, then scroll the lane with wheel, trackpad or keys. Reveal keyboard selection. Keep the active child indicated on a folded group. |
| Narrow toolbar | Move optional actions, bookmark and Reader into More before the address field falls below about 320 pt. Resources can open from More as a toolbar popover. Keep the shield, downloads and origin clear. Preserve the complete address for editing and copying. Protect the registrable domain from long subdomains. |
| Appearance | Opaque graphite `#16181D` and `#292C32`, text `#F3F5F6`, mint `#98EFCF` for focus, protection and primary actions. Use system type at 12–13 pt, 16 pt icons and 28 pt targets. Private windows get two purple rows, a badge and a title prefix. |

**Four open choices.** Q63 compares overflow above the page with a second URL line. Q64 compares a shared address with an address per pane. Q65 compares changing profiles in place with a window per profile. Q66 compares leading with projects or the current group list. The gallery uses examples of these choices. No option is preselected.

## First design pass

1. **Navigate.** Start on the workspace dashboard with the address field focused. Ask for a provider on first search. Use ⌘L for the address, ⌘T for a new tab, ⌘⇧P for local commands and ⌘⇧O for the overview. Generate previews on demand. Never wake unloaded tabs for previews.
2. **Switch projects.** Profiles own cookies and sign-ins. I propose keeping history, library results and shared pins within the profile too. Route external links to the last regular workspace. Keep private windows separate.
3. **Compare.** Treat a split as a linked tab. The active label and focus outline identify the command target. Allow keyboard and pointer resizing. Overlay Visit Later if docking its 320 pt sidebar would leave either pane under 360 pt.
4. **Save.** Visit Later counts cleanup suggestions after three idle days. Nothing moves automatically. Opening a saved page closes the sidebar unless pinned. Full library opens a tab for Visit Later, Bookmarks and Suggested cleanup.

## What must survive a failure

Keep the source tab live until the save succeeds. Skip automatic unload if work may be lost. Keep a temporary Visit Later entry until the intended page successfully opens in its original profile. A failed reopen offers Retry in Servo and local diagnostics. Permanent entries stay. Restore tab records at launch, initially loading only the selection and Keep running pages.

## Limits and next checks

- Start with adjustable strict filtering. Try a site-specific script exception for one reload before offering persistent changes. AdGuard informs the controls. The filtering library is open.
- Preserve Q52 A and the B+C note. Keep manual sign-in. Apple and Google filling in Odin remain unverified. Local password saving is undecided. Start Q58 with built-in tools and leave an experimental extension API for later.
- Validate the shell at 24 and 38 tabs, including keyboard and VoiceOver actions, profile separation, failed saves and reopen attempts. The 24-tab target is 25% lower median RAM than Chrome with Memory Saver enabled. Measure resume time and lost state alongside RAM.
- Personal testing, invited testing and public preview are proposed stages only. No release is authorised.

[Interaction details, recovery rules, platform evidence and validation checks](Design-notes.md)

