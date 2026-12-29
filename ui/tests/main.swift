import Foundation

private var assertions = 0
private func expect(_ condition: @autoclosure () -> Bool, _ message: String,
                    file: StaticString = #file, line: UInt = #line) {
    assertions += 1
    if !condition() { fatalError(message, file: file, line: line) }
}

private let scratch = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
private let exampleFile = URL(fileURLWithPath: CommandLine.arguments[2])
private let start = Date(timeIntervalSince1970: 1_700_000_000)
private let firstURL = "https://trails.example/italy?route=7"
private let secondURL = "https://atlas.example/siusi?from=rail&day=2"

private final class FixtureStore: ProductLibraryStore {
    var disk = [SavedPage]()
    var fail = false
    var ignoreCommit = false
    func load() throws -> [SavedPage] { disk }
    func commit(_ records: [SavedPage]) throws {
        if fail { throw ProductStoreError.simulatedFailure }
        if !ignoreCommit { disk = records }
    }
}

private func session(simulated: Bool = true, store: ProductLibraryStore = FixtureStore()) -> ProductSession {
    let model = ProductSession(simulated: simulated, libraryStore: store)
    model.clock = { start }
    return model
}

private func navigation(_ model: ProductSession, _ kind: PageCommand.Kind) -> PageCommand {
    let sent = model.flushCommands()
    let matches = sent.filter { $0.kind == kind }
    expect(matches.count == 1, "Expected one \(kind) in \(sent)")
    return matches[0]
}

@discardableResult
private func ready(_ model: ProductSession, url: String = firstURL, title: String = "Trail map") -> ProductPage {
    let page = model.open(url, force: true)!
    let sent = navigation(model, .open)
    expect(model.receive(PageEvent(command: sent, outcome: .succeeded, url: url, title: title)), "Open completes")
    return page
}

private func benchmarkAndGeneration() throws {
    let interrupted = session()
    let initialPage = interrupted.open(firstURL)!
    _ = navigation(interrupted, .open)
    interrupted.navigate(initialPage, kind: .back)
    let refused = navigation(interrupted, .back)
    interrupted.receive(PageEvent(command: refused, outcome: .unsupported, url: secondURL, title: "Arrived"))
    expect(initialPage.hasSurface && initialPage.url == secondURL && initialPage.title == "Arrived" &&
           initialPage.load == .ready, "Refused history on a pending redirect retains the actual ready page")
    let editor = session(simulated: false)
    let document = ready(editor)
    let revision = document.generation
    expect(editor.reflectEdits(document.key, generation: revision, editing: true) && editor.hasPossibleEdits,
           "Possible edits protect the active document")
    expect(!editor.reflectEdits(document.key, generation: revision - 1, editing: false) && editor.hasPossibleEdits,
           "An obsolete callback cannot clear real edits")
    editor.navigate(document, kind: .reload)
    expect(editor.flushCommands().isEmpty && document.generation == revision,
           "Background or keyboard reload cannot silently discard edits")
    document.protections.insert("Transfer")
    editor.navigate(document, kind: .reload, discardEdits: true)
    expect(editor.flushCommands().isEmpty, "Discarding edits cannot override a second protection")
    document.protections.remove("Transfer")
    editor.navigate(document, kind: .reload, discardEdits: true)
    let reload = navigation(editor, .reload)
    expect(reload.generation > revision && editor.hasPossibleEdits, "Keep the warning until a new document commits")
    expect(editor.reflectEdits(document.key, generation: reload.generation, editing: false) && !editor.hasPossibleEdits,
           "A newly loaded document can clear the previous warning")
    struct Example: Decodable { let command: PageCommand }
    let example = try JSONDecoder().decode(Example.self, from: Data(contentsOf: exampleFile))
    let key = example.command.key
    let model = ProductSession(simulated: false, benchmark: true)
    expect(model.workspace.tabs.isEmpty && model.flushCommands().isEmpty, "No benchmark dashboard or demo commands")
    expect(model.open(firstURL, key: PageKey(profile: "work", tab: "cross")) == nil, "Reject other live identity")
    let page = model.open(firstURL, key: key, force: true)!
    let sent = model.flushCommands()
    expect(page.key == key && page.generation == 1 && model.current === page, "Exact benchmark identity")
    expect(sent.map(\.kind) == [.open, .select] && sent.allSatisfy { $0.key == key }, "Open then focus")
    let open = sent[0]
    model.navigate(page, kind: .navigate, to: secondURL)
    let replacement = navigation(model, .navigate)
    expect(replacement.generation == 2, "Generation advances")
    expect(!model.receive(PageEvent(command: open, outcome: .succeeded, url: firstURL)), "Ignore stale success")
    expect(page.url == secondURL && page.load == .loading, "Stale outcome has no effect")
    expect(model.receive(PageEvent(command: replacement, outcome: .succeeded, url: secondURL, title: "New")), "Complete new generation")
    expect(!model.receive(PageEvent(command: replacement, outcome: .succeeded, url: firstURL)) && page.url == secondURL,
           "Ignore duplicate navigation success")
    for kind in [PageCommand.Kind.back, .forward, .reload] {
        let old = page.generation
        model.navigate(page, kind: kind)
        let next = navigation(model, kind)
        expect(next.generation == old + 1, "Advance on \(kind)")
        model.receive(PageEvent(command: next, outcome: .succeeded, url: secondURL))
    }
    _ = ready(model)
    let original = page.generation
    let unload = PageCommand(kind: .unload, key: key, generation: original)
    expect(model.receive(PageEvent(command: unload, outcome: .succeeded)), "Policy-initiated unload is recognised")
    let previews = model.overviewTabs("", layout: .recent)
    expect(previews.count == 2 && model.flushCommands().isEmpty && page.load == .unloaded, "Opening overview never wakes page")
    model.select(key)
    let restoration = model.flushCommands()
    expect(restoration.map(\.kind) == [.restore, .hide, .select], "Restoring routes focus to the requested page")
    let restore = restoration[0]
    expect(restore.generation == original + 1 && restore.url == secondURL && restore.key == key, "Restore correct URL and generation")
    model.receive(PageEvent(command: restore, outcome: .updated, url: "https://unexpected.example/sign-in"))
    model.receive(PageEvent(command: restore, outcome: .failed, detail: "Offline"))
    expect(page.needsRestore && page.load == .failed && page.url == secondURL, "Retain original target after a failed redirect")
    model.retry(page)
    let retry = navigation(model, .restore)
    expect(retry.generation == restore.generation + 1 && retry.url == secondURL, "Retry has a new generation and original target")
    expect(!model.receive(PageEvent(command: restore, outcome: .succeeded, url: firstURL)), "Late restore ignored")
    model.receive(PageEvent(command: retry, outcome: .succeeded, url: secondURL))
    expect(page.load == .ready && !page.needsRestore, "Recovered")
    model.close(key)
    expect(!model.receive(PageEvent(command: retry, outcome: .updated, title: "Late")), "Ignore closed page")
    expect(model.open(firstURL, key: key, force: true) == nil, "Closed keys never reused")
    expect(model.history.isEmpty && model.libraryStore == nil, "Benchmark is independent of personal data")
    print("PASS benchmark identity, stale events, navigation generations, unload and restore")
}

