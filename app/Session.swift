import Foundation
#if canImport(AppKit)
import AppKit
#endif

struct Fixture: Decodable {
    let id: String
    let role: String
    let page: String
    let kind: String
    let protection: [String]
    let reload_safe: Bool

    func confirms(_ state: String, at url: String) -> Bool {
        guard let json = try? JSONSerialization.jsonObject(with: Data(state.utf8)) as? [String: Any],
              let origin = json["origin"] as? String, let path = json["path"] as? String,
              let number = json["document"] as? Int, number > 0 else { return false }
        return json["fault"] as? String == "" && json["id"] as? String == id
            && json["kind"] as? String == kind && path == page && origin + path == url
    }
}

struct Workload: Decodable {
    let tasks: [Fixture]
    func fixture(id: String, url: String) -> Fixture? {
        guard let parts = URLComponents(string: url), let port = parts.port,
              (1...65535).contains(port), let task = tasks.first(where: { $0.id == id }),
              url == "http://127.0.0.1:\(port)" + task.page else { return nil }
        return task
    }
}

@MainActor
final class ManagedEngine: BrowserEngine {
    typealias Evaluate = (String, PageKey, @escaping (Result<String, Error>) -> Void) -> Void
    var onEvent: ((PageEvent) -> Void)?
    var observe: ((PageEvent) -> Void)?
    var rejectRestore: ((PageCommand) -> Void)?
    var authorizeRestart: ((PageCommand) throws -> Void)?
    var readIdentity: ((PageKey, UInt64, String) -> String?)?
    var allowsRelease: ((PageKey) -> Bool)?
    var restartedReleases = [PageKey: String]()
    private var isolated: (origin: String, tasks: [Fixture])?
    private let engine: BrowserEngine
    private let recovery: RecoveryPort?
    private let evaluate: Evaluate
    private let automatic: Bool
    private var known = [PageKey: Fixture]()
    private var intended = [PageKey: String]()
    private var retired = Set<PageKey>()
    private var restoring = Set<PageKey>()
    private var savedReleases = [PageKey: (url: String, title: String)]()
    private var releasing = Set<PageKey>()
    private var verified = Set<PageKey>()
    private var edited = Set<PageKey>()
    // A refused restore advances the UI generation without sending any command
    // to Servo. A subsequent close still has to retire the original WebView.
    private var retainedGeneration = [PageKey: UInt64]()
    private(set) var tabs = [PageKey: PolicyTab]()
    private(set) var fault: String?

    init(engine: BrowserEngine, recovery: RecoveryPort?, automatic: Bool, evaluate: @escaping Evaluate) {
        self.engine = engine
        self.recovery = recovery
        self.automatic = automatic
        self.evaluate = evaluate
        engine.onEvent = { [weak self] event in self?.receive(event) }
    }

    #if canImport(AppKit)
    func surface(for key: PageKey) -> NSView? { engine.surface(for: key) }
    #endif

    func register(_ fixture: Fixture, key: PageKey, url: String) {
        guard key.profile == "test", key.tab == fixture.id, tabs[key] == nil else { return }
        known[key] = fixture
        intended[key] = url
    }

    // Only an explicitly launched fixture workflow can recognize a fresh
    // Visit Later or restart key. Never infer trust from a page's own script.
    func allowWorkflow(_ workload: Workload, origin: String) {
        guard let port = URLComponents(string: origin)?.port, (1...65535).contains(port),
              origin == "http://127.0.0.1:\(port)" else { return }
        isolated = (origin, workload.tasks)
    }

    private var now: UInt64 { DispatchTime.now().uptimeNanoseconds / 1_000_000 }

    private func emit(_ event: PageEvent) {
        onEvent?(event)
        observe?(event)
    }

    private func reject(_ command: PageCommand, _ detail: String) {
        emit(PageEvent(command: command, outcome: .failed, detail: detail))
    }

