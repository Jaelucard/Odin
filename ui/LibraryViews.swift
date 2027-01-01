import AppKit

@MainActor
extension ProductWindowController {
    func clearLibrarySearch(side: Bool) {
        if side {
            if sidebarQuery.isEmpty { state.sidebar = false }
            sidebarQuery = ""
            sidebarFilter.stringValue = ""
        } else {
            libraryQuery = ""
            libraryFilter.stringValue = ""
        }
        refresh()
    }

    func chooseSection(_ section: LibrarySection, side: Bool) {
        if side {
            state.sidebarSection = section
        } else {
            librarySection = section
        }
        refresh()
    }

    func addLink(_ section: LibrarySection) {
        guard let fields = ask("Save a link without opening it", ["Web address", "Title (optional)"]) else { return }
        if state.saveLink(fields[0], title: fields[1], bookmark: section == .bookmarks) {
            libraryQuery = ""
            sidebarQuery = ""
            libraryFilter.stringValue = ""
            sidebarFilter.stringValue = ""
        }
        refresh()
    }

    func buildLibrary(in body: ProductBoard, side: Bool) {
        let section = side ? state.sidebarSection : librarySection
        let field = side ? sidebarFilter : libraryFilter
        let query = side ? sidebarQuery : libraryQuery
        let w = body.bounds.width
        let h = body.bounds.height
        let wide = !side && w >= 800
        let rail: CGFloat = wide ? 221 : 0
        let margin: CGFloat = side ? 14 : (wide ? 26 : 18)
        let mainX = rail + margin
        let available = w - mainX - margin
        let items = state.filteredEntries(section, query: query, order: libraryOrder)
        let suggestions = state.suggestions.filter { query.isEmpty || ($0.title + " " + $0.url).localizedCaseInsensitiveContains(query) }
        let isSuggested = section == .suggested
        let total = isSuggested ? suggestions.count : items.count
        let previous = body.subviews.compactMap { $0 as? ProductScroll }.last
        let scrollToken = "\(state.profile):\(section.rawValue):\(query):\(libraryGrid):\(libraryOrder.rawValue)"
        let scrollOffset = previous?.identifier?.rawValue == scrollToken ? (previous?.contentView.bounds.origin.y ?? 0) : 0
        for child in body.subviews where child !== field { child.removeFromSuperview() }
        body.paint(side ? Ink.panel : Ink.body)
        let searchY: CGFloat = side ? 50 : 19
        if side {
            body.text("Library", margin + 4, 8, 171, 33, size: 17, weight: .semibold)
            body.icon(state.pinnedSidebar ? "pin.fill" : "pin", "Keep sidebar open after success", w - 72, 10,
                      color: state.pinnedSidebar ? Ink.accent : Ink.muted) { [weak self] in
                self?.state.pinnedSidebar.toggle()
                self?.refresh()
            }
            body.icon("xmark", "Close Visit Later", w - 37, 10, color: Ink.muted) { [weak self] in self?.perform(.toggleSidebar) }
        }
        let searchWidth = available - (side ? 0 : 110)
        let surround = body.panel(mainX, searchY, searchWidth, 33, side ? Ink.body : Ink.panel,
                                  radius: 8, border: field.currentEditor() == nil ? Ink.edge : Ink.accent)
        surround.icon("magnifyingglass", "Search the library", 2, 2, color: Ink.muted) { [weak self, weak field] in
            self?.window?.makeFirstResponder(field)
        }
        body.place(field, mainX + 33, searchY + 7, searchWidth - 42, 21)
        body.addSubview(surround, positioned: .below, relativeTo: field)
        if !side {
            body.button("Add link", icon: "plus", x: w - margin - 99, y: searchY, w: 99, h: 33,
                        color: Ink.onAccent, fill: Ink.accent) { [weak self] in self?.addLink(section) }
        }
        let counts = [state.entries.filter { !$0.bookmark }.count, state.entries.filter(\.bookmark).count, state.suggestions.count]
        var top: CGFloat
        if side || wide {
            let nav = wide ? body.panel(0, 0, rail, h, Ink.panel) : body
            if wide { nav.text("Library", 18, 17, rail - 38, 35, size: 18, weight: .semibold) }
            let start: CGFloat = side ? 91 : 66
            let navWidth = side ? available : rail - 26
            for (index, category) in LibrarySection.allCases.enumerated() {
                let active = category == section
                let y = start + CGFloat(index) * 34
                let label = "\(category.rawValue)  ·  \(counts[index])"
                nav.button("  \(label)", icon: category.icon, x: 13, y: y, w: navWidth, h: 32,
                           color: active ? Ink.accent : Ink.ink, fill: active ? Ink.selected : .clear, left: true,
                           size: 12.5) { [weak self] in self?.chooseSection(category, side: side) }
            }
            if wide { libraryFacets(in: nav, top: 188, width: rail) }
            top = side ? 201 : 72
        } else {
            let chipWidth = (available - 10) / 3
            for (index, category) in LibrarySection.allCases.enumerated() {
                let chosen = section == category
                let label = (category == .suggested ? "Cleanup" : category.rawValue) + " \(counts[index])"
                body.button(label, x: mainX + CGFloat(index) * (chipWidth + 5), y: 63, w: chipWidth,
                            color: chosen ? Ink.accent : Ink.muted, fill: chosen ? Ink.selected : Ink.panel,
                            size: 11.5) { [weak self] in self?.chooseSection(category, side: false) }
            }
            top = 104
        }
        let title = side ? "\(total) " + (isSuggested ? "suggestions" : "saved") : "\(section.rawValue)  \(total)"
        let optionsWidth: CGFloat = side ? 126 : (available < 450 ? 115 : 178)
        body.text(title, mainX, top, available - optionsWidth, 34, size: side ? 12 : (available < 450 ? 15 : 21),
                  color: side ? Ink.muted : Ink.ink, weight: .semibold)
        if isSuggested {
            body.button("Review \(total)…", x: w - margin - 109, y: top + 2, w: 109, color: Ink.accent,
                        fill: Ink.selected) { [weak self, weak body] in
                if let body = body { self?.bulkReview(suggestions, in: body, y: top + 25) }
            }
        } else {
            let gridControl = !side && available >= 450
            body.button(libraryOrder.rawValue + "  ⌄", x: w - margin - (gridControl ? 157 : 117), y: top + 2, w: 117,
                        color: Ink.muted) { [weak self, weak body] in
                guard let self = self, let body = body else { return }
                let menu = NSMenu()
                for order in LibraryOrder.allCases {
                    menu.choice(order.rawValue, checked: order == self.libraryOrder) { [weak self] in
                        self?.libraryOrder = order
                        self?.refresh()
                    }
                }
                menu.popUp(positioning: nil, at: NSPoint(x: w - 170, y: top + 30), in: body)
            }
            if gridControl {
                body.icon(libraryGrid ? "list.bullet" : "square.grid.2x2", "Toggle library grid",
                          w - margin - 29, top + 2, color: Ink.accent) { [weak self] in self?.libraryGrid.toggle(); self?.refresh() }
            }
        }
        let listY = top + 41
        let bottom: CGFloat = side ? 60 : 12
        let listHeight = max(36, h - listY - bottom)
        let list = ProductBoard()
        let columns = libraryGrid && !side && !isSuggested ? max(1, Int(available / 260)) : 1
        let width = floor(available / CGFloat(columns))
        let rowHeight: CGFloat = columns > 1 ? 94 : (side ? 54 : 63)
        var y: CGFloat = 0
        if total == 0 {
            let title = !query.isEmpty ? "No matching pages." : (isSuggested ? "No tabs need review." : "No saved links here yet.")
            list.text(title, 5, 8, available - 10, 30, color: Ink.muted)
            if !isSuggested && query.isEmpty {
                list.button("Add a link", icon: "plus", x: 4, y: 42, w: 119, color: Ink.accent,
                            fill: Ink.selected) { [weak self] in self?.addLink(section) }
            }
            if isSuggested {
                list.text("After three idle days, review eligible tabs here. Nothing moves automatically.",
                          6, 44, available - 18, 70, size: 12, color: Ink.muted, wrap: true)
            }
            y = 120
        } else if isSuggested {
            for page in suggestions {
                let age = Int(state.clock().timeIntervalSince(page.lastVisit) / 86400)
                list.pageRow(page.title, subtitle: "\(age) days idle · \(page.host)", icon: page.symbol,
                             tint: Ink.amber, x: 0, y: y, w: width - 40, h: rowHeight - 3) { [weak self] in self?.select(page.key) }
                let menuY = y + rowHeight / 2
                list.icon("ellipsis", "Review \(page.title)", width - 33, menuY - 14) { [weak self, weak list] in
                    guard let self = self, let list = list else { return }
                    self.reviewMenu(page).popUp(positioning: nil, at: NSPoint(x: width - 156, y: menuY), in: list)
                }
                y += rowHeight
            }
        } else {
            for (index, item) in items.enumerated() {
                let column = index % columns
                let rowY = CGFloat(index / columns) * rowHeight
                let x = CGFloat(column) * width
                if columns > 1 { list.panel(x + 2, rowY + 2, width - 8, rowHeight - 8, Ink.panel, radius: 9, border: Ink.edge) }
                else { list.panel(x + 5, rowY, width - 12, 1, Ink.edge.withAlphaComponent(0.55)) }
                let detail = URLComponents(string: item.url)?.host ?? item.url
                var tail = item.permanent ? "Keep" : (side ? "" : "Temporary")
                if width > 570 { tail = "\(item.visits) visits" }
                let filed = ([item.folderPath] + item.tags.map { "#\($0)" }).filter { !$0.isEmpty }.joined(separator: "  ·  ")
                let subtitle = !side && columns == 1 && !filed.isEmpty ? detail + "   ·   " + filed : detail
                let main = list.pageRow(item.title, subtitle: subtitle, icon: item.icon, tint: item.permanent ? Ink.accent : Ink.blue,
                                        trailing: tail, x: x + 3, y: rowY + 3, w: width - 44, h: min(55, rowHeight - 5)) { [weak self] in
                    self?.reopenEntry(item.id)
                }
                main.identifier = NSUserInterfaceItemIdentifier("odin.entry.\(item.id.uuidString)")
                main.context = { [weak self] in self?.entryMenu(item) ?? NSMenu() }
                if columns > 1 {
                    list.text(filed.isEmpty ? "\(item.visits) visits" : filed, x + 13, rowY + 57, width - 29, 21,
                              size: 11.5, color: Ink.muted)
                }
                list.icon("ellipsis", "Options for \(item.title)", x + width - 37, rowY + 13) { [weak self, weak list] in
                    guard let self = self, let list = list else { return }
                    self.entryMenu(item).popUp(positioning: nil, at: NSPoint(x: x + width - 167, y: rowY + 35), in: list)
                }
                y = rowY + rowHeight
            }
        }
        list.frame = NSRect(x: 0, y: 0, width: available, height: max(listHeight, y + 3))
        let scroll = body.scroll(mainX, listY, available, listHeight, document: list)
        scroll.identifier = NSUserInterfaceItemIdentifier(scrollToken)
        scroll.go(y: scrollOffset)
        if side {
            body.button("Open full library", icon: "arrow.up.right", x: margin, y: h - 46, w: available, h: 33,
                        color: Ink.onAccent, fill: Ink.accent) { [weak self] in
                guard let self = self else { return }
                self.libraryQuery = self.sidebarQuery
                self.libraryFilter.stringValue = self.libraryQuery
                self.librarySection = section
                self.perform(.library)
            }
        }
    }

