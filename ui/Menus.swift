import AppKit

@MainActor
extension ProductWindowController {
    func workspaceMenu() {
        guard !state.isPrivate else { message("Private simulation", "This window is separate and temporary. It has no regular library or history."); return }
        let menu = NSMenu()
        for project in state.workspaces {
            let label = "\(project.name)   ·   \(state.name(of: project.profile))   ·   \(productTabCount(project.tabs.count))"
            menu.choice(label, checked: project === state.workspace) { [weak self] in self?.switchTo(project) }
        }
        menu.divider()
        menu.choice("New workspace…", icon: "plus") { [weak self] in self?.createWorkspace() }
        menu.choice("Rename workspace…") { [weak self] in
            guard let self = self, let name = self.ask("Rename workspace", ["Name"], values: [self.state.workspace.name])?.first,
                  !name.isEmpty else { return }
            self.state.workspace.name = String(name.prefix(48))
            self.refresh()
        }
        menu.choice("Show workspace strip", checked: state.strip) { [weak self] in self?.perform(.workspaceStrip) }
        if !state.simulated { menu.choice("Test profile only · Isolation unverified", enabled: false) {} }
        let anchor = tabRow.subviews.first { $0.identifier?.rawValue == "odin.workspace" }
        menu.present(from: anchor ?? tabRow)
    }

    func groupMenu(_ name: String, in space: ProductWorkspace) -> NSMenu {
        let menu = NSMenu()
        menu.choice("Rename \(name)…") { [weak self] in
            guard let self = self, let new = self.ask("Rename group", ["Name"], values: [name])?.first,
                  !new.isEmpty, !space.groups.contains(new) else { return }
            for tab in space.tabs where tab.group == name { tab.group = String(new.prefix(48)) }
            if space.folded.remove(name) != nil { space.folded.insert(String(new.prefix(48))) }
            self.refresh()
        }
        menu.choice("Ungroup") { [weak self] in
            for tab in space.tabs where tab.group == name { tab.group = nil }
            space.folded.remove(name)
            self?.refresh()
        }
        menu.divider()
        for tab in space.tabs where tab.group == name {
            menu.choice(tab.title, checked: tab === space.selected) { [weak self] in self?.select(tab.active.key) }
        }
        return menu
    }

    func tabMenu(_ tab: ProductTab) -> NSMenu {
        let menu = NSMenu()
        let page = tab.active
        let space = state.workspace
        let web = page.screen == .web
        menu.choice("Show details", icon: "info.circle") { [weak self] in self?.message("Tab details", page.details) }
        menu.choice("Save to Visit Later", enabled: web && !tab.split && !state.isPrivate && !state.benchmark,
                    icon: "clock") { [weak self] in self?.save(page) }
        if tab.split {
            menu.choice("Unlink panes") { [weak self] in self?.state.select(page.key); self?.perform(.unlink) }
        } else if web && tab.pin == .none {
            menu.choice("Split with…", icon: "rectangle.split.2x1") { [weak self] in self?.select(page.key); self?.splitMenu() }
        }
        let pins = menu.branch("Pin")
        pins.choice("Not pinned", checked: tab.pin == .none) { [weak self] in space.pin(tab, as: .none); self?.refresh() }
        pins.choice("In this workspace", checked: tab.pin == .project) { [weak self] in space.pin(tab, as: .project); self?.refresh() }
        if !state.isPrivate {
            pins.choice("Share in this profile", checked: tab.pin == .profile) { [weak self] in space.pin(tab, as: .profile); self?.refresh() }
        }
        let group = menu.branch("Group")
        group.choice("New group…") { [weak self] in self?.group(tab) }
        group.choice("No group", checked: tab.group == nil) { [weak self] in space.put(tab, in: nil); self?.refresh() }
        for name in space.groups {
            group.choice(name, checked: tab.group == name) { [weak self] in space.put(tab, in: name); self?.refresh() }
        }
        let move = menu.branch("Move")
        move.choice("Left") { [weak self] in space.reorder(tab, by: -1); self?.refresh(); self?.revealSelectedTab() }
        move.choice("Right") { [weak self] in space.reorder(tab, by: 1); self?.refresh(); self?.revealSelectedTab() }
        if !tab.split {
            for other in state.profileSpaces where other !== space {
                move.choice("To \(other.name)") { [weak self] in self?.move(tab, to: other) }
            }
        }
        if web {
            let policy = menu.branch("Memory · \(page.keep.label)")
            keepChoices(policy, page)
            if simulation != nil {
                policy.divider()
                policy.choice("Simulate unload", enabled: canSimulateUnload(page)) { [weak self] in self?.simulateUnload(page) }
            }
            if !state.isPrivate {
                menu.choice("Exclude from cleanup", checked: page.excluded) { [weak self] in page.excluded.toggle(); self?.refresh() }
            }
        }
        menu.divider()
        menu.choice("Close tab") { [weak self] in self?.closePage(page, entire: true) }
        return menu
    }

