import Foundation
#if canImport(AppKit)
import AppKit
#endif

// A deliberately local, opt-in engine. No URLSession, web view or network is used.
@MainActor
final class SimulatedBrowserEngine: BrowserEngine {
    enum Fault: String, CaseIterable {
        case none = "Normal", offline = "Offline", signIn = "Unexpected sign-in"
        case ambiguous = "Unconfirmed content", unsupported = "Unsupported"
    }

    struct Snapshot: Codable, Equatable {
        let version: Int
        let key: PageKey
        let generation: UInt64
        let urls: [String]
        let index: Int
    }

    @MainActor
    final class Entry {
        var urls: [String] = []
        var index = -1
        var generation: UInt64 = 0
        var visible = false
        var unloaded = false
        var draft = ""
        var count = 0
        var url: String? { urls.indices.contains(index) ? urls[index] : nil }
        #if canImport(AppKit)
        var view: ProductDemoPage?
        #endif
    }

    var onEvent: ((PageEvent) -> Void)?
    var draftChanged: ((PageKey, Bool) -> Void)?
    var nextFault = Fault.none
    private(set) var pages = [PageKey: Entry]()
    private(set) var selected: PageKey?
    private(set) var surfaceRequests = 0
    private(set) var navigationCount = 0
    private var recovery = [PageKey: URL]()
    private let directory: URL

    init(directory: URL? = nil) {
        self.directory = directory ?? FileManager.default.temporaryDirectory
            .appendingPathComponent("Odin-Simulation-Recovery-\(UUID().uuidString)", isDirectory: true)
    }

    static func title(_ url: String) -> String {
        let routes = ["dolomites": "The Dolomites", "siusi": "Trail map", "itinerary": "Italy itinerary",
                      "forecast": "Alpine forecast", "bolzano": "Bolzano departures", "huts": "Mountain huts",
                      "tickets": "Train tickets", "sign-in": "Sign in", "conditions": "Trail conditions"]
        let parts = URLComponents(string: url)
        let path = parts?.path.split(separator: "/").last.map(String.init) ?? ""
        if let known = routes[path] { return known }
        if let number = Int(path) { return "Trail \(number)" }
        return parts?.host ?? "Test page"
    }

    func send(_ command: PageCommand) {
        let key = command.key
        let entry = pages[key] ?? Entry()
        func complete(_ outcome: PageEvent.Outcome, _ detail: String? = nil) {
            let url = entry.url
            onEvent?(PageEvent(command: command, outcome: outcome, url: url,
                               title: url.map(Self.title), detail: detail))
        }
        switch command.kind {
        case .open, .navigate, .restore, .back, .forward, .reload:
            guard command.generation > entry.generation else { return }
            entry.generation = command.generation
            pages[key] = entry
            navigationCount += 1
            let fault = nextFault
            nextFault = .none
            onEvent?(PageEvent(command: command, outcome: .started))
            guard pages[key] === entry && entry.generation == command.generation else { return }
            if fault == .offline { complete(.failed, "Simulated connection failure."); return }
            if fault == .unsupported { complete(.unsupported, "Simulated unsupported navigation."); return }
            switch command.kind {
            case .back, .forward:
                let next = entry.index + (command.kind == .back ? -1 : 1)
                guard entry.urls.indices.contains(next) else { complete(.unsupported, "No further history."); return }
                entry.index = next
            case .reload:
                guard entry.url != nil else { complete(.failed, "No loaded page."); return }
            case .restore:
                guard let file = recovery[key], let data = try? Data(contentsOf: file),
                      let saved = try? JSONDecoder().decode(Snapshot.self, from: data),
                      saved.version == 1, saved.key == key, saved.generation < command.generation,
                      saved.urls.indices.contains(saved.index), saved.urls[saved.index] == command.url else {
                    complete(.failed, "The simulation could not verify the recovery record.")
                    return
                }
                entry.urls = saved.urls
                entry.index = saved.index
                entry.unloaded = false
            default:
                guard let url = command.url.flatMap(ProductAddress.web) else { complete(.failed, "Invalid address."); return }
                entry.urls = Array(entry.urls.prefix(entry.index + 1))
                entry.urls.append(url)
                entry.index += 1
            }
            if fault == .signIn && entry.index >= 0 { entry.urls[entry.index] = "https://login.example/sign-in" }
            entry.draft = ""
            entry.count = 0
            draftChanged?(key, false)
            #if canImport(AppKit)
            entry.view = nil
            #endif
            complete(.succeeded, fault == .ambiguous ? "Unconfirmed simulation result" : nil)
        default:
            guard entry.generation == command.generation, pages[key] != nil else { return }
            switch command.kind {
            case .select:
                guard !entry.unloaded else { complete(.failed, "Restore this page first."); return }
                entry.visible = true
                selected = key
            case .hide:
                entry.visible = false
                if selected == key { selected = nil }
            case .close:
                pages[key] = nil
                recovery[key] = nil
                if selected == key { selected = nil }
            case .unload:
                guard !entry.visible && !entry.unloaded && entry.draft.isEmpty && entry.url != nil else {
                    complete(.failed, "Active or edited pages cannot be unloaded.")
                    return
                }
                let snapshot = Snapshot(version: 1, key: key, generation: command.generation,
                                        urls: entry.urls, index: entry.index)
                let file = directory.appendingPathComponent("\(UUID().uuidString).json")
                do {
                    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                    try JSONEncoder().encode(snapshot).write(to: file, options: .atomic)
                    let readback = try JSONDecoder().decode(Snapshot.self, from: Data(contentsOf: file))
                    guard readback == snapshot else { throw ProductStoreError.unconfirmed }
                } catch {
                    complete(.failed, "Simulation save failed. The page is still loaded.")
                    return
                }
                recovery[key] = file
                entry.unloaded = true
                #if canImport(AppKit)
                entry.view = nil
                #endif
            default: break
            }
            complete(.succeeded)
        }
    }

