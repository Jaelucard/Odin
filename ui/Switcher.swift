import AppKit

@MainActor
extension ProductWindowController {
    func showSwitcher(overview: Bool) {
        guard switcher == nil else { return }
        popover?.close()
        let overlay = ProductSwitcher(owner: self, overview: overview)
        switcher = overlay
        overlay.present()
    }

    func dismissSwitcher(restore: Bool) {
        guard let overlay = switcher else { return }
        switcher = nil
        overlay.dismiss(restore: restore)
    }

    func useResult(_ destination: ProductResult.Destination) {
        dismissSwitcher(restore: false)
        switch destination {
        case .page(let key): select(key)
        case .entry(let id): reopenEntry(id)
        case .visit(let url): go(url)
        case .closed(let key): state.reopenClosed(key); refresh(.page)
        case .command(let action): perform(action)
        case .search(let query): webSearch(query, target: nil)
        }
    }
}

@MainActor
final class ProductSwitcher {
    unowned let owner: ProductWindowController
    let overview: Bool
    let curtain = ProductBoard()
    let card = ProductBoard()
    let input: ProductField
    let list = ProductBoard()
    let scroller = ProductScroll()
    let footer = ProductBoard()
    let controls = ProductBoard()
    private weak var prior: NSResponder?
    private weak var priorField: NSTextField?
    private var draft = ""
    private var range: NSRange?
    private var results = [ProductResult]()
    private var tabs = [ProductTab]()
    private var choices = [ProductButton]()
    private var preview = [PageKey: NSImage]()
    private var selected = 0
    private var columns = 1
    private var pageCount = 1
    private var pageSize = 6
    private var sectionWidth: CGFloat = 0
    private var lastSize = NSSize.zero
    private var grid: ProductOverview { owner.prefs.overview }

    init(owner: ProductWindowController, overview: Bool) {
        self.owner = owner
        self.overview = overview
        input = ProductField(overview ? "Search tabs or sites" : "Search or type a command", size: overview ? 14 : 17)
        prior = owner.window?.firstResponder
        if let editor = prior as? NSTextView, let field = editor.delegate as? NSTextField {
            priorField = field
            draft = field.stringValue
            range = editor.selectedRange()
        }
    }

    func present() {
        owner.pageFocusRequest = nil
        curtain.paint(NSColor.black.withAlphaComponent(Ink.contrast ? 0.82 : 0.53))
        curtain.onClick = { [weak self] in self?.owner.dismissSwitcher(restore: true) }
        owner.board.addSubview(curtain)
        curtain.addSubview(card)
        card.paint(overview ? Ink.body : Ink.panel, radius: overview ? 0 : 13, border: Ink.edge)
        card.setAccessibilityRole(.group)
        card.setAccessibilityLabel(overview ? "Tab overview" : "Commands")
        input.change = { [weak self] _ in self?.selected = 0; self?.reload() }
        input.submit = { [weak self] _ in self?.accept() }
        input.escape = { [weak self] in self?.owner.dismissSwitcher(restore: true) }
        input.move = { [weak self] delta in self?.move(delta) }
        scroller.hasVerticalScroller = true
        scroller.autohidesScrollers = true
        scroller.scrollerStyle = .overlay
        scroller.drawsBackground = false
        scroller.documentView = list
        card.addSubview(controls)
        card.addSubview(input)
        card.addSubview(scroller)
        card.addSubview(footer)
        arrange()
        owner.window?.makeFirstResponder(input)
    }

    func dismiss(restore: Bool) {
        curtain.removeFromSuperview()
        preview.removeAll()
        if restore {
            if let field = priorField, field.window === owner.window {
                owner.window?.makeFirstResponder(field)
                field.stringValue = draft
                if let editor = field.currentEditor() as? NSTextView, let range = range, NSMaxRange(range) <= (draft as NSString).length {
                    editor.string = draft
                    editor.setSelectedRange(range)
                }
            } else if let view = prior as? NSView, view.window === owner.window {
                owner.window?.makeFirstResponder(view)
            } else if owner.state.current?.screen == .dashboard { owner.focusAddress() }
            else { owner.focusPage() }
        }
    }

    func arrange() {
        let size = owner.board.bounds.size
        guard lastSize != size else { return }
        lastSize = size
        let y = overview ? owner.deck.frame.minY : 41
        owner.board.place(curtain, 0, y, size.width, size.height - y)
        let w = overview ? size.width : min(660, size.width - 38)
        let h = overview ? size.height - y : min(465, size.height - y - 24)
        let top = overview ? 0 : min(87, (curtain.bounds.height - h) * 0.34)
        curtain.place(card, (size.width - w) / 2, top, w, h)
        let headings: CGFloat = overview ? 72 : 60
        card.place(controls, 0, 0, w, headings)
        card.place(scroller, 12, headings, w - 24, h - headings - 44)
        card.place(footer, 0, h - 44, w, 44)
        sectionWidth = w - 24
        reload()
    }

