import AppKit

@MainActor
private final class MinimalWindow: NSWindow {
    weak var controls: MinimalWindowController?
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        controls?.shortcut(event) == true || super.performKeyEquivalent(with: event)
    }
}

@MainActor
final class MinimalWindowController: NSWindowController {
    private final class Tab {
        let key: PageKey
        var generation: UInt64 = 0
        var address: String
        var title = ""
        var status = "Loading…"
        var unloaded = false
        var loading = false
        var retry: PageCommand.Kind?

        init(key: PageKey, address: String) {
            self.key = key
            self.address = address
        }

        func command(_ kind: PageCommand.Kind, url: String? = nil) -> PageCommand {
            PageCommand(kind: kind, key: key, generation: generation, url: url)
        }
    }

    private let engine: BrowserEngine
    private var tabs: [Tab] = []
    private var active: Tab?
    private let picker = NSPopUpButton(frame: .zero, pullsDown: false)
    private let address = NSTextField()
    private let status = NSTextField(labelWithString: "")
    private let content = NSView()
    private let retry = NSButton()
    private weak var mounted: NSView?

    init(engine: BrowserEngine) {
        self.engine = engine
        let window = MinimalWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1200, height: 800),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false
        )
        super.init(window: window)
        window.controls = self
        window.title = "Odin · Minimal"
        window.appearance = NSAppearance(named: .darkAqua)
        window.minSize = NSSize(width: 640, height: 360)
        window.isReleasedWhenClosed = false
        window.center()
        buildChrome(in: window)
        engine.onEvent = { [weak self] in self?.receive($0) }
        let args = CommandLine.arguments
        guard !args.contains("--bench") else {
            status.stringValue = "Waiting for the fixture driver"
            return
        }
        let urls = args.indices.compactMap { index -> String? in
            guard args[index] == "--url", index + 1 < args.count else { return nil }
            return args[index + 1]
        }
        for url in urls.isEmpty ? ["about:blank"] : urls {
            open(key: newKey(), url: url, select: tabs.isEmpty)
        }
        if urls.isEmpty { focusAddress() }
    }

    required init?(coder: NSCoder) { nil }

    private func buildChrome(in window: NSWindow) {
        let root = NSView()
        root.wantsLayer = true
        root.layer?.backgroundColor = NSColor(calibratedWhite: 0.13, alpha: 1).cgColor
        window.contentView = root
        func button(_ title: String, _ selector: Selector) -> NSButton {
            let button = NSButton(title: title, target: self, action: selector)
            button.bezelStyle = .rounded
            button.setAccessibilityLabel(title)
            return button
        }
        picker.target = self
        picker.action = #selector(pick)
        picker.setAccessibilityLabel("Select tab")
        picker.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        picker.widthAnchor.constraint(equalToConstant: 168).isActive = true
        address.placeholderString = "Enter an address"
        address.setAccessibilityLabel("Page address")
        address.target = self
        address.action = #selector(visit)
        address.cell?.isScrollable = true
        address.cell?.wraps = false
        address.cell?.usesSingleLineMode = true
        address.setContentHuggingPriority(.defaultLow, for: .horizontal)
        address.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let navigation = NSStackView(views: [
            button("Back", #selector(back)), button("Forward", #selector(forward)),
            button("Reload", #selector(reload)), address, picker,
            button("New", #selector(newTab)), button("Close", #selector(closeTab))
        ])
        navigation.orientation = .horizontal
        navigation.alignment = .centerY
        navigation.spacing = 6
        status.lineBreakMode = .byTruncatingMiddle
        status.font = .systemFont(ofSize: 12)
        status.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        status.setContentHuggingPriority(.defaultLow, for: .horizontal)
        retry.title = "Retry in Servo"
        retry.target = self
        retry.action = #selector(retryPage)
        retry.bezelStyle = .rounded
        retry.isHidden = true
        let footer = NSStackView(views: [status, retry])
        footer.orientation = .horizontal
        footer.alignment = .centerY
        for view in [navigation, content, footer] {
            view.translatesAutoresizingMaskIntoConstraints = false
            root.addSubview(view)
        }
        NSLayoutConstraint.activate([
            navigation.topAnchor.constraint(equalTo: root.topAnchor, constant: 8),
            navigation.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 10),
            navigation.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -10),
            content.topAnchor.constraint(equalTo: navigation.bottomAnchor, constant: 8),
            content.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            content.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            content.bottomAnchor.constraint(equalTo: footer.topAnchor),
            footer.leadingAnchor.constraint(equalTo: navigation.leadingAnchor),
            footer.trailingAnchor.constraint(equalTo: navigation.trailingAnchor),
            footer.heightAnchor.constraint(equalToConstant: 30),
            footer.bottomAnchor.constraint(equalTo: root.bottomAnchor)
        ])
        root.layoutSubtreeIfNeeded()
    }

    private func newKey() -> PageKey {
        PageKey(profile: "test", tab: UUID().uuidString)
    }

    func benchOpen(key: PageKey, url: String) { open(key: key, url: url, select: true) }

    func benchAction(key: PageKey, kind: PageCommand.Kind) -> Bool {
        guard let active, active.key == key, !active.loading else { return false }
        switch kind {
        case .back: back()
        case .forward: forward()
        case .reload: reload()
        case .close: closeTab()
        case .restore where active.retry == .restore: retryPage()
        default: return false
        }
        return true
    }

    private func open(key: PageKey, url: String, select: Bool) {
        guard !tabs.contains(where: { $0.key == key }) else { return }
        let tab = Tab(key: key, address: url)
        tabs.append(tab)
        navigate(tab, .open, url: url)
        if select { benchSelect(key: key) } else { refreshPicker() }
    }

    func benchSelect(key: PageKey) {
        guard let tab = tabs.first(where: { $0.key == key }) else { return }
        if let old = active, old !== tab, engine.surface(for: old.key) != nil {
            engine.send(old.command(.hide))
        }
        active = tab
        if tab.unloaded && !tab.loading { navigate(tab, .restore, url: tab.address) }
        mount(tab)
        if engine.surface(for: key) != nil { engine.send(tab.command(.select)) }
        refresh(tab, forceAddress: true)
    }

    private func mount(_ tab: Tab) {
        let surface = engine.surface(for: tab.key)
        guard mounted !== surface else { return }
        mounted?.removeFromSuperview()
        mounted = surface
        guard let surface else { return }
        surface.translatesAutoresizingMaskIntoConstraints = true
        surface.autoresizingMask = [.width, .height]
        surface.frame = content.bounds
        content.addSubview(surface)
    }

    private func navigate(_ tab: Tab, _ kind: PageCommand.Kind, url: String? = nil) {
        tab.generation += 1
        tab.loading = true
        tab.retry = nil
        tab.status = "Loading…"
        if let url { tab.address = url }
        engine.send(tab.command(kind, url: url))
        if tab === active { refresh(tab) }
    }

    private func receive(_ event: PageEvent) {
        let command = event.command
        guard let tab = tabs.first(where: { $0.key == command.key }),
              tab.generation == command.generation else { return }
        switch command.kind {
        case .unload:
            guard event.outcome == .succeeded else { return }
            tab.unloaded = true
            tab.loading = false
            tab.status = "Saved · Reloads on selection"
        case .open, .navigate, .restore, .back, .forward, .reload:
            switch event.outcome {
            case .started:
                tab.loading = true
            case .updated, .succeeded:
                // Preserve a failed restore's original target, including
                // through a redirect to a sign-in or error page.
                if command.kind != .restore || event.outcome == .succeeded || !tab.unloaded {
                    if let url = event.url { tab.address = url }
                    if let title = event.title { tab.title = title }
                }
                if event.outcome == .succeeded {
                    tab.loading = false
                    tab.unloaded = false
                    tab.status = "Ready"
                    tab.retry = nil
                }
            case .failed, .unsupported:
                tab.loading = false
                tab.status = event.detail ?? "Navigation failed."
                if event.outcome == .unsupported, let address = event.url {
                    tab.address = address
                    tab.title = event.title ?? address
                    tab.retry = nil
                    tab.unloaded = false
                    break
                }
                switch command.kind {
                case .restore: tab.retry = .restore
                case .open, .navigate: tab.retry = .navigate
                case .reload: tab.retry = .reload
                default: tab.retry = nil
                }
            }
        default: return
        }
        if tab === active {
            mount(tab)
            refresh(tab)
        } else {
            refreshPicker()
        }
    }

    private func refreshPicker() {
        picker.removeAllItems()
        for (index, tab) in tabs.enumerated() {
            let name = tab.title.isEmpty ? tab.address : tab.title
            let state = tab.unloaded ? " · Saved" : ""
            picker.addItem(withTitle: "\(index + 1)  \(name)\(state)")
        }
        if let active, let index = tabs.firstIndex(where: { $0 === active }) {
            picker.selectItem(at: index)
        }
    }

    private func refresh(_ tab: Tab, forceAddress: Bool = false) {
        if forceAddress || address.currentEditor() == nil { address.stringValue = tab.address }
        status.stringValue = tab.status
        status.toolTip = tab.status
        status.textColor = tab.retry == nil ? .systemMint : .systemOrange
        retry.isHidden = tab.retry == nil
        window?.title = tab.title.isEmpty ? "Odin · Minimal" : "\(tab.title) · Odin"
        refreshPicker()
    }

    @objc private func pick() {
        let index = picker.indexOfSelectedItem
        if tabs.indices.contains(index) { benchSelect(key: tabs[index].key) }
    }

    @objc private func newTab() {
        open(key: newKey(), url: "about:blank", select: true)
        focusAddress()
    }

    @objc private func closeTab() {
        guard let active, let index = tabs.firstIndex(where: { $0 === active }) else { return }
        engine.send(active.command(.close))
        tabs.remove(at: index)
        self.active = nil
        if tabs.isEmpty {
            mounted?.removeFromSuperview()
            mounted = nil
            if CommandLine.arguments.contains("--bench") {
                refreshPicker()
                address.stringValue = ""
                status.stringValue = "No open pages"
                retry.isHidden = true
            } else { newTab() }
        } else { benchSelect(key: tabs[min(index, tabs.count - 1)].key) }
    }

    private func focusAddress() {
        window?.makeFirstResponder(address)
        address.selectText(nil)
    }

    @objc private func visit() {
        guard let active else { return }
        var value = address.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !value.isEmpty else { return }
        if !value.contains("://") && value != "about:blank" { value = "https://" + value }
        navigate(active, .navigate, url: value)
        benchSelect(key: active.key)
    }

    @objc private func back() { if let active, !active.loading { navigate(active, .back) } }
    @objc private func forward() { if let active, !active.loading { navigate(active, .forward) } }
    @objc private func reload() { if let active, !active.loading { navigate(active, .reload) } }
    @objc private func retryPage() {
        guard let active, let kind = active.retry else { return }
        navigate(active, kind, url: kind == .reload ? nil : active.address)
        benchSelect(key: active.key)
    }

    fileprivate func shortcut(_ event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection([.command, .shift, .option, .control])
        if event.keyCode == 48, flags == [.control] || flags == [.control, .shift],
           let active, let index = tabs.firstIndex(where: { $0 === active }) {
            let offset = flags.contains(.shift) ? -1 : 1
            benchSelect(key: tabs[(index + tabs.count + offset) % tabs.count].key)
            return true
        }
        guard flags == [.command], let key = event.charactersIgnoringModifiers?.lowercased() else {
            return false
        }
        switch key {
        case "l": focusAddress()
        case "t": newTab()
        case "w": closeTab()
        case "r": reload()
        case "[": back()
        case "]": forward()
        default:
            guard let n = Int(key), (1...9).contains(n), n <= tabs.count else { return false }
            benchSelect(key: tabs[n - 1].key)
        }
        return true
    }
}
