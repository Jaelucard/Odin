import AppKit

private struct ServoFailure: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
    static var last: ServoFailure { ServoFailure(String(cString: odin_last_error())) }
}

@MainActor
private final class ServoPage {
    enum Phase { case loading, ready, failed }
    var command: PageCommand
    var deferredHistory: PageCommand?
    var displayedURL: String?
    var displayedTitle: String?
    let raw: OpaquePointer
    private var closed = false
    let surface: ServoSurface
    var viewport: ServoViewport
    var phase = Phase.loading
    var visible = false

    init(_ command: PageCommand, raw: OpaquePointer, surface: ServoSurface, viewport: ServoViewport) {
        self.command = command
        self.raw = raw
        self.surface = surface
        self.viewport = viewport
    }

    func close() {
        guard !closed else { return }
        closed = true
        odin_close(raw)
    }

    deinit { if !closed { odin_close(raw) } }
}

@MainActor
final class ServoEngine: BrowserEngine {
    var onEvent: ((PageEvent) -> Void)?
    // State only. No typed text is passed to persistence or chrome.
    var onEditChange: ((PageKey, UInt64, Bool) -> Void)?
    private static weak var current: ServoEngine?
    private let raw: OpaquePointer
    private var pages: [PageKey: ServoPage] = [:]
    private var generations: [PageKey: UInt64] = [:]
    private var closed = Set<PageKey>()
    private var unloaded = Set<PageKey>()
    private var selected: PageKey?
    private var animationScheduled = false
    private var stopped = false
    private var request: UInt64 = 0
    private typealias Completion = (Result<String, Error>) -> Void
    private var evaluations: [UInt64: (key: PageKey, completion: Completion)] = [:]

    init() throws {
        // Servo can wake from any worker thread. No Swift instance pointer
        // escapes into Rust, even during application shutdown.
        guard let handle = odin_create({
            DispatchQueue.main.async { ServoEngine.current?.pump() }
        }) else { throw ServoFailure.last }
        raw = handle
        ServoEngine.current = self
    }

    deinit {
        pages.removeAll()
        odin_destroy(raw)
    }

    func surface(for key: PageKey) -> NSView? { pages[key]?.surface }

    func restartable(_ key: PageKey, generation: UInt64, url: String) -> Bool {
        guard let page = pages[key], page.phase == .ready, !stopped,
              !url.utf8.contains(0), generations[key] == generation else { return false }
        return odin_restartable(page.raw, url)
    }

    func readIdentity(_ key: PageKey, generation: UInt64, url: String) -> String? {
        guard let page = pages[key], page.phase == .ready, !stopped,
              !url.utf8.contains(0), generations[key] == generation else { return nil }
        let value = odin_read_identity(page.raw, url)
        return value == 0 ? nil : String(format: "%016llx", value)
    }

    // The host verifies the recovered content independently of Servo's load.
    // Keep the failed surface mounted until Retry has a replacement. The host
    // owns the saved record and emits the one user-facing failure event.
    func rejectRestore(_ command: PageCommand) {
        guard command.kind == .restore, generations[command.key] == command.generation,
              let page = pages[command.key], page.command.kind == .restore,
              page.command.generation == command.generation, page.phase == .ready else { return }
        page.phase = .failed
        cancelEvaluations(for: command.key)
    }

