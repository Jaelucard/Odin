import AppKit

@MainActor
extension ProductWindowController {
    func updatePageTools() {
        if let tools = pageTools, tools.isCurrent {
            tools.arrangeFind()
            return
        }
        pageTools?.dismiss()
        pageTools = nil
        guard let page = state.current, page.screen == .web, page.load == .ready,
              let surface = hosts[page.key]?.surface as? ScriptableSurface else { return }
        pageTools = ProductPageTools(owner: self, page: page, surface: surface)
    }

    func showFind() {
        guard let tools = pageTools, tools.isCurrent else {
            state.inform(state.simulated ? "Find is unavailable in simulation." : "Find requires a loaded web page.")
            refresh(.preserve, persist: false)
            return
        }
        popover?.close()
        pageFocusRequest = nil
        tools.showFind()
    }
}

@MainActor
final class ProductPageTools {
    private unowned let owner: ProductWindowController
    private let page: ProductPage
    private let generation: UInt64
    private let url: String
    private let surface: ScriptableSurface
    private var findBar: ProductFindBar?
    var pendingMenu: UUID?

    init(owner: ProductWindowController, page: ProductPage, surface: ScriptableSurface) {
        self.owner = owner
        self.page = page
        generation = page.generation
        url = page.url
        self.surface = surface
        surface.linkRequest = { [weak self] point, background in
            self?.requestLink(at: point, background: background)
        }
    }

    var isCurrent: Bool {
        !owner.isClosing && owner.pageTools === self && owner.state.current === page &&
            page.generation == generation && page.url == url && page.load == .ready &&
            owner.hosts[page.key]?.surface === surface && surface.window === owner.window
    }

    func dismiss() {
        surface.linkRequest = nil
        closeFind(restoreFocus: false)
    }