private func projectAndSplit() {
    expect([0, 1, 38].map(productTabCount) == ["0 tabs", "1 tab", "38 tabs"], "Workspace and group count grammar")
    for count in [24, 38] {
        let model = session()
        for index in 1..<count { ready(model, url: "https://trails.example/\(index)", title: "Page \(index)") }
        let space = model.workspace
        let tabs = space.tabs
        let before = model.current!
        for row in tabs[1...5] { space.put(row, in: "Trails") }
        for row in tabs[6...8] { space.put(row, in: "Tickets") }
        expect(space.apply(.init(op: "fold", group: "Trails")), "Fold through the shared shell")
        model.strip = true
        space.scrollX = 95
        let order = space.tabs.map(\.id)
        model.strip = false
        expect(space.tabs.map(\.id) == order && space.scrollX == 95 && before === model.current, "Changing strip preserves order and selection")
        space.reorder(tabs[1], by: 1)
        expect(space.tabs.map(\.id) != order && Set(space.tabs.map(\.id)).count == count, "Reorder without loss")
        space.reorder(tabs[5], by: 1)
        expect(space.tabs.suffix(5).allSatisfy { $0.group == "Trails" }, "Move whole group intact")
        model.select(tabs[1].active.key)
        expect(space.folded.contains("Trails") && space.selected === tabs[1], "Folded child stays selected")
        let a = tabs[1].active
        let b = tabs[2].active
        _ = model.flushCommands()
        model.split(with: b.key)
        let split = model.flushCommands()
        expect(split.map(\.key) == [b.key, a.key] && split.allSatisfy { $0.kind == .select }, "Both panes visible, active last")
        expect(space.tabs.count == count - 1 && model.currentTab!.pages.count == 2, "Pair is one linked tab")
        expect(model.currentTab!.title == a.title + " + " + b.title, "Left pane leads the linked title while active")
        model.select(b.key)
        let switchCommands = model.flushCommands()
        expect(switchCommands.map(\.kind) == [.select] && switchCommands[0].key == b.key, "Focus peer without hiding the other")
        expect(model.currentTab!.title == b.title + " + " + a.title && model.currentTab!.pages.first === a,
               "Right pane leads the linked title without moving either page")
        expect(!model.savePage(a) && !model.savePage(b), "Unlink before saving one pane")
        expect(space.apply(.init(op: "ratio", ratio: 0.62)), "Set the shared divider ratio")
        model.compactSplit = true
        expect(model.flushCommands().map(\.kind) == [.hide], "Narrow layout hides inactive peer")
        model.compactSplit = false
        expect(model.flushCommands().map(\.key) == [a.key, b.key] && space.selected!.ratio == 0.62, "Wide restores pair and ratio")
        model.unlink()
        expect(space.tabs.count == count && model.current === b, "Unlink keeps active page")
        model.split(with: a.key)
        model.close(b.key)
        expect(model.current === a && model.currentTab?.split == false, "Closing pane retains peer")
        let second = model.addWorkspace("Plan")!
        model.switchWorkspace(space)
        expect(model.current === a, "Return to exact selection")
        space.pin(space.selected!, as: .profile)
        model.switchWorkspace(second)
        expect(model.sharedPins.first?.active === a && a.keep == .automatic, "Pin sharing does not change policy")
        model.switchWorkspace(space)
        for layout in ProductOverview.allCases {
            let matches = model.overviewTabs("page", layout: layout)
            expect(matches.count == count - 2, "Search all titles, including folded children")
        }
        print("PASS \(count) tabs, groups, shared pins, split focus, narrow fallback, unlink and close")
    }
    for width in stride(from: 510, through: 1900, by: 5) {
        for ratio in [0.01, 0.4, 0.5, 0.99] {
            let size = ProductLayout(width: Double(width), split: true, ratio: ratio, showLibrary: true)
            expect(size.overlay == (width < 1050) && size.collapsed == (width < 730), "Sidebar threshold")
            if !size.collapsed {
                expect(size.left >= 360 && size.right >= 360, "Preserve minimum readable pane width")
                expect(size.left + size.right + 10 + size.sidebar == Double(width), "Divider fits the window")
            }
        }
    }
    print("PASS split layout across 279 widths and four divider positions")
}

