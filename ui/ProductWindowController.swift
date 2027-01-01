import AppKit

@MainActor
final class ProductWindow: NSWindow {
    weak var product: ProductWindowController?
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if product?.shortcut(event) == true { return true }
        return super.performKeyEquivalent(with: event)
    }
    override func sendEvent(_ event: NSEvent) {
        if [.leftMouseDown, .rightMouseDown, .otherMouseDown].contains(event.type) { product?.willClick(event) }
        if event.type == .keyDown {
            if product?.pageTools?.handleKey(event) == true || product?.localKey(event) == true { return }
        }
        super.sendEvent(event)
    }
}

@MainActor
final class ProductWindowController: NSWindowController, NSWindowDelegate {
    enum Focus { case address, page, preserve }
    let engine: BrowserEngine
    let state: ProductSession
    var simulation: SimulatedBrowserEngine? { engine as? SimulatedBrowserEngine }
    var sessionChanged: (() -> Void)?
    var beforeClose: (() -> Void)?
    var confirmCloseSession: (() -> Bool)?
    var confirmArchive: ((PageKey, UInt64, String) throws -> Bool)? {
        get { state.confirmArchive }
        set { state.confirmArchive = newValue }
    }
    var confirmReopen: ((PageKey, UInt64, String) -> Bool)? {
        get { state.confirmReopen }
        set { state.confirmReopen = newValue }
    }
    var onKeepChange: ((PageKey, UInt64, String) -> Bool)? {
        get { state.onKeepChange }
        set { state.onKeepChange = newValue }
    }
    var prefs: ProductPreferences {
        get { state.preferences }
        set { state.preferences = newValue }
    }
    var profilePreferences = [String: ProductPreferences]()
    let board = ProductBoard()
    let stripRow = ProductBoard()
    let tabRow = ProductBoard()
    let toolbar = ProductBoard()
    let tools = ProductBoard()
    let addressBox = ProductBoard()
    let address = ProductField("Search or enter an address")
    let sidebar = ProductBoard()
    let deck = ProductBoard()
    let divider = ProductDivider()
    let noticeBar = ProductBoard()
    let activity = ProductBoard()
    let libraryFilter = ProductField("Find pages, folders and tags")
    let sidebarFilter = ProductField("Search library")
    var addressKey: PageKey?
    var hosts: [PageKey: ProductHost] = [:]
    var tabLane: ProductScroll?
    var laneOwner: ProductWorkspace?
    var stripLane: ProductScroll?
    var groupsByColor: [String: Int] = [:]
    var tabTargets = [UUID: NSView]()
    var tabFrameKey = ""
    var previousProfile = ""
    var previousTab: UUID?
    var previousPrimary: PageKey?
    var pageFocusRequest: PageKey?
    var orderedWindow = false
    var pendingFocus = Focus.preserve
    var isUpdating = false
    var needsUpdate = false
    var needsSessionChange = false
    var isClosing = false
    var warnBeforeDiscardingEdits = false
    var childrenWindows = [UUID: ProductWindowController]()
    var closed: (() -> Void)?
    var noticeID: UUID?
    var popover: NSPopover?
    var switcher: ProductSwitcher?
    var pageTools: ProductPageTools?
    var libraryOrder = LibraryOrder.frequency
    var librarySection = LibrarySection.later
    var libraryQuery = ""
    var sidebarQuery = ""
    var libraryGrid = false
    var settingsSection = "Appearance"
    var resizeLedger = [PageKey: NSSize]()
    var simulationSeeded = false
    var lastSize = NSSize.zero
    var smokeRequested = false

    convenience init(engine: BrowserEngine) {
        self.init(engine: engine, libraryStore: nil)
    }

