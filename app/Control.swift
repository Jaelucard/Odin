#if SERVO
import AppKit

@MainActor
protocol DrivenWindow: AnyObject {
    var window: NSWindow? { get }
    func benchOpen(key: PageKey, url: String)
    func benchSelect(key: PageKey)
    func benchAction(key: PageKey, kind: PageCommand.Kind) -> Bool
}
extension MinimalWindowController: DrivenWindow {}
#if PRODUCT
extension ProductWindowController: DrivenWindow {
    func benchAction(key: PageKey, kind: PageCommand.Kind) -> Bool {
        guard state.benchmark, let page = state.current, page.key == key, page.load != .loading else {
            return false
        }
        let generation = page.generation
        switch kind {
        case .back, .forward, .reload: state.navigate(page, kind: kind)
        case .close: state.close(key)
        case .restore where page.needsRestore: state.retry(page)
        default: return false
        }
        refresh(.page)
        return kind == .close ? state.locate(key) == nil : page.generation > generation
    }
}
#endif

// The explicit benchmark and isolated workflow modes alone read stdin.
// One request owns the pipe until navigation or evaluation has actually finished.
@MainActor
final class ControlPipe {
    private struct Request: Decodable {
        let seq: Int
        let op: String
        var id, url, script, role, text, level: String?
        var reload_safe: Bool?
        var protection: [String]?
        var x, y, dy, width, height: Double?
    }

    private let output: FileHandle
    private let host: DrivenWindow
    private let session: ManagedEngine
    private let engine: ServoEngine
    private let workload: Workload
    private let options: LaunchOptions
    private var waiting: (key: PageKey, kind: PageCommand.Kind)?
    private var port: Int?
    private var last = 0
    private var current: Int?

    init(output: FileHandle, host: DrivenWindow, session: ManagedEngine, engine: ServoEngine,
         options: LaunchOptions) throws {
        guard options.mode == .benchmark || options.mode == .workflow,
              let url = Bundle.main.url(forResource: "manifest", withExtension: "json") else {
            throw LaunchError("A packaged test manifest is required")
        }
        workload = try JSONDecoder().decode(Workload.self, from: Data(contentsOf: url))
        self.output = output
        self.host = host
        self.session = session
        self.engine = engine
        self.options = options
        self.port = options.fixtureOrigin.flatMap { URLComponents(string: $0)?.port }
        session.observe = { [weak self] in self?.observed($0) }
    }