    private func libraryFacets(in rail: ProductBoard, top: CGFloat, width: CGFloat) {
        let rows = ProductBoard()
        let folders = Set(state.entries.flatMap { entry in
            entry.folder.indices.map { index in entry.folder.prefix(index + 1).joined(separator: "/") }
        }).sorted()
        let tags = Set(state.entries.flatMap(\.tags)).sorted()
        var y: CGFloat = 0
        for (title, labels) in [("FOLDERS", folders), ("TAGS", tags)] {
            rows.text(title, 16, y, width - 36, 28, size: 10.5, color: Ink.muted, weight: .semibold)
            y += 29
            if labels.isEmpty {
                rows.text("Edit a link to add one.", 16, y, width - 31, 24, size: 11.5, color: Ink.muted)
                y += 30
            }
            for name in labels {
                let path = name.split(separator: "/")
                let leading = title == "FOLDERS" ? min(66, CGFloat(max(0, path.count - 1)) * 14) : 0
                let label = title == "FOLDERS" ? String(path.last ?? "") : name
                rows.button(" \(label)", icon: title == "FOLDERS" ? "folder" : "tag", help: name,
                            x: 14 + leading, y: y, w: width - leading - 29, color: Ink.muted, left: true) { [weak self] in
                    self?.libraryFilter.stringValue = name
                    self?.libraryQuery = name
                    self?.refresh()
                }
                y += 30
            }
            y += 18
        }
        rows.frame = NSRect(x: 0, y: 0, width: width, height: y)
        rail.scroll(0, top, width, rail.bounds.height - top, document: rows)
    }