    func send(_ c: PageCommand) {
        let key = c.key
        guard key.profile == "test", !key.tab.isEmpty, c.generation > 0, !retired.contains(key) else {
            reject(c, "Unavailable test identity")
            return
        }
        var tab = tabs[key] ?? PolicyTab(key: key, generation: 0, url: c.url ?? "")
        switch c.kind {
        case .unload:
            reject(c, "A durable policy decision is required")
            return
        case .open, .navigate, .back, .forward, .reload, .restore:
            guard c.generation > tab.generation,
                  c.kind != .open || tab.generation == 0,
                  tab.generation != 0 || c.kind == .open || c.kind == .restore else {
                reject(c, "Stale navigation")
                return
            }
            if restoring.remove(key) != nil { recovery?.cancel(key) }
            if let isolated, let url = c.url,
               let task = isolated.tasks.first(where: { url == isolated.origin + $0.page }) {
                known[key] = task
                intended[key] = url
            }
            if c.kind == .restore {
                do {
                    if savedReleases[key] != nil {
                        guard try recovery?.authorize(c) == true else { throw LaunchError("Restore mismatch") }
                        restoring.insert(key)
                    } else {
                        guard let authorizeRestart else { throw LaunchError("Missing session reservation") }
                        try authorizeRestart(c)
                        if let original = restartedReleases[key], original == c.url { restoring.insert(key) }
                    }
                } catch {
                    recovery?.cancel(key)
                    guard tab.generation != 0 else { reject(c, error.localizedDescription); return }
                    retainedGeneration[key] = retainedGeneration[key] ?? tab.generation
                    tab.generation = c.generation
                    tab.load = "failed"
                    tab.navigation = "unknown"
                    tab.protection = ["uncertain"]
                    verified.remove(key)
                    tabs[key] = tab
                    reject(c, error.localizedDescription)
                    return
                }
            }
            retainedGeneration.removeValue(forKey: key)
            tab.generation = c.generation
            tab.url = c.url ?? tab.url
            tab.load = "loading"
            tab.readIdentity = nil
            tab.protection = ["uncertain"]
            tab.navigation = "unknown"
            verified.remove(key)
        case .hide, .select, .close, .resize:
            guard c.generation == tab.generation else { return }
            if let previous = retainedGeneration[key] {
                if c.kind == .close {
                    engine.send(PageCommand(kind: .close, key: key, generation: previous))
                }
                return
            }
            if c.kind == .select {
                tab.visible = true
                tab.lastInteractionMs = now
            }
            if c.kind == .close {
                if restoring.remove(key) != nil { recovery?.cancel(key) }
                verified.remove(key)
                edited.remove(key)
            }
        }
        tabs[key] = tab
        engine.send(c)
    }

    private func receive(_ event: PageEvent) {
        let c = event.command, key = c.key
        if c.kind == .close, let current = tabs[key]?.generation,
           retainedGeneration[key] == c.generation {
            let close = PageCommand(kind: .close, key: key, generation: current)
            if event.outcome == .succeeded { retainedGeneration.removeValue(forKey: key) }
            receive(PageEvent(command: close, outcome: event.outcome, detail: event.detail))
            return
        }
        guard var tab = tabs[key], c.generation == tab.generation else { return }
        let navigation = [.open, .restore, .navigate, .back, .forward, .reload].contains(c.kind)
        if navigation {
            if let url = event.url { tab.url = url }
            if let title = event.title { tab.title = title }
            if event.outcome == .started || tab.url != intended[key] {
                verified.remove(key)
                tab.navigation = "unknown"
                tab.protection = ["uncertain"]
            }
            if event.outcome == .started { tab.load = "loading" }
            if event.outcome == .unsupported && [.back, .forward, .reload].contains(c.kind) {
                // Servo refused an unavailable traversal without replacing the displayed page.
                tab.load = "ready"
            } else if event.outcome == .failed || event.outcome == .unsupported {
                tab.load = "failed"
                if restoring.remove(key) != nil { _ = try? recovery?.confirm(event, intended: false, readIdentity: nil) }
            }
            if event.outcome == .succeeded {
                tab.load = "ready"
                tabs[key] = tab
                if let task = known[key], let url = intended[key] {
                    // Confirm content independently of address and HTTP completion.
                    checkDocument(task, url: url, event: event)
                    return
                }
                if let identity = readIdentity?(key, c.generation, tab.url), !edited.contains(key) {
                    tab.readIdentity = identity
                    tab.navigation = "get"
                    tab.activity = "standby"
                    tab.protection = []
                    tab.lastInteractionMs = now
                    intended[key] = tab.url
                }
                if restoring.remove(key) != nil {
                    guard let identity = tab.readIdentity,
                          (try? recovery?.confirm(event, intended: true, readIdentity: identity)) == true else {
                        rejectRestore?(c)
                        recovery?.cancel(key)
                        tab.load = "failed"
                        tab.protection = ["uncertain"]
                        tabs[key] = tab
                        reject(c, "The original page could not be verified. Recovery entry retained.")
                        return
                    }
                    savedReleases[key] = nil
                    restartedReleases[key] = nil
                }
            }
        } else if c.kind == .unload {
            guard releasing.remove(key) != nil else { return }
            if event.outcome == .succeeded {
                tab.load = "unloaded"
                savedReleases[key] = (tab.url, tab.title)
                verified.remove(key)
            } else {
                tab.protection = ["uncertain"]
                fault = event.detail ?? "Unload was not confirmed"
            }
        } else if event.outcome == .succeeded {
            if c.kind == .hide { tab.visible = false }
            if c.kind == .close {
                tabs[key] = nil
                known[key] = nil
                intended[key] = nil
                savedReleases[key] = nil
                restartedReleases[key] = nil
                retired.insert(key)
                emit(event)
                return
            }
        }
        tabs[key] = tab
        emit(event)
    }

