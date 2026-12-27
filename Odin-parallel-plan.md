# Odin | Five concurrent workstreams for macOS, developed on Jae

**One Persistent Mode lead coordinates five concurrent workers.** Begin all five after a short shared setup. Keep the first working macOS build available for comparison while memory management and the interface evolve. Only one worker runs timed tests on the Mac.

## Active instructions

Jarrod has authorised the five concurrent Odin workstreams. Start now in Persistent Mode on Jae, the Windows development host. You are the lead and sole integration owner. Build locally through a personal test prototype of the macOS browser. Read Odin-parallel-plan.md in the project root. It supersedes all earlier launch instructions in the planning archive. The written decisions, illustrated references and original design sources are available under planning/ here. Use this project's own local Git baseline. Prepare the smallest shared interfaces and commit the baseline locally, then dispatch all five P1 to P5 assignments asynchronously in separate T3 worktrees on Jae. Use T3 orchestration capabilities and delegate_task, isolation worktree, on the local provider. Give each worker its brief and references. Report the actual starts promptly and continue through integration, review, failure recovery and verification. Do not wait for one worker to finish before dispatching the others. If capacity is limited, use all available slots and take unassigned work yourself. No second implementation coordinator.

Keep all development, edits, fixes, primary evidence and integration on Jae. The target remains macOS. Work with deterministic fixtures, portable code and Windows checks on Jae. Only when a concrete native test is ready, launch a test-only thread on Jarrod's linked MacBook Pro in its existing Odin project. Provide a reproducible source snapshot, exact revision and test instructions. Do not start a Mac planning, development or idle waiting thread. Keep platform measurements separate. Return failures to Jae for repairs. Keep commits local. No publishing, remote pushes, PRs, permission changes, purchases, external sharing, destructive operations, personal browser profiles or thread organisation. Continue through the plan without routine approval pauses. Leave a tested local build where possible, raw evidence and the exact next action for any blocker.

### Host responsibilities

- Jae owns the source tree, five worker checkouts, the integration branch, fixtures, tooling and implementation of the Mac UI. Treat Windows builds and simulated lifecycle checks as development evidence only. Avoid a competing product UI for Windows. Keep the actual Mac target buildable and locally reproducible.
- Prepare and verify a small source snapshot from the tested local revision for the first concrete native check. Use a supported private transfer between Jarrod's own environments. The linked T3 launch does not accept file attachments directly. If needed use bounded source messages for relevant text files with exact versions and integrity checks. Never publish code for transport. Preserve source identities. Do not include credentials, browser data or unrelated files.
- Mac tests only, when required. Reuse the registered Odin project on Jarrod’s MacBook Pro. Confirm the linked environment and available provider at that point. Use a test-only thread for native toolchain and runtime checks of ready code, Servo embedding, actual GUI and VoiceOver interactions, native page recovery and controlled Chrome comparisons. Use the same test thread for further native runs if available. Report the tested revision, environment, raw measurements and failures to Jae. Keep code fixes on Jae. Never substitute Windows measurements for Mac results. Do not hold up dispatch or independent implementation for a Mac check.
- Keep one heavy build at a time per host. Let Jae work normally while the Mac is measuring. The controls for quiet trials apply to the benchmark machine.

## Shared setup | Lead

Inspect existing files and Git state. For a new project, prepare a minimal local Git baseline. Include the shared contracts, test examples and relevant briefs in the starting revision or provide them directly to each worker. Uncommitted files in the lead's checkout may be absent from other worktrees. Keep the reference archive out of the app.

Settle only the interfaces needed for concurrent work. Use the simplest format the chosen tools can consume.

| Shared interface | What to agree on |
| --- | --- |
| Tabs and pages | Stable tab and profile IDs, navigation generation, URL, title, visibility, activity, protection reason and load state. Commands cover open, navigate, select, close, unload and restore. Events report success, failure and unsupported operations. |
| Recovery | Save a versioned record with the owning profile, URL and recoverable state. Require a confirmed save before releasing the view. Reject stale completion events. Keep failed restores retryable. |
| Workload and results | Each task has an ID, role, page, actions, timing, timeout, expected state and success check. Each result identifies the build, workload version, role, outcome, timings and raw samples. |

The lead owns shared interfaces, build configuration, dependency locks, integration and the final status file. Agree on the boundary between the window controls and the Servo rendering surface immediately. P5 can work against simulated events while P1 proves embedding. Route changes to shared files through the lead.

## Five worker briefs

### P1. Servo and the minimal browser

**Own the engine adapter and minimal test window.** Pin the Servo revision, document build features and prove a release build on the Mac. Implement the address field, Back, Forward, Reload, tab selection and close. Route input to the intended page. Test JavaScript interaction, text entry, resize, scrolling, retry and relaunch.

Give P2 and P4 a launch command and stable build identity as soon as two independent pages work. Give P3 and P5 real events and a list of supported lifecycle operations. Retain a minimal window for controlled tests. P5 owns the finished interface.

### P2. Workload, compatibility and baseline

**Own the pages, actions and pass criteria.** Start immediately with deterministic fixtures and a separate public, no-login compatibility set. Define the 1, 8, 24 and 38-tab sessions. Give P4 one sample task early, then freeze the full manifest before tuning.

For the proposed 24-tab mix, rotate through 5 frequently used tabs, verify 3 continuing background tasks, revisit 10 standby tabs and restore 6 dormant tabs. Include forms, navigation, media, long pages and failed loads. Check the correct page and expected state after each action. Keep failed sites in the report.

