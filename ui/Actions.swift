import AppKit

@MainActor
extension ProductWindowController {
    func shortcut(_ event: NSEvent) -> Bool {
        guard event.type == .keyDown, window?.attachedSheet == nil else { return false }
        let flags = event.modifierFlags.intersection([.command, .shift, .option, .control])
        let key = event.charactersIgnoringModifiers?.lowercased() ?? ""
        if switcher != nil {
            if flags == [.command, .shift] && ["o", "p"].contains(key) {
                dismissSwitcher(restore: true)
                return true
            }
            return false
        }
        if event.keyCode == 48 && (flags == .control || flags == [.control, .shift]) {
            state.cycle(flags.contains(.shift) ? -1 : 1)
            refresh(.page)
            return true
        }
        if flags == [.command, .option] {
            switch event.keyCode {
            case 123, 124: state.cycle(event.keyCode == 123 ? -1 : 1); refresh(.page)
            default:
                switch key {
                case "s": perform(.toggleSidebar)
                case "i": perform(.tabInfo)
                case "p": perform(.switchPane)
                case "r": perform(.resources)
                case "l": perform(.address)
                case "b": perform(.library)
                case "d": if state.currentTab?.split == true { window?.makeFirstResponder(divider) }
                default: return false
                }
            }
            return true
        }
        if flags == [.command, .shift] {
            if key == prefs.saveKey { perform(.later); return true }
            switch key {
            case "p": showSwitcher(overview: false)
            case "o": perform(.overview)
            case "n": perform(.privateWindow)
            case "s": perform(state.currentTab?.split == true ? .unlink : .split)
            case "{", "[": state.cycle(-1); refresh(.page)
            case "}", "]": state.cycle(1); refresh(.page)
            case "g": perform(.group)
            default:
                if [123, 124].contains(event.keyCode), address.currentEditor() == nil, let tab = state.currentTab {
                    state.workspace.reorder(tab, by: event.keyCode == 123 ? -1 : 1)
                    refresh()
                    revealSelectedTab()
                } else { return false }
            }
            return true
        }
        guard flags == .command else { return false }
        switch key {
        case "l": perform(.focus)
        case "t": perform(.newTab)
        case "w": if let page = state.current { closePage(page, entire: true) } else { window?.performClose(nil) }
        case "r": perform(.reload)
        case "[": navigate(.back)
        case "]": navigate(.forward)
        case "d": perform(.bookmark)
        case "y": perform(.history)
        case ",": perform(.settings)
        case "f": perform(.find)
        case "1"..."9":
            guard let number = Int(key) else { return false }
            if state.selectStripPosition(number) { refresh(.page) }
        default: return false
        }
        return true
    }

    func localKey(_ event: NSEvent) -> Bool {
        if event.keyCode == 53 {
            if switcher != nil { dismissSwitcher(restore: true); return true }
            if popover?.isShown == true { popover?.close(); return true }
            if address.currentEditor() != nil { cancelAddress(); return true }
            if sidebarFilter.currentEditor() != nil || libraryFilter.currentEditor() != nil { return false }
            if state.sidebar { state.sidebar = false; refresh(.page); return true }
            if state.notice != nil { state.notice = nil; refresh(); return true }
        }
        if let overlay = switcher { return overlay.key(event) }
        if event.modifierFlags.contains(.control) && event.keyCode == 48 { return shortcut(event) }
        if event.keyCode == 44 && !event.modifierFlags.contains(.command) &&
            !(window?.firstResponder is NSTextView) && state.current?.screen == .library {
            window?.makeFirstResponder(libraryFilter)
            return true
        }
        return false
    }

    func perform(_ action: ProductAction) {
        guard state.available(action) else {
            if action == .privateWindow { state.inform("Private browsing is disabled until profile isolation is verified.") }
            else { state.inform("This action is unavailable for the current page or window.") }
            refresh()
            return
        }
        switch action {
        case .newTab: state.show(.dashboard); refresh(.address)
        case .focus: focusAddress()
        case .overview: showSwitcher(overview: true)
        case .library: state.sidebar = false; state.show(.library); refresh(.page)
        case .settings: state.show(.settings); refresh(.page)
        case .history: state.show(.history); refresh(.page)
        case .toggleSidebar:
            state.sidebar.toggle()
            refresh()
            if state.sidebar { window?.makeFirstResponder(sidebarFilter) } else { focusPage() }
        case .workspaceStrip: state.strip.toggle(); refresh()
        case .privateWindow: openPrivateSimulation()
        case .later: if let page = state.current { save(page) }
        case .newProject: createWorkspace()
        case .bookmark:
            guard let page = state.current else { return }
            if let existing = state.entries.first(where: { $0.bookmark && $0.url == page.url }) {
                state.removeEntry(existing.id)
            } else { state.saveLink(page.url, title: page.title, bookmark: true) }
            refresh()
        case .reload: navigate(.reload)
        case .split: splitMenu()
        case .unlink: state.unlink(); refresh(.page)
        case .switchPane:
            if let other = state.currentTab?.pages.first(where: { $0 !== state.current }) { select(other.key) }
        case .group: if let tab = state.currentTab { group(tab) }
        case .tabInfo: if let page = state.current { message("Tab details", page.details) }
        case .resources: showResources()
        case .downloads: showDownloads()
        case .protection: protectionPanel()
        case .address: fullAddress()
        case .find:
            let name = state.current?.title ?? "this page"
            state.inform("Find in \(name) is unavailable in this engine.")
            refresh()
        }
    }