private func sharedShellProjection() {
    let model = session()
    let space = model.workspace
    let dashboard = model.currentTab!
    let a = ready(model)
    let left = model.currentTab!
    let b = ready(model, url: secondURL)
    let right = model.currentTab!
    a.protections.insert("Draft")
    let generation = a.generation
    let original = space.tabs.map(\.id)
    expect(!space.apply(.init(op: "close", id: a.key.tab, whole: true), removing: [b]),
           "Reject a response that would discard a different page")
    expect(!space.apply(.init(op: "open", id: a.key.tab)) && !space.apply(.init(op: "fold", group: "Missing")),
           "Reject duplicate pages and stale groups")
    expect(space.tabs.map(\.id) == original && model.current === b && model.flushCommands().isEmpty,
           "Rejected actions change neither the workspace nor the engine")
    model.cycle(1)
    expect(model.currentTab === dashboard, "Cycle wraps from the last tab to the first")
    model.cycle(-1)
    expect(model.currentTab === right, "Reverse cycle wraps to the last active page")
    model.split(with: a.key)
    expect(model.currentTab === right && model.current === b && model.visible.last === a, "Preserve the split owner")
    expect(right.stripTitle(hosts: true) == "atlas.example + trails.example" && right.title == b.title + " + " + a.title,
           "Host titles keep the active pane first without replacing page names")
    expect(!space.apply(.init(op: "ratio", ratio: .nan)) && right.ratio == 0.5, "Reject invalid divider positions")
    model.select(a.key)
    model.close(b.key)
    expect(model.currentTab === right && model.current === a && !right.split &&
           a.protections.contains("Draft") && a.generation == generation, "Retain the page and tab after closing the left pane")
    expect(!space.pin(left, as: .profile), "Reject a stale owner after a split")
    let next = model.addWorkspace("Destination")!
    let otherDashboard = next.selected!
    expect(space.pin(right, as: .profile) && space.transfer(right, to: next), "Transfer a pinned tab")
    expect(space.selected === dashboard && next.selected === otherDashboard && next.tabs.first === right &&
           next.tabs.last === otherDashboard && right.active === a && right.pin == .profile, "Keep identity, selection and pin order")
    expect(next.put(right, in: "Travel") && next.apply(.init(op: "fold", group: "Travel")) &&
           next.renameGroup("Travel", to: "  Tours  ") && next.folded == ["Tours"], "Rename the folded group without a stale fold")
    let c = ready(model, url: "https://trails.example/c")
    let last = model.currentTab!
    expect(next.drop(last, on: right) && last.group == "Tours" && next.folded.isEmpty &&
           next.tabs.last === right && model.current === c, "Drag into a folded group without changing focus")
    expect(next.renameGroup("Tours", to: nil) && next.groups.isEmpty, "Ungroup in place")
    expect(next.put(right, in: "Tours") && next.apply(.init(op: "fold", group: "Tours")),
           "Prepare a folded group for NFC rename")
    _ = ready(model, url: "https://trails.example/d")
    _ = ready(model, url: "https://trails.example/e")
    let member = model.currentTab!
    let decomposed = "Cafe\u{0301}"
    let composed = "Caf\u{00e9}"
    expect(next.renameGroup("Tours", to: decomposed) && next.groups == [composed] &&
           next.folded == [composed] && Array(next.groups[0].utf8) == Array(composed.utf8),
           "Rename normalizes decomposed input to NFC")
    let header = next.groups[0]
    expect(next.put(member, in: header) && next.folded.isEmpty, "Add a new member through the folded header name")
    let rightIndex = next.tabs.firstIndex { $0 === right }
    let memberIndex = next.tabs.firstIndex { $0 === member }
    expect(rightIndex != nil && memberIndex == rightIndex! + 1, "Grouped tabs remain contiguous after NFC rename")
    expect(right.group.map { Array($0.utf8) } == Array(composed.utf8) &&
           member.group.map { Array($0.utf8) } == Array(composed.utf8),
           "Group members share identical NFC UTF-8 bytes")
    expect(next.apply(.init(op: "fold", group: header)) && next.folded == [composed],
           "Fold the normalized group")
    let capped = String(repeating: "a", count: 47) + "\u{00e9}"
    expect(next.renameGroup(header, to: " " + String(repeating: "a", count: 47) + "e\u{0301} ") &&
           next.folded == [capped] && right.group.map { Array($0.utf8) } == Array(capped.utf8) &&
           member.group.map { Array($0.utf8) } == Array(capped.utf8),
           "Normalize before trimming and capping to 48 scalars on rename")
    expect(next.renameGroup(capped, to: nil) && next.groups.isEmpty && next.folded.isEmpty,
           "Ungroup after normalized rename")
    let foreign = model.addWorkspace("Foreign", profile: "work")!
    expect(!next.transfer(right, to: foreign) && model.locate(a.key)?.tab === right,
           "Failed cross-profile transfer preserves the source tab")
    expect(SharedShell.safety(a, pendingGet: true)?.replayGet == false, "Never replay a protected GET")
    a.protections.removeAll()
    expect(SharedShell.safety(a, confirmedGet: true)?.replayGet == true &&
           SharedShell.safety(a)?.replayGet == false, "Only a verified request can replay")
    let live = session(simulated: false)
    let edited = ready(live)
    live.confirmArchive = { _, _, _ in edited.protections.insert("Draft"); return true }
    expect(live.savePage(edited) && live.current === edited && live.flushCommands().isEmpty,
           "Recheck edits made during archive confirmation")
    print("PASS shared shell identity, atomic rejection, workspace moves, group edits and safety")
}

