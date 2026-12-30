import AppKit

@main
struct Routing {
    @MainActor static func main() async throws {
        let engine = try ServoEngine()
        let a = PageKey(profile: "test", tab: "A")
        let b = PageKey(profile: "test", tab: "B")
        let other = PageKey(profile: "different", tab: "A")
        let base = "http://127.0.0.1:8000/"
        var received: [PageEvent] = []
        engine.onEvent = { received.append($0) }
        var edited = [PageKey]()
        engine.onEditChange = { key, _, dirty in if dirty { edited.append(key) } }

        func send(_ key: PageKey, _ kind: PageCommand.Kind, _ generation: UInt64, _ url: String? = nil) {
            engine.send(PageCommand(kind: kind, key: key, generation: generation, url: url))
        }
        func evaluate(_ key: PageKey, _ script: String = "snapshot") async throws -> String {
            try await withCheckedThrowingContinuation { pass in
                engine.evaluate(script, for: key) { pass.resume(with: $0) }
            }
        }
        func flush() async {
            await withCheckedContinuation { continuation in
                DispatchQueue.main.async { continuation.resume() }
            }
        }
        func reject(_ f: () throws -> Void) {
            do { try f(); fatalError("Expected input rejection") } catch {}
        }

        send(other, .open, 1, base + "unknown")
        precondition(engine.surface(for: other) == nil && received.last?.outcome == .unsupported)
        send(a, .open, 1, base + "a")
        send(a, .select, 1)
        send(b, .open, 1, base + "b")
        send(b, .select, 1)
        await flush()
        precondition(engine.surface(for: a) !== engine.surface(for: b))
        precondition(received.filter { $0.outcome == .succeeded && $0.command.kind == .open }.count == 2)
        try engine.click(at: CGPoint(x: 20, y: 30), for: b)
        try engine.typeText("Beta é", for: b)
        try engine.scroll(by: 345, at: CGPoint(x: 20, y: 30), for: b)
        reject { try engine.typeText("wrong", for: a) }
        precondition(edited == [b], "Only accepted input marks a page once")
        reject { try engine.click(at: CGPoint(x: 1e6, y: 1), for: b) }
        let aa = try await evaluate(a), bb = try await evaluate(b)
        precondition(aa == base + "a|0|0|" && bb == base + "b|1|345|Beta é")
        do { _ = try await evaluate(a, "throw"); fatalError("Expected JS error") } catch {}
        print("PASS distinct keys, rejected profile, focused input, bounds, JS errors")

        send(a, .unload, 1)
        precondition(received.last?.outcome == .unsupported)
        send(a, .hide, 1)
        send(a, .unload, 1)
        precondition(received.last?.outcome == .succeeded && engine.surface(for: a) == nil)
        send(a, .restore, 2, base + "fail")
        await flush()
        precondition(received.last?.outcome == .failed)
        send(a, .restore, 3, base + "a")
        send(a, .select, 3)
        await flush()
        let restored = try await evaluate(a)
        precondition(restored == base + "a|0|0|")

        // Host confirmation may arrive late. Only this live restore can fail.
        let confirmation = PageCommand(kind: .restore, key: a, generation: 3, url: base + "a")
        engine.rejectRestore(PageCommand(kind: .restore, key: a, generation: 2))
        engine.rejectRestore(PageCommand(kind: .open, key: a, generation: 3))
        engine.rejectRestore(PageCommand(kind: .restore, key: b, generation: 1))
        send(a, .restore, 4, base + "unsafe")
        precondition(received.last?.outcome == .failed)
        let stillReady = try await evaluate(a)
        precondition(stillReady == restored)
        let surface = engine.surface(for: a)
        let count = received.count
        var cancelled: [Result<String, Error>] = []
        engine.evaluate("pending", for: a) { cancelled.append($0) }
        engine.rejectRestore(confirmation)
        await flush()
        precondition(received.count == count && engine.surface(for: a) === surface)
        precondition(cancelled.count == 1 && (try? cancelled[0].get()) == nil)
        reject { try engine.typeText("rejected", for: a) }
        let retained = try await evaluate(b)
        precondition(retained == bb)
        send(a, .restore, 4, base + "retry")
        await flush()
        precondition(received.last?.outcome == .succeeded && engine.surface(for: a) === surface)
        engine.rejectRestore(confirmation)
        let retry = try await evaluate(a)
        precondition(retry == base + "retry|0|0|")
        print("PASS hide, unload, failed restore, independent rejection, retry, stale confirmation")

        let before = received.count
        var late: [Result<String, Error>] = []
        engine.evaluate("before", for: a) { late.append($0) }
        send(a, .navigate, 5, base + "five")
        send(a, .navigate, 6, base + "six")
        send(a, .hide, 4)
        await flush()
        let after = received[before...].filter { $0.outcome == .succeeded }
        precondition(after.count == 1 && after.first?.command.generation == 6 && after.first?.url == base + "six")
        precondition(late.count == 1 && (try? late[0].get()) == nil)
        try engine.typeText("Six", for: a)
        send(a, .back, 7)
        precondition(received.last?.outcome == .unsupported)
        let current = try await evaluate(a)
        precondition(current == base + "six|0|0|Six")
        print("PASS navigation supersession, JS cancellation, unavailable traversal retains input")

        let loading = PageKey(profile: "test", tab: "partial")
        send(loading, .open, 1, base + "interactive")
        send(loading, .select, 1)
        let loadingSurface = engine.surface(for: loading) as! ServoSurface
        engine.keyboard(loadingSurface, true, "o", "KeyO", 0, false)
        engine.keyboard(loadingSurface, true, "d", "KeyD", 0, false)
        engine.pointer(loadingSurface, Int32(ODIN_UP), CGPoint(x: 20, y: 30), 0, 0, 0, 0)
        precondition(!engine.restartable(loading, generation: 1, url: base + "interactive"))
        send(a, .select, 7)
        engine.keyboard(loadingSurface, true, "x", "KeyX", 0, false)
        await flush()
        send(loading, .select, 1)
        try engine.typeText("in", for: loading)
        let word = try await evaluate(loading)
        precondition(word == base + "interactive|1|0|odin")
        send(loading, .close, 1)
        print("PASS early input is isolated from recovery and pane selection")

        let e = PageKey(profile: "test", tab: "E")
        send(e, .open, 1, base + "start")
        send(e, .reload, 2)
        await flush()
        await flush()
        let reloads = received.filter { $0.command.key == e && $0.outcome == .succeeded }
        precondition(reloads.count == 1 && reloads[0].command.kind == .reload, "Reload during open")
        send(e, .navigate, 3, base + "next")
        send(e, .back, 4)
        await flush()
        await flush()
        precondition(received.last?.command.generation == 4 && received.last?.outcome == .unsupported)
        let next = try await evaluate(e)
        precondition(next == base + "next|0|0|")
        send(e, .navigate, 5, base + "older")
        send(e, .reload, 6)
        send(e, .navigate, 7, base + "latest")
        await flush()
        await flush()
        let newest = received.filter { $0.command.key == e && $0.command.generation >= 5 && $0.outcome == .succeeded }
        precondition(newest.count == 1 && newest[0].command.generation == 7)
        print("PASS overlapping Reload and Back, superseded history command")

        let during = PageKey(profile: "test", tab: "during")
        send(during, .open, 1, base + "initial")
        send(during, .select, 1)
        let visibleView = engine.surface(for: during) as! ServoSurface
        send(during, .back, 2)
        engine.keyboard(visibleView, true, "x", "KeyX", 0, false)
        await flush()
        precondition(received.last?.outcome == .unsupported && received.last?.url == base + "initial")
        let beforeRefusal = try await evaluate(during)
        precondition(beforeRefusal == base + "initial|0|0|", "Input reached the superseded loading document")
        send(during, .navigate, 3, base + "redirect")
        send(during, .forward, 4)
        await flush()
        precondition(received.last?.outcome == .unsupported && received.last?.url == base + "actual")
        precondition(received.last?.title == "Test")
        let actual = try await evaluate(during)
        precondition(actual == base + "actual|0|0|")
        print("PASS refused history reports the actual document and title after open and redirect")
        var latestEdits: (UInt64, Bool)?
        engine.onEditChange = { key, generation, dirty in
            if key == during { latestEdits = (generation, dirty) }
        }
        engine.keyboard(visibleView, true, "x", "KeyX", 0, false)
        precondition(latestEdits?.0 == 4 && latestEdits?.1 == true)
        send(during, .forward, 5)
        precondition(latestEdits?.0 == 5 && latestEdits?.1 == true, "Refused history must carry forward the edits")
        let textAfterRefusal = try await evaluate(during)
        precondition(textAfterRefusal == base + "actual|0|0|x")
        print("PASS reject input to superseded documents and reconcile retained edits on refused traversal")

        send(b, .close, 1)
        send(b, .open, 2, base + "new")
        precondition(engine.surface(for: b) == nil && received.last?.outcome == .failed)
        let c = PageKey(profile: "test", tab: "C")
        send(c, .open, 1, base + "c")
        send(c, .close, 1)
        await flush()
        precondition(!received.contains { $0.command.key == c && $0.command.kind == .open && $0.outcome == .succeeded })
        let d = PageKey(profile: "test", tab: "D")
        engine.onEvent = { event in
            received.append(event)
            if event.command.key == d && event.command.kind == .open && event.outcome == .updated {
                send(d, .close, 1)
            }
        }
        send(d, .open, 1, base + "d")
        await flush()
        precondition(engine.surface(for: d) == nil)
        precondition(!received.contains { $0.command.key == d && $0.command.kind == .open && $0.outcome == .succeeded })
        engine.onEvent = nil
        print("PASS retired key, close before completion, close inside event callback")
    }
}