    func key(_ event: NSEvent) -> Bool {
        if (input.currentEditor() as? NSTextView)?.hasMarkedText() == true { return false }
        let flags = event.modifierFlags.intersection([.command, .option, .control, .shift])
        if overview && flags == .command, let raw = event.charactersIgnoringModifiers,
           let number = Int(raw), ProductOverview.allCases.indices.contains(number - 1) {
            chooseLayout(ProductOverview.allCases[number - 1])
            return true
        }
        if flags == .command && event.charactersIgnoringModifiers == "w", overview, tabs.indices.contains(selected) {
            let tab = tabs[selected]
            owner.closePage(tab.active, entire: true)
            reload()
            return true
        }
        guard flags.isEmpty || flags == .shift else { return false }
        switch event.keyCode {
        case 125: move(overview ? columns : 1)
        case 126: move(overview ? -columns : -1)
        case 123, 124:
            guard overview && input.stringValue.isEmpty else { return false }
            move(event.keyCode == 123 ? -1 : 1)
        case 36, 76:
            if owner.window?.firstResponder is NSButton { return false }
            accept()
        case 121, 116: move((event.keyCode == 121 ? 1 : -1) * (overview ? pageSize : 5))
        case 48:
            // Keep Tab within this temporary surface. Arrow navigation never enters a live page.
            let targets: [NSView] = [input] + controls.subviews.compactMap { $0 as? NSButton } +
                footer.subviews.compactMap { $0 as? NSButton }
            let index = targets.firstIndex { $0 === owner.window?.firstResponder } ?? 0
            let jump = flags.contains(.shift) ? -1 : 1
            owner.window?.makeFirstResponder(targets[(index + jump + targets.count) % targets.count])
        default: return false
        }
        return true
    }

    private func move(_ delta: Int) {
        let count = overview ? tabs.count : results.count
        if count == 0 { return }
        let oldPage = selected / pageSize
        selected = min(count - 1, max(0, selected + delta))
        if overview && grid == .large && oldPage != selected / pageSize { reload() }
        else { highlight() }
        let message = overview ? tabs[selected].title : results[selected].title + ", " + results[selected].label
        NSAccessibility.post(element: input, notification: .announcementRequested,
                             userInfo: [.announcement: message, .priority: NSAccessibilityPriorityLevel.medium.rawValue])
    }

    private func accept() {
        if overview {
            guard tabs.indices.contains(selected) else { return }
            owner.useResult(.page(tabs[selected].active.key))
        } else {
            guard results.indices.contains(selected) else { return }
            owner.useResult(results[selected].destination)
        }
    }

    private func reload() {
        list.clearContents()
        controls.clearContents()
        footer.clearContents()
        choices.removeAll()
        if overview { buildOverview() } else { buildCommands() }
        let count = overview ? tabs.count : results.count
        if count == 0 {
            list.text(overview ? "No matching tabs" : "No local matches", 10, 24, sectionWidth - 20, 40,
                      color: Ink.muted, align: .center)
        }
        highlight()
    }

    private func highlight() {
        for choice in choices {
            let active = choice.tag == selected
            choice.layer?.borderColor = active ? Ink.accent.cgColor : NSColor.clear.cgColor
            choice.layer?.borderWidth = active ? 2 : 0
            choice.setAccessibilityValue(active ? "Selected" : "")
            if active { list.scrollToVisible(choice.frame.insetBy(dx: 0, dy: -4)) }
        }
    }

    private func makeChoice(_ index: Int, title: String, action: ProductResult.Destination, rect: NSRect) {
        let button = list.button("", help: title, x: rect.minX, y: rect.minY, w: rect.width, h: rect.height) { [weak self] in
            self?.owner.useResult(action)
        }
        button.tag = index
        if case .command(let command) = action {
            button.identifier = NSUserInterfaceItemIdentifier("odin.command.\(command.rawValue)")
        }
        choices.append(button)
    }

