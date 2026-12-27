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
        let restored = LiveSession(state: state, disk: second, origin: origin) { _, _, _ in false }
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
        print("PASS verified reopen in a fresh tab consumes only its temporary library record")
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
        try interruption(root.appendingPathComponent("interruption"), origin: origin)
        try protectedRestart(root.appendingPathComponent("protected"), origin: origin)
        try peerSelection(root.appendingPathComponent("peer"), origin: origin)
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
}