    func submitAddress(_ text: String) {
        guard let page = state.current else { return }
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if let local = [ProductScreen.library, .history, .settings].first(where: { $0.address == trimmed }) {
            perform(local == .library ? .library : (local == .history ? .history : .settings))
            return
        }
        switch ProductAddress.parse(text) {
        case .url(let url): go(url, target: page)
        case .query(let query): webSearch(query, target: page)
        case .invalid:
            state.inform("Enter a web address without credentials or type a search.")
            refresh()
        }
    }

    func go(_ url: String, target: ProductPage? = nil, force: Bool = false) {
        if let page = target, !page.addressOnly, !page.protections.isEmpty,
           !confirm("Leave \(page.title)?", "This page may have unsaved work.", accept: "Leave page") { return }
        guard target == nil || state.current === target else { return }
        window?.makeFirstResponder(nil)
        state.open(url, in: target, force: force)
        refresh(.page)
    }

    func webSearch(_ text: String, target: ProductPage?) {
        let owner = state.profile
        if state.provider == nil {
            let prompt = NSAlert()
            prompt.messageText = "Choose a search provider"
            prompt.informativeText = state.simulated
                ? "This simulation will only display the selected search address."
                : "Only submitted searches go to this provider. Suggestions are off."
            for provider in ProductProvider.allCases { prompt.addButton(withTitle: provider.rawValue) }
            prompt.addButton(withTitle: "Cancel").keyEquivalent = "\u{1b}"
            let index = prompt.runModal().rawValue - NSApplication.ModalResponse.alertFirstButtonReturn.rawValue
            guard ProductProvider.allCases.indices.contains(index), state.profile == owner else { return }
            state.provider = ProductProvider.allCases[index]
        }
        if let provider = state.provider { go(provider.search(text), target: target) }
    }

