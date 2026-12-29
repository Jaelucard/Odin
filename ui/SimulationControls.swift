import AppKit

@MainActor
private final class NativePressTarget: NSObject {
    private(set) var count = 0
    @objc func pressed(_ sender: NSButton) { count += 1 }
}

@MainActor
extension ProductWindowController {
    func seedExamples() {
        guard state.simulated, !state.isPrivate, !state.benchmark, !simulationSeeded, let dashboard = state.current else { return }
        simulationSeeded = true
        let initial = state.workspace
        let examples = [("https://farfield.example/guides/dolomites", "Trails"),
                        ("https://atlas.example/siusi?route=7", "Trails"),
                        ("https://rail.example/tickets", "Tickets")]
        for (url, name) in examples {
            if let page = state.open(url), let tab = state.locate(page.key)?.tab { initial.put(tab, in: name) }
        }
        initial.apply(.init(op: "fold", group: "Tickets"))
        if let first = initial.tabs.first, first.active === dashboard {
            initial.put(first, in: nil)
        }
        state.addWorkspace("Dev", profile: "work")
        state.addWorkspace("Design", profile: "work")
        state.switchWorkspace(initial)
        state.select(dashboard.key)
        guard state.entries.isEmpty else { return }
        var examplesToSave: [SavedPage] = []
        for (index, url) in ["https://rail.example/bolzano", "https://meteo.example/forecast",
                             "https://farfield.example/huts", "https://atlas.example/conditions"].enumerated() {
            var item = SavedPage(profile: "test", url: url, title: SimulatedBrowserEngine.title(url),
                                 now: state.clock().addingTimeInterval(-Double(index * 300)),
                                 bookmark: index == 3, permanent: index == 1)
            item.file(folder: "Travel/Italy", tags: index == 0 ? "Transit" : "Alpine")
            item.visits = 7 - index
            examplesToSave.append(item)
        }
        _ = state.persist(examplesToSave)
    }

    func populateSimulation(_ count: Int) {
        guard state.simulated, !state.isPrivate, !state.benchmark, let selected = state.current else { return }
        let start = state.workspace.tabs.count
        guard count > start else { return }
        for index in (start + 1)...count {
            let host = ["atlas", "meteo", "notes", "rail"][(index - 1) % 4]
            guard let page = state.open("https://\(host).example/walk/\(index)", force: true),
                  let tab = state.locate(page.key)?.tab else { continue }
            if index <= 10 { state.workspace.put(tab, in: "Routes") }
            else if index <= 16 { state.workspace.put(tab, in: "Research") }
        }
        state.select(selected.key)
        refresh()
    }

    func canSimulateUnload(_ page: ProductPage) -> Bool {
        simulation != nil && !state.isPrivate && !state.benchmark && page.key.profile == state.profile &&
        page.load == .ready && page.savedID == nil && page.keep == .automatic && page.protections.isEmpty &&
        state.locate(page.key)?.tab.split == false && !state.visible.contains(where: { $0 === page })
    }

    func simulateUnload(_ page: ProductPage) {
        guard canSimulateUnload(page), let simulation = simulation else { return }
        simulation.send(PageCommand(kind: .unload, key: page.key, generation: page.generation))
    }

    private func childSimulation(isPrivate: Bool, count: Int? = nil, smoke: Bool = false) {
        guard simulation != nil && !state.isPrivate && !state.benchmark else { return }
        let id = UUID()
        let child = ProductWindowController(engine: SimulatedBrowserEngine(), libraryStore: nil,
                                            privateMode: isPrivate, benchmark: false)
        child.smokeRequested = smoke
        childrenWindows[id] = child
        child.closed = { [weak self] in self?.childrenWindows[id] = nil }
        if let count = count { child.populateSimulation(count) }
        if let frame = window?.frame {
            child.window?.setFrameTopLeftPoint(NSPoint(x: frame.minX + 28, y: frame.maxY - 28))
        }
        child.showWindow(nil)
        child.window?.makeKeyAndOrderFront(nil)
    }

    func openPrivateSimulation() { childSimulation(isPrivate: true) }

