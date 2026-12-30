// Swift product state, real on-disk policy and library, deterministic page replies.
import Foundation
#if canImport(AppKit)
import AppKit
#endif

@MainActor
private final class PendingRenderer: BrowserEngine {
    var onEvent: ((PageEvent) -> Void)?
    var sent: [PageCommand] = []
    #if canImport(AppKit)
    func surface(for key: PageKey) -> NSView? { nil }
    #endif
    func send(_ command: PageCommand) { sent.append(command) }
}

@main
private enum RestoredWindow {
    @MainActor static func main() throws {
        let fs = FileManager.default
        let root = fs.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try fs.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? fs.removeItem(at: root) }
        let library = ProductFileLibrary(file: root.appendingPathComponent("links.json"))
        let origin = "http://127.0.0.1:4321"
        let location = root.appendingPathComponent("recovery")
        let first = try DiskRecovery(root: location, enabled: false)
        let initial = ProductSession(simulated: false, libraryStore: library)
        func add(_ id: String, _ keep: ProductKeep) -> ProductPage {
            let key = PageKey(profile: "test", tab: id)
            let page = initial.open(origin + "/page/" + id, key: key, force: true)!
            page.keep = keep
            let command = page.pending!
            _ = initial.receive(PageEvent(command: command, outcome: .succeeded, url: command.url))
            return page
        }
        let active = add("t19", .automatic)
        let later = add("t20", .loaded)
        let background = add("t21", .running)
        let form = add("t01", .running)
        let edited = add("t22", .running)
        precondition(initial.reflectEdits(edited.key, generation: edited.generation, editing: true))
        let archived = add("t24", .automatic)
        initial.confirmArchive = { try library.confirmsSave(key: $0, generation: $1, url: $2) }
        precondition(initial.savePage(archived))
        precondition(initial.locate(archived.key) == nil)
        let saved = try library.load()
        precondition(saved.count == 1 && saved[0].sourceKey == archived.key)
        let wrong = try library.confirmsSave(key: active.key, generation: 1, url: archived.url)
        precondition(!wrong)
        print("PASS Visit Later requires a synchronized record for the current page and generation")
        initial.select(active.key)
        let current = LiveSession(state: initial, disk: first, origin: origin) { key, _, _ in key != form.key }
        try current.checkpoint()
        first.stop()