    init(engine: BrowserEngine, libraryStore: ProductLibraryStore?, privateMode: Bool = false, benchmark: Bool? = nil) {
        let args = CommandLine.arguments
        let bench = benchmark ?? args.contains("--bench")
        let simulated = engine is SimulatedBrowserEngine
        let store = (bench || privateMode) ? nil : (libraryStore ?? ProductFileLibrary.testLibrary(simulated: simulated))
        self.engine = engine
        self.state = ProductSession(simulated: simulated, isPrivate: privateMode, benchmark: bench, libraryStore: store)
        let native = ProductWindow(contentRect: NSRect(x: 0, y: 0, width: 1120, height: 698),
                                   styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                                   backing: .buffered, defer: false)
        super.init(window: native)
        native.product = self
        native.delegate = self
        native.isReleasedWhenClosed = false
        native.titlebarAppearsTransparent = true
        native.titleVisibility = .hidden
        native.titlebarSeparatorStyle = .none
        native.tabbingMode = .disallowed
        native.acceptsMouseMovedEvents = true
        native.appearance = NSAppearance(named: .darkAqua)
        native.backgroundColor = Ink.strip
        native.contentMinSize = NSSize(width: 540, height: 390)
        native.contentView = board
        native.center()
        native.isRestorable = false
        board.paint(Ink.body)
        for row in [stripRow, tabRow, toolbar, deck, sidebar, activity, noticeBar] { board.addSubview(row) }
        for row in [stripRow, tabRow, toolbar] { row.dragWindow = true }
        toolbar.addSubview(tools)
        toolbar.addSubview(addressBox)
        addressBox.addSubview(address)
        sidebar.paint(Ink.panel, border: Ink.edge)
        deck.setAccessibilityLabel("Pages")
        tabRow.setAccessibilityLabel("Tabs")
        toolbar.setAccessibilityLabel("Browser controls")
        stripRow.setAccessibilityLabel("Workspaces")
        sidebar.setAccessibilityLabel("Library sidebar")
        native.initialFirstResponder = address
        wireControls()
        engine.onEvent = { [weak self] event in
            guard let self = self, !self.isClosing else { return }
            // A keyboard or accessibility action can focus the peer without a mouse down.
            if !self.isUpdating, event.command.kind == .select, event.outcome == .succeeded,
               self.state.current?.key != event.command.key,
               self.state.visible.contains(where: { $0.key == event.command.key && $0.generation == event.command.generation }) {
                self.state.select(event.command.key)
                self.refresh()
                return
            }
            if self.state.receive(event) {
                if event.command.kind == .unload { self.resizeLedger[event.command.key] = nil }
                self.refresh()
            }
        }
        simulation?.draftChanged = { [weak self] key, dirty in
            guard let self = self, let page = self.state.locate(key)?.page else { return }
            if dirty { page.protections.insert("Unsaved draft") }
            else { page.protections.remove("Unsaved draft") }
            self.tabFrameKey = ""
        }
        if simulated && !bench && !privateMode {
            seedExamples()
            smokeRequested = args.contains("--ui-smoke")
        }
        if let error = state.libraryReadError { state.inform(error) }
        refresh(bench ? .preserve : .address)
    }

    required init?(coder: NSCoder) { fatalError("Programmatic window") }

    // Only the runner supplies these identities. Identical URLs still get independent pages.
    func benchOpen(key: PageKey, url: String) {
        guard state.benchmark, key.profile == "test", state.open(url, key: key, force: true) != nil else { return }
        refresh(.page)
    }

    func benchSelect(key: PageKey) {
        guard state.benchmark, key.profile == "test", state.locate(key) != nil else { return }
        state.select(key)
        refresh(.page)
    }

    func openExternalURL(_ url: URL) {
        guard !state.isPrivate && !state.benchmark else { return }
        state.externalLink(url.absoluteString)
        refresh(.page)
    }

    func windowDidBecomeKey(_ notification: Notification) {
        guard !orderedWindow else { return }
        orderedWindow = true
        if !state.benchmark && state.current?.screen == .dashboard { focusAddress() }
        if smokeRequested {
            smokeRequested = false
            DispatchQueue.main.async { [weak self] in self?.runNativeSmoke() }
        }
    }

    func windowDidResize(_ notification: Notification) {
        if board.bounds.size != lastSize { refresh() }
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard warnBeforeDiscardingEdits, !isClosing else { return true }
        if state.hasPossibleEdits &&
            !confirm("Close with possible unsaved edits?",
                     "Text entered in a page will be lost. Save your work on the page before closing.",
                     accept: "Close anyway") {
            return false
        }
        return confirmCloseSession?() ?? true
    }