    private func entryMenu(_ item: SavedPage) -> NSMenu {
        let menu = NSMenu()
        menu.choice("Open saved page") { [weak self] in self?.reopenEntry(item.id) }
        if !item.bookmark {
            menu.choice("Keep after reopening", checked: item.permanent) { [weak self] in
                self?.state.editEntry(item.id) { $0.permanent.toggle() }
                self?.refresh()
            }
        }
        menu.choice("Edit title, folder and tags…") { [weak self] in
            guard let self = self, let values = self.ask("Organise saved page", ["Title", "Folder path (Travel/Italy)", "Tags separated by commas"],
                                                        values: [item.title, item.folderPath, item.tags.joined(separator: ", ")]) else { return }
            self.state.editEntry(item.id) { entry in
                if !values[0].isEmpty { entry.title = values[0] }
                entry.file(folder: values[1], tags: values[2])
            }
            self.refresh()
        }
        menu.choice("Remove from library…") { [weak self] in
            guard let self = self, self.confirm("Remove this saved link?", item.title, accept: "Remove") else { return }
            self.state.removeEntry(item.id)
            self.refresh()
        }
        return menu
    }

    private func reviewMenu(_ page: ProductPage) -> NSMenu {
        let menu = NSMenu()
        menu.choice("Save for later") { [weak self] in _ = self?.save(page) }
        menu.choice("Dismiss for three days") { [weak self] in page.dismissedAt = self?.state.clock(); self?.refresh() }
        menu.choice("Exclude this tab") { [weak self] in page.excluded = true; self?.refresh() }
        return menu
    }

    private func bulkReview(_ pages: [ProductPage], in body: NSView, y: CGFloat) {
        guard !pages.isEmpty else { return }
        let menu = NSMenu()
        menu.choice("Dismiss these \(pages.count) suggestions") { [weak self] in
            guard let self = self else { return }
            for page in pages { page.dismissedAt = self.state.clock() }
            self.refresh()
        }
        menu.choice("Save these links, keep tabs open…") { [weak self] in
            guard let self = self, self.confirm("Save \(pages.count) links to Visit Later?",
                                                "All original tabs will stay open.", accept: "Save links") else { return }
            let eligible = self.state.suggestions
            for page in pages where eligible.contains(where: { $0 === page }) {
                if !self.state.savePage(page, linkOnly: true) { break }
            }
            self.refresh()
        }
        menu.popUp(positioning: nil, at: NSPoint(x: body.bounds.width - 228, y: y), in: body)
    }
}