    private func requestLink(at point: CGPoint, background: Bool) {
        guard isCurrent, let script = SharedShell.linkScript(x: point.x, y: point.y) else { return }
        let request = UUID()
        pendingMenu = background ? nil : request
        surface.evaluate(script) { [weak self] response in
            guard let response, response.utf8.count <= 16_384, let address = ProductAddress.web(response) else { return }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.isCurrent else { return }
                if background {
                    self.openLink(address, beside: false)
                } else if self.pendingMenu == request, self.owner.window?.isKeyWindow == true,
                          self.owner.switcher == nil, self.owner.window?.attachedSheet == nil {
                    self.pendingMenu = nil
                    self.showLinkMenu(address, at: point)
                }
            }
        }
    }

    private var canSplit: Bool {
        owner.state.available(.split) && owner.state.currentTab?.pin == ProductPin.none
    }

    private func showLinkMenu(_ address: String, at point: CGPoint) {
        let menu = NSMenu()
        menu.choice("Open in Background", icon: "plus.square.on.square") { [weak self] in
            self?.openLink(address, beside: false)
        }
        menu.choice("Open Beside", enabled: canSplit, icon: "rectangle.split.2x1") { [weak self] in
            self?.openLink(address, beside: true)
        }
        menu.divider()
        menu.choice("Save Link to Visit Later", enabled: owner.state.available(.later), icon: "clock") { [weak self] in
            guard let self, self.isCurrent, self.owner.state.available(.later) else { return }
            self.owner.state.saveLink(address)
            self.owner.refresh()
        }
        let position = NSPoint(x: surface.bounds.minX + point.x, y: surface.bounds.maxY - point.y)
        menu.popUp(positioning: nil, at: position, in: surface)
    }

    private func openLink(_ address: String, beside: Bool) {
        guard isCurrent, !beside || canSplit else { return }
        let state = owner.state
        if let opened = state.open(address, force: true) {
            state.select(page.key)
            if beside { state.split(with: opened.key) }
        }
        owner.refresh()
    }

    func showFind() {
        pendingMenu = nil
        if findBar == nil {
            let bar = ProductFindBar(frame: .zero)
            findBar = bar
            bar.field.change = { [weak self] _ in self?.find() }
            bar.field.move = { [weak self] delta in self?.find(delta) }
            bar.field.submit = { [weak self] _ in self?.find(1) }
            bar.field.escape = { [weak self] in self?.closeFind() }
            bar.icon("chevron.up", "Previous match", 246, 6) { [weak self] in self?.find(-1) }
            bar.icon("chevron.down", "Next match", 275, 6) { [weak self] in self?.find(1) }
            bar.icon("xmark", "Close Find", 306, 6) { [weak self] in self?.closeFind() }
            arrangeFind()
        }
        guard let field = findBar?.field else { return }
        owner.window?.makeFirstResponder(field)
        field.selectText(nil)
    }

    func arrangeFind() {
        guard let bar = findBar else { return }
        let pane = owner.board.convert(surface.bounds, from: surface)
        owner.board.place(bar, pane.maxX - 348, pane.minY + 8, 340, 40)
    }

    func handleKey(_ event: NSEvent) -> Bool {
        pendingMenu = nil
        guard let bar = findBar, owner.switcher == nil, owner.popover?.isShown != true,
              owner.window?.attachedSheet == nil else { return false }
        let editor = bar.field.currentEditor() as? NSTextView
        guard editor?.hasMarkedText() != true else { return false }
        let focused = owner.window?.firstResponder as? NSView
        if event.keyCode == 53, editor != nil || focused === surface || focused?.isDescendant(of: bar) == true {
            closeFind()
            return true
        }
        if editor != nil, event.keyCode == 36 || event.keyCode == 76 {
            find(event.modifierFlags.contains(.shift) ? -1 : 1)
            return true
        }
        return false
    }

    private func closeFind(restoreFocus: Bool = true) {
        guard let bar = findBar else { return }
        findBar = nil
        if bar.field.currentEditor() != nil { owner.window?.makeFirstResponder(nil) }
        bar.removeFromSuperview()
        if bar.searched, !owner.isClosing, page.generation == generation, page.url == url, page.load == .ready,
           let script = SharedShell.findScript(text: "", index: 0) {
            surface.evaluate(script) { _ in }
        }
        if restoreFocus && isCurrent { owner.focusPage() }
    }

    private func find(_ delta: Int = 0) {
        guard isCurrent, let bar = findBar else { return }
        let text = bar.field.stringValue
        if text.isEmpty && delta != 0 { return }
        bar.index = delta == 0 || bar.pending ? 0 : bar.index + delta
        let request = UUID()
        bar.request = request
        bar.pending = delta == 0 && !text.isEmpty
        bar.result.stringValue = text.isEmpty ? "" : "…"
        if bar.pending {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) { [weak self] in
                self?.runFind(text, request: request)
            }
        } else {
            runFind(text, request: request)
        }
    }

    private func runFind(_ text: String, request: UUID) {
        guard isCurrent, let bar = findBar, bar.request == request else { return }
        bar.pending = false
        if text.isEmpty && !bar.searched { return }
        guard let script = SharedShell.findScript(text: text, index: bar.index) else {
            bar.result.stringValue = text.utf8.count > 4096 ? "Too long" : "Unavailable"
            return
        }
        bar.searched = !text.isEmpty
        surface.evaluate(script) { [weak self, weak bar] response in
            guard let self, self.isCurrent, let bar, self.findBar === bar, bar.request == request else { return }
            guard let response, let result = try? JSONDecoder().decode(FindResult.self, from: Data(response.utf8)),
                  result.count >= 0, result.index >= 0, result.index < max(result.count, 1) else {
                bar.result.stringValue = "Unavailable"
                return
            }
            bar.index = Int(result.index)
            if text.isEmpty { bar.result.stringValue = "" }
            else if result.count == 0 { bar.result.stringValue = "No matches" }
            else { bar.result.stringValue = "\(result.index + 1) of \(result.count)" }
        }
    }
}

private struct FindResult: Decodable {
    let index, count: Int32
}

@MainActor
private final class ProductFindBar: ProductBoard {
    let field = ProductField("Find on page")
    let result = NSTextField(labelWithString: "")
    var request: UUID?
    var index = 0
    var pending = false
    var searched = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        paint(Ink.panel, radius: 9, border: Ink.edge)
        panel(6, 6, 145, 28, Ink.body, radius: 6, border: Ink.accent)
        place(field, 12, 11, 133, 20)
        result.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        result.textColor = Ink.muted
        result.alignment = .center
        result.setAccessibilityLabel("Find matches")
        place(result, 154, 12, 90, 17)
    }

    required init?(coder: NSCoder) { fatalError("Programmatic Find bar") }
}