    private func buildCommands() {
        let w = card.bounds.width
        controls.icon("magnifyingglass", "Search commands", 12, 15, color: Ink.accent) { [weak self] in
            guard let self = self else { return }
            self.owner.window?.makeFirstResponder(self.input)
        }
        card.place(input, 46, 18, w - 236, 27)
        let all = owner.prefs.sources.count == ProductSource.allCases.count
        controls.button(all ? "All sources  ⌄" : "Sources  ⌄", x: w - 177, y: 15, w: 116, color: Ink.muted) { [weak self] in
            self?.sourceMenu()
        }
        controls.button("Esc", help: "Close commands", x: w - 53, y: 15, w: 41, fill: Ink.tile) { [weak self] in
            self?.owner.dismissSwitcher(restore: true)
        }
        controls.panel(0, 58, w, 1, Ink.edge)
        results = owner.state.palette(input.stringValue, preferences: owner.prefs)
        selected = min(selected, max(0, results.count - 1))
        var y: CGFloat = 7
        var previous: String?
        for (index, result) in results.enumerated() {
            let group: String
            if case .command = result.destination { group = "Pinned shortcuts" } else { group = "Recent tabs" }
            if input.stringValue.isEmpty && group != previous {
                list.text(group, 10, y, sectionWidth - 30, 25, size: 12, color: Ink.muted, weight: .semibold)
                y += 28
                previous = group
            }
            let row = list.panel(1, y, sectionWidth - 6, 42, Ink.tile.withAlphaComponent(0.46), radius: 7)
            let symbol = NSImageView()
            symbol.image = Ink.symbol(result.icon, size: 16)
            symbol.contentTintColor = Ink.accent
            row.place(symbol, 12, 10, 21, 21)
            row.text(result.title, 44, 0, sectionWidth - 222, 42, size: 14, weight: .medium)
            row.text(result.label, sectionWidth - 169, 0, 145, 42, size: 12, color: Ink.muted, align: .right)
            makeChoice(index, title: result.title + ", " + result.label, action: result.destination, rect: row.frame)
            y += 46
        }
        list.frame = NSRect(x: 0, y: 0, width: sectionWidth, height: max(96, y + 5))
        footer.panel(0, 0, w, 1, Ink.edge)
        footer.text("↑ ↓  Navigate      Return to select", 17, 3, w - 173, 38, size: 12, color: Ink.muted)
        footer.button("Customise", icon: "slider.horizontal.3", x: w - 134, y: 8, w: 118, color: Ink.accent) { [weak self] in
            guard let self = self else { return }
            self.owner.settingsSection = "Commands"
            self.owner.useResult(.command(.settings))
        }
    }

    private func sourceMenu() {
        let menu = NSMenu()
        for source in ProductSource.allCases {
            menu.choice(source.rawValue, checked: owner.prefs.sources.contains(source)) { [weak self] in
                guard let self = self else { return }
                if self.owner.prefs.sources.remove(source) == nil { self.owner.prefs.sources.insert(source) }
                self.selected = 0
                self.reload()
            }
        }
        menu.popUp(positioning: nil, at: NSPoint(x: controls.bounds.width - 181, y: 49), in: controls)
    }

    private func chooseLayout(_ layout: ProductOverview) {
        owner.prefs.overview = layout
        selected = 0
        scroller.go()
        reload()
    }

