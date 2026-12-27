import AppKit

@MainActor
extension ProductWindowController {
    func buildTabs(reveal: Bool) {
        let width = tabRow.bounds.width
        let compact = width < 970
        let hasStrip = !stripRow.isHidden
        let top = state.isPrivate ? Ink.purple : Ink.graphite
        let active = state.isPrivate ? Ink.plum : Ink.bar
        let space = state.workspace
        let tabs = space.tabs
        let count = state.suggestions.count
        let tabState = tabs.map { "\($0.id):\($0.active.key.tab):\($0.title):\($0.active.load):\($0.group ?? ""):\($0.pin):\($0.active.keep)" }
        let projects = state.workspaces.map { "\($0.id):\($0.name):\($0.tabs.count)" }
        let signature = (tabState + projects + space.folded.sorted() + [
            "\(space.id):\(space.selected?.id.uuidString ?? ""):\(width):\(hasStrip):\(state.sidebar):\(count):\(prefs.minimumTabWidth)",
            state.sharedPins.map { $0.title }.joined(separator: "|")
        ]).joined(separator: "\u{1f}")
        if signature == tabFrameKey {
            if reveal { revealSelectedTab() }
            return
        }
        tabFrameKey = signature
        let previousWidth = tabLane?.frame.width
        if let scroll = tabLane { laneOwner?.scrollX = Double(scroll.contentView.bounds.origin.x) }
        laneOwner = space
        tabRow.clearContents()
        tabRow.paint(top)
        tabTargets.removeAll()
        if hasStrip { workspaceStrip(width) } else { stripRow.clearContents() }
        var x: CGFloat = hasStrip ? 10 : 84
        if !state.isPrivate {
            let w: CGFloat = compact ? (count > 0 ? 55 : 34) : (count > 0 ? 122 : 104)
            let title = compact ? (count > 0 ? " \(count)" : "") : " Visit Later" + (count > 0 ? "  \(count)" : "")
            let button = tabRow.button(title, icon: "books.vertical", help: "Visit Later, \(count) cleanup suggestions",
                                       x: x, y: 6, w: w, color: Ink.mint, fill: state.sidebar ? Ink.forest : Ink.panel,
                                       border: Ink.edge) { [weak self] in self?.perform(.toggleSidebar) }
            button.identifier = NSUserInterfaceItemIdentifier("odin.later")
            button.isEnabled = !state.benchmark
            button.receiveTab = { [weak self] token in
                guard let self = self, let tab = self.tab(from: token) else { return false }
                self.save(tab.active)
                return true
            }
            button.receiveURL = { [weak self] url in
                guard let self = self else { return false }
                let saved = self.state.saveLink(url)
                self.refresh()
                return saved
            }
            x += w + 8
        }
        if !hasStrip {
            let profile = state.name(of: state.profile)
            let label = state.isPrivate ? " Private" : (" " + space.name + (compact ? "  ⌄" : " · \(profile)  ⌄"))
            let w: CGFloat = state.isPrivate ? 102 : (compact ? 96 : 158)
            let picker = tabRow.button(label, icon: state.isPrivate ? "eyeglasses" : (compact ? "person.crop.circle" : "mountain.2"),
                                       help: "\(space.name) · \(profile) profile. Switch workspace",
                                       x: x, y: 6, w: w, color: state.isPrivate ? Ink.lavender : Ink.amber,
                                       fill: state.isPrivate ? Ink.plum : Ink.color(0x302C28),
                                       border: state.isPrivate ? Ink.lavender : Ink.color(0x534838)) { [weak self] in self?.workspaceMenu() }
            picker.identifier = NSUserInterfaceItemIdentifier("odin.workspace")
            x += w + 9
        }
        if state.simulated {
            let w: CGFloat = width < 760 ? 35 : 77
            tabRow.button(width < 760 ? "SIM" : "Simulation", help: "Simulation controls. All pages and profiles are synthetic.",
                          x: x, y: 8, w: w, h: 24, color: Ink.amber, fill: Ink.color(0x40352B),
                          size: 11) { [weak self] in self?.simulationMenu() }
            x += w + 6
        }
        let laneWidth = max(62, width - x - 105)
        let lane = ProductBoard(frame: NSRect(x: 0, y: 0, width: laneWidth, height: 40))
        lane.autoresizesSubviews = false
        lane.dragWindow = true
        let shared = state.sharedPins
        let visibleTabs = tabs.filter { !space.folded.contains($0.group ?? "") }
        let groupBudget = CGFloat(space.groups.count) * 110
        let rawWidth = (laneWidth - groupBudget - CGFloat(shared.count) * 116) / CGFloat(max(1, visibleTabs.count)) - 3
        let tabWidth = min(184, max(CGFloat(prefs.minimumTabWidth), rawWidth.rounded(.down)))
        var cursor: CGFloat = 0
        for pin in shared {
            lane.button(" \(pin.title)", icon: "pin", help: "Shared pin · \(pin.title). Switch to its workspace.",
                        x: cursor, y: 6, w: 110, color: Ink.mint, fill: Ink.panel) { [weak self] in self?.select(pin.active.key) }
            cursor += 115
        }
        var renderedGroups = Set<String>()
        for tab in tabs {
            let selected = tab === space.selected
            var accent: NSColor?
            if let group = tab.group {
                if groupsByColor[group] == nil { groupsByColor[group] = groupsByColor.count }
                let hue = [Ink.blue, Ink.coral, Ink.lavender, Ink.amber][(groupsByColor[group] ?? 0) % 4]
                accent = hue
                let folded = space.folded.contains(group)
                if renderedGroups.insert(group).inserted {
                    let members = tabs.filter { $0.group == group }
                    let hiddenSelection = folded && space.selected?.group == group
                    let groupWidth = min(155, max(84, 50 + CGFloat(group.count) * 6.5))
                    let help = "\(group), \(productTabCount(members.count)), \(folded ? "collapsed" : "expanded")" +
                        (hiddenSelection ? ". Active tab \(space.selected?.title ?? "")" : "")
                    let header = lane.button(" \(group)  \(members.count)", icon: folded ? "chevron.right" : "chevron.down",
                                             help: help, x: cursor, y: 6, w: groupWidth, color: hue,
                                             fill: hiddenSelection ? Ink.forest : Ink.panel, border: hiddenSelection ? Ink.mint : nil) { [weak self] in
                        if folded { space.folded.remove(group) } else { space.folded.insert(group) }
                        self?.refresh()
                    }
                    header.receiveTab = { [weak self] token in
                        guard let self = self, let item = self.tab(from: token) else { return false }
                        space.put(item, in: group)
                        self.refresh()
                        return true
                    }
                    header.context = { [weak self] in self?.groupMenu(group, in: space) ?? NSMenu() }
                    if hiddenSelection, let child = space.selected { tabTargets[child.id] = header }
                    lane.panel(cursor, 37, groupWidth, 2, hue)
                    cursor += groupWidth + 5
                }
                if folded { continue }
            }
            let holder = lane.panel(cursor, 5, tabWidth, 35, selected ? active : .clear, radius: 8)
            if selected { holder.layer?.maskedCorners = [.layerMinXMinYCorner, .layerMaxXMinYCorner] }
            let symbol = tab.split ? "rectangle.split.2x1" : (tab.pin == .none ? tab.active.symbol : "pin.fill")
            let help = (selected ? "Selected. " : "") + tab.pages.map { page in
                (tab.split ? (page === tab.active ? "Active pane. " : "Other pane. ") : "") + page.details
            }.joined(separator: "\n")
            let row = holder.button(" \(tab.title)", icon: symbol, help: help, x: 5, y: 3,
                                    w: tabWidth - 36, color: selected ? Ink.ink : Ink.muted, left: true) { [weak self] in
                self?.select(tab.active.key)
            }
            row.identifier = NSUserInterfaceItemIdentifier("odin.tab.\(tab.id.uuidString)")
            row.setAccessibilityValue(selected ? "Selected" : tab.active.load.rawValue)
            row.dragToken = tab.id.uuidString
            row.context = { [weak self] in self?.tabMenu(tab) ?? NSMenu() }
            row.receiveTab = { [weak self] token in self?.dropTab(token, on: tab) ?? false }
            holder.icon("xmark", "Close \(tab.title)", tabWidth - 30, 3, color: Ink.muted) { [weak self] in
                self?.closePage(tab.active, entire: true)
            }
            if let accent = accent { lane.panel(cursor, 37, tabWidth, 2, accent) }
            else if selected { lane.panel(cursor + 7, 37, tabWidth - 14, 2, Ink.mint) }
            if !selected { lane.panel(cursor + tabWidth, 12, 1, 18, Ink.edge) }
            tabTargets[tab.id] = holder
            cursor += tabWidth + 3
        }
        lane.frame = NSRect(x: 0, y: 0, width: max(laneWidth, cursor), height: 40)
        let scroll = tabRow.scroll(x, 0, laneWidth, 40, document: lane, horizontal: true)
        tabLane = scroll
        scroll.go(x: CGFloat(space.scrollX))
        if reveal || previousWidth != scroll.frame.width || state.currentTab?.group.map({ space.folded.contains($0) }) == true {
            revealSelectedTab()
        }
        if cursor > laneWidth {
            tabRow.icon("chevron.right", "Scroll tabs. Hold Shift to scroll back.", width - 101, 6, color: Ink.muted) { [weak scroll] in
                guard let scroll = scroll else { return }
                let direction: CGFloat = NSEvent.modifierFlags.contains(.shift) ? -1 : 1
                scroll.go(x: scroll.contentView.bounds.origin.x + direction * max(tabWidth, laneWidth * 0.7))
            }
        }
        let add = tabRow.icon("plus", "New tab (⌘T)", width - 69, 6) { [weak self] in self?.perform(.newTab) }
        add.identifier = NSUserInterfaceItemIdentifier("odin.newTab")
        tabRow.icon("square.grid.2x2", "Tab overview (⇧⌘O)", width - 36, 6) { [weak self] in self?.perform(.overview) }
    }

