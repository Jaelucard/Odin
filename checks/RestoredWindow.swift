// Swift product state, real on-disk policy and library, deterministic page replies.
import Foundation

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
        precondition(state.profilePages.count == 4 && state.entries.count == 1)
        let batch = state.flushCommands()
        let automatic = batch.filter { $0.kind == .restore }
        precondition(automatic.map(\.key) == [active.key, background.key])
        for command in automatic {
            try restored.authorize(command)
            precondition((try? restored.authorize(command)) == nil)
            _ = state.receive(PageEvent(command: command, outcome: .succeeded, url: command.url))
        }
        precondition(state.locate(later.key)?.page.load == .unloaded)
        precondition(state.locate(form.key)?.page.load == .failed)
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
    }
}