private func librarySafety() throws {
    let store = FixtureStore()
    let live = session(simulated: false, store: store)
    let page = ready(live)
    store.fail = true
    expect(!live.savePage(page) && live.current === page && live.entries.isEmpty, "Write error leaves page alive")
    store.fail = false
    store.ignoreCommit = true
    expect(!live.savePage(page) && live.current === page, "Unconfirmed write leaves page alive")
    store.ignoreCommit = false
    expect(live.savePage(page) && live.current === page, "Unproven policy retains the live page")
    expect(live.flushCommands().allSatisfy { $0.kind != .close && $0.kind != .unload }, "No release without confirmation")
    live.removeEntry(live.entries[0].id)
    live.confirmArchive = { _, _, _ in throw ProductStoreError.unconfirmed }
    expect(live.savePage(page) && live.current === page, "Failing policy does not drop the tab")
    live.removeEntry(live.entries[0].id)
    live.confirmArchive = { key, generation, url in
        expect(store.disk.contains { $0.url == url }, "Entry persisted before confirmation")
        return key == page.key && generation == page.generation && url == firstURL
    }
    expect(live.savePage(page) && live.locate(page.key) == nil, "Confirmed save releases exact source")
    let entry = live.entries[0]
    live.sidebar = true
    live.reopen(entry.id)
    let initial = navigation(live, .open)
    live.receive(PageEvent(command: initial, outcome: .failed, detail: "Offline"))
    expect(live.entries == [entry] && live.sidebar && live.current?.load == .failed, "Failed reopen stays retryable")
    let scenarios: [(String?, String?)] = [(nil, nil), ("https://trails.example/sign-in", nil), (firstURL, "uncertain"), (firstURL, nil)]
    for (url, detail) in scenarios {
        let previous = live.current!
        let fresh = previous.load == .ready
        live.retry(previous)
        let retry = navigation(live, fresh ? .open : .navigate)
        expect((retry.key != previous.key) == fresh, "Only reuse a key when no live document exists")
        expect(retry.url == firstURL, "Always retry the saved URL")
        live.receive(PageEvent(command: retry, outcome: .succeeded, url: url, detail: detail))
        expect(live.entries == [entry] && live.sidebar, "Missing, redirected, uncertain and unchecked results do not consume")
    }
    live.confirmReopen = { _, _, _ in true }
    live.retry(live.current!)
    let uncheckedSession = live.current!
    let uncheckedCmd = navigation(live, .open)
    live.receive(PageEvent(command: uncheckedCmd, outcome: .succeeded, url: firstURL))
    expect(store.disk == [entry] && live.entries == [entry] && live.sidebar && uncheckedSession.savedID == entry.id,
           "Unconfirmed session keeps saved link")

    live.confirmReopenSession = { _, _, _ in throw ProductStoreError.simulatedFailure }
    live.retry(live.current!)
    let failedSession = live.current!
    let failedSessionCmd = navigation(live, .open)
    live.receive(PageEvent(command: failedSessionCmd, outcome: .succeeded, url: firstURL))
    expect(store.disk == [entry] && live.entries == [entry] && live.sidebar &&
           failedSession.savedID == entry.id && failedSession.failure != nil,
           "Disk failure during session checkpoint keeps saved link")

    live.confirmReopenSession = { _, _, _ in false }
    live.retry(live.current!)
    let rejectedSessionCmd = navigation(live, .open)
    live.receive(PageEvent(command: rejectedSessionCmd, outcome: .succeeded, url: firstURL))
    expect(store.disk == [entry] && live.entries == [entry] && live.sidebar,
           "Missing reopened tab in session keeps saved link")

    var sessionCheckedBeforeDelete = false
    live.confirmReopenSession = { key, generation, url in
        sessionCheckedBeforeDelete = store.disk == [entry] && key == live.current?.key &&
            generation == live.current?.generation && url == firstURL
        return sessionCheckedBeforeDelete
    }
    store.fail = true
    live.retry(live.current!)
    let libFailPage = live.current!
    let libFailCmd = navigation(live, .open)
    live.receive(PageEvent(command: libFailCmd, outcome: .succeeded, url: firstURL))
    expect(sessionCheckedBeforeDelete && store.disk == [entry] && live.entries == [entry] &&
           libFailPage.savedID == entry.id && libFailPage.failure != nil,
           "Library write failure after session commit keeps saved link")
    store.fail = false
    sessionCheckedBeforeDelete = false

    live.retry(live.current!)
    let reopened = live.current!
    let success = navigation(live, .open)
    expect(!live.receive(PageEvent(command: initial, outcome: .succeeded, url: firstURL)), "Late initial success cannot consume")
    let foreign = PageCommand(kind: .navigate, key: PageKey(profile: "work", tab: reopened.key.tab),
                              generation: success.generation, url: firstURL)
    expect(!live.receive(PageEvent(command: foreign, outcome: .succeeded, url: firstURL)), "Wrong profile cannot consume")
    live.receive(PageEvent(command: success, outcome: .succeeded, url: firstURL))
    expect(sessionCheckedBeforeDelete && store.disk.isEmpty && live.entries.isEmpty && !live.sidebar,
           "Consume exactly once after session commit and confirmation")
    let removed = session()
    removed.confirmReopen = { _, _, _ in false }
    expect(removed.saveLink(firstURL), "Save a link for an unconfirmed reopen")
    let removedID = removed.entries[0].id
    removed.reopen(removedID)
    let initialAttempt = navigation(removed, .open)
    removed.receive(PageEvent(command: initialAttempt, outcome: .succeeded, url: firstURL))
    let edited = removed.current!
    expect(edited.failure != nil && edited.load == .ready, "Unconfirmed live page has a retry notice")
    removed.removeEntry(removedID)
    expect(edited.savedID == nil && edited.failure == nil && removed.notice == nil, "Removing a link clears stale Retry")
    removed.retry(edited)
    expect(edited.generation == initialAttempt.generation &&
           !removed.flushCommands().contains { [.navigate, .open, .reload].contains($0.kind) },
           "A delayed Retry cannot replace a ready page once its entry is gone")
    let model = session()
    expect(model.saveLink(secondURL), "Add unopened URL")
    expect(model.flushCommands().isEmpty, "Save link does not navigate")
    let id = model.entries[0].id
    model.editEntry(id) { $0.permanent = true; $0.file(folder: "Travel / Italy", tags: "Hiking, Rail, Rail") }
    model.sidebar = true
    model.pinnedSidebar = true
    model.reopen(id)
    let command = navigation(model, .open)
    model.receive(PageEvent(command: command, outcome: .succeeded, url: secondURL))
    expect(model.entries.first?.visits == 1 && model.sidebar, "Permanent entry and pinned sidebar stay")
    expect(model.filteredEntries(.later, query: "Travel/Italy", order: .name).first?.tags == ["Hiking", "Rail"], "Nested folder and tags")
    let file = ProductFileLibrary(file: scratch.appendingPathComponent("test/library-v1.json"))
    try file.commit(model.entries)
    let reloaded = try file.load()
    expect(reloaded == model.entries, "Atomic file round trip")
    try Data("{\"version\":99,\"records\":[]}".utf8).write(to: file.file)
    let damaged = session(store: file)
    expect(damaged.libraryReadError != nil && !damaged.saveLink(firstURL), "Refuse unknown schema without overwriting")
    print("PASS archive ordering, failed writes, ambiguous recovery, saved metadata and file integrity")
}