    private func workspaceStrip(_ width: CGFloat) {
        let offset = stripLane?.contentView.bounds.origin.x ?? 0
        stripRow.clearContents()
        stripRow.paint(Ink.graphite)
        let lane = ProductBoard(frame: NSRect(x: 0, y: 0, width: width - 160, height: 28))
        lane.autoresizesSubviews = false
        lane.dragWindow = true
        var x: CGFloat = 0
        var selection: NSView?
        for project in state.workspaces {
            let active = project === state.workspace
            let label = "\(project.name) \(project.tabs.count) · \(state.name(of: project.profile))"
            let item = lane.button(" \(label)", icon: "folder", help: "\(label), switch workspace", x: x, y: 2, w: 166,
                                   h: 24, color: active ? Ink.amber : Ink.muted, fill: active ? Ink.tile : .clear,
                                   size: 11) { [weak self] in self?.switchTo(project) }
            if active { selection = item }
            x += 170
        }
        lane.frame = NSRect(x: 0, y: 0, width: max(x, width - 160), height: 28)
        let scroll = stripRow.scroll(84, 0, width - 160, 28, document: lane, horizontal: true)
        stripLane = scroll
        scroll.go(x: offset)
        if let selection = selection { scroll.revealHorizontally(selection.frame) }
        stripRow.icon("plus", "New workspace", width - 70, 0) { [weak self] in self?.perform(.newProject) }
        stripRow.icon("rectangle.compress.vertical", "Use workspace menu", width - 36, 0) { [weak self] in self?.perform(.workspaceStrip) }
    }

