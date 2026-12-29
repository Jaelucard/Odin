import AppKit

@MainActor
final class ProductDivider: ProductBoard {
    var moved: ((CGFloat) -> Void)?
    override var acceptsFirstResponder: Bool { true }
    override func becomeFirstResponder() -> Bool { paint(Ink.mint); return true }
    override func resignFirstResponder() -> Bool { paint(Ink.tile); return true }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .resizeLeftRight) }
    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        if event.clickCount == 2 { centre() }
    }
    override func mouseDragged(with event: NSEvent) {
        guard let parent = superview else { return }
        moved?(parent.convert(event.locationInWindow, from: nil).x - frame.width / 2)
    }
    override func keyDown(with event: NSEvent) {
        switch event.keyCode {
        case 123: moved?(frame.minX - 24)
        case 124: moved?(frame.minX + 24)
        case 36, 76: centre()
        default: super.keyDown(with: event)
        }
    }
    func centre() { if let parent = superview { moved?((parent.bounds.width - frame.width) / 2) } }
    override func accessibilityPerformIncrement() -> Bool { moved?(frame.minX + 24); return true }
    override func accessibilityPerformDecrement() -> Bool { moved?(frame.minX - 24); return true }
}

@MainActor
final class ProductHost: ProductBoard {
    let header = ProductBoard()
    let body = ProductBoard()
    let status = ProductBoard()
    let field = ProductField("Pane address")
    weak var surface: NSView?
    weak var firstControl: NSView?
    var generation: UInt64?
    var renderedScreen: ProductScreen?
    var headerSignature = ""

    override init(frame: NSRect) {
        super.init(frame: frame)
        addSubview(header)
        addSubview(body)
        addSubview(status)
        body.wantsLayer = true
        body.layer?.masksToBounds = true
        setAccessibilityRole(.group)
        setAccessibilityElement(true)
    }
    required init?(coder: NSCoder) { fatalError("Programmatic host") }
}

@MainActor
extension ProductWindowController {
    func showPages(_ layout: ProductLayout) {
        let displayed = state.visible
        let activeKeys = Set(displayed.map(\.key))
        for key in Array(hosts.keys) where !activeKeys.contains(key) {
            if let host = hosts.removeValue(forKey: key) {
                host.surface?.removeFromSuperview()
                host.removeFromSuperview()
            }
            resizeLedger[key] = nil
        }
        let split = state.currentTab?.split == true
        let width = deck.bounds.width
        let height = deck.bounds.height
        if split && !layout.collapsed {
            let left = CGFloat(layout.left)
            deck.place(divider, left, 0, CGFloat(ProductLayout.divider), height)
            divider.paint(window?.firstResponder === divider ? Ink.mint : Ink.tile)
            divider.setAccessibilityElement(true)
            divider.setAccessibilityRole(.slider)
            divider.setAccessibilityLabel("Resize panes. Use left and right arrows. Return centres the divider.")
            divider.setAccessibilityValue(NSNumber(value: Int(100 * left / max(1, width - 10))))
            divider.toolTip = "Drag or use arrow keys. Double-click or press Return to centre."
            if divider.subviews.isEmpty {
                let grip = divider.panel(3, height / 2 - 18, 4, 36, Ink.muted, radius: 2)
                grip.setAccessibilityElement(false)
            } else { divider.subviews[0].frame.origin.y = height / 2 - 18 }
        } else { divider.removeFromSuperview() }

        for (index, page) in displayed.enumerated() {
            let host = hosts[page.key] ?? ProductHost(frame: .zero)
            hosts[page.key] = host
            let left = index == 0
            let w = left ? CGFloat(layout.left) : CGFloat(layout.right)
            let x = left ? 0 : width - w
            let active = page === state.current
            deck.place(host, x, 0, w, height)
            host.setAccessibilityLabel(split ? "\(active ? "Active" : "Inactive") pane, \(page.title)" : page.title)
            let heading: CGFloat = split ? 34 : 0
            host.place(host.header, 0, 0, w, heading)
            host.header.isHidden = !split
            if split { paneHeader(host, page, active: active, collapsed: layout.collapsed) }
            let warning = page.load == .ready && page.failure != nil
            let warningHeight: CGFloat = warning ? 40 : 0
            host.status.isHidden = !warning
            if warning {
                host.place(host.status, 0, heading, w, warningHeight)
                host.status.clearContents()
                host.status.paint(Ink.tile)
                host.status.text("Still saved · Content unconfirmed", 12, 0, w - 162, 40, size: 12, color: Ink.amber)
                host.status.button("Retry", x: w - 143, y: 6, w: 60, color: Ink.deep, fill: Ink.mint) { [weak self] in
                    self?.state.select(page.key)
                    self?.state.retry(page)
                    self?.refresh(.page)
                }
                host.status.button("Details", x: w - 78, y: 6, w: 70, fill: Ink.bar) { [weak self] in self?.diagnostics(page) }
            }
            host.place(host.body, 0, heading + warningHeight, w, height - heading - warningHeight)
            if host.renderedScreen != page.screen {
                host.body.clearContents()
                host.renderedScreen = page.screen
            }
            switch page.screen {
            case .web: mount(page, on: host)
            case .dashboard: dashboard(host)
            case .library: buildLibrary(in: host.body, side: false); host.firstControl = libraryFilter
            case .history: historyPage(host)
            case .settings: settingsPage(host)
            }
        }
    }