private func identityAndCleanup() {
    let model = session()
    let personal = model.workspace
    let a = ready(model)
    let b = ready(model, url: secondURL)
    model.clock = { start.addingTimeInterval(3 * 24 * 60 * 60 - 1) }
    expect(model.suggestions.isEmpty, "Not before three idle days")
    model.clock = { start.addingTimeInterval(3 * 24 * 60 * 60) }
    expect(model.suggestions.map(\.key) == [a.key] && model.workspace.tabs.count == 3, "Suggest without automatically archiving")
    model.setKeep(.loaded, for: a)
    expect(model.suggestions.isEmpty, "Respect keep loaded")
    model.setKeep(.automatic, for: a)
    a.protections.insert("Draft")
    expect(model.suggestions.isEmpty, "Protect drafts")
    a.protections.removeAll()
    a.dismissedAt = model.clock()
    expect(model.suggestions.isEmpty, "Dismiss")
    a.excluded = true
    model.clock = { start.addingTimeInterval(9 * 24 * 60 * 60) }
    expect(model.suggestions.isEmpty, "Exclude")
    model.workspace.pin(model.currentTab!, as: .profile)
    model.provider = .brave
    _ = model.saveLink(firstURL, title: "Private trip")
    let id = model.entries[0].id
    let work = model.addWorkspace("Dev", profile: "work")!
    model.select(b.key)
    model.reopen(id)
    expect(model.workspace === work && model.current?.screen == .dashboard, "Reject implicit cross-profile selection or reopening")
    expect(model.history.isEmpty && model.entries.isEmpty && model.sharedPins.isEmpty && model.provider == nil, "No metadata leak")
    let choices = model.palette("trail", preferences: ProductPreferences())
    expect(choices.allSatisfy { if case .search = $0.destination { return true }; return false }, "Local palette scoped by profile")
    model.switchWorkspace(personal)
    expect(model.entries.first?.id == id && model.provider == .brave, "Return to profile-specific choices")
    let privateWindow = ProductSession(simulated: true, isPrivate: true, libraryStore: FixtureStore())
    let secret = ready(privateWindow)
    expect(privateWindow.history.isEmpty && privateWindow.libraryStore == nil && !privateWindow.savePage(secret), "Ephemeral private simulation")
    let live = session(simulated: false)
    expect(live.addWorkspace("Other", profile: "work") == nil && !live.available(.privateWindow), "Fail closed in live mode")
    print("PASS profile boundaries, private simulation, explicit web search and three-day cleanup")
}

private func timelinePreferences() {
    let model = session()
    ready(model)
    expect(model.history.count == 1 && model.rememberHistory, "Timeline starts enabled")
    let original = model.workspace
    model.rememberHistory = false
    let paused = ready(model, url: secondURL)
    expect(model.history.count == 1 && paused.history.isEmpty, "Pause new visits and saved navigation hints")
    _ = model.addWorkspace("Other", profile: "work")
    expect(model.rememberHistory && model.history.isEmpty, "Pause applies only to the current profile")
    ready(model)
    model.switchWorkspace(original)
    expect(!model.rememberHistory && model.history.count == 1, "Switching preserves profile choice")
    model.rememberHistory = true
    ready(model, url: secondURL)
    expect(model.history.count == 2 && model.history.first?.url == secondURL, "Resume records future visits")
    print("PASS pause and resume history independently in each profile")
}

private func addresses() {
    expect(ProductAddress.parse("localhost:8000/page/1") == .url("http://localhost:8000/page/1"), "Local fixture")
    expect(ProductAddress.parse("example.test/path?next=1#there") == .url("https://example.test/path?next=1#there"), "Full URL")
    expect(ProductAddress.parse("val gardena") == .query("val gardena"), "Ask for provider")
    expect(ProductAddress.parse("TCP/IP basics") == .query("TCP/IP basics"), "Multi-word slash query")
    expect(ProductAddress.parse("24/7 pharmacy") == .query("24/7 pharmacy"), "Multi-word numeric slash query")
    for input in ["javascript:alert(1)", "https://user:secret@host.example/", "file:///tmp/profile",
                  "data:text/html,ok", "not://valid", "https://example.test/\nspoof", "https://", "auth@example.com",
                  "../notes", "C:\\Private", "file:/notes", "TCP/IP", "24/7", "notes/draft",
                  "/etc/hosts check", "../notes draft", "./run test", "~/dir notes", "C:\\Private doc",
                  "auth@example.com help", "file:///tmp/profile notes", "javascript:alert(1) test"] {
        expect(ProductAddress.parse(input) == .invalid, "Disallowed input: \(input)")
    }
    for provider in ProductProvider.allCases {
        let url = provider.search("x+y & z?#")
        expect(URLComponents(string: url)?.queryItems?.first?.value == "x+y & z?#" && !url.contains("+"), "Search escaping")
        for (query, encoded) in [("TCP/IP basics", "TCP%2FIP%20basics"), ("24/7 pharmacy", "24%2F7%20pharmacy")] {
            let searchURL = provider.search(query)
            expect(searchURL.hasSuffix("?q=\(encoded)") &&
                   URLComponents(string: searchURL)?.queryItems?.first?.value == query,
                   "Percent-encoded slash search for \(query)")
        }
    }
    let model = session()
    let prefs = ProductPreferences()
    for query in ["TCP/IP basics", "24/7 pharmacy"] {
        let choices = model.palette(query, preferences: prefs)
        let matches = choices.filter {
            if case let .search(text) = $0.destination { return text == query && $0.label == "Choose provider" }
            return false
        }
        expect(matches.count == 1 && model.provider == nil && model.flushCommands().isEmpty,
               "Palette offers explicit search without sending or picking a provider for \(query)")
    }
    for blocked in ["TCP/IP", "notes/draft", "../notes draft", "/etc/hosts check"] {
        let choices = model.palette(blocked, preferences: prefs)
        let hasExternal = choices.contains {
            switch $0.destination {
            case .search, .visit: return true
            default: return false
            }
        }
        expect(!hasExternal && model.provider == nil && model.flushCommands().isEmpty,
               "Palette blocks invalid external search or visit for \(blocked)")
    }
    print("PASS address routing and explicit search encoding")
}

