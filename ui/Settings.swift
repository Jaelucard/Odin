import AppKit

@MainActor
extension ProductWindowController {
    func settingsPage(_ host: ProductHost) {
        let view = host.body
        let width = view.bounds.width
        let height = view.bounds.height
        let narrow = width < 700
        let old = view.subviews.compactMap { $0 as? ProductScroll }.last
        let previous = old?.identifier?.rawValue == settingsSection ? old?.contentView.bounds.origin.y ?? 0 : 0
        view.clearContents()
        let categories = ["Appearance", "Commands", "Search", "Memory", "Privacy", "About"]
        if narrow {
            view.text("Settings", 18, 15, 142, 36, size: 20, weight: .semibold)
            view.button(settingsSection + "   ⌄", x: width - 178, y: 16, w: 158, h: 33, color: Ink.accent, fill: Ink.selected) { [weak self, weak view] in
                guard let self = self, let view = view else { return }
                let menu = NSMenu()
                for name in categories {
                    menu.choice(name, checked: name == self.settingsSection) { [weak self] in self?.settingsSection = name; self?.refresh() }
                }
                menu.popUp(positioning: nil, at: NSPoint(x: width - 180, y: 53), in: view)
            }
        } else {
            let rail = view.panel(0, 0, 202, height, Ink.panel)
            rail.text("Settings", 18, 15, 165, 39, size: 21, weight: .semibold)
            for (index, name) in categories.enumerated() {
                let selected = settingsSection == name
                let icon = ["rectangle.3.group", "command", "magnifyingglass", "memorychip", "lock", "info.circle"][index]
                rail.button("  \(name)", icon: icon, x: 11, y: 72 + CGFloat(index) * 38, w: 180, h: 34,
                            color: selected ? Ink.accent : Ink.ink, fill: selected ? Ink.selected : .clear,
                            left: true, size: 13) { [weak self] in self?.settingsSection = name; self?.refresh() }
            }
        }
        let x: CGFloat = narrow ? 0 : 202
        let top: CGFloat = narrow ? 58 : 0
        let pageWidth = width - x
        let w = min(690, pageWidth - 40)
        let left = (pageWidth - w) / 2
        let rows = ProductBoard()
        rows.text(settingsSection, left, 13, w, 42, size: 24, weight: .semibold)
        rows.text("\(state.name(of: state.profile))   ·   Changes apply in this session", left, 57, w, 24, size: 12, color: Ink.muted)
        var y: CGFloat = 98
        func option(_ title: String, value: String, action: @escaping () -> Void) {
            let size = min(144, w * 0.39)
            rows.text(title, left, y, w - size - 10, 37, size: 13, weight: .medium)
            rows.button(value, help: "\(title), \(value)", x: left + w - size, y: y + 3, w: size, h: 30,
                        color: Ink.accent, fill: Ink.selected, action: action)
            y += 46
        }
        func toggle(_ title: String, _ key: WritableKeyPath<ProductPreferences, Bool>) {
            option(title, value: prefs[keyPath: key] ? "On" : "Off") { [weak self] in
                self?.prefs[keyPath: key].toggle()
                self?.refresh()
            }
        }
        func subheading(_ title: String) {
            rows.text(title, left, y, w, 34, size: 15, color: Ink.accent, weight: .semibold)
            y += 40
        }
        func explanation(_ text: String) {
            let lines = max(2, ceil(CGFloat(text.count) / max(20, (w - 10) / 7)))
            let height = lines * 19 + 18
            rows.text(text, left, y, w, height, size: 13, color: Ink.muted, wrap: true)
            y += height + 8
        }
        switch settingsSection {
        case "Appearance":
            if !state.isPrivate {
                option("Workspace strip", value: state.strip ? "On" : "Off") { [weak self] in self?.perform(.workspaceStrip) }
                toggle("Lead dashboard with workspaces", \.projectFirst)
                toggle("Visit Later inside the address field", \.visitLaterButton)
            }
            toggle("Use a second line for long addresses", \.wrapAddress)
            toggle("Show both addresses in split view", \.separateAddresses)
            toggle("Use host names for tab titles", \.compactTitles)
            option("Minimum tab width", value: "\(Int(prefs.minimumTabWidth)) pt") { [weak self] in
                guard let self = self else { return }
                self.prefs.minimumTabWidth = self.prefs.minimumTabWidth >= 160 ? 120 : self.prefs.minimumTabWidth + 20
                self.refresh()
            }
            explanation("⌘L always edits the entire address. Use ⌥⌘L for an expanded, selectable view. Below 730 pt a linked pair keeps its ratio and shows a pane switcher.")
        case "Commands":
            toggle("Pinned shortcuts", \.showPinned)
            toggle("Recent tabs before typing", \.showRecent)
            option("Save for later", value: "⇧⌘" + prefs.saveKey.uppercased()) { [weak self] in
                guard let self = self else { return }
                let keys = ["d", "l", "v"]
                self.prefs.saveKey = keys[((keys.firstIndex(of: self.prefs.saveKey) ?? 0) + 1) % keys.count]
                self.refresh()
            }
            option("Pinned actions", value: "Choose…") { [weak self, weak rows] in
                guard let self = self, let rows = rows else { return }
                let menu = NSMenu()
                for action in ProductAction.allCases where self.state.available(action) {
                    menu.choice(action.rawValue, checked: self.prefs.pinned.contains(action)) { [weak self] in
                        guard let self = self else { return }
                        if self.prefs.pinned.contains(action) { self.prefs.pinned.removeAll { $0 == action } }
                        else { self.prefs.pinned.append(action) }
                    }
                }
                menu.popUp(positioning: nil, at: NSPoint(x: left + w - 182, y: 253), in: rows)
            }
            subheading("Local ranking")
            explanation("Choose a source to rank it first. Use the Sources menu in Commands to hide individual sources.")
            for (index, source) in prefs.ranking.enumerated() {
                option("\(index + 1). \(source.rawValue)", value: index == 0 ? "First" : "Move to top") { [weak self] in
                    self?.prefs.ranking.removeAll { $0 == source }
                    self?.prefs.ranking.insert(source, at: 0)
                    self?.refresh()
                }
            }
            subheading("Custom commands")
            option("Local address shortcut", value: "Add…") { [weak self] in
                guard let self = self, let values = self.ask("New local command", ["Command name", "HTTP or HTTPS address"]) else { return }
                guard let url = ProductAddress.web(values[1]), !values[0].isEmpty else {
                    self.message("Invalid command", "Use a name and a web address without credentials.")
                    return
                }
                self.prefs.commands[values[0]] = url
                self.refresh()
            }
            for name in prefs.commands.keys.sorted() {
                option(name, value: "Remove") { [weak self] in self?.prefs.commands[name] = nil; self?.refresh() }
            }
        case "Search":
            subheading("Search provider")
            option("Ask on first search", value: state.provider == nil ? "Selected" : "Reset") { [weak self] in
                self?.state.provider = nil
                self?.refresh()
            }
            for provider in ProductProvider.allCases {
                option(provider.rawValue, value: state.provider == provider ? "Selected" : "Choose") { [weak self] in
                    self?.state.provider = provider
                    self?.refresh()
                }
            }
            explanation("Suggestions are off. Command searches stay local until you explicitly select web search. The simulation never sends a network request.")
        case "Memory":
            option("Open pages and protections", value: "Resources") { [weak self] in self?.showResources() }
            explanation("Keep loaded protects against automatic unloading. Keep running also prevents suspension. Pinning only organises tabs. Use the tab menu to choose a policy.")
            explanation(state.simulated ? "Only the simulation can inject test unloads. It checks visibility and draft state, writes a recovery record and reads it back before releasing a view." :
                        "The policy adapter must confirm changes. Resource estimates and automatic unloading are unavailable unless the engine supplies them.")
            if !state.isPrivate {
                let excluded = state.profilePages.filter(\.excluded)
                if !excluded.isEmpty {
                    subheading("Excluded from cleanup")
                    for page in excluded {
                        option(page.title, value: "Include") { [weak self] in page.excluded = false; self?.refresh() }
                    }
                }
            }
        case "Privacy":
            if !state.isPrivate && !state.benchmark {
                option("Remember history this session", value: state.rememberHistory ? "On" : "Off") { [weak self] in
                    guard let self = self else { return }
                    self.state.rememberHistory.toggle()
                    self.refresh()
                }
                explanation("Pausing stops new timeline entries for this profile. Open tabs and links you save can still store their addresses.")
            }
            subheading("Profile boundaries")
            explanation(state.simulated ? "Profiles use separate simulated pages, history and libraries. Private simulation uses a separate engine and a temporary window without history or saved pages." :
                        "Only the test profile is available. Additional profiles and private browsing are disabled until site-data isolation is verified.")
            subheading("Protection")
            explanation("Strict filtering is a design goal. This build cannot confirm blocking, site exceptions, camera prompts or password integrations. Avoid personal data.")
            subheading("Data on this device")
            explanation(state.simulated
                        ? "Simulation uses a temporary library. Private simulation keeps no library or history."
                        : "This test profile stores local links, recent addresses for saved tabs and session details such as URLs, titles and Keep settings. It cannot restore entered text. The timeline and workspace layout stay in memory.")
            explanation("Odin sends no crash reports or search suggestions. Submitting a search sends the query to the provider you select.")
        default:
            subheading("Odin for macOS")
            explanation(state.simulated ? "You are using a local simulation. It can test browsing workflows without loading real sites." :
                        "Prototype using the supplied Servo engine. Page compatibility and recovery depend on the engine and policy adapter.")
            explanation("Downloads, PDF preview, Reader, credential providers, import and export, updates and add-ons are not connected in this prototype.")
        }
        rows.frame = NSRect(x: 0, y: 0, width: pageWidth, height: y + 24)
        let scroll = view.scroll(x, top, pageWidth, height - top, document: rows)
        scroll.identifier = NSUserInterfaceItemIdentifier(settingsSection)
        scroll.go(y: previous)
    }
}