    func send(_ command: PageCommand) {
        let key = command.key
        guard key.profile == "test" else {
            emit(command, .unsupported, "Live profiles and private browsing are not isolated.")
            return
        }
        guard !closed.contains(key), !key.tab.isEmpty else {
            emit(command, .failed, "Invalid or retired page key.")
            return
        }
        guard !stopped || command.kind == .close else {
            emit(command, .failed, "Servo stopped. Relaunch the test app.")
            return
        }
        let page = pages[key]
        switch command.kind {
        case .open, .restore, .navigate, .back, .forward, .reload:
            guard command.generation > (generations[key] ?? 0) else {
                emit(command, .failed, "Stale navigation generation.")
                return
            }
            if command.kind == .open && generations[key] != nil {
                emit(command, .failed, "Page key is already in use.")
                return
            }
            if command.kind == .restore, let page,
               !(page.phase == .failed && page.command.kind == .restore) {
                emit(command, .failed, "Refusing to replace a live page with a restore.")
                return
            }
            if page == nil && command.kind != .open && command.kind != .restore &&
                !(command.kind == .navigate && generations[key] != nil && !unloaded.contains(key)) {
                emit(command, .failed, "Open or restore this page first.")
                return
            }
            generations[key] = command.generation
            page?.deferredHistory = nil
            cancelEvaluations(for: key)
            navigate(command, existing: page)
        case .select, .hide, .resize, .unload, .close:
            guard generations[key] == command.generation else {
                emit(command, .failed, "Unknown page or stale generation.")
                return
            }
            if command.kind == .close {
                closed.insert(key)
                unloaded.remove(key)
                generations.removeValue(forKey: key)
                release(key)
                emit(command, .succeeded)
                return
            }
            guard let page else {
                emit(command, .failed, "Page is not loaded.")
                return
            }
            switch command.kind {
            case .select:
                guard select(page) else {
                    emit(command, .failed, ServoFailure.last.message)
                    return
                }
            case .hide:
                guard odin_display(page.raw, false, false) else {
                    emit(command, .failed, ServoFailure.last.message)
                    return
                }
                if selected == key { selected = nil }
                page.visible = false
                page.surface.clear()
            case .resize:
                guard resize(page) else {
                    emit(command, .failed, ServoFailure.last.message)
                    return
                }
            case .unload:
                // The policy wrapper sends this only after a durable save.
                guard !page.visible, page.phase == .ready, page.command.generation == command.generation,
                      odin_can_unload(page.raw) else {
                    emit(command, .unsupported, "Keep visible, uncertain or submitted pages loaded.")
                    return
                }
                unloaded.insert(key)
                release(key)
            default: return
            }
            emit(command, .succeeded)
        }
    }

    private func emit(_ command: PageCommand, _ outcome: PageEvent.Outcome, _ detail: String? = nil) {
        onEvent?(PageEvent(command: command, outcome: outcome, detail: detail))
    }

    private func release(_ key: PageKey) {
        if selected == key { selected = nil }
        let page = pages.removeValue(forKey: key)
        page?.surface.owner = nil
        page?.surface.clear()
        // The pump may still retain a page snapshot during a synchronous
        // policy callback. Drop its WebView before reporting unload success.
        page?.close()
        cancelEvaluations(for: key)
    }

    private func navigate(_ command: PageCommand, existing: ServoPage?, announce: Bool = true) {
        let key = command.key
        let address = command.url ?? (command.kind == .open ? "about:blank" : "")
        guard !address.utf8.contains(0) else {
            emit(command, .failed, "Invalid address.")
            return
        }
        // LoadStatus has no navigation ID. Never let the previous in-flight
        // document report success for a later command, even to the same URL.
        let replace = command.kind == .restore || existing == nil ||
            (command.kind == .navigate && (existing?.phase != .ready ||
                existing.map { !odin_ready($0.raw) } == true))
        if replace {
            let surface = existing?.surface ?? ServoSurface(key: key, owner: self)
            let size = existing?.viewport ?? selected.flatMap { pages[$0]?.viewport } ?? surface.viewport
            guard let handle = odin_open(raw, command.generation, address, command.kind == .restore,
                                         size.width, size.height, size.scale) else {
                emit(command, .failed, ServoFailure.last.message)
                return
            }
            let page = ServoPage(command, raw: handle, surface: surface, viewport: size)
            if existing?.visible == true {
                guard odin_display(handle, true, selected == key) else {
                    emit(command, .failed, ServoFailure.last.message)
                    return
                }
                page.visible = true
            }
            pages[key] = page
            existing?.close()
            unloaded.remove(key)
            surface.clear()
        } else if let page = existing {
            let action: Int32
            switch command.kind {
            case .navigate: action = ODIN_NAVIGATE
            case .back: action = ODIN_BACK
            case .forward: action = ODIN_FORWARD
            case .reload: action = ODIN_RELOAD
            default: return
            }
            // A history operation needs this same WebView. Wait for its
            // current document to settle and suppress the superseded reply.
            if announce, command.kind != .navigate, page.phase == .loading ||
                (page.phase == .ready && !odin_ready(page.raw)) {
                page.deferredHistory = command
                started(command)
                return
            }
            guard odin_navigate(page.raw, command.generation, action, address) else {
                let error = ServoFailure.last
                // A refused traversal leaves the verified document in place.
                // Rust has advanced its stamp even though no load was issued.
                let preserved = page.phase == .ready && odin_ready(page.raw)
                if preserved { page.command = command }
                if preserved && command.kind != .navigate {
                    onEditChange?(key, command.generation, odin_has_edits(page.raw))
                    onEvent?(PageEvent(command: command, outcome: .unsupported,
                                       url: page.displayedURL, title: page.displayedTitle, detail: error.message))
                } else {
                    emit(command, .failed, error.message)
                }
                return
            }
            page.command = command
            page.phase = .loading
        }
        if announce { started(command) }
    }