    func chooseCloseOnSaveFailure(_ detail: String) -> SessionCloseChoice {
        let alert = NSAlert()
        alert.messageText = "Could not confirm saving your session"
        alert.informativeText = "\(detail)\n\nTry Again to retry saving, Stay Open to keep working, or Close Anyway to close without saving."
        let retry = alert.addButton(withTitle: "Try Again")
        retry.keyEquivalent = ""
        let stay = alert.addButton(withTitle: "Stay Open")
        stay.keyEquivalent = "\r"
        let close = alert.addButton(withTitle: "Close Anyway")
        close.keyEquivalent = ""
        switch alert.runModal() {
        case .alertFirstButtonReturn: return .retry
        case .alertThirdButtonReturn: return .closeAnyway
        default: return .stay
        }
    }

    func windowWillClose(_ notification: Notification) {
        beforeClose?()
        isClosing = true
        pageTools?.dismiss()
        pageTools = nil
        engine.onEvent = nil
        for page in state.workspaces.flatMap(\.pages) where page.generation > 0 {
            engine.send(PageCommand(kind: .close, key: page.key, generation: page.generation))
        }
        popover?.close()
        switcher = nil
        closed?()
    }

    func wireControls() {
        address.submit = { [weak self] text in self?.submitAddress(text) }
        address.escape = { [weak self] in self?.cancelAddress() }
        address.onFocus = { [weak self] in
            guard let self = self else { return }
            self.addressKey = self.state.current?.key
            if self.address.currentEditor() == nil { self.address.stringValue = self.state.current?.url ?? "" }
            self.addressBox.paint(Ink.body, radius: 8, border: Ink.accent, weight: 2)
        }
        address.onBlur = { [weak self] in
            self?.addressBox.paint(Ink.body, radius: 8, border: Ink.edge)
        }
        divider.moved = { [weak self] position in
            guard let self = self, let tab = self.state.currentTab, tab.split else { return }
            let usable = self.deck.bounds.width - CGFloat(ProductLayout.divider)
            guard usable >= 720 else { return }
            let ratio = Double(min(usable - 360, max(360, position)) / usable)
            self.state.workspace.apply(.init(op: "ratio", ratio: ratio))
            self.refresh()
        }
        libraryFilter.change = { [weak self] text in
            self?.libraryQuery = text
            self?.refresh()
        }
        sidebarFilter.change = { [weak self] text in
            self?.sidebarQuery = text
            self?.refresh()
        }
        libraryFilter.escape = { [weak self] in self?.clearLibrarySearch(side: false) }
        sidebarFilter.escape = { [weak self] in self?.clearLibrarySearch(side: true) }
    }