private func interruptedRecovery() {
    let model = session()
    let page = ready(model)
    _ = ready(model, url: secondURL)
    model.receive(PageEvent(command: PageCommand(kind: .unload, key: page.key, generation: page.generation), outcome: .succeeded))
    model.select(page.key)
    let restore = navigation(model, .restore)
    model.receive(PageEvent(command: restore, outcome: .failed, detail: "Offline"))
    model.navigate(page, kind: .back)
    expect(model.flushCommands().isEmpty, "Do not send traversal commands to a released surface")
    let new = model.open("https://new.example/test", in: page)!
    let fresh = navigation(model, .open)
    expect(new !== page && new.key == fresh.key && fresh.url == "https://new.example/test", "A different destination needs a new surface")
    expect(page.url == firstURL && page.generation == restore.generation && page.needsRestore, "Original recovery target remains intact")
    model.select(page.key)
    _ = model.open(firstURL, in: page)
    let retry = navigation(model, .restore)
    expect(retry.key == page.key && retry.generation == restore.generation + 1, "Entering the saved URL retries the same recovery")
    model.receive(PageEvent(command: retry, outcome: .succeeded, url: firstURL))
    expect(model.notice == nil, "Old unload and retry notices disappear after recovery")
    print("PASS interrupted recovery, address replacement and same-key retry")
}

@MainActor
private func livePageSafety() {
    let model = session()
    let engine = SimulatedBrowserEngine(directory: scratch.appendingPathComponent("draft-test"))
    engine.onEvent = { model.receive($0) }
    func pump() { for command in model.flushCommands() { engine.send(command) } }
    _ = model.saveLink(firstURL)
    let id = model.entries[0].id
    engine.nextFault = .ambiguous
    model.reopen(id)
    pump()
    let live = model.current!
    let initialGeneration = live.generation
    live.protections.insert("Unsaved draft")
    engine.pages[live.key]?.draft = "Do not clear this draft"
    let navigationCount = engine.navigationCount
    model.reopen(id)
    pump()
    let protected = model.current === live && model.entries.first?.id == id &&
        engine.navigationCount == navigationCount && live.generation == initialGeneration &&
        engine.pages[live.key]?.draft == "Do not clear this draft"

    let other = session(simulated: false)
    let page = ready(other)
    let done = PageCommand(kind: .open, key: page.key, generation: page.generation, url: firstURL)
    let wrong = PageCommand(kind: .navigate, key: page.key, generation: page.generation, url: firstURL)
    expect(!other.receive(PageEvent(command: wrong, outcome: .failed, detail: "Other command")), "Reject unrelated post-load failure")
    let reported = other.receive(PageEvent(command: done, outcome: .failed, detail: "Renderer stopped"))
    let surfaced = reported && page.load == .failed && page.failure == "Renderer stopped"
    if !protected || !surfaced {
        FileHandle.standardError.write(Data("draft-preserved=\(protected), renderer-failure-surfaced=\(surfaced)\n".utf8))
    }
    expect(protected, "Opening an already-live saved page cannot replace its draft")
    expect(surfaced, "Surface a same-command failure that occurs after a successful load")
    model.retry(live)
    pump()
    expect(model.current !== live && model.current?.url == firstURL && model.entries.isEmpty, "Explicit saved-page retry uses a fresh key")
    expect(engine.pages[live.key]?.draft == "Do not clear this draft" && live.generation == initialGeneration,
           "Retry keeps the original live view and draft")
    expect(!other.receive(PageEvent(command: done, outcome: .failed)), "Do not repeat a renderer failure")
    other.retry(page)
    let retry = navigation(other, .navigate)
    expect(retry.generation == done.generation + 1 && retry.url == firstURL, "Post-load failure is recoverable")
    other.receive(PageEvent(command: retry, outcome: .succeeded, url: firstURL))
    expect(!other.receive(PageEvent(command: done, outcome: .failed, detail: "Late failure")) && page.load == .ready,
           "Old renderer failure cannot replace a newer successful generation")
    print("PASS existing saved-page drafts, explicit fresh-key retry and post-load renderer failure")
}