    private func started(_ command: PageCommand) {
        emit(command, .started)
        checkDeadline(command)
    }

    private func checkDeadline(_ command: PageCommand) {
        let key = command.key
        DispatchQueue.main.asyncAfter(deadline: .now() + 30) { [weak self] in
            guard let self, let page = self.pages[key], self.generations[key] == command.generation,
                  page.deferredHistory?.generation == command.generation ||
                  (page.command.generation == command.generation && page.phase == .loading) else { return }
            if page.deferredHistory == nil, odin_interactive(page.raw) {
                self.checkDeadline(command)
                return
            }
            page.deferredHistory = nil
            page.phase = .failed
            self.emit(command, .failed, "Navigation timed out. Retry in Servo.")
        }
    }

    private func select(_ page: ServoPage, requestFocus: Bool = true) -> Bool {
        let key = page.command.key
        if let selected, selected != key, let previous = pages[selected] {
            guard odin_display(previous.raw, previous.visible, false) else { return false }
        }
        guard odin_display(page.raw, true, true) else { return false }
        selected = key
        page.visible = true
        if requestFocus, let window = page.surface.window, window.firstResponder !== page.surface {
            window.makeFirstResponder(page.surface)
        }
        return true
    }

    private func page(for surface: ServoSurface) -> ServoPage? {
        guard let page = pages[surface.key], page.surface === surface else { return nil }
        return page
    }

    func attached(_ surface: ServoSurface) {
        guard let page = page(for: surface) else { return }
        resized(surface)
        if selected == surface.key, pages[surface.key] === page, !select(page) {
            emit(page.command, .failed, ServoFailure.last.message)
        }
    }

    func focused(_ surface: ServoSurface, _ focused: Bool) {
        guard let page = page(for: surface), page.visible else { return }
        if focused && selected != surface.key, let generation = generations[surface.key] {
            // Do not call makeFirstResponder from inside becomeFirstResponder.
            let command = PageCommand(kind: .select, key: surface.key, generation: generation)
            if select(page, requestFocus: false) { emit(command, .succeeded) }
            else { emit(command, .failed, ServoFailure.last.message) }
        } else {
            _ = odin_display(page.raw, true, focused)
        }
    }

    private func resize(_ page: ServoPage) -> Bool {
        let size = page.surface.viewport
        guard page.viewport != size else { return true }
        guard odin_resize(page.raw, size.width, size.height, size.scale) else { return false }
        page.viewport = size
        return true
    }

    func resized(_ surface: ServoSurface) {
        guard let page = page(for: surface), surface.window != nil,
              surface.bounds.width > 0, surface.bounds.height > 0 else { return }
        if !resize(page) { emit(page.command, .failed, ServoFailure.last.message) }
    }