    private func paneHeader(_ host: ProductHost, _ page: ProductPage, active: Bool, collapsed: Bool) {
        let row = host.header
        let w = row.bounds.width
        let dual = prefs.separateAddresses && !collapsed
        let key = "\(page.key.tab):\(w):\(active):\(dual):\(collapsed):\(page.title):\(page.url)"
        if host.headerSignature == key { return }
        host.headerSignature = key
        row.paint(active ? Ink.forest : Ink.panel, border: active ? Ink.mint : nil)
        for view in row.subviews where !dual || view !== host.field { view.removeFromSuperview() }
        let right: CGFloat = collapsed ? 135 : 39
        let choose = { [weak self] in self?.select(page.key) }
        if dual {
            row.place(host.field, 10, 8, w - 110, 22)
            host.field.setAccessibilityLabel("Address for \(page.title)")
            if host.field.currentEditor() == nil { host.field.stringValue = page.url }
            host.field.toolTip = page.url
            host.field.onFocus = { [weak self] in
                guard let self = self, self.state.current !== page else { return }
                self.state.select(page.key)
                self.refresh()
            }
            host.field.submit = { [weak self] draft in
                self?.state.select(page.key)
                self?.submitAddress(draft)
            }
            host.field.escape = { [weak self, weak host] in
                host?.field.stringValue = page.url
                self?.focusPage()
            }
        } else {
            row.button(" \(page.title)", icon: page.symbol, help: "\(active ? "Active" : "Focus") pane, \(page.title), \(page.url)",
                       x: 7, y: 3, w: w - right - 95, left: true) { choose() }
        }
        row.button(active ? "Active" : (dual ? "Focus" : page.host), help: "Focus \(page.title)", x: w - right - 86,
                   y: 4, w: 82, h: 26, color: active ? Ink.mint : Ink.muted, size: 11) { choose() }
        if collapsed {
            row.button("Switch", icon: "arrow.left.arrow.right", x: w - 131, y: 3, w: 92, fill: Ink.bar) { [weak self] in
                self?.perform(.switchPane)
            }
        }
        row.icon("xmark", "Close \(page.title) pane", w - 33, 3) { [weak self] in self?.closePage(page) }
    }

    private func mount(_ page: ProductPage, on host: ProductHost) {
        let body = host.body
        let width = body.bounds.width
        let height = body.bounds.height
        guard page.load == .ready || page.load == .loading else {
            host.generation = nil
            statusPage(host, page, unloaded: page.load == .unloaded)
            return
        }
        // The controller never asks for an inactive, hidden or unloaded preview.
        // Reuse the same NSView across toolbar changes, focus switches and resizes.
        let existing = host.generation == page.generation ? host.surface : nil
        guard let view = existing ?? engine.surface(for: page.key) else {
            if page.load == .loading {
                body.clearContents()
                body.text("Opening \(page.host)…", 20, height / 2 - 16, width - 40, 32, color: Ink.muted, align: .center)
            } else {
                statusPage(host, page, unloaded: false, missingSurface: true)
            }
            return
        }
        if view.frame != body.bounds { view.frame = body.bounds }
        view.autoresizingMask = [.width, .height]
        if view.superview !== body {
            body.clearContents()
            body.addSubview(view)
            host.surface = view
            resizeLedger[page.key] = nil
        }
        host.generation = page.generation
        if resizeLedger[page.key] != body.bounds.size && width > 0 && height > 0 {
            resizeLedger[page.key] = body.bounds.size
            engine.send(PageCommand(kind: .resize, key: page.key, generation: page.generation))
        }
    }

    private func statusPage(_ host: ProductHost, _ page: ProductPage, unloaded: Bool, missingSurface: Bool = false) {
        let body = host.body
        body.clearContents()
        host.surface = nil
        let w = body.bounds.width
        let y = max(12, (body.bounds.height - 200) / 2)
        body.text(page.addressOnly ? "Saved address" :
                  (unloaded ? "Unloaded" : (missingSurface ? "Page view unavailable" : "This page didn’t load")),
                  14, y, w - 28, 36, size: w > 500 ? 25 : 20, weight: .semibold, align: .center)
        let location = body.text(page.url, 18, y + 43, w - 36, 24, color: Ink.muted, align: .center)
        location.isSelectable = true
        let reason = page.savedID != nil ? "Your saved page is still in the library." :
            (unloaded ? "Reload this page when you need it." : (page.failure ?? "The engine did not provide a view."))
        body.text(reason, 24, y + 78, w - 48, 50, color: Ink.muted, align: .center, wrap: true)
        let retry = page.addressOnly ? "Review address" :
            (unloaded ? "Reload" : (state.simulated ? "Retry simulation" : "Retry in Servo"))
        host.firstControl = body.button(retry, x: w / 2 - 145, y: y + 132, w: 138, h: 34, color: Ink.deep, fill: Ink.mint) { [weak self] in
            guard let self = self else { return }
            self.state.select(page.key)
            if page.addressOnly {
                // Deliberately require an explicit address submission on a new
                // tab. An unverified request must never be replayed by Retry.
                guard self.state.current === page, self.state.newTab() != nil else { return }
                self.refresh(.address)
                if let editor = self.address.currentEditor() as? NSTextView {
                    editor.insertText(page.url, replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
                    editor.selectAll(nil)
                }
                return
            }
            if !unloaded { self.state.retry(page) }
            self.refresh(.page)
        }
        body.button("Local diagnostics", x: w / 2 + 7, y: y + 132, w: 138, h: 34, fill: Ink.tile) { [weak self] in
            self?.diagnostics(page)
        }
    }

    func diagnostics(_ page: ProductPage) {
        guard page.key.profile == state.profile else { return }
        let mode = state.simulated ? "Simulation" : "Servo"
        message("Local diagnostics", "\(mode) · \(page.load.rawValue) · generation \(page.generation)\n\(page.url)\n\n" +
                (page.failure ?? "No diagnostic was supplied by the engine.") + "\n\nNothing is sent from this window.")
    }
}