    #if canImport(AppKit)
    func surface(for key: PageKey) -> NSView? {
        surfaceRequests += 1
        guard let entry = pages[key], !entry.unloaded, let url = entry.url else { return nil }
        if entry.view == nil {
            let view = ProductDemoPage(url: url, draft: entry.draft, count: entry.count)
            view.changed = { [weak self, weak entry] text, count in
                guard let self = self, let entry = entry, self.pages[key] === entry else { return }
                entry.draft = text
                entry.count = count
                self.draftChanged?(key, !text.isEmpty)
            }
            entry.view = view
        }
        return entry.view
    }
    #endif
}

#if canImport(AppKit)
@MainActor
final class ProductDemoPage: ProductBoard {
    let address: String
    let editor = ProductField("Type a test draft", size: 15)
    let heading = NSTextField(labelWithString: "")
    let source = NSTextField(labelWithString: "")
    let countButton = ProductButton(frame: .zero)
    let instructions = NSTextField(wrappingLabelWithString: "Type here, switch tabs, then come back to check that each page kept its own input.")
    let art = ProductContour()
    var changed: ((String, Int) -> Void)?
    var counter: Int

    init(url: String, draft: String, count: Int) {
        address = url
        counter = count
        super.init(frame: .zero)
        paint(Ink.color(0xF3F2E9))
        art.paint(url.contains("atlas") ? Ink.color(0x284B67) : Ink.color(0x1E4036))
        art.layer?.masksToBounds = true
        heading.stringValue = SimulatedBrowserEngine.title(url)
        heading.textColor = Ink.ink
        heading.font = .systemFont(ofSize: 28, weight: .bold)
        heading.lineBreakMode = .byTruncatingTail
        source.stringValue = "SIMULATION   /   \(URLComponents(string: url)?.host ?? "Local")"
        source.font = .systemFont(ofSize: 12, weight: .semibold)
        source.textColor = Ink.accent
        instructions.font = .systemFont(ofSize: 15)
        instructions.textColor = Ink.onAccent
        editor.textColor = Ink.onAccent
        editor.placeholderAttributedString = NSAttributedString(string: "Type a test draft", attributes: [.foregroundColor: Ink.color(0x596961)])
        editor.stringValue = draft
        editor.paint(.white, radius: 6, border: Ink.color(0x90AA9E))
        editor.change = { [weak self] text in
            guard let self = self else { return }
            self.changed?(text, self.counter)
        }
        updateCounter()
        setAccessibilityLabel("Simulated page, \(heading.stringValue)")
    }

    required init?(coder: NSCoder) { fatalError("Programmatic page") }
    override var acceptsFirstResponder: Bool { true }
    private func updateCounter() {
        countButton.configure("Test click   \(counter)", icon: "hand.tap", help: "Test click, count \(counter)",
                              color: Ink.ink, fill: Ink.selected, border: nil, left: false, size: 13) { [weak self] in
            guard let self = self else { return }
            self.counter += 1
            self.updateCounter()
            self.changed?(self.editor.stringValue, self.counter)
        }
    }
    override func layout() {
        super.layout()
        let margin = max(24, (bounds.width - 590) / 2)
        let width = max(0, bounds.width - margin * 2)
        let top = max(95, min(165, bounds.height * 0.27))
        place(art, 0, 0, bounds.width, top)
        place(source, margin, top - 82, width, 20)
        place(heading, margin, top - 59, width, 44)
        place(instructions, margin, top + 23, width, 60)
        place(editor, margin, top + 90, width, 30)
        place(countButton, margin, top + 136, 144, 34)
    }
}
#endif