@MainActor
private func simulationLoop() {
    let engine = SimulatedBrowserEngine(directory: scratch.appendingPathComponent("recovery"))
    let model = session()
    engine.onEvent = { event in model.receive(event) }
    func pump() { for command in model.flushCommands() { engine.send(command) } }
    let a = model.open(firstURL)!
    pump()
    let b = model.open(secondURL)!
    pump()
    expect(engine.pages.count == 2 && engine.selected == b.key, "Independent simulation pages")
    expect(engine.pages[a.key]?.visible == false && engine.pages[b.key]?.visible == true, "Hide previous surface")
    model.split(with: a.key)
    pump()
    expect(engine.pages[a.key]?.visible == true && engine.selected == b.key, "Split is a pair of live pages")
    engine.send(PageCommand(kind: .unload, key: a.key, generation: a.generation))
    expect(a.load == .ready, "Engine protects a visible peer")
    model.unlink()
    pump()
    engine.pages[a.key]?.draft = "Keep this"
    engine.send(PageCommand(kind: .unload, key: a.key, generation: a.generation))
    expect(a.load == .ready, "Draft protected")
    engine.pages[a.key]?.draft = ""
    engine.send(PageCommand(kind: .unload, key: a.key, generation: a.generation))
    expect(a.load == .unloaded && engine.pages[a.key]?.unloaded == true, "Verified simulated save before unload")
    let count = engine.navigationCount
    for layout in ProductOverview.allCases { _ = model.overviewTabs("", layout: layout) }
    _ = model.palette("trail", preferences: ProductPreferences())
    pump()
    expect(engine.surfaceRequests == 0 && engine.navigationCount == count, "Metadata paths never ask for surfaces")
    engine.nextFault = .offline
    model.select(a.key)
    pump()
    expect(a.load == .failed && a.needsRestore, "Restore failure remains retryable")
    model.retry(a)
    pump()
    expect(a.load == .ready && a.url == firstURL && engine.selected == a.key, "Retry recovers the correct page")
    expect(model.savePage(a), "Save to Visit Later")
    pump()
    let id = model.entries[0].id
    for fault in [SimulatedBrowserEngine.Fault.offline, .signIn, .ambiguous, .unsupported] {
        engine.nextFault = fault
        if let attempt = model.current, attempt.savedID == id { model.retry(attempt) }
        else { model.reopen(id) }
        pump()
        expect(engine.nextFault == .none && model.entries.first?.id == id, "Retain the saved page on \(fault)")
    }
    model.retry(model.current!)
    pump()
    expect(model.entries.isEmpty && model.current?.url == firstURL, "Retire only on exact success")
    print("PASS simulated engine, guarded unload, failure injection and repeatable recovery")
}

#if MANAGED_UI_CHECK
// This double selects a single eligible fixture. The production wrapper still has
// to validate the candidate, request an unload and confirm the returned content.
@MainActor
private final class ShellRecovery: RecoveryPort {
    var saved: PolicyTab?
    var attempts: [PageCommand] = []
    var checked: [Bool] = []
    func pressure(_ level: String, tabs: [PolicyTab]) throws -> PageCommand? {
        guard let page = tabs.first(where: { !$0.visible && ($0.keep ?? "automatic") == "automatic" }) else { return nil }
        saved = page
        return PageCommand(kind: .unload, key: page.key, generation: page.generation)
    }
    func archive(_ tab: PolicyTab) throws -> Bool { saved = tab; return true }
    func authorize(_ command: PageCommand) throws -> Bool {
        attempts.append(command)
        guard let saved = saved else { return false }
        return command.key == saved.key && command.url == saved.url && command.generation > saved.generation
    }
    func confirm(_ event: PageEvent, intended: Bool) throws -> Bool {
        checked.append(intended)
        if intended { saved = nil }
        return intended
    }
    func cancel(_ key: PageKey) {}
}

@MainActor
private func managedIntegration() throws {
    let simulated = SimulatedBrowserEngine(directory: scratch.appendingPathComponent("managed"))
    let recovery = ShellRecovery()
    let model = ProductSession(simulated: false, benchmark: true)
    let origin = "http://127.0.0.1:8181"
    let managed = ManagedEngine(engine: simulated, recovery: recovery, automatic: true) { _, key, completion in
        let value = """
        {"origin":"\(origin)","path":"/\(key.tab)","document":1,"fault":"","id":"\(key.tab)","kind":"article"}
        """
        completion(.success(value))
    }
    managed.onEvent = { model.receive($0) }
    model.onKeepChange = { managed.keep($0, generation: $1, value: $2) }
    func pump() { for command in model.flushCommands() { managed.send(command) } }
    func open(_ id: String) -> ProductPage {
        let key = PageKey(profile: "test", tab: id)
        let fixture = Fixture(id: id, role: "standby", page: "/" + id, kind: "article", protection: [], reload_safe: true)
        let url = origin + fixture.page
        managed.register(fixture, key: key, url: url)
        let page = model.open(url, key: key, force: true)!
        pump()
        return page
    }
    let a = open("alpha")
    let b = open("bravo")
    expect(managed.confirms(a.key, generation: a.generation, url: a.url), "Wrapper confirmed first fixture")
    expect(managed.tabs[a.key]?.visible == false && managed.tabs[b.key]?.visible == true, "Wrapper visibility follows tab selection")
    model.split(with: a.key)
    pump()
    let splitRelease = try managed.pressure("critical")
    expect(splitRelease == nil && managed.tabs[a.key]?.visible == true, "Neither visible split pane is a candidate")
    model.unlink()
    pump()
    model.setKeep(.running, for: a)
    let kept = try managed.pressure("critical")
    expect(kept == nil && managed.tabs[a.key]?.keep == "keepRunning", "Keep running survives the bridge")
    model.setKeep(.automatic, for: a)
    let release = try managed.pressure("critical")
    expect(release == a.key && a.load == .unloaded, "Actual wrapper reports external unload")
    simulated.nextFault = .offline
    model.select(a.key)
    pump()
    expect(a.load == .failed && recovery.saved?.key == a.key, "Failed restore keeps wrapper record")
    model.retry(a)
    pump()
    expect(recovery.attempts.map(\.generation) == [2, 3] && recovery.checked == [false, true], "Exact recovery command and confirmation sequence")
    expect(a.load == .ready && recovery.saved == nil && simulated.selected == a.key, "Recovered through actual policy wrapper")
    print("PASS ManagedEngine integration with simulated document evidence and controlled recovery port")
}
#endif