    private func buildOverview() {
        let w = card.bounds.width
        let compact = w < 775
        let leading: CGFloat = compact ? 20 : 208
        if !compact { controls.text("Tab overview", 21, 16, 183, 39, size: 22, weight: .semibold) }
        let fieldWidth = min(380, w - leading - 219)
        controls.panel(leading, 18, fieldWidth, 34, Ink.panel, radius: 8, border: Ink.edge)
        card.place(input, leading + 11, 25, fieldWidth - 22, 22)
        controls.button(grid.rawValue + "  ⌄", x: w - 204, y: 19, w: 148, h: 32, color: Ink.accent,
                        fill: Ink.selected) { [weak self] in
            guard let self = self else { return }
            let menu = NSMenu()
            for (index, layout) in ProductOverview.allCases.enumerated() {
                menu.choice("\(layout.rawValue)    ⌘\(index + 1)", checked: self.grid == layout) { [weak self] in self?.chooseLayout(layout) }
            }
            menu.popUp(positioning: nil, at: NSPoint(x: w - 205, y: 56), in: self.controls)
        }
        controls.icon("xmark", "Close overview", w - 44, 21) { [weak self] in self?.owner.dismissSwitcher(restore: true) }
        tabs = owner.state.overviewTabs(input.stringValue, layout: grid)
        selected = min(selected, max(0, tabs.count - 1))
        columns = max(1, min(grid == .large ? 3 : 5, Int(sectionWidth / (grid == .large ? 265 : 205))))
        pageSize = columns * 2
        pageCount = max(1, (tabs.count + pageSize - 1) / pageSize)
        let start = grid == .large ? selected / pageSize * pageSize : 0
        let end = grid == .large ? min(tabs.count, start + pageSize) : tabs.count
        let tileWidth = floor((sectionWidth - 10) / CGFloat(columns)) - 9
        var y: CGFloat = 4
        var column = 0
        var lastHost = ""
        if grid == .recent && !tabs.isEmpty {
            list.text("Recently used", 10, 0, sectionWidth - 30, 26, size: 14, weight: .semibold)
            y += 29
        }
        for index in start..<end {
            let tab = tabs[index]
            let page = tab.active
            let large = grid == .large || (grid == .recent && index < columns)
            if grid == .recent && index == columns {
                list.text("Other tabs", 10, y + 4, sectionWidth - 20, 28, size: 14, weight: .semibold)
                y += 38
            }
            if grid == .sites && page.host != lastHost {
                if column > 0 { y += 50; column = 0 }
                lastHost = page.host
                list.text(lastHost, 10, y, sectionWidth - 20, 31, size: 13, color: Ink.accent, weight: .semibold)
                y += 34
            }
            let h: CGFloat = large ? (grid == .large ? 187 : 144) : 41
            let x = 6 + CGFloat(column) * (tileWidth + 9)
            let box = list.panel(x, y, tileWidth, h, Ink.panel, radius: 8, border: Ink.edge)
            box.layer?.masksToBounds = true
            if large { previewCard(page, in: box, width: tileWidth, height: h - 39) }
            box.text(tab.title, 11, h - 37, tileWidth - 48, 34, size: 12.5, weight: .medium)
            let indicator = NSImageView()
            indicator.image = Ink.symbol(tab.split ? "rectangle.split.2x1" : page.symbol)
            indicator.contentTintColor = page.load == .unloaded ? Ink.blue : Ink.accent
            box.place(indicator, tileWidth - 30, h - 29, 18, 18)
            makeChoice(index, title: "\(tab.title), \(page.load.rawValue)", action: .page(page.key), rect: box.frame)
            choices.last?.context = { [weak self] in self?.owner.tabMenu(tab) ?? NSMenu() }
            column += 1
            if column == columns || index == end - 1 { y += h + 9; column = 0 }
        }
        list.frame = NSRect(x: 0, y: 0, width: sectionWidth, height: max(96, y + 8))
        let unloaded = tabs.filter { $0.active.load == .unloaded }.count
        let project = owner.state.workspace
        let info = "\(project.name) · \(owner.state.name(of: project.profile))   /   \(productTabCount(tabs.count)) · \(unloaded) unloaded"
        footer.panel(0, 0, w, 1, Ink.edge)
        footer.text(info, 20, 4, w - 241, 35, size: 12, color: Ink.muted)
        if grid == .large {
            footer.icon("chevron.left", "Previous previews", w - 164, 8) { [weak self] in
                guard let self = self else { return }
                self.move(-self.pageSize)
            }
            footer.text("\(selected / pageSize + 1) / \(pageCount)", w - 126, 5, 60, 33, color: Ink.muted, align: .center)
            footer.icon("chevron.right", "Next previews", w - 55, 8) { [weak self] in
                guard let self = self else { return }
                self.move(self.pageSize)
            }
        } else {
            footer.text("Return to switch   ·   Esc to close", w - 239, 4, 216, 35, size: 12, color: Ink.muted, align: .right)
        }
    }

    private func previewCard(_ page: ProductPage, in box: NSView, width: CGFloat, height: CGFloat) {
        // Only capture a view that is already attached and ready in this profile.
        // No BrowserEngine.surface lookup, select, restore or off-screen rendering.
        if page.load == .ready, page.key.profile == owner.state.profile,
           let surface = owner.hosts[page.key]?.surface, surface.window === owner.window, !surface.bounds.isEmpty {
            if preview[page.key] == nil, let bitmap = surface.bitmapImageRepForCachingDisplay(in: surface.bounds) {
                surface.cacheDisplay(in: surface.bounds, to: bitmap)
                let image = NSImage(size: surface.bounds.size)
                image.addRepresentation(bitmap)
                preview[page.key] = image
            }
            if let image = preview[page.key] {
                let imageView = NSImageView()
                imageView.image = image
                imageView.imageScaling = .scaleProportionallyUpOrDown
                box.place(imageView, 1, 1, width - 2, height - 1)
                return
            }
        }
        let status = page.load == .unloaded ? "Unloaded" : (page.screen == .web ? page.host : page.title)
        let placeholder = box.panel(1, 1, width - 2, height - 1, page.load == .unloaded ? Ink.strip : Ink.selected)
        let glyph = NSImageView()
        glyph.image = Ink.symbol(page.symbol, size: 24)
        glyph.contentTintColor = page.load == .unloaded ? Ink.blue : Ink.accent
        placeholder.place(glyph, width / 2 - 15, height / 2 - 28, 30, 30)
        placeholder.text(status, 8, height / 2 + 6, width - 16, 24, size: 12, color: Ink.muted, align: .center)
    }
}