Provide a repeatable workload, a compatibility matrix and minimal reproductions. Run functional checks in Chrome and then P1. Use P4's measurements for the baseline report so there is only one memory collector.

### P3. Tab memory policy and recovery

**Own the policy, persistence and recovery tests.** Use a fake clock, simulated pressure signals and a test engine immediately. Protect unsaved work, calls, media, transfers, visible panes and uncertain state. Respect Keep loaded and Keep running independently of pinning. Prefer eligible dormant tabs, then least recently used eligible standby tabs.

Test failed saves, failed reopens, stale events, offline recovery and interrupted restarts. A failed save keeps the page alive. A failed restore keeps its record. Never replay a form submission. On restart, initially load only the selection and Keep running pages.

Deliver a switch to disable automatic policy and a test report separating simulated checks from native behaviour. With P1, demonstrate which operations actually suspend activity or release memory. Leave unsupported operations explicit.

### P4. Measurements and comparison

**Own the benchmark runner and every timed trial.** Start by testing sample collection, process attribution, units, timing and report calculations with controlled inputs. Validate that deliberately failed tasks cannot produce a passing result. Use a disposable Chrome profile and verify Memory Saver is enabled. Balanced is the proposed setting.

Produce raw samples, run metadata, per-trial results, median, range, resume timings, timeouts and state failures. Give P2 the initial measurements and the lead the final comparison. Use the protocol below.

### P5. macOS interface and workflows

**Own the product window and controls.** Start with a simulated implementation of the shared tab interface, using the supplied graphite and mint design. Build the tab strip, workspaces, groups and dashboard first. Then add Visit Later, library, keyboard palette, overview, resources, profile switching, private windows and split view. Keep simulated data visibly labelled in development.

Connect one real page and two switchable tabs as soon as P1 is available. Verify keyboard focus, address changes and correct page input before connecting the remaining controls. Test at 24 and 38 tabs, including narrow windows, VoiceOver, failed recovery, profile separation and inactive previews that never wake a tab.

Keep long URL display, split-pane addresses, profile switching and dashboard emphasis reversible pending Jarrod's choices. If isolation is unproven, keep affected features out of personal use. Report every simulated or incomplete path.

## Integration order | Lead

| As soon as this is available | Do this next | Evidence to preserve |
| --- | --- | --- |
| P1 can switch pages | Connect P5 to real Servo in an integration build. Give P2 and P4 a separately reproducible minimal build. | Two real tabs accept input independently. |
| P1 minimal build, P2 frozen workload and P4 collector | Run the original baseline with automatic policy disabled and Chrome. Repeat the pair to check consistency. | Build identity, task outcomes and raw measurements before optimisation. |
| P3 and real engine events | Integrate policy behind its switch. Exercise recovery before enabling it for benchmarks. | Policy off and on at the same revision, including failures. |
| P5 and recovery are connected | Exercise Visit Later, restore, profile boundaries and split view end to end. Preserve the minimal window as a comparison option. | A runnable personal test build and a list of remaining limitations. |
| Combined revision passes functional checks | Run the final comparison. Compare the minimal and full windows under the same policy to isolate UI overhead. | A reproducible decision on memory, responsiveness and compatibility. |

## Protect the measurements

- Allow one heavy Servo build at a time. Give each worktree separate outputs, temporary data, ports and profiles. During P4's timed windows, stop competing project builds, GUI automation and stress tests. Continue light review and planning. Defer trials if the Mac remains under unusual pressure. Never close unrelated user apps.
- Use the same Mac, matched test profiles, content, filtering, cache preparation, power conditions, window sizes and action timings. Measure one browser at a time. Include all browser helpers. Record the memory metric, shared-memory treatment, actual deactivations and sampling windows.
- Use five paired trials of the integrated build and Chrome, alternating order. Compare median total footprint across the same working interval including returns. Calculate each browser's median of trial medians. Report savings as `100 × (1 − Odin / Chrome)`, with the individual pairs and range. Run the 38-tab stress case separately.
- The agreed target is **at least 25% lower median RAM at 24 working tabs** versus Chrome with Memory Saver enabled. Require all 24 tasks to work and zero protected state loss. Missing tasks invalidate the comparison. A volatile result is inconclusive.
- Measure selection through the first successful page action, including reloads. Preserve original tab roles and count timeouts. Two comparable return cycles per trial give 100 standby attempts. Report how many meet 250 ms. The proposed 95 of 100 threshold remains open.

## Finish and resume

Each worker returns its local change set, exact checks, evidence paths, limitations and next integration step. The lead integrates the changes, reruns affected checks on the combined revision and updates `STATUS.md` at each handoff. Resume from the actual working state. If a dependency is missing, complete independent tasks and retain the smallest reproduction.

If protected work is lost, disable unsafe unloading and investigate first. If the RAM target is missed, try up to two changes supported by profiling, one at a time. Keep prior results and rerun the frozen workload. Report a miss honestly. Deliver the launch command, tested revision, compatibility matrix, benchmark report and unresolved decisions together.

## Design references

Use the [product handoff](planning/Browser-design/Frontend-handoff.md) and [recorded answers](planning/Browser-design/Browser-answers.md) for confirmed direction. The [frontend plan](planning/Odin-frontend-planning/Odin-frontend-plan.md), [interaction notes](planning/Odin-frontend-planning/Design-notes.md) and [illustrated options](planning/Odin-frontend-planning/Odin-review.html) guide P5. Earlier questionnaire prompts describe the design phase only.