    func readNext() {
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let line = readLine()
            DispatchQueue.main.async {
                guard let line else { NSApp.terminate(nil); return }
                self?.dispatch(line)
            }
        }
    }

    private func finish(_ value: Any = NSNull(), error: String? = nil, quit: Bool = false) {
        guard let seq = current else { return }
        waiting = nil
        current = nil
        var packet: [String: Any] = ["seq": seq, "ok": error == nil]
        if let error { packet["error"] = error } else { packet["value"] = value }
        do {
            var data = try JSONSerialization.data(withJSONObject: packet)
            data.append(10)
            try output.write(contentsOf: data)
        } catch {
            NSApp.terminate(nil)
            return
        }
        if quit { NSApp.terminate(nil) } else { readNext() }
    }

    private func observed(_ event: PageEvent) {
        guard let waiting, waiting.key == event.command.key,
              waiting.kind == event.command.kind else { return }
        switch event.outcome {
        case .failed, .unsupported:
            finish(error: event.detail ?? "Page command failed")
        case .succeeded:
            if waiting.kind == .restore { finish(["deactivated": true]) }
            else { finish() }
        default: break
        }
    }

    private func dispatch(_ line: String) {
        current = 0
        do {
            guard line.utf8.count <= 1_048_576 else { throw LaunchError("Request too large") }
            let r = try JSONDecoder().decode(Request.self, from: Data(line.utf8))
            current = r.seq
            guard r.seq > last else { throw LaunchError("Out of order request") }
            last = r.seq
            if r.op == "quit" { finish(quit: true); return }
            guard let window = host.window else { throw LaunchError("Window closed") }
            if let fault = session.fault { throw LaunchError(fault) }
            if r.op == "info" {
                let frame = window.frame
                finish(["window": options.window.rawValue, "policy": options.automatic ? "on" : "off",
                        "width": Int(frame.width), "height": Int(frame.height),
                        "build": buildRevision] as [String: Any])
                return
            }
            if r.op == "inventory" {
                // Pure metadata, including released pages. Never select a tab for an audit.
                finish(session.tabs.values.sorted { $0.key.tab < $1.key.tab }.map { tab in
                    ["id": tab.key.tab, "url": tab.url, "load": tab.load,
                     "visible": tab.visible] as [String: Any]
                })
                return
            }
            #if PRODUCT
            if options.mode == .workflow, let shell = host as? ProductWindowController {
                var argument = r.text
                if r.op == "enter-address" || r.op == "accept-address" {
                    guard let origin = options.fixtureOrigin,
                          let task = workload.tasks.first(where: { $0.id == r.id })
                    else { throw LaunchError("Unknown address fixture") }
                    argument = origin + task.page
                }
                if let result = try shell.workflowAction(r.op, id: r.id, text: argument) {
                    finish(result)
                    return
                }
            }
            #endif
            if r.op == "pressure" {
                guard let level = r.level, ["normal","warning","critical"].contains(level) else {
                    throw LaunchError("Invalid pressure signal")
                }
                let key = try session.pressure(level)
                finish(key?.tab ?? "")
                return
            }
            if r.op == "resize" {
                guard let w = r.width, let h = r.height, (640...4096).contains(w),
                      (420...4096).contains(h) else { throw LaunchError("Bad dimensions") }
                window.setFrame(NSRect(origin: window.frame.origin, size: CGSize(width: w, height: h)),
                                display: true)
                finish()
                return
            }
            guard let id = r.id else { throw LaunchError("Missing tab id") }
            let key = PageKey(profile: "test", tab: id)
            let tab = session.tabs[key]
            if r.op == "open" {
                guard tab == nil, let address = r.url, let task = workload.fixture(id: id, url: address),
                      let server = URLComponents(string: address)?.port, port == nil || port == server,
                      r.role == task.role, r.protection == task.protection, r.reload_safe == task.reload_safe
                else { throw LaunchError("Unrecognized workload tab, origin or protection") }
                port = server
                if !options.unclassifiedPages { session.register(task, key: key, url: address) }
                waiting = (key, .open)
                #if PRODUCT
                if options.mode == .workflow, let shell = host as? ProductWindowController {
                    guard shell.state.open(address, key: key, force: true) != nil else {
                        throw LaunchError("Workflow page unavailable")
                    }
                    shell.refresh(.page)
                    return
                }
                #endif
                host.benchOpen(key: key, url: address)
                return
            }
            if r.op == "select" {
                var unloaded = tab?.load == "unloaded"
                #if PRODUCT
                if options.mode == .workflow, let shell = host as? ProductWindowController {
                    guard let page = shell.state.locate(key)?.page else { throw LaunchError("Unknown workflow tab") }
                    if page.load == .unloaded { unloaded = true }
                    if unloaded { waiting = (key, .restore) }
                    shell.state.select(key)
                    shell.refresh(.page)
                    if unloaded { return }
                    guard session.tabs[key]?.visible == true, engine.surface(for: key)?.window === window
                    else { throw LaunchError("The workflow view is not attached") }
                    finish(["deactivated": false])
                    return
                }
                #endif
                guard tab != nil else { throw LaunchError("Unknown tab") }
                if unloaded { waiting = (key, .restore) }
                host.benchSelect(key: key)
                if !unloaded {
                    guard session.tabs[key]?.visible == true, engine.surface(for: key)?.window === window
                    else { throw LaunchError("The selected view is not attached") }
                    finish(["deactivated": false])
                }
                return
            }
            guard let tab else { throw LaunchError("Unknown tab") }
            if let kind = PageCommand.Kind(rawValue: r.op),
               [.back, .forward, .reload, .close, .restore].contains(kind) {
                guard tab.visible, tab.load == (kind == .restore ? "failed" : "ready") else {
                    throw LaunchError("Select the requested page first")
                }
                waiting = (key, kind)
                if !host.benchAction(key: key, kind: kind) {
                    throw LaunchError("Window refused the requested page action")
                }
                return
            }
            guard tab.load == "ready", let address = URLComponents(string: tab.url),
                  address.scheme == "http", address.host == "127.0.0.1", address.port == port,
                  address.user == nil, address.password == nil else {
                throw LaunchError("No ready document on the current test origin")
            }
            switch r.op {
            case "get-intent":
                guard options.mode == .workflow else { throw LaunchError("Fixture workflow required") }
                finish(engine.restartable(key, generation: tab.generation, url: tab.url))
                return
            case "eval":
                guard let js = r.script else { throw LaunchError("Missing script") }
                engine.evaluate(js, for: key) { [weak self] response in
                    guard let self, self.current == r.seq else { return }
                    do { self.finish(try response.get()) }
                    catch { self.finish(error: error.localizedDescription) }
                }
                return
            case "click", "scroll":
                guard let x = r.x, let y = r.y else { throw LaunchError("Missing position") }
                let point = CGPoint(x: x, y: y)
                if r.op == "click" { try engine.click(at: point, for: key) }
                else if let dy = r.dy { try engine.scroll(by: dy, at: point, for: key) }
                else { throw LaunchError("Missing scroll distance") }
            case "type":
                guard let text = r.text, text.count <= 256 else { throw LaunchError("Missing or excessive input") }
                try engine.typeText(text, for: key)
            case "view":
                guard let view = engine.surface(for: key) else { throw LaunchError("Missing surface") }
                finish(["attached": view.window === window, "focused": window.firstResponder === view,
                        "width": view.bounds.width, "height": view.bounds.height] as [String: Any])
                return
            case "frame", "workspace-frame":
                // Explicit untimed test only. Capture this app's own fixture view,
                // never the desktop, other windows, or a normal browsing session.
                guard tab.visible, session.confirms(key, generation: tab.generation, url: tab.url),
                      let surface = engine.surface(for: key), surface.window === window,
                      !surface.isHiddenOrHasHiddenAncestor, !surface.bounds.isEmpty
                else { throw LaunchError("No verified visible fixture") }
                let view: NSView
                if r.op == "workspace-frame" {
                    #if PRODUCT
                    guard options.mode == .workflow, let shell = host as? ProductWindowController,
                          shell.state.current?.key == key, shell.state.visible.allSatisfy({ page in
                              session.confirms(page.key, generation: page.generation, url: page.url)
                          }) else { throw LaunchError("Only visible, verified workflow fixtures can be captured") }
                    view = shell.board
                    #else
                    throw LaunchError("A product window is required")
                    #endif
                } else { view = surface }
                view.layoutSubtreeIfNeeded()
                view.displayIfNeeded()
                guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)
                else { throw LaunchError("No fixture image") }
                view.cacheDisplay(in: view.bounds, to: bitmap)
                guard let png = bitmap.representation(using: .png, properties: [:]),
                      png.count < 2_900_000 else { throw LaunchError("Invalid fixture frame") }
                var ink = 0
                for y in stride(from: 0, to: bitmap.pixelsHigh, by: 6) {
                    for x in stride(from: 0, to: bitmap.pixelsWide, by: 6) {
                        if let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB),
                           color.alphaComponent > 0.5,
                           min(color.redComponent, color.greenComponent, color.blueComponent) < 0.7 {
                            ink += 1
                        }
                    }
                }
                finish(["width": bitmap.pixelsWide, "height": bitmap.pixelsHigh,
                        "ink": ink, "png": png.base64EncodedString()] as [String: Any])
                return
            default: throw LaunchError("Unsupported operation")
            }
            finish()
        } catch { finish(error: error.localizedDescription) }
    }
}
#endif