        let second = try DiskRecovery(root: location, enabled: false)
        defer { second.stop() }
        let state = ProductSession(simulated: false, libraryStore: library)
        let restored = LiveSession(state: state, disk: second, origin: origin, sessionFile: location.appendingPathComponent("odin-74657374.json")) { _, _, _ in false }
        try restored.resume()
        precondition(state.current?.key == active.key)
        precondition(state.profilePages.count == 5 && state.entries.count == 1)
        let batch = state.flushCommands()
        let automatic = batch.filter { $0.kind == .restore }
        precondition(automatic.map(\.key) == [active.key, background.key])
        for command in automatic {
            try restored.authorize(command)
            precondition((try? restored.authorize(command)) == nil)
            _ = state.receive(PageEvent(command: command, outcome: .succeeded, url: command.url))
        }
        precondition(state.locate(later.key)?.page.load == .unloaded)
        precondition(state.locate(form.key)?.page.addressOnly == true)
        precondition(state.locate(edited.key)?.page.addressOnly == true)
        print("PASS possible edits prevent automatic reopening of an otherwise repeatable GET")
        state.select(form.key)
        state.retry(state.current!)
        precondition(!state.flushCommands().contains { [.open, .navigate, .restore].contains($0.kind) })
        print("PASS rehydrate selection and Keep running, keep deferred pages asleep, refuse form replay")
        state.select(later.key)
        let lazy = state.flushCommands().filter { $0.kind == .restore }
        precondition(lazy.count == 1 && lazy[0].key == later.key)
        try restored.authorize(lazy[0])
        _ = state.receive(PageEvent(command: lazy[0], outcome: .succeeded, url: lazy[0].url))
        precondition(state.current?.load == .ready)
        print("PASS deferred page reserves and starts one restoration on selection")
        let oldKey = saved[0].sourceKey!
        state.confirmReopen = { _, _, _ in true }
        state.reopen(saved[0].id)
        let retry = state.flushCommands().first { $0.kind == .open }!
        precondition(retry.key != oldKey && retry.url == saved[0].url)
        _ = state.receive(PageEvent(command: retry, outcome: .succeeded, url: retry.url))
        let remaining = try library.load()
        precondition(remaining.isEmpty && state.current?.load == .ready)
        let savedSession = try sessionContains(location.appendingPathComponent("odin-74657374.json"),
                                               key: retry.key, generation: retry.generation, url: saved[0].url)
        precondition(savedSession)
        print("PASS verified reopen commits replacement session before consuming its temporary library record")
        state.select(form.key)
        let placeholder = state.current!
        let review = state.newTab()!
        precondition(!state.flushCommands().contains { [.open, .navigate, .restore].contains($0.kind) })
        guard state.open(placeholder.url, in: review) === review else {
            throw LaunchError("Review address selected the failed placeholder instead of the new tab")
        }
        let explicit = state.flushCommands().filter { [.open, .navigate, .restore].contains($0.kind) }
        precondition(explicit.count == 1 && explicit[0].kind == .open && explicit[0].key == review.key)
        precondition(explicit[0].url == form.url && placeholder.addressOnly && placeholder.pending == nil)
        _ = state.receive(PageEvent(command: explicit[0], outcome: .succeeded, url: form.url))
        precondition(state.open(form.url) === review && state.current === review)
        print("PASS explicitly submitting a saved address opens a fresh GET and preserves the placeholder")
        second.stop()
        try restoredProjects(root.appendingPathComponent("projects"), origin: origin)
        try interruption(root.appendingPathComponent("interruption"), origin: origin)
        try interruptedPressureRestore(root.appendingPathComponent("pressure-redirect"), origin: origin)
        try protectedRestart(root.appendingPathComponent("protected"), origin: origin)
        try peerSelection(root.appendingPathComponent("peer"), origin: origin)
        try reopenDurabilityAndClose(root.appendingPathComponent("reopen-durability"), origin: origin)
        try reopenReconciliationEdges(root.appendingPathComponent("reopen-reconciliation"), origin: origin)
        try continuousUpdatesAndModalTimer(root.appendingPathComponent("continuous-updates"), origin: origin)
    }

    @MainActor static func restoredProjects(_ root: URL, origin: String) throws {
        let writer = try DiskRecovery(root: root, enabled: false)
        let source = ProductSession(simulated: false)
        let live = LiveSession(state: source, disk: writer, origin: origin) { _, _, _ in true }
        func add(_ id: String) -> ProductPage {
            let page = source.open(origin + "/page/" + id, force: true)!
            let command = page.pending!
            _ = source.receive(PageEvent(command: command, outcome: .succeeded, url: command.url))
            return page
        }
        source.workspace.name = "Research"
        source.preferences.minimumTabWidth = 160
        source.preferences.compactTitles = true
        source.preferences.separateAddresses = true
        source.provider = .brave
        source.strip = true
        let pin = add("t19")
        precondition(source.workspace.pin(source.currentTab!, as: .profile))
        let folded = add("t20")
        precondition(source.workspace.put(source.currentTab!, in: "Reading"))
        precondition(source.workspace.apply(.init(op: "fold", group: "Reading")))
        _ = source.addWorkspace("Comparison")
        let left = add("t21")
        let right = add("t22")
        source.select(left.key)
        source.split(with: right.key)
        source.select(right.key)
        precondition(source.workspace.apply(.init(op: "ratio", ratio: 0.63)))
        try live.checkpoint()
        writer.stop()

        let reader = try DiskRecovery(root: root, enabled: false)
        defer { reader.stop() }
        let state = ProductSession(simulated: false)
        let restored = LiveSession(state: state, disk: reader, origin: origin) { _, _, _ in true }
        try restored.resume()
        precondition(state.workspaces.map(\.name) == ["Research", "Comparison"])
        precondition(state.workspace === state.workspaces[1] && state.current?.key == right.key)
        precondition(state.workspaces[0].pages.map(\.key) == [pin.key, folded.key])
        precondition(state.workspaces[0].folded == ["Reading"])
        precondition(state.sharedPins.first?.active.key == pin.key)
        precondition(state.currentTab?.pages.map(\.key) == [left.key, right.key])
        precondition(state.currentTab?.ratio == 0.63)
        precondition(state.preferences.minimumTabWidth == 160 && state.preferences.compactTitles)
        precondition(state.preferences.separateAddresses && state.provider == .brave && state.strip)
        state.compactSplit = true
        let starts = state.flushCommands().filter { $0.kind == .restore }
        precondition(starts.map(\.key) == [right.key])
        state.compactSplit = false
        let peers = state.flushCommands().filter { $0.kind == .restore }
        precondition(peers.map(\.key) == [left.key])
        for command in starts + peers {
            try restored.authorize(command)
            _ = state.receive(PageEvent(command: command, outcome: .succeeded, url: command.url))
        }
        precondition(state.workspaces[0].pages.allSatisfy { $0.load == .unloaded })
        state.canRestartReload = { key, _, _ in key == right.key }
        state.close(right.key, entireTab: true, remember: true)
        precondition(state.recentlyClosed.map(\.key) == [right.key])
        let rows = state.palette("recently closed", preferences: state.preferences)
        precondition(rows.contains { row in
            if case .closed(let key) = row.destination { return key == right.key }
            return false
        })
        state.reopenClosed()
        precondition(state.current?.url == right.url && state.current?.key != right.key)
        precondition(state.recentlyClosed.isEmpty)
        state.rememberHistory = false
        let hidden = state.current!
        let current = hidden.pending!
        _ = state.receive(PageEvent(command: current, outcome: .succeeded, url: current.url))
        state.canRestartReload = { _, _, _ in true }
        state.close(hidden.key, remember: true)
        precondition(state.recentlyClosed.isEmpty)
        print("PASS restored projects, folds, pins, split geometry, deferred tabs and recently closed GETs")
    }

    @MainActor static func protectedRestart(_ root: URL, origin: String) throws {
        let key = PageKey(profile: "test", tab: "t24")
        let original = origin + "/page/t24"
        for failed in [false, true] {
            let disk = try DiskRecovery(root: root.appendingPathComponent(String(failed)), enabled: false)
            defer { disk.stop() }
            var saved = PolicyTab(key: key, generation: 1, url: original)
            saved.navigation = "get"
            try disk.checkpoint([saved], selected: key)
            let browser = ProductSession(simulated: false, libraryStore: nil)
            let live = LiveSession(state: browser, disk: disk, origin: origin) { _, _, _ in true }
            try live.resume()
            let start = browser.flushCommands().first { $0.kind == .restore }!
            try live.authorize(start)
            _ = browser.receive(PageEvent(command: start, outcome: .updated, url: origin + "/page/redirect"))
            precondition(browser.reflectEdits(key, generation: start.generation, editing: true))
            if failed { _ = browser.receive(PageEvent(command: start, outcome: .failed, detail: "Offline")) }
            try live.checkpoint()
            let next = try disk.restart()
            precondition(next.starts.isEmpty, "An edited pending or failed restore must not replay")
            precondition(next.session.pages.first?.record.url == original)
        }
        print("PASS edited pending and failed restores retain only their original address")
    }

    @MainActor static func peerSelection(_ root: URL, origin: String) throws {
        let disk = try DiskRecovery(root: root, enabled: false)
        defer { disk.stop() }
        let pages = ["t20", "t21"].map { id -> PolicyTab in
            var tab = PolicyTab(key: PageKey(profile: "test", tab: id), generation: 1, url: origin + "/page/" + id)
            tab.navigation = "get"
            return tab
        }
        try disk.checkpoint(pages, selected: pages[0].key)
        let browser = ProductSession(simulated: false, libraryStore: nil)
        let live = LiveSession(state: browser, disk: disk, origin: origin) { _, _, _ in true }
        try live.resume()
        let start = browser.flushCommands().first { $0.kind == .restore }!
        try live.authorize(start)
        _ = browser.receive(PageEvent(command: start, outcome: .succeeded, url: start.url))
        browser.split(with: pages[1].key)
        let peer = browser.flushCommands().first { $0.kind == .restore }!
        try live.authorize(peer)
        precondition(browser.current?.key == start.key && peer.key == pages[1].key)
        // Stop before any debounced checkpoint can repair an incorrect on-disk selection.
        disk.stop()
        let reopened = try DiskRecovery(root: root, enabled: false)
        defer { reopened.stop() }
        let next = try reopened.restart()
        precondition(next.session.selected == start.key && next.starts.map(\.key) == [start.key],
                     "An inactive split peer must not become the selected tab on disk")
        precondition(next.session.pages.first { $0.record.key == peer.key }?.record.generation == peer.generation)
        print("PASS inactive split peer reserves a generation without changing the durable selection")
    }

    @MainActor static func interruptedPressureRestore(_ root: URL, origin: String) throws {
        let disk = try DiskRecovery(root: root, enabled: true)
        let state = ProductSession(simulated: false)
        let live = LiveSession(state: state, disk: disk, origin: origin) { _, _, _ in true }
        let renderer = PendingRenderer()
        let managed = ManagedEngine(engine: renderer, recovery: disk, automatic: true) { _, _, _ in }
        managed.onEvent = { _ = state.receive($0) }
        managed.readIdentity = { _, _, _ in "00000000000000ab" }
        state.releasedTitle = { managed.releasedTitle($0, url: $1) }
        let original = origin + "/page/t24"
        let article = state.open(original, force: true)!
        for command in state.flushCommands() { managed.send(command) }
        renderer.onEvent?(PageEvent(command: article.pending!, outcome: .succeeded, url: original, title: "Saved"))
        _ = state.newTab()
        for command in state.flushCommands() {
            managed.send(command)
            if command.kind == .hide { renderer.onEvent?(PageEvent(command: command, outcome: .succeeded)) }
        }
        try live.checkpoint()
        let released = try managed.pressure("critical")
        precondition(released == article.key)
        let unload = renderer.sent.last { $0.kind == .unload }!
        renderer.onEvent?(PageEvent(command: unload, outcome: .succeeded))
        state.select(article.key)
        for command in state.flushCommands() { managed.send(command) }
        let attempt = renderer.sent.last { $0.kind == .restore }!
        renderer.onEvent?(PageEvent(command: attempt, outcome: .updated,
                                    url: origin + "/page/interstitial", title: "Redirect"))
        precondition(article.url != original)
        try live.checkpoint()
        disk.stop()
        let reader = try DiskRecovery(root: root, enabled: true)
        defer { reader.stop() }
        let next = try reader.restart()
        precondition(next.starts.count == 1 && next.starts[0].url == original)
        precondition(next.session.pages[0].record.title == "Saved")
        precondition(next.starts[0].generation == attempt.generation + 1)
        print("PASS interruption during a pressure restore preserves the initial URL and title")
    }

    @MainActor static func interruption(_ root: URL, origin: String) throws {
        let key = PageKey(profile: "test", tab: "t24")
        let original = origin + "/page/t24"
        let setup = try DiskRecovery(root: root, enabled: false)
        var tab = PolicyTab(key: key, generation: 1, url: original, title: "Saved")
        tab.navigation = "get"
        try setup.checkpoint([tab], selected: key)
        setup.stop()
        for generation: UInt64 in [2, 3, 4, 6] {
            let disk = try DiskRecovery(root: root, enabled: false)
            defer { disk.stop() }
            let browser = ProductSession(simulated: false, libraryStore: nil)
            let live = LiveSession(state: browser, disk: disk, origin: origin) { _, _, _ in false }
            let renderer = PendingRenderer()
            let managed = ManagedEngine(engine: renderer, recovery: disk, automatic: false) { _, _, _ in }
            managed.onEvent = { _ = browser.receive($0) }
            managed.authorizeRestart = { try live.authorize($0) }
            try live.resume()
            let page = browser.current!
            for command in browser.flushCommands() { managed.send(command) }
            guard let attempt = renderer.sent.first(where: { $0.kind == .restore }) else {
                preconditionFailure("a failed or interrupted GET must still be recoverable")
            }
            precondition(attempt.generation == generation && attempt.url == original && page.title == "Saved")
            if generation == 2 {
                renderer.onEvent?(PageEvent(command: attempt, outcome: .updated,
                                            url: origin + "/page/interstitial", title: "Redirect"))
                precondition(page.url != original)
                try live.checkpoint()
            } else if generation == 3 || generation == 4 {
                renderer.onEvent?(PageEvent(command: attempt, outcome: .failed, detail: "Offline"))
                precondition(page.load == .failed)
                if generation == 3 { live.finish() }
                else {
                    browser.retry(page)
                    for command in browser.flushCommands() { managed.send(command) }
                    let retry = renderer.sent.last(where: { $0.kind == .restore })
                    precondition(retry?.generation == 5 && retry?.url == original)
                    // Interrupt before any subsequent session checkpoint.
                }
            }
        }
        print("PASS preserve original GET through redirect, offline quit and interruption after retry dispatch")
    }

    private struct DiskSnapshot: Decodable {
        let session: RestartPlan.Session
    }

    private static func sessionContains(_ file: URL, key: PageKey, generation: UInt64, url: String) throws -> Bool {
        let snapshot = try JSONDecoder().decode(DiskSnapshot.self, from: Data(contentsOf: file))
        return snapshot.session.pages.contains {
            $0.record.key == key && $0.record.generation == generation && $0.record.url == url
        }
    }

    @MainActor static func reopenDurabilityAndClose(_ root: URL, origin: String) throws {
        let fs = FileManager.default
        try fs.createDirectory(at: root, withIntermediateDirectories: true)
        let location = root.appendingPathComponent("recovery")
        let sessionFile = location.appendingPathComponent("odin-74657374.json")
        let blocker = location.appendingPathComponent("odin-74657374.next")
        let library = ProductFileLibrary(file: root.appendingPathComponent("links.json"))
        let disk = try DiskRecovery(root: location, enabled: false)
        defer {
            try? fs.removeItem(at: blocker)
            disk.stop()
        }
        let browser = ProductSession(simulated: false, libraryStore: library)
        let live = LiveSession(state: browser, disk: disk, origin: origin, sessionFile: sessionFile) { _, _, _ in true }
        var reconcileCount = 0
        live.onReconcile = { reconcileCount += 1 }
        live.retryBaseInterval = 0.05
        live.retryCapInterval = 0.2
        let url = origin + "/page/t19"
        precondition(browser.saveLink(url, title: "Saved"))
        let entry = try library.load()[0]
        browser.confirmReopen = { _, _, _ in true }
        try fs.createDirectory(at: blocker, withIntermediateDirectories: false)
        browser.reopen(entry.id)
        let opened = browser.flushCommands().first { $0.kind == .open }!
        _ = browser.receive(PageEvent(command: opened, outcome: .succeeded, url: url))
        let keptOnFailure = try library.load()
        precondition(keptOnFailure == [entry])
        precondition(browser.entries == [entry])
        precondition(browser.current?.savedID == entry.id && browser.current?.failure != nil)
        precondition(live.hasPendingCheckpoint && live.scheduledRetryCount >= 1)

        let expectedDelays: [TimeInterval] = [0.5, 1.0, 2.0, 4.0, 8.0, 8.0]
        for (index, expected) in expectedDelays.enumerated() {
            precondition(LiveSession.backoffDelay(failures: index) == expected)
        }
        precondition(LiveSession.backoffDelay(failures: 12) == 8.0)

        try fs.removeItem(at: blocker)
        let deadline = Date().addingTimeInterval(3.0)
        while live.hasPendingCheckpoint && Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.03))
        }
        precondition(!live.hasPendingCheckpoint && live.scheduledRetryCount == 0)
        let keptAfterRecovery = try library.load()
        precondition(keptAfterRecovery == [entry] && browser.entries == [entry])
        let persistedAfterRecovery = try sessionContains(sessionFile, key: opened.key, generation: opened.generation, url: url)
        precondition(persistedAfterRecovery)
        precondition(browser.current?.key == opened.key && browser.current?.generation == opened.generation)
        precondition(browser.current?.load == .ready && browser.current?.savedID == nil && browser.current?.failure == nil)
        precondition(browser.notice == nil && reconcileCount == 1)
        precondition(!browser.flushCommands().contains { [.open, .navigate, .reload, .restore].contains($0.kind) })
        let pagesBeforeRetry = browser.profilePages.count
        browser.retry(browser.current!)
        precondition(browser.profilePages.count == pagesBeforeRetry && browser.current?.key == opened.key &&
                     browser.current?.generation == opened.generation &&
                     !browser.flushCommands().contains { [.open, .navigate, .reload, .restore].contains($0.kind) })

        try fs.createDirectory(at: blocker, withIntermediateDirectories: false)
        var nestedPrompted = false
        precondition(!live.prepareClose { _ in
            let reentrant = live.prepareClose { _ in
                nestedPrompted = true
                return .closeAnyway
            }
            precondition(!reentrant && !nestedPrompted)
            return .stay
        })
        precondition(live.hasPendingCheckpoint)

        var retryCount = 0
        precondition(live.prepareClose { _ in
            retryCount += 1
            try? fs.removeItem(at: blocker)
            return .retry
        })
        precondition(retryCount == 1 && !live.hasPendingCheckpoint)

        let second = LiveSession(state: browser, disk: disk, origin: origin, sessionFile: sessionFile) { _, _, _ in true }
        try fs.createDirectory(at: blocker, withIntermediateDirectories: false)
        precondition(second.prepareClose { _ in .closeAnyway })
        try fs.removeItem(at: blocker)
        print("PASS failed reopen checkpoint preserves link, retries with bounded backoff, and close allows stay or retry")
    }

    private final class FailingLibraryStore: ProductLibraryStore {
        var records = [SavedPage]()
        var failCommit = false
        func load() throws -> [SavedPage] { records }
        func commit(_ next: [SavedPage]) throws {
            if failCommit { throw ProductStoreError.simulatedFailure }
            records = next
        }
    }

    @MainActor static func reopenReconciliationEdges(_ root: URL, origin: String) throws {
        let fs = FileManager.default
        try fs.createDirectory(at: root, withIntermediateDirectories: true)
        let url = origin + "/page/t19"

        func start(_ name: String, store: ProductLibraryStore? = nil, missingSession: Bool = false,
                   block: Bool = true, confirm: @escaping (PageKey, UInt64, String) -> Bool = { _, _, _ in true },
                   beforeReceive: ((ProductLibraryStore) -> Void)? = nil)
            throws -> (browser: ProductSession, live: LiveSession, disk: DiskRecovery, sessionFile: URL,
                       blocker: URL, entry: SavedPage, opened: PageCommand, page: ProductPage) {
            let dir = root.appendingPathComponent(name)
            try fs.createDirectory(at: dir, withIntermediateDirectories: true)
            let location = dir.appendingPathComponent("recovery")
            let sessionFile = missingSession
                ? dir.appendingPathComponent("missing-session.json")
                : location.appendingPathComponent("odin-74657374.json")
            let blocker = location.appendingPathComponent("odin-74657374.next")
            let libraryStore: ProductLibraryStore = store ?? ProductFileLibrary(file: dir.appendingPathComponent("links.json"))
            let disk = try DiskRecovery(root: location, enabled: false)
            let browser = ProductSession(simulated: false, libraryStore: libraryStore)
            let live = LiveSession(state: browser, disk: disk, origin: origin, sessionFile: sessionFile) { _, _, _ in true }
            live.retryBaseInterval = 60.0
            live.retryCapInterval = 60.0
            precondition(browser.saveLink(url, title: "Saved"))
            let entry = browser.entries[0]
            browser.confirmReopen = confirm
            if block { try fs.createDirectory(at: blocker, withIntermediateDirectories: false) }
            beforeReceive?(libraryStore)
            browser.reopen(entry.id)
            let opened = browser.flushCommands().first { $0.kind == .open }!
            _ = browser.receive(PageEvent(command: opened, outcome: .succeeded, url: url))
            return (browser, live, disk, sessionFile, blocker, entry, opened, browser.current!)
        }

        do {
            let c = try start("newer-notice")
            defer { try? fs.removeItem(at: c.blocker); c.disk.stop() }
            precondition(c.page.savedID == c.entry.id && c.page.failure != nil)
            c.browser.inform("Bookmark saved.")
            let newerNoticeID = c.browser.notice?.id
            try fs.removeItem(at: c.blocker)
            try c.live.checkpoint()
            let saved = try sessionContains(c.sessionFile, key: c.opened.key, generation: c.opened.generation, url: url)
            precondition(saved && c.page.savedID == nil && c.page.failure == nil)
            precondition(c.browser.notice?.id == newerNoticeID && c.browser.notice?.text == "Bookmark saved." &&
                         c.browser.entries == [c.entry])
        }

        do {
            let c = try start("edited-page")
            defer { try? fs.removeItem(at: c.blocker); c.disk.stop() }
            let originalFailure = c.page.failure, originalNoticeID = c.browser.notice?.id
            precondition(c.browser.reflectEdits(c.page.key, generation: c.page.generation, editing: true))
            try fs.removeItem(at: c.blocker)
            try c.live.checkpoint()
            let saved = try sessionContains(c.sessionFile, key: c.opened.key, generation: c.opened.generation, url: url)
            precondition(saved && c.page.savedID == c.entry.id && c.page.failure == originalFailure &&
                         c.browser.notice?.id == originalNoticeID && c.browser.entries == [c.entry])
        }

        do {
            let c = try start("confirm-false")
            defer { try? fs.removeItem(at: c.blocker); c.disk.stop() }
            let originalFailure = c.page.failure, originalNoticeID = c.browser.notice?.id
            c.browser.confirmReopen = { _, _, _ in false }
            try fs.removeItem(at: c.blocker)
            try c.live.checkpoint()
            let saved = try sessionContains(c.sessionFile, key: c.opened.key, generation: c.opened.generation, url: url)
            precondition(saved && c.page.savedID == c.entry.id && c.page.failure == originalFailure &&
                         c.browser.notice?.id == originalNoticeID && c.browser.entries == [c.entry])
        }

        do {
            let c = try start("edit-during-recheck")
            defer { try? fs.removeItem(at: c.blocker); c.disk.stop() }
            let originalFailure = c.page.failure
            c.browser.confirmReopen = { key, generation, _ in
                _ = c.browser.reflectEdits(key, generation: generation, editing: true)
                return true
            }
            try fs.removeItem(at: c.blocker)
            try c.live.checkpoint()
            let saved = try sessionContains(c.sessionFile, key: c.opened.key, generation: c.opened.generation, url: url)
            precondition(saved && c.page.savedID == c.entry.id && c.page.failure == originalFailure &&
                         c.browser.entries == [c.entry])
        }

        do {
            let c = try start("changed-page")
            defer { try? fs.removeItem(at: c.blocker); c.disk.stop() }
            _ = c.browser.receive(PageEvent(command: c.opened, outcome: .failed, detail: "Renderer stopped"))
            precondition(c.page.load == .failed && c.page.failure == "Renderer stopped")
            try fs.removeItem(at: c.blocker)
            try c.live.checkpoint()
            precondition(c.page.load == .failed && c.page.failure == "Renderer stopped" && c.page.savedID == c.entry.id)
        }

        do {
            let c = try start("navigated-page")
            defer { try? fs.removeItem(at: c.blocker); c.disk.stop() }
            let nextURL = origin + "/page/t20"
            c.browser.navigate(c.page, kind: .navigate, to: nextURL)
            let moved = c.browser.flushCommands().first { $0.kind == .navigate }!
            _ = c.browser.receive(PageEvent(command: moved, outcome: .succeeded, url: nextURL))
            let movedNoticeID = c.browser.notice?.id
            try fs.removeItem(at: c.blocker)
            try c.live.checkpoint()
            precondition(c.page.generation == moved.generation && c.page.url == nextURL &&
                         c.page.savedID == c.entry.id && c.browser.notice?.id == movedNoticeID &&
                         c.browser.entries == [c.entry])
        }

        do {
            let c = try start("missing-disk-record", missingSession: true)
            defer { try? fs.removeItem(at: c.blocker); c.disk.stop() }
            let originalFailure = c.page.failure, originalNoticeID = c.browser.notice?.id
            try fs.removeItem(at: c.blocker)
            try c.live.checkpoint()
            precondition(c.page.savedID == c.entry.id && c.page.failure == originalFailure &&
                         c.browser.notice?.id == originalNoticeID && c.browser.entries == [c.entry])
        }

        do {
            let c = try start("unrelated-ambiguous", block: false, confirm: { _, _, _ in false })
            defer { c.disk.stop() }
            let ambiguousFailure = c.page.failure, ambiguousNoticeID = c.browser.notice?.id
            precondition(c.page.savedID == c.entry.id && ambiguousFailure != nil)
            c.browser.confirmReopen = { _, _, _ in true }
            try c.live.checkpoint()
            let saved = try sessionContains(c.sessionFile, key: c.opened.key, generation: c.opened.generation, url: url)
            precondition(saved && c.page.savedID == c.entry.id && c.page.failure == ambiguousFailure &&
                         c.browser.notice?.id == ambiguousNoticeID && c.browser.entries == [c.entry])
        }

        do {
            let store = FailingLibraryStore()
            let c = try start("unrelated-library-failure", store: store, block: false, beforeReceive: { _ in store.failCommit = true })
            defer { c.disk.stop() }
            let libFailure = c.page.failure
            precondition(c.page.savedID == c.entry.id && libFailure != nil && c.browser.entries == [c.entry])
            store.failCommit = false
            try c.live.checkpoint()
            let saved = try sessionContains(c.sessionFile, key: c.opened.key, generation: c.opened.generation, url: url)
            precondition(saved && c.page.savedID == c.entry.id && c.page.failure == libFailure &&
                         c.browser.entries == [c.entry])
        }

        do {
            let c = try start("newer-attempt")
            defer { try? fs.removeItem(at: c.blocker); c.disk.stop() }
            c.browser.retry(c.page)
            let second = c.browser.flushCommands().first { $0.kind == .open }!
            let secondPage = c.browser.current!
            precondition(secondPage !== c.page && secondPage.savedID == c.entry.id && c.page.savedID == nil)
            c.browser.confirmReopen = { key, _, _ in key != second.key }
            _ = c.browser.receive(PageEvent(command: second, outcome: .succeeded, url: url))
            let secondFailure = secondPage.failure, secondNoticeID = c.browser.notice?.id
            precondition(secondFailure != nil && secondNoticeID != nil)
            try fs.removeItem(at: c.blocker)
            try c.live.checkpoint()
            precondition(secondPage.savedID == c.entry.id && secondPage.failure == secondFailure &&
                         c.browser.notice?.id == secondNoticeID && c.browser.entries == [c.entry])
        }

        do {
            let dir = root.appendingPathComponent("reopen-during-close-dialog")
            try fs.createDirectory(at: dir, withIntermediateDirectories: true)
            let location = dir.appendingPathComponent("recovery")
            let sessionFile = location.appendingPathComponent("odin-74657374.json")
            let blocker = location.appendingPathComponent("odin-74657374.next")
            let library = ProductFileLibrary(file: dir.appendingPathComponent("links.json"))
            let disk = try DiskRecovery(root: location, enabled: false)
            defer { try? fs.removeItem(at: blocker); disk.stop() }
            let browser = ProductSession(simulated: false, libraryStore: library)
            let live = LiveSession(state: browser, disk: disk, origin: origin, sessionFile: sessionFile) { _, _, _ in true }
            live.retryBaseInterval = 0.05
            live.retryCapInterval = 0.2
            precondition(browser.saveLink(url, title: "Saved"))
            let entry = browser.entries[0]
            browser.confirmReopen = { _, _, _ in true }
            try fs.createDirectory(at: blocker, withIntermediateDirectories: false)
            browser.reopen(entry.id)
            let opened = browser.flushCommands().first { $0.kind == .open }!
            let page = browser.current!
            var deliveredInDialog = false
            precondition(!live.prepareClose { _ in
                deliveredInDialog = browser.receive(PageEvent(command: opened, outcome: .succeeded, url: url))
                precondition(page.savedID == entry.id && page.failure != nil && browser.entries == [entry])
                return .stay
            })
            precondition(deliveredInDialog && live.hasPendingCheckpoint)
            try fs.removeItem(at: blocker)
            let deadline = Date().addingTimeInterval(3.0)
            while live.hasPendingCheckpoint && Date() < deadline {
                RunLoop.main.run(until: Date().addingTimeInterval(0.03))
            }
            let saved = try sessionContains(sessionFile, key: opened.key, generation: opened.generation, url: url)
            let kept = try library.load()
            precondition(!live.hasPendingCheckpoint && live.scheduledRetryCount == 0 && saved)
            precondition(page.savedID == nil && page.failure == nil && browser.notice == nil)
            precondition(browser.entries == [entry] && kept == [entry])
        }

        print("PASS reopen reconciliation preserves newer notices, edits, changed pages, unrelated failures and newer attempts")
    }

    private static func savedTitle(_ file: URL, key: PageKey) throws -> String? {
        let snapshot = try JSONDecoder().decode(DiskSnapshot.self, from: Data(contentsOf: file))
        return snapshot.session.pages.first { $0.record.key == key }?.record.title
    }

    @MainActor static func continuousUpdatesAndModalTimer(_ root: URL, origin: String) throws {
        let fs = FileManager.default
        try fs.createDirectory(at: root, withIntermediateDirectories: true)
        let location = root.appendingPathComponent("recovery")
        let sessionFile = location.appendingPathComponent("odin-74657374.json")
        let blocker = location.appendingPathComponent("odin-74657374.next")
        let disk = try DiskRecovery(root: location, enabled: false)
        defer {
            try? fs.removeItem(at: blocker)
            disk.stop()
        }
        let browser = ProductSession(simulated: false, libraryStore: nil)
        let live = LiveSession(state: browser, disk: disk, origin: origin, sessionFile: sessionFile) { _, _, _ in true }
        live.debounceInterval = 0.12
        live.retryBaseInterval = 0.05
        live.retryCapInterval = 0.2
        let key = PageKey(profile: "test", tab: "t19")
        let url = origin + "/page/t19"
        let page = browser.open(url, key: key, force: true)!
        let openCmd = browser.flushCommands().first { $0.kind == .open }!
        _ = browser.receive(PageEvent(command: openCmd, outcome: .succeeded, url: url, title: "Initial"))
        try live.checkpoint()
        let initialTitle = try savedTitle(sessionFile, key: key)
        precondition(initialTitle == "Initial")

        var tick = 0
        var checkpointedWhileUpdating = false
        let deadline = Date().addingTimeInterval(1.2)
        while Date() < deadline {
            tick += 1
            page.title = "Tick \(tick)"
            live.schedule()
            RunLoop.main.run(until: Date().addingTimeInterval(0.04))
            let onDisk = try savedTitle(sessionFile, key: key)
            if let onDisk, onDisk.hasPrefix("Tick ") {
                checkpointedWhileUpdating = true
                break
            }
        }
        precondition(checkpointedWhileUpdating && tick >= 3)

        page.title = "Settled"
        live.schedule()
        let settleDeadline = Date().addingTimeInterval(1.0)
        while live.hasPendingCheckpoint && Date() < settleDeadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.03))
        }
        let settledTitle = try savedTitle(sessionFile, key: key)
        precondition(settledTitle == "Settled" && !live.hasPendingCheckpoint)

        try fs.createDirectory(at: blocker, withIntermediateDirectories: false)
        var nestedPrompted = false
        live.debounceInterval = 0.04
        precondition(!live.prepareClose { _ in
            page.title = "During Close Dialog"
            live.schedule()
            RunLoop.main.run(until: Date().addingTimeInterval(0.10))
            let reentrant = live.prepareClose { _ in
                nestedPrompted = true
                return .closeAnyway
            }
            precondition(!reentrant && !nestedPrompted)
            return .stay
        })
        precondition(live.hasPendingCheckpoint)

        try fs.removeItem(at: blocker)
        page.title = "After Stay"
        live.schedule()
        let recoverDeadline = Date().addingTimeInterval(2.0)
        while live.hasPendingCheckpoint && Date() < recoverDeadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.03))
        }
        let recoveredTitle = try savedTitle(sessionFile, key: key)
        precondition(!live.hasPendingCheckpoint && recoveredTitle == "After Stay")
        print("PASS continuous updates checkpoint without starvation and modal close timer does not block future saves")
    }
}