    func simulationMenu() {
        guard let engine = simulation else { return }
        let menu = NSMenu()
        menu.choice("SIMULATION · No network traffic", enabled: false) {}
        if !state.isPrivate && !state.benchmark {
            menu.choice("Open 24-tab test window") { [weak self] in self?.childSimulation(isPrivate: false, count: 24) }
            menu.choice("Open 38-tab test window") { [weak self] in self?.childSimulation(isPrivate: false, count: 38) }
            menu.choice("Open private simulation") { [weak self] in self?.openPrivateSimulation() }
            menu.divider()
            menu.choice("Age three background pages by four days") { [weak self] in
                guard let self = self else { return }
                for page in self.state.workspace.pages.filter(self.canSimulateUnload).prefix(3) {
                    page.lastVisit = self.state.clock().addingTimeInterval(-4 * 86400)
                }
                self.refresh()
            }
            let candidate = state.workspace.pages.first(where: canSimulateUnload)
            menu.choice("Unload one eligible background page", enabled: candidate != nil) { [weak self] in
                if let candidate = candidate { self?.simulateUnload(candidate) }
            }
            menu.choice("Fail next library write", checked: state.failNextWrite) { [weak self] in
                self?.state.failNextWrite.toggle()
            }
            menu.choice("Run native smoke in a fresh window") { [weak self] in self?.childSimulation(isPrivate: false, smoke: true) }
        }
        let faults = menu.branch("Next navigation")
        for fault in SimulatedBrowserEngine.Fault.allCases {
            faults.choice(fault.rawValue, checked: engine.nextFault == fault) { [weak self] in
                self?.simulation?.nextFault = fault
                self?.state.inform("Next simulated navigation · \(fault.rawValue)")
                self?.refresh()
            }
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 150, y: tabRow.bounds.height), in: tabRow)
    }

    // A mounted stock pair provides a reference for this AppKit runtime. Its
    // behaviour is diagnostic only. Product controls must meet the same checks
    // on every runtime, including negative cases and exactly-once dispatch.
    private func probeAccessibility(_ check: (String, Bool) -> Void) -> [String: Any] {
        let panel = board.panel(10, 90, 360, 40, Ink.panel)
        defer { panel.removeFromSuperview() }
        let target = NativePressTarget()
        let stock = NSButton(title: "Reference", target: target, action: #selector(NativePressTarget.pressed(_:)))
        let field = NSTextField(string: "")
        stock.setAccessibilityLabel("Reference")
        field.setAccessibilityLabel("Reference field")
        panel.place(stock, 4, 6, 108, 28)
        panel.place(field, 116, 6, 126, 28)
        func describe(_ view: NSView) -> [String: Any] {
            ["role": view.accessibilityRole()?.rawValue ?? "missing", "element": view.isAccessibilityElement(),
             "label": view.accessibilityLabel() ?? "", "mounted": view.window === window]
        }
        var reference = describe(stock)
        reference["accepted"] = stock.accessibilityPerformPress()
        reference["actions"] = target.count

        var actions = 0
        let probe: NSButton = panel.button("Press once", x: 246, y: 6, w: 110) { actions += 1 }
        var observed = describe(probe)
        func press(_ name: String, allowed: Bool) {
            let before = actions
            let accepted = probe.accessibilityPerformPress()
            let delta = actions - before
            observed[name] = ["accepted": accepted, "actions": delta] as [String: Any]
            check("axPress-" + name, accepted == allowed && delta == (allowed ? 1 : 0))
        }
        probe.isEnabled = false
        press("disabled", allowed: false)
        probe.isEnabled = true
        panel.isHidden = true
        press("hidden", allowed: false)
        panel.isHidden = false
        press("enabled", allowed: true)
        probe.removeFromSuperview()
        press("detached", allowed: false)
        return ["NSButton": reference, "NSTextField": describe(field), "ProductButton": observed]
    }

    // Query through NSView and press through NSButton, as an AppKit caller
    // would. Observe the resulting state even when the selector returns false.
    private func checkAccessibility(_ check: (String, Bool) -> Void) -> [String: [String: Any]] {
        var evidence = [String: [String: Any]]()
        func button(_ identifier: String, in parent: NSView?) -> ProductButton? {
            parent?.subviews.first { $0.identifier?.rawValue == identifier } as? ProductButton
        }
        func inspect(_ name: String, _ view: NSView?, _ prefix: String, role: NSAccessibility.Role = .button) {
            let observed = view?.accessibilityRole()
            let label = view?.accessibilityLabel() ?? ""
            let mounted = view?.window === window && view?.isHiddenOrHasHiddenAncestor == false
            let element = view?.isAccessibilityElement() == true
            evidence[name] = ["role": observed?.rawValue ?? "missing", "label": label,
                              "mounted": mounted, "element": element]
            check("ax-" + name, mounted && element && observed == role && label.hasPrefix(prefix))
        }
        func activate(_ name: String, _ test: String, _ button: NSButton?, effect: () -> Bool) {
            let accepted = button?.accessibilityPerformPress() == true
            let changed = effect()
            evidence[name, default: [:]]["accepted"] = accepted
            evidence[name, default: [:]]["effect"] = changed
            check(test, accepted && changed)
        }
        let add = button("odin.newTab", in: tabRow)
        inspect("newTab", add, "New tab")
        let count = state.workspace.tabs.count
        activate("newTab", "axNewTabActivation", add) {
            state.current?.screen == .dashboard && state.workspace.tabs.count == count + 1
        }
        if let page = state.current, page.screen == .dashboard {
            let first = "https://nav.example/first"
            let second = "https://nav.example/second"
            address.submit?(first)
            address.submit?(second)
            inspect("address", address, "Address for nav.example", role: .textField)
            let steps: [(PageCommand.Kind, String, String)] = [
                (.back, "Back", first), (.forward, "Forward", second), (.reload, "Reload", second)
            ]
            for (kind, name, url) in steps {
                let control = button("odin.navigation.\(kind.rawValue)", in: tools)
                inspect(kind.rawValue, control, name)
                let prior = page.generation
                activate(kind.rawValue, "ax\(name)Activation", control) {
                    state.current === page && page.load == .ready && page.generation == prior + 1 &&
                    page.completed?.kind == kind && page.url == url && address.stringValue == url &&
                    simulation?.selected == page.key
                }
            }
        } else { check("axNavigationSetup", false) }

        showSwitcher(overview: false)
        inspect("commandField", switcher?.input, "Search or type a command", role: .textField)
        let openLibrary = button("odin.command.\(ProductAction.library.rawValue)", in: switcher?.list)
        inspect("openLibrary", openLibrary, "Open library, Command")
        activate("openLibrary", "axCommandActivation", openLibrary) {
            switcher == nil && state.current?.screen == .library
        }
        if switcher != nil { dismissSwitcher(restore: true) }

        let later = button("odin.later", in: tabRow)
        inspect("visitLater", later, "Visit Later")
        activate("visitLater", "axLaterActivation", later) {
            state.sidebar && !sidebar.isHidden && sidebarFilter.currentEditor() != nil
        }
        inspect("laterField", sidebarFilter, "Search library", role: .textField)
        if let item = state.entries.first(where: { $0.url == "https://rail.example/bolzano" && !$0.permanent }) {
            let list = sidebar.subviews.compactMap { $0 as? ProductScroll }.last?.documentView
            let entry = button("odin.entry.\(item.id.uuidString)", in: list)
            inspect("savedPage", entry, "Bolzano departures, rail.example")
            activate("savedPage", "axSavedPageActivation", entry) {
                !state.sidebar && state.current?.load == .ready && state.current?.url == item.url &&
                !state.entries.contains { $0.id == item.id }
            }
        } else { check("axSavedPageSetup", false) }
        if state.sidebar { perform(.toggleSidebar) }
        return evidence
    }

    // Runs on an explicitly requested simulation window only. Leaves the window
    // open for VoiceOver, focus-ring, rendering and manual interaction inspection.
    @discardableResult
    func runNativeSmoke() -> Bool {
        guard let engine = simulation, let native = window as? ProductWindow, !state.benchmark, !state.isPrivate else { return false }
        var checks = [String: Bool]()
        var images = [String: String]()
        var captureErrors = [String: String]()
        var stripEvidence = [String: Any]()
        func check(_ name: String, _ value: Bool) { checks[name] = value }
        func checkTitles(_ name: String) {
            board.layoutSubtreeIfNeeded()
            board.displayIfNeeded()
            guard let scroll = tabLane, let selected = state.currentTab,
                  let pixels = tabRow.bitmapImageRepForCachingDisplay(in: tabRow.bounds) else {
                check("visibleTitles-" + name, false)
                return
            }
            tabRow.cacheDisplay(in: tabRow.bounds, to: pixels)
            let viewport = tabRow.convert(scroll.contentView.bounds, from: scroll.contentView).intersection(tabRow.bounds)
            let sx = CGFloat(pixels.pixelsWide) / tabRow.bounds.width
            let sy = CGFloat(pixels.pixelsHigh) / tabRow.bounds.height
            var readable = 0
            var selectedReadable = false
            var visible = [[String: Any]]()
            for tab in state.workspace.tabs {
                guard let holder = tabTargets[tab.id],
                      let button = holder.subviews.first(where: { $0.identifier?.rawValue.hasPrefix("odin.tab.") == true }) as? ProductButton,
                      !button.isHiddenOrHasHiddenAncestor, button.window === native else { continue }
                let label = button.attributedTitle
                let textWidth = min(max(0, button.bounds.width - 23), ceil(label.size().width) + 4)
                let text = NSRect(x: 21, y: (button.bounds.height - 16) / 2, width: textWidth, height: 16)
                let frame = tabRow.convert(text, from: button)
                let clipped = frame.intersection(viewport).intersection(tabRow.convert(button.visibleRect, from: button))
                if clipped.isEmpty && tab !== selected { continue }
                var lightPixels = 0
                if !clipped.isEmpty && clipped.width > 0 && clipped.height > 0 {
                    let x0 = max(0, Int(clipped.minX * sx))
                    let x1 = min(pixels.pixelsWide, Int(clipped.maxX * sx))
                    // Sample only the central text band, outside the icon, close
                    // button, group underline and active tab borders.
                    let y0 = max(0, Int(8 * sy))
                    let y1 = min(pixels.pixelsHigh, Int(32 * sy))
                    for x in x0..<max(x0, x1) {
                        for y in y0..<max(y0, y1) {
                            if let color = pixels.colorAt(x: x, y: y)?.usingColorSpace(.sRGB),
                               color.alphaComponent > 0.7, color.redComponent > 0.50,
                               color.greenComponent > 0.50, color.blueComponent > 0.50 { lightPixels += 1 }
                        }
                    }
                }
                let ok = label.string.trimmingCharacters(in: .whitespaces) == tab.title &&
                    textWidth > 8 && clipped.height >= 14 && clipped.width >= textWidth * 0.8 && lightPixels >= 12
                if ok { readable += 1 }
                if tab === selected { selectedReadable = ok }
                visible.append(["title": tab.title, "selected": tab === selected, "frame": String(describing: frame),
                                "visible": String(describing: clipped), "lightPixels": lightPixels])
            }
            stripEvidence[name] = ["viewport": String(describing: viewport), "topInset": Double(scroll.contentInsets.top),
                                   "clip": String(describing: scroll.contentView.bounds), "labels": visible]
            check("visibleTitles-" + name, readable >= (viewport.width >= 470 ? 2 : 1))
            check("selectedTitle-" + name, selectedReadable)
        }
        // Render only this synthetic content view. No desktop, user windows, screen
        // recording API or accessibility permission is consulted.
        func capture(_ name: String) {
            guard CommandLine.arguments.contains("--ui-smoke"),
                  let path = ProcessInfo.processInfo.environment["ODIN_EVIDENCE_DIR"], !path.isEmpty else { return }
            let key = "png-" + name
            check(key, false)
            guard path.hasPrefix("/"), path != "/" else {
                captureErrors[name] = "Use an absolute, dedicated evidence directory."
                return
            }
            native.contentView?.layoutSubtreeIfNeeded()
            board.displayIfNeeded()
            guard let bitmap = board.bitmapImageRepForCachingDisplay(in: board.bounds) else {
                captureErrors[name] = "The content view did not supply a bitmap."
                return
            }
            board.cacheDisplay(in: board.bounds, to: bitmap)
            guard let png = bitmap.representation(using: .png, properties: [:]) else {
                captureErrors[name] = "PNG encoding failed."
                return
            }
            do {
                let directory = URL(fileURLWithPath: path, isDirectory: true)
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                let file = directory.appendingPathComponent("odin-\(name).png")
                try png.write(to: file, options: .withoutOverwriting)
                images[name] = file.path
                check(key, true)
            } catch { captureErrors[name] = error.localizedDescription }
        }
        func key(_ text: String, code: UInt16, flags: NSEvent.ModifierFlags) -> Bool {
            guard let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
                                               windowNumber: native.windowNumber, context: nil, characters: text,
                                               charactersIgnoringModifiers: text, isARepeat: false, keyCode: code) else { return false }
            return native.performKeyEquivalent(with: event)
        }
        let originalSize = board.bounds.size
        let initial = state.workspace
        check("dashboard", state.current?.screen == .dashboard)
        check("commandL", key("l", code: 37, flags: .command) && address.currentEditor() != nil)
        checkTitles("dashboard")
        capture("dashboard")
        let priorCount = initial.tabs.count
        let add = tabRow.subviews.first(where: { $0.identifier?.rawValue == "odin.newTab" }) as? ProductButton
        add?.performClick(nil)
        check("newTabButton", initial.tabs.count == priorCount + 1)
        let aURL = "https://smoke.example/one?from=shell"
        let bURL = "https://smoke.example/two?from=shell"
        address.submit?(aURL)
        let a = state.current
        let demo = a.flatMap { hosts[$0.key]?.surface as? ProductDemoPage }
        demo?.countButton.performClick(nil)
        check("firstInput", demo?.counter == 1 && address.stringValue == aURL)
        check("commandT", key("t", code: 17, flags: .command))
        address.submit?(bURL)
        let b = state.current
        let otherDemo = b.flatMap { hosts[$0.key]?.surface as? ProductDemoPage }
        check("secondInput", otherDemo?.counter == 0 && address.stringValue == bURL)
        if let a = a, let b = b, a !== b {
            select(a.key)
            check("returnToFirst", hosts[a.key]?.surface === demo && demo?.counter == 1 && engine.selected == a.key)
            state.split(with: b.key)
            refresh(.page)
            check("twoVisible", hosts.count == 2 && engine.pages[a.key]?.visible == true && engine.pages[b.key]?.visible == true)
            perform(.switchPane)
            check("focusedPeer", state.current === b && address.stringValue == bURL && engine.selected == b.key)
            capture("split")
            state.workspace.apply(.init(op: "ratio", ratio: 0.59))
            native.setContentSize(NSSize(width: 760, height: 540))
            state.sidebar = true
            refresh()
            check("overlay", deck.frame.minX == 0 && hosts.count == 2 && sidebar.frame.width == 320)
            native.setContentSize(NSSize(width: 620, height: 500))
            refresh()
            check("narrow", hosts.count == 1 && hosts[b.key] != nil && state.currentTab?.split == true)
            native.setContentSize(originalSize)
            state.sidebar = false
            refresh()
            check("ratioRestored", hosts.count == 2 && state.currentTab?.ratio == 0.59)
            perform(.unlink)
            simulateUnload(a)
            let count = engine.navigationCount
            let lookups = engine.surfaceRequests
            let commandO = key("o", code: 31, flags: [.command, .shift])
            check("overview", commandO && switcher?.overview == true && engine.navigationCount == count &&
                  engine.surfaceRequests == lookups && a.load == .unloaded)
            dismissSwitcher(restore: true)
            focusAddress()
            let commandP = key("p", code: 35, flags: [.command, .shift])
            check("palette", commandP && switcher?.overview == false && switcher?.input.currentEditor() != nil)
            capture("palette")
            dismissSwitcher(restore: true)
            check("escapeFocus", address.currentEditor() != nil)
            engine.nextFault = .offline
            select(a.key)
            check("restoreFailed", a.load == .failed && a.needsRestore)
            capture("failed-restore")
            perform(.reload)
            check("restoreRetry", a.load == .ready && a.url == aURL)
            focusAddress()
            state.failNextWrite = true
            save(a)
            check("writeFailure", state.locate(a.key) != nil && a.load == .ready && address.currentEditor() != nil)
            save(a)
            let saved = state.entries.first { $0.url == aURL }
            let archivedFocus = state.current?.screen == .dashboard
                ? (address.currentEditor() != nil && address.stringValue.isEmpty)
                : (address.currentEditor() == nil && state.current?.key != a.key)
            check("archive", saved != nil && state.locate(a.key) == nil && archivedFocus)
            if let saved = saved {
                engine.nextFault = .signIn
                reopenEntry(saved.id)
                check("unexpectedSignIn", state.entries.contains { $0.id == saved.id })
                if let live = state.current, let view = hosts[live.key]?.surface as? ProductDemoPage {
                    let draft = "Preserve this draft"
                    view.editor.stringValue = draft
                    view.editor.change?(draft)
                    let generation = live.generation
                    let count = engine.navigationCount
                    reopenEntry(saved.id)
                    check("reopenKeepsDraft", state.current === live && engine.navigationCount == count &&
                          view.editor.stringValue == draft && engine.pages[live.key]?.draft == draft)
                    state.retry(live)
                    refresh(.page)
                    check("retryUsesFreshKey", state.current !== live && live.generation == generation &&
                          engine.pages[live.key]?.draft == draft)
                } else { check("reopenKeepsDraft", false) }
                check("confirmedReopen", !state.entries.contains { $0.id == saved.id } && state.current?.url == aURL)
                if let live = state.current, let command = live.completed {
                    engine.onEvent?(PageEvent(command: command, outcome: .failed, detail: "Simulated renderer failure"))
                    check("rendererFailure", live.load == .failed && hosts[live.key]?.firstControl != nil)
                    perform(.reload)
                    check("rendererRetry", live.load == .ready && live.generation == command.generation + 1 &&
                          hosts[live.key]?.surface != nil)
                } else { check("rendererFailure", false) }
            }
        } else { check("twoDistinctKeys", false) }
        if let work = state.workspaces.first(where: { $0.profile == "work" }) {
            switchTo(work)
            check("profileScope", state.entries.isEmpty && state.history.isEmpty && hosts.values.allSatisfy { $0.surface == nil })
            let soleURL = "https://smoke.example/sole"
            address.submit?(soleURL)
            if let sole = state.current, sole.screen == .web, sole.url == soleURL, work.tabs.count == 1 {
                save(sole)
                check("archiveLastFocusesAddress", state.locate(sole.key) == nil &&
                      state.current?.screen == .dashboard && address.currentEditor() != nil &&
                      address.stringValue.isEmpty)
                if let entry = state.entries.first(where: { $0.url == soleURL }) { state.removeEntry(entry.id) }
            } else { check("archiveLastFocusesAddress", false) }
            switchTo(initial)
        } else { check("profileScope", false) }
        let accessibilityProbe = probeAccessibility(check)
        let accessibility = checkAccessibility(check)
        func focused(_ tab: ProductTab?) -> Bool {
            guard let tab = tab else { return false }
            return state.currentTab === tab && engine.selected == tab.active.key && address.stringValue == tab.active.url
        }
        for amount in [24, 38] {
            populateSimulation(amount)
            let order = initial.tabs.map(\.id)
            state.strip.toggle()
            refresh()
            state.strip.toggle()
            refresh()
            check("strip\(amount)", initial.tabs.map(\.id) == order && order.count == amount)
            native.setContentSize(NSSize(width: 620, height: 500))
            refresh()
            check("lane\(amount)", (tabLane?.documentView?.frame.width ?? 0) > (tabLane?.frame.width ?? 0))
            check("lastTab\(amount)", key("9", code: 25, flags: .command) && state.currentTab === initial.tabs.last)
            checkTitles("narrow-\(amount)")
            capture("narrow-\(amount)")
            check("nextTab\(amount)", key("\t", code: 48, flags: .control) && focused(initial.tabs.first))
            check("previousTab\(amount)", key("\t", code: 48, flags: [.control, .shift]) && focused(initial.tabs.last))
            check("firstTab\(amount)", key("1", code: 18, flags: .command) && state.currentTab === initial.tabs.first)
            checkTitles("first-\(amount)")
            check("rightTab\(amount)", key("\u{F703}", code: 124, flags: [.command, .option]) &&
                  focused(initial.tabs.dropFirst().first))
            check("leftTab\(amount)", key("\u{F702}", code: 123, flags: [.command, .option]) && focused(initial.tabs.first))
            native.setContentSize(originalSize)
            refresh()
            if amount == 24 {
                showSwitcher(overview: true)
                capture("overview-24")
                dismissSwitcher(restore: true)
            }
        }
        let failed = checks.filter { !$0.value }.map(\.key).sorted()
        let result: [String: Any] = ["passed": failed.isEmpty, "checks": checks, "failed": failed, "simulation": true,
                                    "images": images, "captureErrors": captureErrors, "tabStrip": stripEvidence,
                                    "accessibility": accessibility, "accessibilityProbe": accessibilityProbe]
        if let data = try? JSONSerialization.data(withJSONObject: result, options: [.sortedKeys]) {
            FileHandle.standardOutput.write(Data("ODIN_UI_SMOKE ".utf8) + data + Data("\n".utf8))
        }
        let summary = failed.isEmpty ? "\(checks.count) native simulation checks passed." : "Smoke failed · \(failed.joined(separator: ", "))"
        state.inform(summary)
        refresh(.page)
        return failed.isEmpty
    }
}