private func stripPositionShortcuts() {
    let model = session()
    let spaceA = model.workspace
    let pinA = ready(model, url: "https://trails.example/pin-a", title: "Pin A")
    expect(spaceA.pin(model.currentTab!, as: .profile), "Pin tab across same-profile workspaces")
    _ = ready(model, url: "https://trails.example/local-a", title: "Local A")

    let spaceB = model.addWorkspace("Second")!
    let b0 = spaceB.tabs[0].active
    let f1a = ready(model, url: "https://trails.example/f1a", title: "F1A")
    let f1b = ready(model, url: "https://trails.example/f1b", title: "F1B")
    model.split(with: f1a.key)
    let f1Tab = model.currentTab!
    expect(f1Tab.active === f1b, "Split keeps right active pane before folding")
    let f2 = ready(model, url: "https://trails.example/f2", title: "F2")
    let f2Tab = model.currentTab!
    let e1 = ready(model, url: "https://trails.example/e1", title: "E1")
    let e1Tab = model.currentTab!
    let e2 = ready(model, url: "https://trails.example/e2", title: "E2")
    let e2Tab = model.currentTab!
    expect(spaceB.put(f1Tab, in: "Folded") && spaceB.put(f2Tab, in: "Folded"), "Group folded tabs")
    expect(spaceB.put(e1Tab, in: "Open") && spaceB.put(e2Tab, in: "Open"), "Group expanded tabs")
    let t1 = ready(model, url: "https://trails.example/t1", title: "T1")
    let t2 = ready(model, url: "https://trails.example/t2", title: "T2")
    model.split(with: t1.key)
    let tailTab = model.currentTab!
    expect(tailTab.active === t2, "Tail split keeps active pane")
    expect(spaceB.apply(.init(op: "fold", group: "Folded")), "Fold target group")
    _ = model.flushCommands()

    for missing in [0, 7, 8, 10] {
        expect(!model.selectStripPosition(missing), "Out-of-range strip position \(missing) is a no-op")
    }
    expect(model.workspace === spaceB && model.current === t2 && spaceB.folded == ["Folded"] &&
           model.flushCommands().isEmpty, "Missing strip targets leave state and commands untouched")

    expect(model.selectStripPosition(2) && model.current === b0, "Position 2 targets first local tab after shared pin")
    expect(model.selectStripPosition(4) && model.current === e1, "Folded group counts as one target and expanded heading takes no number")
    expect(model.selectStripPosition(5) && model.current === e2, "Position 5 targets second tab in expanded group")
    expect(model.selectStripPosition(9) && model.current === t2 && model.currentTab === tailTab, "Position 9 targets last visual item and honors split active pane")

    expect(model.selectStripPosition(3) && !spaceB.folded.contains("Folded") &&
           model.currentTab === f1Tab && model.current === f1b,
           "Targeting folded group expands via shared fold and selects first member honoring split pane")

    model.select(f2.key)
    expect(spaceB.apply(.init(op: "fold", group: "Folded")), "Refold group with second member selected")
    expect(model.selectStripPosition(3) && !spaceB.folded.contains("Folded") &&
           model.currentTab === f2Tab && model.current === f2,
           "Targeting folded group keeps currently selected member")

    expect(model.selectStripPosition(4) && model.current === f2 &&
           model.selectStripPosition(5) && model.current === e1 &&
           model.selectStripPosition(7) && model.current === t2 &&
           !model.selectStripPosition(8),
           "Expanded group members take consecutive numbers")

    model.close(t2.key, entireTab: true)
    expect(spaceB.apply(.init(op: "fold", group: "Open")), "Fold trailing group")
    model.select(b0.key)
    expect(model.selectStripPosition(9) && !spaceB.folded.contains("Open") && model.current === e1,
           "Position 9 expands a trailing folded group and selects its first member")

    expect(model.selectStripPosition(1) && model.workspace === spaceA && model.current === pinA,
           "Position 1 targets same-profile shared pin in another workspace")

    let work = model.addWorkspace("Work", profile: "work")!
    let w1 = work.tabs[0].active
    _ = model.flushCommands()
    expect(model.selectStripPosition(1) && model.workspace === work && model.current === w1 && model.profile == "work",
           "Other profile ignores foreign shared pins")
    expect(!model.selectStripPosition(2) && model.workspace === work && model.current === w1 && model.flushCommands().isEmpty,
           "Out of range in second profile never crosses profiles")
    expect(model.selectStripPosition(9) && model.workspace === work && model.current === w1,
           "Position 9 in single-tab profile targets its only tab")

    let privateModel = ProductSession(simulated: true, isPrivate: true, libraryStore: FixtureStore())
    privateModel.clock = { start }
    let p0 = privateModel.current!
    let p1 = ready(privateModel, url: "https://trails.example/p1", title: "P1")
    let p1Tab = privateModel.currentTab!
    let p2 = ready(privateModel, url: "https://trails.example/p2", title: "P2")
    let p2Tab = privateModel.currentTab!
    expect(privateModel.workspace.put(p1Tab, in: "PrivateGroup") && privateModel.workspace.put(p2Tab, in: "PrivateGroup") &&
           privateModel.workspace.apply(.init(op: "fold", group: "PrivateGroup")), "Fold group in private window")
    privateModel.select(p0.key)
    _ = privateModel.flushCommands()
    expect(!privateModel.selectStripPosition(3) && privateModel.current === p0 && privateModel.flushCommands().isEmpty,
           "Out-of-range position in private window is a no-op")
    expect(privateModel.selectStripPosition(9) && !privateModel.workspace.folded.contains("PrivateGroup") &&
           privateModel.current === p1, "Private window position 9 expands folded group")
    expect(privateModel.selectStripPosition(3) && privateModel.current === p2, "Private window selects expanded member")

    let emptyBench = ProductSession(simulated: false, benchmark: true)
    expect(!emptyBench.selectStripPosition(1) && !emptyBench.selectStripPosition(9) && emptyBench.flushCommands().isEmpty,
           "Empty benchmark workspace treats all strip positions as no-op")
    print("PASS visual strip Command+1..9 numbering for shared pins, folded groups, splits, out-of-range, last and profile isolation")
}

try benchmarkAndGeneration()
projectAndSplit()
stripPositionShortcuts()
sharedShellProjection()
try librarySafety()
identityAndCleanup()
timelinePreferences()
addresses()
interruptedRecovery()
MainActor.assumeIsolated { livePageSafety() }
MainActor.assumeIsolated { simulationLoop() }
#if MANAGED_UI_CHECK
try MainActor.assumeIsolated { try managedIntegration() }
#endif
print("PASS \(assertions) checks")
