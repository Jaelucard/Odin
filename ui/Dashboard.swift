import AppKit

@MainActor
extension NSView {
    // The whole row is one named native button. Decorative text isn't announced twice.
    @discardableResult
    func pageRow(_ title: String, subtitle: String, icon: String, tint: NSColor, trailing: String = "",
                 x: CGFloat, y: CGFloat, w: CGFloat, h: CGFloat = 54,
                 action: @escaping () -> Void) -> ProductButton {
        let size: CGFloat = w > 250 ? 33 : 27
        let iconBox = panel(x + 5, y + (h - size) / 2, size, size, tint.withAlphaComponent(0.15), radius: 8)
        let symbol = NSImageView()
        symbol.image = Ink.symbol(icon, size: size * 0.55)
        symbol.contentTintColor = tint
        symbol.setAccessibilityElement(false)
        iconBox.place(symbol, 5, 5, size - 10, size - 10)
        let lead = size + 15
        let reserved: CGFloat = trailing.isEmpty ? 4 : min(95, w / 3)
        text(title, x + lead, y + h / 2 - 20, w - lead - reserved, 22, weight: .semibold).setAccessibilityElement(false)
        text(subtitle, x + lead, y + h / 2, w - lead - 4, 20, size: 11.5, color: Ink.muted).setAccessibilityElement(false)
        if !trailing.isEmpty {
            text(trailing, x + w - reserved, y + h / 2 - 20, reserved - 5, 21, size: 11.5,
                 color: tint, align: .right).setAccessibilityElement(false)
        }
        let help = [title, subtitle, trailing].filter { !$0.isEmpty }.joined(separator: ", ")
        return button("", help: help, x: x, y: y, w: w, h: h, action: action)
    }
}

