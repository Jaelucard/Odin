# Browser decisions · Q31–62

Use these answers alongside Frontend-handoff.md. Several selections mean the features may be combined. Follow the notes for defaults and exceptions. Suggestions in the questionnaire remain open unless selected.

## Q31 Which desktop should the first build target?

- **B · macOS**  Use Mac controls and Command shortcuts.

## Q32 What should the default appearance be?

- **A · Graphite**  Use dark surfaces with mint accents.

## Q33 How much room should browser controls take?

- **A · Compact**  Fit more of the page above the fold.

## Q34 Which tools should start beside the address bar?

- **B · Essentials**  Show protection and downloads.

## Q35 How much of the address stays visible while reading?

- **A · Full address**  Keep the scheme, path and query visible.

## Q36 What belongs on a fresh tab?

- **C · Workspace dashboard**  Show projects and saved pages together.

## Q37 How should the browser choose a search provider?

- **C · Ask on first use**  Leave the provider unset until the user picks one.

## Q38 Where should browser settings open?

- **C · Settings tab**  Use a dedicated page with categories.

## Q39 Where should a pinned tab appear?

- **C · Choose per pin**  Start local and share individual pins where needed.

## Q40 Where should a link from another app open?

- **A · Current workspace**  Open a new tab in the last active regular workspace.

## Q41 What happens when you open the same URL twice in one workspace?

- **B · Switch to the tab**  Focus the existing tab and offer to open a copy.

## Q42 How much split view support belongs in the first version?

- **B · Two panes**  Put two pages side by side with a draggable divider.

## Q43 Where should active downloads appear?

- **A · Toolbar panel**  Click the download icon to see recent files and progress.

## Q44 How should saved browsing history be organised by default?

- **A · Timeline**  Show the latest pages first, grouped by day.

## Q45 What should happen when you follow a PDF link?

- **A · Read in a tab**  Preview the document and offer a download button.

## Q46 When should articles switch into reader mode?

- **B · On demand**  Use a toolbar control to simplify eligible articles.

## Q47 Which workspaces should share cookies and sign-ins?

- **B · Choose a profile**  Assign each workspace to a profile. Only workspaces with the same profile share site data.

## Q48 How obvious should a private window be?

- **B · Tinted frame**  Colour the full tab bar and toolbar purple, with a private badge.

## Q49 What should content blocking target by default?

- **C · Strict filtering**  Also restrict third-party scripts. Some sites may need exceptions.

add like adguard or smth on it, and make sure its adjustable

## Q50 How should a site ask to use your camera?

- **A · Prompt immediately**  Show a blocking choice with a one-time allow button.

## Q51 How long should regular browsing data be kept by default?

- **A · Manual clearing**  Keep history and site data until you clear them or they expire.

## Q52 Which password experience belongs in the first release?

- **A · No built-in vault**  Enter credentials manually or use a separate password manager yourself.

B + C, see if we can integrate apple passwords/google passwords manager into it

## Q53 How should saved data move between devices?

- **B · Manual transfer**  Export or import bookmarks and settings. Changes stay separate afterward.

## Q54 How should the browser handle crash reporting?

- **C · Optional automatic reports**  Keep sharing off until explicit opt-in, with a setting to turn it off again.

## Q55 Where should you check resource usage across tabs?

- **A · Toolbar popup**  Check a quick summary without moving the page.

## Q56 How should routine tab unloading be surfaced?

- **B · Brief notification**  Offer an immediate way to bring unloaded tabs back.

## Q57 If a site fails in Servo, which action should come first?

- **A · Retry here**  Try again in Servo and offer local diagnostics.

## Q58 How far should add-ons go in the first build?

- **B · Built-in tools**  Include a small set of native utilities that users can enable.

B, but give an option for C in the future

## Q59 How much should the welcome screen offer to import?

- **A · Start clean**  Skip import during setup and offer it later in Settings.

## Q60 What RAM reduction should we aim for in the 24-tab test?

- **B · 25% less RAM**  Set a substantial target and measure the cost of resuming tabs.

## Q61 When should routine browser updates install?

- **B · At next launch**  Download in the background and apply on the next normal launch.

## Q62 Who should get the first installable build?

- **A · Just me**  Test a local build with your own daily workflow.
- **B · Small test group**  Prepare a limited preview for invited testers and collect site failures.
- **C · Public preview**  Offer an experimental download with visible limitations and a feedback route.

## Additional direction

Odin is the browser name and the repo project name.