    private func checkDocument(_ task: Fixture, url: String, event: PageEvent) {
        let command = event.command, key = command.key
        evaluate("JSON.stringify(window.odin ? window.odin.read() : null)", key) { [weak self] result in
            guard let self, var tab = self.tabs[key], tab.generation == command.generation,
                  tab.load == "ready" else { return }
            let confirmed = event.url == url && tab.url == url && task.confirms((try? result.get()) ?? "", at: url)
            let resuming = self.restoring.remove(key) != nil
            let accepted = resuming ? (try? self.recovery?.confirm(event, intended: confirmed, readIdentity: nil)) == true : confirmed
            if command.kind == .restore && !accepted {
                self.rejectRestore?(command)
                self.recovery?.cancel(key)
                tab.load = "failed"
                tab.protection = ["uncertain"]
                self.tabs[key] = tab
                self.reject(command, "Could not verify restored document. Recovery entry retained.")
                return
            }
            if confirmed {
                if resuming {
                    self.savedReleases[key] = nil
                    self.restartedReleases[key] = nil
                }
                self.verified.insert(key)
                tab.activity = task.role
                tab.navigation = task.reload_safe ? "get" : "unknown"
                tab.protection = task.reload_safe ? task.protection : task.protection + ["uncertain"]
                if self.edited.contains(key) { tab.protection.append("unsaved") }
                tab.lastInteractionMs = self.now
                self.tabs[key] = tab
            }
            self.emit(event)
        }
    }

    func releasedTitle(_ key: PageKey, url: String) -> String? {
        guard let saved = savedReleases[key], saved.url == url else { return nil }
        return saved.title
    }

    func passive(_ key: PageKey, generation: UInt64, url: String) -> String? {
        guard let tab = tabs[key], tab.generation == generation, tab.url == url,
              tab.load == "ready", tab.protection.isEmpty, !edited.contains(key),
              let identity = tab.readIdentity, readIdentity?(key, generation, url) == identity else { return nil }
        return identity
    }

    func pressure(_ level: String) throws -> PageKey? {
        guard automatic, fault == nil, let recovery, releasing.isEmpty else { return nil }
        let timestamp = now
        let candidates = tabs.values.compactMap { tab -> PolicyTab? in
            guard !restoring.contains(tab.key), allowsRelease?(tab.key) != false else { return nil }
            if verified.contains(tab.key) { return tab }
            guard passive(tab.key, generation: tab.generation, url: tab.url) != nil else { return nil }
            var candidate = tab
            if timestamp >= tab.lastInteractionMs && timestamp - tab.lastInteractionMs >= 600_000 {
                candidate.activity = "dormant"
            }
            return candidate
        }
        guard let command = try recovery.pressure(level, tabs: Array(candidates)) else { return nil }
        let key = command.key
        guard command.kind == .unload, let tab = tabs[key], tab.generation == command.generation,
              candidates.contains(where: { $0.key == key && $0.generation == command.generation }),
              verified.contains(key) || passive(key, generation: tab.generation, url: tab.url) != nil,
              allowsRelease?(key) != false, !tab.visible, tab.load == "ready", tab.navigation == "get",
              tab.protection.isEmpty, (tab.keep ?? "automatic") == "automatic",
              ["dormant", "standby"].contains(tab.activity) else {
            fault = "Recovery store selected an unsafe release"
            throw LaunchError(fault!)
        }
        releasing.insert(key)
        engine.send(command)
        return key
    }

    func protectInput(_ key: PageKey, generation: UInt64, editing: Bool) {
        guard var tab = tabs[key], tab.generation == generation else { return }
        if editing {
            edited.insert(key)
            if !tab.protection.contains("unsaved") { tab.protection.append("unsaved") }
        } else {
            // A newly verified navigation establishes its own protections.
            edited.remove(key)
        }
        tabs[key] = tab
    }

    func mayArchive(_ key: PageKey, generation: UInt64, url: String) -> Bool {
        guard confirms(key, generation: generation, url: url) || passive(key, generation: generation, url: url) != nil,
              let tab = tabs[key],
              tab.protection.isEmpty, tab.navigation == "get", tab.load == "ready",
              (tab.keep ?? "automatic") == "automatic",
              !["background", "unknown"].contains(tab.activity) else { return false }
        return true
    }

    func confirmArchive(_ key: PageKey, generation: UInt64, url: String) throws -> Bool {
        guard mayArchive(key, generation: generation, url: url), let tab = tabs[key] else { return false }
        return try recovery?.archive(tab) == true
    }

    func confirms(_ key: PageKey, generation: UInt64, url: String) -> Bool {
        verified.contains(key) && tabs[key]?.generation == generation && tabs[key]?.url == url
    }

    func keep(_ key: PageKey, generation: UInt64, value: String) -> Bool {
        guard tabs[key]?.generation == generation,
              let keep = ["automatic": "automatic", "keep_loaded": "keepLoaded",
                          "keep_running": "keepRunning"][value] else { return false }
        tabs[key]?.keep = keep
        return true
    }
}