    func move(_ tab: ProductTab, to other: ProductWorkspace) {
        let space = state.workspace
        guard other.profile == space.profile, other !== space, !tab.split,
              let index = space.tabs.firstIndex(where: { $0 === tab }) else { return }
        space.tabs.remove(at: index)
        space.folded.formIntersection(Set(space.groups))
        tab.group = nil
        other.tabs.append(tab)
        if tab.pin != .none { other.pin(tab, as: tab.pin) }
        if space.selected === tab {
            space.selected = space.tabs.isEmpty ? nil : space.tabs[min(index, space.tabs.count - 1)]
            if let next = space.selected { state.select(next.active.key) }
            else { state.show(.dashboard) }
        }
        refresh(.page)
    }

    func keepChoices(_ menu: NSMenu, _ page: ProductPage) {
        for keep in ProductKeep.allCases {
            menu.choice(keep.label, checked: page.keep == keep, enabled: state.simulated || onKeepChange != nil) { [weak self] in
                self?.state.setKeep(keep, for: page)
                self?.popover?.close()
                self?.refresh()
            }
        }
    }

    func splitMenu() {
        let eligible = state.workspace.tabs.filter { $0 !== state.currentTab && !$0.split && $0.pin == .none && $0.active.screen == .web }
        guard !eligible.isEmpty, state.currentTab?.pin == ProductPin.none else {
            state.inform("Open two unpinned pages in this workspace first.")
            refresh()
            return
        }
        let menu = NSMenu()
        menu.choice("Compare with", enabled: false) {}
        for tab in eligible {
            menu.choice(tab.title, icon: tab.active.symbol) { [weak self] in
                self?.state.split(with: tab.active.key)
                self?.refresh(.page)
            }
        }
        menu.popUp(positioning: nil, at: NSPoint(x: toolbar.bounds.width - 246, y: toolbar.bounds.height), in: toolbar)
    }

    func moreMenu() {
        let menu = NSMenu()
        menu.choice("Commands   ⇧⌘P", icon: "command") { [weak self] in self?.showSwitcher(overview: false) }
        func add(_ action: ProductAction, label: String? = nil) {
            menu.choice(label ?? action.rawValue, enabled: state.available(action), icon: action.icon) { [weak self] in
                self?.perform(action)
            }
        }
        add(.overview, label: "Tab overview   ⇧⌘O")
        add(.privateWindow, label: state.simulated ? "Private simulation   ⇧⌘N" : "Private window · Isolation unverified")
        if !state.isPrivate {
            menu.choice("Workspaces…", icon: "folder") { [weak self] in self?.workspaceMenu() }
            add(.workspaceStrip, label: state.strip ? "Use workspace menu" : "Show workspace strip")
        }
        menu.divider()
        add(.later, label: "Save for later   ⇧⌘\(prefs.saveKey.uppercased())")
        add(.bookmark)
        add(.library)
        add(.history)
        menu.divider()
        if state.currentTab?.split == true {
            add(.switchPane)
            add(.unlink)
            menu.choice("Resize divider   ⌥⌘D", enabled: !state.compactSplit) { [weak self] in
                guard let self = self else { return }
                self.window?.makeFirstResponder(self.divider)
            }
        } else { add(.split) }
        if let tab = state.currentTab {
            menu.choice("Current tab").submenu = tabMenu(tab)
        }
        add(.resources)
        add(.address)
        add(.settings, label: "Settings   ⌘,")
        if state.simulated && !state.isPrivate {
            menu.divider()
            menu.choice("Simulation controls…") { [weak self] in self?.simulationMenu() }
        }
        menu.popUp(positioning: nil, at: NSPoint(x: toolbar.bounds.width - 245, y: toolbar.bounds.height), in: toolbar)
    }

    func anchoredPanel(width: CGFloat = 330, height: CGFloat, leading: Bool = false,
                       draw: (ProductBoard) -> Void) {
        popover?.close()
        let panel = ProductBoard(frame: NSRect(x: 0, y: 0, width: width, height: height))
        panel.paint(Ink.panel)
        panel.appearance = NSAppearance(named: .darkAqua)
        draw(panel)
        let controller = NSViewController()
        controller.view = panel
        let popup = NSPopover()
        popup.behavior = .transient
        popup.animates = false
        popup.contentViewController = controller
        popup.contentSize = panel.frame.size
        popover = popup
        popup.show(relativeTo: NSRect(x: leading ? 110 : toolbar.bounds.width - 103, y: 7, width: 27, height: 26),
                   of: toolbar, preferredEdge: .maxY)
    }