    private func pump() {
        guard !stopped else { return }
        guard odin_pump(raw) else {
            stopped = true
            let error = ServoFailure.last
            for (key, page) in pages {
                cancelEvaluations(for: key)
                emit(page.deferredHistory ?? page.command, .failed, error.message)
            }
            return
        }
        var animating = false
        var verifying = false
        for (key, page) in pages {
            // Event observers may synchronously navigate, unload or close.
            var event = OdinEvent()
            while pages[key] === page && odin_poll(page.raw, &event) {
                guard page.command.generation == event.generation else { continue }
                if event.kind == ODIN_UPDATED || event.kind == ODIN_SUCCEEDED {
                    if let url = event.url { page.displayedURL = String(cString: url) }
                    page.displayedTitle = event.title.map { String(cString: $0) }
                }
                if let next = page.deferredHistory, generations[key] == next.generation {
                    // The queue can already contain a success behind an early
                    // redirect. Reconcile only its confirmed destination.
                    guard event.kind == ODIN_FAILED || event.kind == ODIN_SUCCEEDED ||
                            (event.kind == ODIN_UPDATED && page.phase == .ready && odin_ready(page.raw))
                    else { continue }
                    page.deferredHistory = nil
                    page.phase = event.kind == ODIN_FAILED ? .failed : .ready
                    page.surface.setAccessibilityLabel(page.displayedTitle ?? page.displayedURL ?? "Servo page")
                    navigate(next, existing: page, announce: false)
                    continue
                }
                guard generations[key] == event.generation else { continue }
                handle(event, for: page)
            }
            guard pages[key] === page else { continue }
            if odin_recheck_pending(page.raw) { verifying = true }
            guard page.visible else { continue }
            var frame = OdinFrame()
            if odin_frame(page.raw, &frame), !page.surface.present(frame) {
                emit(page.command, .failed, "Could not display the Servo frame.")
            }
            if pages[key] === page && odin_animating(page.raw) { animating = true }
        }
        if (animating || verifying) && !animationScheduled {
            animationScheduled = true
            let delay = animating ? 1.0 / 60.0 : 0.05
            DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
                self?.animationScheduled = false
                self?.pump()
            }
        }
    }

    private func handle(_ event: OdinEvent, for page: ServoPage) {
        let detail = event.detail.map { String(cString: $0) }
        if event.kind == ODIN_JS_RESULT || event.kind == ODIN_JS_ERROR {
            guard let pending = evaluations.removeValue(forKey: event.request),
                  pending.key == page.command.key else { return }
            if event.kind == ODIN_JS_RESULT, let detail {
                pending.completion(.success(detail))
            } else {
                pending.completion(.failure(ServoFailure(detail ?? "JavaScript failed.")))
            }
            return
        }
        guard page.phase != .failed else { return }
        let url = event.url.map { String(cString: $0) }
        let title = event.title.map { String(cString: $0) }
        let outcome: PageEvent.Outcome
        switch event.kind {
        case ODIN_UPDATED:
            outcome = .updated
        case ODIN_SUCCEEDED:
            guard page.phase == .loading, let url, !url.isEmpty else { return }
            page.phase = .ready
            onEditChange?(page.command.key, page.command.generation, odin_has_edits(page.raw))
            outcome = .succeeded
        case ODIN_FAILED:
            let wasReady = page.phase == .ready
            page.phase = .failed
            cancelEvaluations(for: page.command.key)
            if wasReady && !odin_has_edits(page.raw) {
                onEditChange?(page.command.key, page.command.generation, false)
            }
            outcome = .failed
        default: return
        }
        page.surface.setAccessibilityLabel(title ?? url ?? "Servo page")
        onEvent?(PageEvent(command: page.command, outcome: outcome, url: url, title: title, detail: detail))
    }

    func evaluate(_ script: String, for key: PageKey, completion: @escaping (Result<String, Error>) -> Void) {
        guard let page = pages[key], page.phase == .ready, !stopped,
              !script.utf8.contains(0), generations[key] == page.command.generation else {
            completion(.failure(ServoFailure("No ready document for this request.")))
            return
        }
        request += 1
        let id = request
        guard odin_evaluate(page.raw, id, script) else {
            completion(.failure(ServoFailure.last))
            return
        }
        evaluations[id] = (key, completion)
        DispatchQueue.main.asyncAfter(deadline: .now() + 10) { [weak self] in
            self?.evaluations.removeValue(forKey: id)?.completion(.failure(ServoFailure("JavaScript timed out.")))
        }
    }

    private func cancelEvaluations(for key: PageKey) {
        for (id, value) in evaluations where value.key == key {
            evaluations.removeValue(forKey: id)
            DispatchQueue.main.async { value.completion(.failure(ServoFailure("Page changed or closed."))) }
        }
    }

    func pointer(_ surface: ServoSurface, _ action: Int32, _ point: CGPoint, _ button: UInt16,
                 _ dx: CGFloat, _ dy: CGFloat, _ flags: UInt32) {
        guard let page = page(for: surface), page.visible, !stopped,
              page.deferredHistory == nil, page.command.generation == generations[surface.key],
              page.phase != .failed, odin_interactive(page.raw) else { return }
        _ = odin_pointer(page.raw, action, Float(point.x), Float(point.y), button, Double(dx), Double(dy), flags)
    }

    func keyboard(_ surface: ServoSurface, _ down: Bool, _ value: String, _ code: String,
                  _ flags: UInt32, _ repeated: Bool) {
        guard let page = page(for: surface), page.visible, selected == surface.key, !stopped,
              page.deferredHistory == nil, page.command.generation == generations[surface.key],
              page.phase != .failed, odin_interactive(page.raw) else { return }
        _ = sendKey(page, down, value, code, flags, repeated)
    }

    private func sendKey(_ page: ServoPage, _ down: Bool, _ value: String, _ code: String,
                         _ flags: UInt32, _ repeated: Bool) -> Bool {
        let previous = odin_has_edits(page.raw)
        guard odin_key(page.raw, down, value, code, flags, repeated) else { return false }
        if !previous && odin_has_edits(page.raw) {
            onEditChange?(page.command.key, page.command.generation, true)
        }
        return true
    }

    private func inputTarget(_ key: PageKey, at point: CGPoint? = nil) throws -> ServoPage {
        guard !stopped, selected == key, let page = pages[key], page.visible,
              generations[key] == page.command.generation, page.phase == .ready, odin_ready(page.raw),
              let window = page.surface.window, window.firstResponder === page.surface,
              !page.surface.isHiddenOrHasHiddenAncestor else {
            throw ServoFailure("A visible, loaded and focused page is required.")
        }
        if let point, !page.surface.bounds.contains(point) {
            throw ServoFailure("Input point lies outside the page.")
        }
        return page
    }

    func click(at point: CGPoint, for key: PageKey) throws {
        let page = try inputTarget(key, at: point)
        for action in [ODIN_MOVE, ODIN_DOWN, ODIN_UP] {
            guard odin_pointer(page.raw, action, Float(point.x), Float(point.y), 0, 0, 0, 0) else {
                throw ServoFailure.last
            }
        }
    }

    func scroll(by deltaY: CGFloat, at point: CGPoint, for key: PageKey) throws {
        let page = try inputTarget(key, at: point)
        guard odin_pointer(page.raw, ODIN_WHEEL, Float(point.x), Float(point.y), 0, 0, Double(deltaY), 0)
        else { throw ServoFailure.last }
    }

    func typeText(_ text: String, for key: PageKey) throws {
        let page = try inputTarget(key)
        for character in text {
            let value: String
            switch character {
            case "\n", "\r", "\r\n": value = "Enter"
            case "\t": value = "Tab"
            default: value = String(character)
            }
            let code = value == "Enter" || value == "Tab" ? value : "Unidentified"
            for down in [true, false] {
                guard sendKey(page, down, value, code, 0, false) else { throw ServoFailure.last }
            }
        }
    }
}
