// Real Swift <-> Rust bridge and filesystem. Only the page engine is simulated.
import Foundation
#if canImport(AppKit)
import AppKit
#endif

@MainActor
private final class EngineDouble: BrowserEngine {
    var onEvent: ((PageEvent) -> Void)?
    var sent = [PageCommand]()
    var beforeRelease: ((PageCommand) -> Void)?
    var documents = [PageKey: String]()
    var failed = false
    #if canImport(AppKit)
    func surface(for key: PageKey) -> NSView? { nil }
    #endif
    func send(_ command: PageCommand) {
        sent.append(command)
        if command.kind == .unload { beforeRelease?(command) }
        let outcome: PageEvent.Outcome = failed && command.kind == .restore ? .failed : .succeeded
        onEvent?(PageEvent(command: command, outcome: outcome, url: command.url))
    }
}

@main
private enum Integration {
    static func assertTrue(_ ok: Bool, _ label: String) {
        precondition(ok, label)
        print("PASS", label)
    }

    @MainActor static func main() throws {
        let fs = FileManager.default
        let root = fs.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try fs.createDirectory(at: root, withIntermediateDirectories: false)
        defer { try? fs.removeItem(at: root) }
        let tasks = try JSONDecoder().decode(Workload.self, from: Data(contentsOf:
            URL(fileURLWithPath: "workload/manifest.json")))
        let origin = "http://127.0.0.1:8080"
        let path = root.appendingPathComponent("test")
        let disk = try DiskRecovery(root: path, enabled: true)
        defer { disk.stop() }
        let engine = EngineDouble()
        let session = ManagedEngine(engine: engine, recovery: disk, automatic: true) { _, key, done in
            done(.success(engine.documents[key] ?? "null"))
        }
        var events: [PageEvent] = []
        session.onEvent = { events.append($0) }
        func open(_ id: String) throws -> PageKey {
            let key = PageKey(profile: "test", tab: id)
            let url = origin + "/page/" + id
            let task = tasks.fixture(id: id, url: url)!
            session.register(task, key: key, url: url)
            let data = try JSONSerialization.data(withJSONObject: [
                "id": id, "origin": origin, "path": task.page, "document": 1,
                "kind": task.kind, "fault": ""] as [String: Any])
            engine.documents[key] = String(decoding: data, as: UTF8.self)
            session.send(PageCommand(kind: .open, key: key, generation: 1, url: url))
            return key
        }
        func saved(_ key: PageKey) throws -> Bool {
            let file = try fs.contentsOfDirectory(at: path, includingPropertiesForKeys: nil)
                .first { $0.pathExtension == "json" }
            guard let file else { return false }
            let value = try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as! [String: Any]
            return (value["entries"] as? [String: Any])?[key.tab] != nil
        }
        let draft = try open("t01")
        let standby = try open("t09")
        let dormant = try open("t19")
        let target = origin + "/page/t19"
        let good = engine.documents[dormant]
        engine.beforeRelease = { c in
            assertTrue((try? saved(c.key)) == true, "recovery is durable BEFORE WebView release")
        }
        assertTrue(tasks.fixture(id: "t19", url: "http://127.0.0.1:8080@other.invalid/page/t19") == nil,
                   "reject spoofed fixture origin")
        session.send(PageCommand(kind: .unload, key: draft, generation: 1))
        assertTrue(!engine.sent.contains { $0.kind == .unload }, "direct release cannot bypass save")
        session.send(PageCommand(kind: .select, key: dormant, generation: 1))
        assertTrue(session.keep(standby, generation: 1, value: "keep_loaded"), "keep override accepted")
        assertTrue(try session.pressure("critical") == nil, "visible, Keep loaded and draft all protected")
        session.send(PageCommand(kind: .hide, key: dormant, generation: 1))
        assertTrue(try session.pressure("normal") == nil, "stop on normal pressure")
        assertTrue(try session.pressure("warning") == dormant, "hidden safe dormant selected")
        assertTrue(session.tabs[dormant]?.load == "unloaded", "unload requires engine acknowledgement")
        engine.failed = true
        func restore(_ generation: UInt64) {
            session.send(PageCommand(kind: .restore, key: dormant, generation: generation, url: target))
        }
        restore(2)
        assertTrue(try saved(dormant) && session.tabs[dormant]?.load == "failed", "offline retry retains record")
        engine.failed = false
        engine.documents[dormant] = "null"
        restore(3)
        assertTrue(try saved(dormant) && events.last?.outcome == .failed, "same URL without content retains record")
        let count = events.count
        engine.onEvent?(PageEvent(command: PageCommand(kind: .restore, key: dormant, generation: 2,
                                                       url: target), outcome: .succeeded, url: target))
        assertTrue(try saved(dormant) && events.count == count, "stale completion discarded")
        engine.documents[dormant] = good
        restore(4)
        assertTrue(try !saved(dormant) && events.last?.outcome == .succeeded, "confirmed retry consumes record")
        session.send(PageCommand(kind: .select, key: dormant, generation: 4))
        let rejected = try open("t21")
        assertTrue(try session.pressure("critical") == rejected, "second hidden page released")
        let countBefore = engine.sent.count
        session.send(PageCommand(kind: .restore, key: rejected, generation: 2, url: target))
        assertTrue(engine.sent.count == countBefore && events.last?.outcome == .failed,
                   "mismatched restore never reaches renderer")
        session.send(PageCommand(kind: .close, key: rejected, generation: 1))
        assertTrue(session.tabs[rejected] != nil, "old close ignored after refused restore")
        session.send(PageCommand(kind: .close, key: rejected, generation: 2))
        assertTrue(session.tabs[rejected] == nil && engine.sent.last?.generation == 1 &&
                   engine.sent.last?.kind == .close && events.last?.command.generation == 2,
                   "close after refused restore retires the original engine generation")
        let article = PageKey(profile: "test", tab: "article")
        let address = origin + "/page/article"
        var identity = "00000000000000ab"
        session.readIdentity = { key, _, url in key == article && url == address ? identity : nil }
        session.send(PageCommand(kind: .open, key: article, generation: 1, url: address))
        var checked = PolicyTab(key: article, generation: 1, url: address)
        checked.navigation = "get"
        checked.keep = "automatic"
        try disk.checkpoint([checked], selected: article)
        session.allowsRelease = { $0 != article }
        assertTrue(try session.pressure("critical") == nil, "hidden split remains protected")
        session.allowsRelease = nil
        assertTrue(try session.pressure("critical") == article, "ordinary GET released after session checkpoint")
        identity = "00000000000000cd"
        session.send(PageCommand(kind: .restore, key: article, generation: 2, url: address))
        assertTrue(try saved(article) && events.last?.outcome == .failed, "changed article keeps its entry")
        identity = "00000000000000ab"
        session.send(PageCommand(kind: .restore, key: article, generation: 3, url: address))
        assertTrue(try !saved(article) && events.last?.outcome == .succeeded, "identical article consumes its entry")
        session.send(PageCommand(kind: .close, key: article, generation: 3))
        session.send(PageCommand(kind: .hide, key: dormant, generation: 4))
        let lock = try fs.contentsOfDirectory(at: path, includingPropertiesForKeys: nil)
            .first { $0.pathExtension == "lock" }!
        let staging = lock.deletingPathExtension().appendingPathExtension("next")
        try fs.createDirectory(at: staging, withIntermediateDirectories: false)
        var failedWrite = false
        let before = engine.sent.count
        do { _ = try session.pressure("critical") } catch { failedWrite = true }
        assertTrue(failedWrite && before == engine.sent.count && session.tabs[dormant]?.load == "ready",
                   "failed filesystem save leaves the live page untouched")
        let other = PageKey(profile: "work", tab: draft.tab)
        session.send(PageCommand(kind: .open, key: other, generation: 1, url: target))
        assertTrue(session.tabs[other] == nil && engine.sent.count == before, "unverified identity blocked")
        session.send(PageCommand(kind: .close, key: draft, generation: 1))
        session.send(PageCommand(kind: .open, key: draft, generation: 2, url: target))
        assertTrue(session.tabs[draft] == nil, "retired tab identity cannot be reused")
        let basic = try LaunchOptions(["--minimal", "--url", target], hasProduct: true)
        assertTrue(!basic.automatic && basic.window == .minimal, "baseline starts with policy off")
        let bad = [["--bench", "--profile-dir", path.path], ["--bench", "--simulate"],
                   ["--window", "other"], ["--bench", "--url", target], ["--policy", "maybe"],
                   ["--unclassified-pages"], ["--bench", "--unclassified-pages"]]
        for args in bad {
            assertTrue((try? LaunchOptions(args, hasProduct: true)) == nil, "refused unsafe mode \(args.first!)")
        }
        let temporary = root.appendingPathComponent("workflow")
        let exercise = ["--workflow-origin", origin, "--profile-dir", temporary.path]
        let fresh = try LaunchOptions(exercise, hasProduct: true)
        assertTrue(fresh.mode == .workflow && fresh.fixtureOrigin == origin, "isolated fixture workflow")
        assertTrue((try? LaunchOptions(exercise, hasProduct: true)) == nil, "reject accidental profile reuse")
        assertTrue((try? LaunchOptions(exercise + ["--resume-workflow"], hasProduct: true)) != nil,
                   "permit explicit restart of matching test profile")
        assertTrue((try? LaunchOptions(exercise + ["--resume-workflow", "--unclassified-pages"], hasProduct: true)) == nil,
                   "refuse to change recognition on restart")
        let plain = ["--workflow-origin", origin, "--profile-dir", root.appendingPathComponent("ordinary").path]
        let ordinary = try LaunchOptions(plain + ["--unclassified-pages"], hasProduct: true)
        assertTrue(ordinary.unclassifiedPages && ordinary.mode == .workflow, "ordinary pages use isolated workflow storage")
        assertTrue((try? LaunchOptions(plain + ["--resume-workflow"], hasProduct: true)) == nil,
                   "ordinary pages never inherit fixture trust")
        assertTrue((try? LaunchOptions(plain + ["--resume-workflow", "--unclassified-pages"], hasProduct: true)) != nil,
                   "allow restart in the original unclassified session")
        for other in ["https://example.invalid", "http://127.0.0.1:9", origin + "/page/t19"] {
            assertTrue((try? LaunchOptions(["--workflow-origin", other, "--profile-dir", temporary.path,
                                             "--resume-workflow"], hasProduct: true)) == nil,
                       "reject unrelated workflow origin")
        }
        disk.stop()
        let restartRoot = root.appendingPathComponent("restart")
        func metadata(_ id: String, _ keep: String, _ navigation: String = "get") -> PolicyTab {
            var tab = PolicyTab(key: PageKey(profile: "test", tab: id), generation: 1,
                                url: origin + "/page/" + id)
            tab.keep = keep
            tab.navigation = navigation
            return tab
        }
        let safe = metadata("t19", "automatic")
        let later = metadata("t21", "keepLoaded")
        let running = metadata("t06", "keepRunning")
        let form = metadata("t01", "keepRunning", "form")
        let writer = try DiskRecovery(root: restartRoot, enabled: false)
        try writer.checkpoint([safe, later, running, form], selected: safe.key)
        writer.stop()
        let reader = try DiskRecovery(root: restartRoot, enabled: false)
        defer { reader.stop() }
        let first = try reader.restart()
        assertTrue(first.session.pages.count == 4 && first.session.selected == safe.key &&
                   first.starts.map(\.key) == [safe.key, running.key],
                   "restart reserves only the selected GET and Keep running GET")
        assertTrue(first.starts.allSatisfy { $0.generation == 2 && $0.kind == .restore },
                   "restart durably advances generation")
        assertTrue((try? reader.activate(form.key)) == nil, "never replay a submitted form")
        let activated = try reader.activate(later.key)
        assertTrue(activated.key == later.key && activated.generation == 2 && activated.url == later.url,
                   "deferred shell starts only on explicit selection")
    }
}