    func reviewAddress(_ page: ProductPage) {
        guard state.current === page, state.newTab() != nil else { return }
        refresh(.address)
        if let editor = address.currentEditor() as? NSTextView {
            editor.insertText(page.url, replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
            editor.selectAll(nil)
        }
    }

    func navigate(_ kind: PageCommand.Kind) {
        guard let page = state.current, page.screen == .web else { return }
        if kind == .reload && (page.addressOnly || state.needsAddressReview(page)) {
            reviewAddress(page)
            return
        }
        if [.back, .forward].contains(kind) && page.load == .failed { return }
        if (page.load == .failed || page.load == .unloaded || page.savedID != nil) && kind == .reload {
            state.retry(page)
        } else if kind == .reload && page.protections == [ProductPage.editWarning] {
            let generation = page.generation
            guard confirm("Reload and discard edits?", "Odin cannot restore text entered on this page.",
                          accept: "Reload"), state.current === page, generation == page.generation else { return }
            state.navigate(page, kind: .reload, discardEdits: true)
        } else {
            if !page.protections.isEmpty && kind != .reload &&
                !confirm("Leave this page?", page.details, accept: "Continue") { return }
            state.navigate(page, kind: kind)
        }
        refresh(.page)
    }

    func saveLinkOnly(_ page: ProductPage) -> Bool {
        page.keep != .automatic || !page.protections.isEmpty || page.load != .ready ||
            (!state.simulated && confirmArchive == nil)
    }

    @discardableResult
    func finishSave(_ page: ProductPage, linkOnly: Bool) -> Bool {
        guard !state.isPrivate && !state.benchmark else { return false }
        guard state.locate(page.key)?.tab.split == false else {
            state.inform("Unlink the panes before saving one.")
            refresh()
            return false
        }
        let previous = state.current?.key
        let saved = state.savePage(page, linkOnly: linkOnly)
        refresh(state.current?.key != previous ? .page : .preserve)
        return saved
    }

    @discardableResult
    func save(_ page: ProductPage) -> Bool {
        guard !state.isPrivate && !state.benchmark else { return false }
        guard state.locate(page.key)?.tab.split == false else {
            state.inform("Unlink the panes before saving one.")
            refresh()
            return false
        }
        let linkOnly = saveLinkOnly(page)
        if linkOnly && !confirm("Save just the link?", "This page will stay open. Drafts and live activity are not saved.",
                                 accept: "Save link and keep open") { return false }
        return finishSave(page, linkOnly: linkOnly)
    }

    func reopenEntry(_ id: UUID) {
        state.reopen(id)
        refresh(.page)
    }

    func createWorkspace() {
        let fields = state.simulated && !state.isPrivate ? ["Workspace name", "Profile (Personal or Work)"] : ["Workspace name"]
        let current = state.name(of: state.profile)
        guard let result = ask("New workspace", fields, values: ["", current]), !result[0].isEmpty else { return }
        let profile = result.count > 1 ? result[1].lowercased() : "test"
        guard ["test", "personal", "work"].contains(profile) else {
            message("Unknown profile", "Choose Personal or Work in this simulation.")
            return
        }
        _ = state.addWorkspace(result[0], profile: profile == "work" ? "work" : "test")
        refresh(.address)
    }

    func group(_ tab: ProductTab) {
        if let name = ask("New group", ["Group name"])?.first, !name.isEmpty {
            state.workspace.put(tab, in: name)
            refresh()
        }
    }

    func message(_ heading: String, _ text: String) {
        let alert = NSAlert()
        alert.messageText = heading
        alert.informativeText = text
        alert.addButton(withTitle: "Done")
        alert.runModal()
    }

    func confirm(_ heading: String, _ text: String, accept: String) -> Bool {
        let alert = NSAlert()
        alert.messageText = heading
        alert.informativeText = text
        let acceptButton = alert.addButton(withTitle: accept)
        acceptButton.keyEquivalent = ""
        alert.addButton(withTitle: "Cancel").keyEquivalent = "\r"
        return alert.runModal() == .alertFirstButtonReturn
    }

    func ask(_ title: String, _ fields: [String], values: [String] = []) -> [String]? {
        let alert = NSAlert()
        alert.messageText = title
        let section = ProductBoard(frame: NSRect(x: 0, y: 0, width: 342, height: 60 * CGFloat(fields.count)))
        var inputs: [NSTextField] = []
        for (index, field) in fields.enumerated() {
            let y = CGFloat(index) * 60
            section.text(field, 0, y, 340, 22, size: 12, color: .labelColor)
            let input = NSTextField(string: values.indices.contains(index) ? values[index] : "")
            input.setAccessibilityLabel(field)
            section.place(input, 0, y + 23, 340, 26)
            inputs.append(input)
        }
        alert.accessoryView = section
        alert.addButton(withTitle: "Save")
        alert.addButton(withTitle: "Cancel").keyEquivalent = "\u{1b}"
        alert.window.initialFirstResponder = inputs.first
        guard alert.runModal() == .alertFirstButtonReturn else { return nil }
        return inputs.map { $0.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) }
    }

    func showNotice() {
        guard let note = state.notice, state.profile == note.profile else {
            noticeBar.isHidden = true
            noticeID = nil
            return
        }
        let width = min(560, board.bounds.width - 44)
        board.place(noticeBar, (board.bounds.width - width) / 2, board.bounds.height - 68, width, 50)
        noticeBar.isHidden = false
        if noticeID == note.id && noticeBar.subviews.first?.frame.width == width - (note.action == nil ? 55 : 169) { return }
        let fresh = noticeID != note.id
        noticeID = note.id
        noticeBar.clearContents()
        noticeBar.paint(Ink.panel, radius: 10, border: Ink.edge)
        noticeBar.text(note.text, 13, 6, width - (note.action == nil ? 55 : 169), 38, size: 12, wrap: true)
        if let action = note.action {
            let label: String
            switch action {
            case .copy: label = "Open copy"
            case .retry: label = state.simulated ? "Retry" : "Retry in Servo"
            case .restore: label = "Reload"
            case .library: label = "Library"
            }
            noticeBar.button(label, x: width - 146, y: 10, w: 104, h: 30, color: Ink.deep, fill: Ink.mint) { [weak self] in
                guard let self = self, self.state.profile == note.profile else { return }
                self.state.notice = nil
                switch action {
                case .copy(let url): self.go(url, force: true)
                case .retry(let key):
                    if let page = self.state.locate(key)?.page {
                        self.state.select(key)
                        self.state.retry(page)
                        self.refresh(.page)
                    }
                case .restore(let key): self.select(key)
                case .library: self.perform(.library)
                }
            }
        }
        noticeBar.icon("xmark", "Dismiss notification", width - 36, 11) { [weak self] in self?.state.notice = nil; self?.refresh() }
        if fresh {
            NSAccessibility.post(element: board, notification: .announcementRequested,
                                 userInfo: [.announcement: note.text, .priority: NSAccessibilityPriorityLevel.medium.rawValue])
            DispatchQueue.main.asyncAfter(deadline: .now() + 7) { [weak self] in
                guard let self = self, self.state.notice?.id == note.id else { return }
                self.state.notice = nil
                self.showNotice()
            }
        }
    }
}