    func fullAddress() {
        let url = state.current?.url ?? ""
        guard !url.isEmpty else { focusAddress(); return }
        let width = min(620, board.bounds.width - 50)
        anchoredPanel(width: width, height: 192, leading: true) { view in
            view.text("Full address", 16, 10, width - 40, 28, size: 15, weight: .semibold)
            let scroll = NSScrollView(frame: NSRect(x: 15, y: 45, width: width - 30, height: 89))
            scroll.hasVerticalScroller = true
            scroll.drawsBackground = false
            let field = NSTextView(frame: NSRect(x: 0, y: 0, width: width - 46, height: 89))
            field.string = url
            field.textColor = Ink.ink
            field.isEditable = false
            field.isSelectable = true
            field.drawsBackground = false
            field.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
            field.isVerticallyResizable = true
            field.isHorizontallyResizable = false
            field.textContainer?.widthTracksTextView = true
            field.setAccessibilityLabel("Complete URL")
            scroll.documentView = field
            view.addSubview(scroll)
            view.button("Edit address", x: 16, y: 146, w: 117, color: Ink.mint, fill: Ink.forest) { [weak self] in
                self?.popover?.close()
                self?.focusAddress()
            }
            view.button("Copy", icon: "doc.on.doc", x: width - 106, y: 146, w: 90, fill: Ink.tile) { [weak self] in
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(url, forType: .string)
                self?.popover?.close()
            }
        }
    }

    func showDownloads() {
        anchoredPanel(height: 142) { panel in
            panel.text("Downloads", 18, 12, 280, 28, size: 16, weight: .semibold)
            panel.text("This build has no download event feed. Check the page before relying on a download.",
                       18, 53, 290, 72, color: Ink.muted, wrap: true)
        }
    }

    func protectionPanel() {
        guard let page = state.current else { return }
        anchoredPanel(height: 205, leading: true) { panel in
            panel.text(page.host, 16, 13, 298, 27, size: 15, weight: .semibold)
            panel.text("Filtering is unverified", 16, 46, 298, 23, color: Ink.amber, weight: .semibold)
            panel.text("The engine has not confirmed ad, tracker or third-party script filtering. No exception or permission is granted here.",
                       16, 80, 296, 70, color: Ink.muted, wrap: true)
            panel.button("Privacy settings", x: 16, y: 158, w: 154, color: Ink.mint, fill: Ink.forest) { [weak self] in
                self?.popover?.close()
                self?.settingsSection = "Privacy"
                self?.perform(.settings)
            }
        }
    }

    func showResources() {
        let pages = state.profilePages.filter { $0.screen == .web }
        let count = pages.filter { $0.load == .unloaded }.count
        let height = CGFloat(min(7, max(1, pages.count))) * 49 + 138
        anchoredPanel(width: 360, height: height) { panel in
            panel.text("Resources", 17, 12, 160, 28, size: 16, weight: .semibold)
            panel.text(state.simulated ? "Simulation" : "Test profile", 198, 13, 144, 26, size: 12, color: Ink.amber, align: .right)
            panel.text("\(pages.count) pages    ·    \(count) unloaded", 17, 43, 326, 24, color: Ink.muted)
            let rows = ProductBoard(frame: NSRect(x: 0, y: 0, width: 334, height: CGFloat(max(1, pages.count)) * 49))
            if pages.isEmpty { rows.text("No open web pages", 4, 6, 289, 34, color: Ink.muted) }
            for (index, page) in pages.enumerated() {
                let y = CGFloat(index) * 49
                rows.button(" \(page.title)", icon: page.symbol, help: page.details, x: 0, y: y, w: 285, left: true) { [weak self] in
                    self?.popover?.close()
                    self?.select(page.key)
                }
                let label = state.visible.contains { $0 === page } ? "Visible" : page.load.rawValue
                rows.text("\(label)   ·   \(page.keep.label)", 21, y + 25, 267, 19, size: 11, color: Ink.muted)
                rows.icon("ellipsis", "Memory settings for \(page.title)", 296, y + 5) { [weak self, weak rows] in
                    guard let self = self, let rows = rows else { return }
                    let choices = NSMenu()
                    self.keepChoices(choices, page)
                    if self.simulation != nil {
                        choices.choice("Simulate unload", enabled: self.canSimulateUnload(page)) { [weak self] in
                            self?.popover?.close()
                            self?.simulateUnload(page)
                        }
                    }
                    choices.popUp(positioning: nil, at: NSPoint(x: 177, y: y + 30), in: rows)
                }
            }
            panel.scroll(13, 74, 334, height - 138, document: rows)
            panel.text("RAM and CPU by tab unavailable", 17, height - 57, 325, 21, size: 12, color: Ink.muted)
            panel.button("Memory settings", x: 13, y: height - 33, w: 144, color: Ink.mint) { [weak self] in
                self?.popover?.close()
                self?.settingsSection = "Memory"
                self?.perform(.settings)
            }
        }
    }
}