@MainActor
extension ProductWindowController {
    func dashboard(_ host: ProductHost) {
        let body = host.body
        let oldY = (body.subviews.first as? ProductScroll)?.contentView.bounds.origin.y ?? 0
        body.clearContents()
        let w = body.bounds.width
        let h = body.bounds.height
        let narrow = w < 640
        let privateMode = state.isPrivate
        let area = ProductBoard(frame: NSRect(x: 0, y: 0, width: w, height: max(h, narrow ? 706 : 516)))
        let cardWidth = min(724, w - (narrow ? 28 : 74))
        let x = (w - cardWidth) / 2
        let y = max(20, (area.bounds.height - (narrow ? 665 : 478)) / 2)
        area.button(privateMode ? " Private simulation" : " Odin", icon: privateMode ? "eyeglasses" : "hexagon",
                    help: "Focus the address field", x: x, y: y, w: privateMode ? 199 : 105, h: 35,
                    color: privateMode ? Ink.lavender : Ink.accent, left: true, size: 18) { [weak self] in self?.focusAddress() }
        area.button("⌘ ⇧ P   Commands", x: x + cardWidth - 137, y: y + 1, w: 137,
                    color: Ink.muted) { [weak self] in self?.showSwitcher(overview: false) }
        if !state.simulated {
            area.button("Test build · Avoid sign-ins", icon: "info.circle", help: "Review test profile limits",
                        x: x + 105, y: y + 1, w: min(210, cardWidth - 248), color: Ink.muted, left: true,
                        size: 12) { [weak self] in
                self?.settingsSection = "Privacy"
                self?.perform(.settings)
            }
        }
        let cardHeight: CGFloat = privateMode ? 260 : (narrow ? 545 : 380)
        let card = area.panel(x, y + 47, cardWidth, cardHeight, Ink.panel, radius: 12, border: Ink.edge)
        card.layer?.masksToBounds = true
        let banner = card.place(ProductContour(), 1, 1, cardWidth - 2, 93)
        banner.paint(privateMode ? Ink.plum : Ink.strip)
        banner.layer?.masksToBounds = true
        let title = state.workspace.name
        let profile = state.name(of: state.profile)
        let titleWidth = min(cardWidth - 190, (title as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 26, weight: .semibold)]).width + 10)
        banner.text(title, 23, narrow ? 18 : 26, titleWidth, 40, size: 26, weight: .semibold)
        let profileX = narrow ? 23 : 25 + titleWidth
        banner.text(profile, profileX, narrow ? 55 : 36, narrow ? 119 : max(80, cardWidth - profileX - 159), 24,
                    color: privateMode ? Ink.lavender : Ink.accent, weight: .medium)
        if privateMode {
            card.text("Separate, temporary test window", 24, 116, cardWidth - 48, 37, size: 17, weight: .semibold)
            card.text("These are simulated pages. Regular tabs, history and saved links are unavailable. This is not a private browsing guarantee.",
                      24, 160, cardWidth - 48, 87, color: Ink.muted, wrap: true)
        } else {
            if !narrow || cardWidth > 364 {
                banner.button("Switch workspace", x: cardWidth - 151, y: 31, w: 131, h: 31, color: Ink.accent,
                              fill: Ink.selected, border: Ink.edge) { [weak self] in self?.workspaceMenu() }
            } else {
                banner.icon("arrow.left.arrow.right", "Switch workspace", cardWidth - 50, 32,
                            color: Ink.accent, fill: Ink.selected) { [weak self] in self?.workspaceMenu() }
            }
            let col = narrow ? cardWidth - 40 : (cardWidth - 89) / 2
            let left: CGFloat = narrow ? 20 : 26
            let right = narrow ? left : cardWidth / 2 + 17
            let rightY: CGFloat = narrow ? 321 : 120
            if !narrow { card.panel(cardWidth / 2 - 6, 123, 1, 221, Ink.edge) }
            let header = prefs.projectFirst ? "Workspaces" : "Continue in \(title)"
            card.text(header, left, 117, col - 31, 28, size: 17, weight: .semibold)
            card.icon("plus", "New workspace", left + col - 28, 117, color: Ink.accent) { [weak self] in self?.createWorkspace() }
            if prefs.projectFirst {
                let ordered = [state.workspace] + state.workspaces.filter { $0 !== state.workspace }
                for (index, space) in ordered.prefix(3).enumerated() {
                    let color = [Ink.workspaceText, Ink.blue, Ink.coral][index]
                    let icon = ["mountain.2", "chevron.left.forwardslash.chevron.right", "diamond"][index]
                    card.pageRow(space.name, subtitle: state.name(of: space.profile), icon: icon, tint: color,
                                 trailing: productTabCount(space.tabs.count), x: left - 4, y: 156 + CGFloat(index) * 53, w: col + 5,
                                 h: 51) { [weak self] in self?.switchTo(space) }
                }
            } else {
                let tabs = state.workspace.tabs.filter { $0 !== state.currentTab }
                if tabs.isEmpty {
                    card.text("Your other tabs and groups will appear here.", left, 164, col, 78, color: Ink.muted, wrap: true)
                }
                for (index, tab) in tabs.prefix(3).enumerated() {
                    card.pageRow(tab.title, subtitle: tab.group ?? tab.active.host, icon: tab.active.symbol, tint: Ink.blue,
                                 x: left - 4, y: 156 + CGFloat(index) * 53, w: col + 5, h: 51) { [weak self] in self?.select(tab.active.key) }
                }
            }
            card.text("Visit Later", right, rightY, col - 79, 26, size: 17, weight: .semibold)
            card.button("View all", x: right + col - 69, y: rightY, w: 69, color: Ink.accent) { [weak self] in
                self?.librarySection = .later
                self?.perform(.library)
            }
            let saved = state.filteredEntries(.later, query: "", order: .recent)
            if saved.isEmpty {
                card.text("Save a page to resume it from this workspace.", right, rightY + 49, col, 72, color: Ink.muted, wrap: true)
                card.button("Add a link", icon: "plus", x: right, y: rightY + 130, w: 112, color: Ink.accent,
                            fill: Ink.selected) { [weak self] in self?.addLink(.later) }
            }
            for (index, entry) in saved.prefix(3).enumerated() {
                let domain = URLComponents(string: entry.url)?.host ?? entry.url
                card.pageRow(entry.title, subtitle: domain, icon: entry.icon, tint: [Ink.lavender, Ink.amber, Ink.accent][index],
                             trailing: entry.permanent ? "Keep" : "", x: right - 4, y: rightY + 37 + CGFloat(index) * 53, w: col + 5,
                             h: 51) { [weak self] in self?.reopenEntry(entry.id) }
            }
        }
        let footer = y + 54 + cardHeight
        let label = state.simulated ? "Simulation · No network requests" :
            (state.provider.map { "Search with \($0.rawValue)" } ?? "Choose a provider on your first search.")
        area.text(label, x, footer, cardWidth - 101, 32, size: 12, color: Ink.muted)
        area.button("Customise", x: x + cardWidth - 94, y: footer + 1, w: 94, color: Ink.accent) { [weak self] in
            self?.settingsSection = "Appearance"
            self?.perform(.settings)
        }
        let scroll = body.scroll(0, 0, w, h, document: area)
        scroll.go(y: oldY)
        host.firstControl = address
    }

    func historyPage(_ host: ProductHost) {
        let body = host.body
        let offset = (body.subviews.last as? ProductScroll)?.contentView.bounds.origin.y ?? 0
        body.clearContents()
        let width = body.bounds.width
        let col = min(width - 46, 820)
        let left = (width - col) / 2
        body.text("History", left, 18, col - 135, 39, size: 24, weight: .semibold)
        body.button("Clear this profile", x: left + col - 136, y: 24, w: 136, fill: Ink.tile) { [weak self] in
            guard let self = self, self.confirm("Clear this session’s history?", "This clears the current profile’s timeline and recently closed tabs.", accept: "Clear") else { return }
            let profile = self.state.profile
            self.state.visits.removeAll { $0.key.profile == profile }
            self.state.closed.removeAll { $0.key.profile == profile }
            self.refresh()
        }
        let rows = ProductBoard()
        rows.text("This session   ·   \(state.name(of: state.profile))", left, 0, col, 22, size: 12, color: Ink.muted)
        var lastDay: Date?
        var y: CGFloat = 36
        for visit in state.history {
            let day = Calendar.current.startOfDay(for: visit.time)
            if lastDay != day {
                let date = DateFormatter.localizedString(from: day, dateStyle: .long, timeStyle: .none)
                rows.text(date, left, y, col, 32, size: 15, color: Ink.accent, weight: .semibold)
                y += 36
                lastDay = day
            }
            let time = DateFormatter.localizedString(from: visit.time, dateStyle: .none, timeStyle: .short)
            rows.pageRow(visit.title, subtitle: visit.url, icon: "globe", tint: Ink.blue, trailing: time,
                         x: left, y: y, w: col) { [weak self] in self?.go(visit.url) }
            y += 56
        }
        if lastDay == nil { rows.text("No visits yet.", left, y, col, 34, color: Ink.muted); y += 44 }
        rows.frame = NSRect(x: 0, y: 0, width: width, height: y + 18)
        body.scroll(0, 66, width, body.bounds.height - 66, document: rows).go(y: offset)
    }
}