    func revealSelectedTab() {
        if let tab = state.currentTab, let view = tabTargets[tab.id] { tabLane?.revealHorizontally(view.frame) }
    }

    func tab(from token: String) -> ProductTab? { state.workspace.tabs.first { $0.id.uuidString == token } }

    func dropTab(_ token: String, on destination: ProductTab) -> Bool {
        let space = state.workspace
        guard let source = tab(from: token), source !== destination, source.pin == destination.pin else { return false }
        if source.group != destination.group { space.put(source, in: destination.group) }
        guard let from = space.tabs.firstIndex(where: { $0 === source }),
              let to = space.tabs.firstIndex(where: { $0 === destination }) else { return false }
        space.tabs.remove(at: from)
        space.tabs.insert(source, at: to)
        refresh()
        return true
    }

    func addressRowHeight(width: CGFloat) -> CGFloat {
        guard prefs.wrapAddress, let text = state.current?.url else { return 40 }
        let length = (text as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 13)]).width
        return length > width - 320 ? 59 : 40
    }

    func buildToolbar() {
        let w = toolbar.bounds.width
        let extended = toolbar.bounds.height > 40
        let compact = w < 736
        let page = state.current
        let web = page?.screen == .web
        let tint = state.isPrivate ? Ink.plum : Ink.bar
        toolbar.paint(tint)
        toolbar.place(tools, 0, 0, w, toolbar.bounds.height)
        tools.clearContents()
        let items: [(String, String, PageCommand.Kind)] = [
            ("arrow.left", "Back (⌘[)", .back), ("arrow.right", "Forward (⌘])", .forward),
            ("arrow.clockwise", "Reload (⌘R)", .reload)
        ]
        for (index, item) in items.enumerated() {
            let button = tools.icon(item.0, item.1, 8 + CGFloat(index) * 32, 6) { [weak self] in self?.navigate(item.2) }
            button.identifier = NSUserInterfaceItemIdentifier("odin.navigation.\(item.2.rawValue)")
            button.isEnabled = web
        }
        var end = w - 10
        func tool(_ name: String, _ help: String, _ action: @escaping () -> Void) {
            end -= 32
            tools.icon(name, help, end, 6, action: action)
        }
        tool("ellipsis", "More commands") { [weak self] in self?.moreMenu() }
        if !compact { tool("gauge.with.dots.needle.50percent", "Resources") { [weak self] in self?.perform(.resources) } }
        tool("arrow.down.to.line", "Downloads") { [weak self] in self?.perform(.downloads) }
        if state.currentTab?.split == true && !compact {
            tool("rectangle.split.2x1", "Switch active pane") { [weak self] in self?.perform(.switchPane) }
        }
        let fieldWidth = end - 113
        toolbar.place(addressBox, 106, 6, fieldWidth, extended ? 47 : 28)
        for child in addressBox.subviews where child !== address { child.removeFromSuperview() }
        let editing = address.currentEditor() != nil
        addressBox.paint(state.isPrivate ? Ink.purple : Ink.body, radius: 8, border: editing ? Ink.mint : Ink.edge,
                         weight: editing ? 2 : 1)
        addressBox.icon(web ? "shield" : "magnifyingglass", web ? "Protection status for this origin" : "Focus address",
                        2, 0, color: web ? Ink.muted : Ink.mint) { [weak self] in
            self?.perform(web ? .protection : .focus)
        }
        var right = fieldWidth - 4
        if web && !compact && !state.isPrivate && !state.benchmark {
            right -= 28
            let marked = state.entries.contains { $0.bookmark && $0.url == page?.url }
            addressBox.icon(marked ? "star.fill" : "star", marked ? "Remove bookmark" : "Bookmark this page (⌘D)",
                            right, 0, color: marked ? Ink.amber : Ink.muted) { [weak self] in self?.perform(.bookmark) }
            if prefs.visitLaterButton {
                right -= 28
                addressBox.icon("clock.badge.plus", "Save for later", right, 0, color: Ink.mint) { [weak self] in self?.perform(.later) }
            }
        }
        let full = page?.url ?? ""
        let textWidth = (full as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 13)]).width
        let overflow = textWidth > right - 38
        if overflow {
            right -= 28
            addressBox.icon("chevron.down", "Show the complete address", right, 0) { [weak self] in self?.perform(.address) }
        }
        addressBox.place(address, 32, 5, right - 34, 21)
        address.toolTip = full.isEmpty ? "Search or enter an address (⌘L)" : full
        address.setAccessibilityLabel("Address for \(page?.title ?? "new tab")")
        address.setAccessibilityHelp(full)
        if !editing {
            address.lineBreakMode = .byTruncatingTail
            address.stringValue = full
            if overflow, let parts = URLComponents(string: full), let scheme = parts.scheme, let host = parts.host {
                let origin = "\(scheme)://\(host)" + (parts.port.map { ":\($0)" } ?? "")
                if (origin as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 13)]).width > right - 38 {
                    // Keep the domain suffix visible even with an arbitrarily long subdomain.
                    address.stringValue = origin
                    address.lineBreakMode = .byTruncatingMiddle
                } else if extended {
                    address.stringValue = origin
                }
            }
        }
        if extended, let parts = URLComponents(string: full) {
            let path = parts.percentEncodedPath + (parts.percentEncodedQuery.map { "?" + $0 } ?? "") +
                (parts.percentEncodedFragment.map { "#" + $0 } ?? "")
            addressBox.text(path, 32, 25, fieldWidth - 44, 18, size: 12, color: Ink.muted)
        }
    }
}