    func refresh(_ focus: Focus = .preserve, persist: Bool = true) {
        guard !isClosing else { return }
        if focus != .preserve { pendingFocus = focus }
        if persist { needsSessionChange = true }
        needsUpdate = true
        if isUpdating { return }
        isUpdating = true
        defer {
            isUpdating = false
            if needsSessionChange {
                needsSessionChange = false
                sessionChanged?()
            }
        }
        while needsUpdate {
            needsUpdate = false
            let width = board.bounds.width
            let height = board.bounds.height
            let profileChanged = previousProfile != state.profile
            if profileChanged {
                if !previousProfile.isEmpty {
                    profilePreferences[previousProfile] = prefs
                    prefs = profilePreferences[state.profile] ?? ProductPreferences()
                }
                previousProfile = state.profile
                dismissSwitcher(restore: false)
                popover?.close()
                libraryQuery = ""
                sidebarQuery = ""
                libraryFilter.stringValue = ""
                sidebarFilter.stringValue = ""
                librarySection = .later
                settingsSection = "Appearance"
                addressKey = nil
                tabFrameKey = ""
                noticeID = nil
            }
            let split = state.currentTab?.split == true
            let layout = ProductLayout(width: Double(width), split: split,
                                       ratio: state.currentTab?.ratio ?? 0.5, showLibrary: state.sidebar)
            state.compactSplit = layout.collapsed
            let commands = state.flushCommands()
            for command in commands {
                if command.kind == .close || command.kind == .hide { resizeLedger[command.key] = nil }
                engine.send(command)
            }
            if needsUpdate { continue }
            let changed = previousPrimary != state.current?.key
            let tabChanged = previousTab != state.currentTab?.id
            previousPrimary = state.current?.key
            previousTab = state.currentTab?.id
            if changed {
                pageFocusRequest = nil
                if address.currentEditor() != nil { window?.makeFirstResponder(nil) }
                addressKey = state.current?.key
                popover?.close()
            }
            let prefix = state.isPrivate ? "Private · " : ""
            let mode = state.simulated ? "Simulation" : "Test"
            window?.title = "\(prefix)\(state.current?.title ?? "Odin") · \(state.workspace.name) · \(mode) · Odin"
            let stripHeight: CGFloat = state.strip && !state.isPrivate ? 28 : 0
            let toolbarHeight = addressRowHeight(width: width)
            let top = stripHeight + 40 + toolbarHeight
            board.place(stripRow, 0, 0, width, stripHeight)
            stripRow.isHidden = stripHeight == 0
            board.place(tabRow, 0, stripHeight, width, 40)
            board.place(toolbar, 0, stripHeight + 40, width, toolbarHeight)
            board.place(deck, CGFloat(layout.sidebar), top, width - CGFloat(layout.sidebar), height - top)
            board.place(sidebar, 0, top, 320, height - top)
            sidebar.isHidden = !state.sidebar
            lastSize = board.bounds.size
            buildTabs(reveal: changed || tabChanged)
            buildToolbar()
            showPages(layout)
            updatePageTools()
            if state.sidebar { buildLibrary(in: sidebar, side: true) }
            else { sidebar.clearContents() }
            showNotice()
            if state.current?.load == .loading {
                board.place(activity, 0, top - 2, width * 0.38, 2)
                activity.paint(Ink.accent)
                activity.isHidden = false
            } else { activity.isHidden = true }
            switcher?.arrange()
            if pendingFocus != .preserve {
                let desired = pendingFocus
                pendingFocus = .preserve
                if desired == .address || state.current?.screen == .dashboard { focusAddress() }
                else { focusPage() }
            } else if let request = pageFocusRequest, request == state.current?.key, state.current?.load == .ready {
                focusPage()
            }
        }
    }

    func focusAddress() {
        pageFocusRequest = nil
        addressKey = state.current?.key
        address.stringValue = state.current?.url ?? ""
        window?.makeFirstResponder(address)
        address.selectText(nil)
        addressBox.paint(Ink.body, radius: 8, border: Ink.accent, weight: 2)
    }

    func cancelAddress() {
        window?.makeFirstResponder(nil)
        address.stringValue = state.current?.url ?? ""
        if state.current?.screen == .web { focusPage() }
        refresh()
    }

    func focusPage() {
        pageFocusRequest = nil
        guard let page = state.current, let host = hosts[page.key], switcher == nil else { return }
        if page.load == .loading { pageFocusRequest = page.key }
        if let surface = host.surface, page.load != .failed { window?.makeFirstResponder(surface) }
        else if let fallback = host.firstControl { window?.makeFirstResponder(fallback) }
        else { window?.makeFirstResponder(nil) }
    }

    func willClick(_ event: NSEvent) {
        pageTools?.pendingMenu = nil
        guard switcher == nil else { return }
        pageFocusRequest = nil
        let click = board.convert(event.locationInWindow, from: nil)
        if state.sidebar && sidebar.frame.contains(click) { return }
        if !noticeBar.isHidden && noticeBar.frame.contains(click) { return }
        guard state.currentTab?.split == true else { return }
        for (key, host) in hosts where key != state.current?.key {
            let point = host.convert(event.locationInWindow, from: nil)
            if host.bounds.contains(point), point.y >= host.header.frame.maxY {
                state.select(key)
                refresh(.page)
                return
            }
        }
    }

    func select(_ key: PageKey) {
        state.select(key)
        refresh(.page)
    }

    func switchTo(_ project: ProductWorkspace) {
        dismissSwitcher(restore: false)
        state.switchWorkspace(project)
        refresh(.page)
    }

    func closePage(_ page: ProductPage, entire: Bool = false) {
        guard let found = state.locate(page.key), page.key.profile == state.profile else { return }
        let collection = entire ? found.tab.pages : [page]
        if collection.contains(where: { !$0.protections.isEmpty }) &&
            !confirm("Close with protected work?", "This page may still contain a draft or an active task.", accept: "Close anyway") { return }
        state.close(page.key, entireTab: entire, remember: true)
        refresh(.page)
    }
}
