import Foundation

func productTabCount(_ count: Int) -> String { "\(count) " + (count == 1 ? "tab" : "tabs") }

// Pure window state. Commands drain only after the entire mutation has completed.
// This allows BrowserEngine.send to synchronously call back into the controller.
enum ProductScreen: String {
    case dashboard = "New tab", web = "Page", library = "Library", history = "History", settings = "Settings"
    var address: String {
        switch self {
        case .dashboard, .web: return ""
        case .library: return "odin://library"
        case .history: return "odin://history"
        case .settings: return "odin://settings"
        }
    }
}

enum ProductLoad: String {
    case local = "Local", loading = "Loading", ready = "Loaded", unloaded = "Unloaded", failed = "Failed"
}

enum ProductKeep: String, CaseIterable {
    case automatic, loaded = "keep_loaded", running = "keep_running"
    var label: String {
        switch self {
        case .automatic: return "Automatic"
        case .loaded: return "Keep loaded"
        case .running: return "Keep running"
        }
    }
}

enum ProductPin: String, Codable { case none, project, profile }

enum SessionCloseChoice { case retry, stay, closeAnyway }

final class ProductPage {
    static let editWarning = "Possible unsaved edits"
    static let unverifiedNavigation = "Unverified navigation"
    var addressOnly: Bool {
        needsRestore && load == .failed && !hasSurface && protections.contains(Self.unverifiedNavigation)
    }
    let key: PageKey
    var screen: ProductScreen
    var generation: UInt64 = 0
    var url: String
    var loadedURL: String?
    var reviewOnFailure = false
    var title: String
    var load: ProductLoad = .local
    var pending: PageCommand?
    var completed: PageCommand?
    var failure: String?
    var lastVisit: Date
    var visits = 0
    var keep: ProductKeep = .automatic
    var protections = Set<String>()
    var excluded = false
    var dismissedAt: Date?
    var savedID: UUID?
    var needsRestore = false
    var restoreURL: String?
    var hasSurface = false
    var history = [String]()
    var scrollY: Double?

    init(_ key: PageKey, screen: ProductScreen, now: Date) {
        self.key = key
        self.screen = screen
        url = screen.address
        title = screen.rawValue
        lastVisit = now
    }

    var host: String { URLComponents(string: url)?.host ?? screen.rawValue }
    var symbol: String {
        if load == .unloaded { return "moon" }
        if load == .failed { return "exclamationmark.triangle" }
        switch screen {
        case .dashboard: return "hexagon"
        case .library: return "books.vertical"
        case .history: return "clock.arrow.circlepath"
        case .settings: return "gearshape"
        case .web: return url.lowercased().contains(".pdf") ? "doc.richtext" : "globe"
        }
    }

    var details: String {
        let reasons = protections.sorted().joined(separator: ", ")
        let time = DateFormatter.localizedString(from: lastVisit, dateStyle: .short, timeStyle: .short)
        return [title, url, "\(load.rawValue) · \(keep.label)", reasons, "Last used \(time)"]
            .filter { !$0.isEmpty }.joined(separator: "\n")
    }
}

final class ProductTab {
    let id = UUID()
    var pages: [ProductPage]
    var active: ProductPage
    var group: String?
    var pin: ProductPin = .none
    var ratio: Double = 0.5
    init(_ page: ProductPage) { pages = [page]; active = page }
    var split: Bool { pages.count == 2 }
    // Only the beginning fits in a narrow tab. Keep the command target first
    // without swapping the panes or changing their divider.
    var title: String { stripTitle(hosts: false) }
    func stripTitle(hosts: Bool) -> String {
        func name(_ page: ProductPage) -> String {
            hosts && page.screen == .web ? page.host : page.title
        }
        guard let peer = pages.first(where: { $0 !== active }) else { return name(active) }
        return SharedShell.title(name(active), peer: name(peer))
    }
    func contains(_ key: PageKey) -> Bool { pages.contains { $0.key == key } }
}

final class ProductWorkspace {
    let id = UUID()
    let profile: String
    var name: String
    var tabs = [ProductTab]()
    var selected: ProductTab?
    var folded = Set<String>()
    var scrollX: Double = 0

    init(_ name: String, profile: String) { self.name = name; self.profile = profile }
    var pages: [ProductPage] { tabs.flatMap(\.pages) }
    var groups: [String] {
        tabs.compactMap(\.group).reduce(into: [String]()) { if !$0.contains($1) { $0.append($1) } }
    }

    // Keep the members contiguous. Moving between groups is an explicit action.
    @discardableResult
    func put(_ tab: ProductTab, in group: String?) -> Bool {
        guard tabs.contains(where: { $0 === tab }) else { return false }
        return apply(.init(op: "group", id: tab.active.key.tab, group: group?.precomposedStringWithCanonicalMapping))
    }

    @discardableResult
    func pin(_ tab: ProductTab, as kind: ProductPin) -> Bool {
        guard tabs.contains(where: { $0 === tab }) else { return false }
        return apply(.init(op: "pin", id: tab.active.key.tab, pin: kind))
    }

    // Crossing another group moves the whole block without splitting it.
    func reorder(_ tab: ProductTab, by delta: Int) {
        guard tabs.contains(where: { $0 === tab }) else { return }
        apply(.init(op: "reorder", id: tab.active.key.tab, delta: delta))
    }
}

struct ProductVisit {
    let key: PageKey
    let title: String
    let url: String
    let time: Date
}

struct ProductNotice {
    enum Action {
        case copy(String), restore(PageKey), retry(PageKey), library
    }
    let id = UUID()
    let profile: String
    let text: String
    let action: Action?
}

struct ProductLayout: Equatable, Decodable {
    let overlay: Bool
    let collapsed: Bool
    let sidebar: Double
    let left: Double
    let right: Double
    static let divider = 10.0
    static let minPane = 360.0
    init(width: Double, split: Bool, ratio: Double, showLibrary: Bool) {
        if let result = SharedShell.layout(width: width, split: split, ratio: ratio, showLibrary: showLibrary) {
            self = result
            return
        }
        overlay = showLibrary
        collapsed = split
        sidebar = 0
        left = width.isFinite ? max(0, width) : 0
        right = 0
    }
}

final class ProductSession {
    let simulated: Bool
    let isPrivate: Bool
    let benchmark: Bool
    let libraryStore: ProductLibraryStore?
    var clock: () -> Date = Date.init
    var confirmArchive: ((PageKey, UInt64, String) throws -> Bool)?
    var readIdentity: ((PageKey, UInt64, String) -> String?)?
    var releasedTitle: ((PageKey, String) -> String?)?
    var confirmReopen: ((PageKey, UInt64, String) -> Bool)?
    var confirmReopenSession: ((PageKey, UInt64, String) throws -> Bool)?
    var onReopenSessionFailure: ((ProductPage, UUID, UInt64, String, String, UUID?) -> Void)?
    var onKeepChange: ((PageKey, UInt64, String) -> Bool)?
    var canRestartReload: ((PageKey, UInt64, String) -> Bool)?
    var workspaces: [ProductWorkspace]
    var workspace: ProductWorkspace
    var profile: String { workspace.profile }
    var current: ProductPage? { workspace.selected?.active }
    var currentTab: ProductTab? { workspace.selected }
    var profileSpaces: [ProductWorkspace] { workspaces.filter { $0.profile == profile } }
    var profilePages: [ProductPage] { profileSpaces.flatMap(\.pages) }

    @discardableResult
    func reflectEdits(_ key: PageKey, generation: UInt64, editing: Bool) -> Bool {
        guard let page = locate(key)?.page, page.generation == generation else { return false }
        if editing { return page.protections.insert(ProductPage.editWarning).inserted }
        return page.protections.remove(ProductPage.editWarning) != nil
    }

    var hasPossibleEdits: Bool {
        profilePages.contains { $0.protections.contains(ProductPage.editWarning) }
    }

    func needsAddressReview(_ page: ProductPage) -> Bool {
        guard page.load == .failed else { return false }
        if page.reviewOnFailure { return true }
        guard page.completed != nil else { return false }
        if let loaded = page.loadedURL, page.url != loaded { return true }
        return !simulated && page.savedID == nil
    }
    var visible: [ProductPage] {
        guard let selected = workspace.selected else { return [] }
        return compactSplit ? [selected.active] : selected.pages
    }
    var sharedPins: [ProductTab] {
        profileSpaces.filter { $0 !== workspace }.flatMap(\.tabs).filter { $0.pin == .profile }
    }
    var compactSplit = false
    var preferences = ProductPreferences()
    var sidebar = false
    var pinnedSidebar = false
    var strip = false
    var sidebarSection: LibrarySection = .later
    var notice: ProductNotice?
    private var pausedHistory = Set<String>()
    var rememberHistory: Bool {
        get { !isPrivate && !benchmark && !pausedHistory.contains(profile) }
        set {
            if newValue { pausedHistory.remove(profile) }
            else { pausedHistory.insert(profile) }
        }
    }
    var visits = [ProductVisit]()
    var closed = [ProductVisit]()
    var recentlyClosed: [ProductVisit] { closed.filter { $0.key.profile == profile } }
    var history: [ProductVisit] { visits.filter { $0.key.profile == profile } }
    var records = [SavedPage]()
    var libraryReadError: String?
    var providers = [String: ProductProvider]()
    var provider: ProductProvider? {
        get { providers[profile] }
        set { providers[profile] = newValue }
    }
    var lastRegularWorkspace: ProductWorkspace
    var failNextWrite = false
    var queued = [PageCommand]()
    var seenKeys = Set<PageKey>()
    var presented = [PageKey: UInt64]()
    var focused: PageKey?

    init(simulated: Bool, isPrivate: Bool = false, benchmark: Bool = false,
         libraryStore: ProductLibraryStore? = nil) {
        precondition(!isPrivate || simulated, "Private windows require isolated simulation")
        self.simulated = simulated
        self.isPrivate = isPrivate
        self.benchmark = benchmark
        self.libraryStore = (isPrivate || benchmark) ? nil : libraryStore
        let project = ProductWorkspace(isPrivate ? "Private" : (simulated && !benchmark ? "Italy" : "Workspace"),
                                       profile: isPrivate ? "private-\(UUID().uuidString)" : "test")
        workspace = project
        lastRegularWorkspace = project
        workspaces = [project]
        if let store = self.libraryStore {
            do {
                let existing = try store.load()
                guard existing.allSatisfy({ $0.profile == "test" || (simulated && $0.profile == "work") }) else {
                    throw ProductStoreError.wrongProfile
                }
                records = existing
            } catch {
                libraryReadError = "Could not read the library. Saving is disabled to preserve the file."
            }
        }
        if !benchmark { _ = newTab() }
    }

    func name(of id: String) -> String {
        if isPrivate { return "Private" }
        if id == "test" { return simulated && !benchmark ? "Personal" : "Test" }
        return "Work"
    }

    func inform(_ text: String, action: ProductNotice.Action? = nil) {
        notice = ProductNotice(profile: profile, text: text, action: action)
    }

    func locate(_ key: PageKey) -> (space: ProductWorkspace, tab: ProductTab, page: ProductPage)? {
        for space in workspaces where space.profile == key.profile {
            for tab in space.tabs {
                if let page = tab.pages.first(where: { $0.key == key }) { return (space, tab, page) }
            }
        }
        return nil
    }

    @discardableResult
    func newTab(_ screen: ProductScreen = .dashboard, key suppliedKey: PageKey? = nil) -> ProductPage? {
        let key = suppliedKey ?? PageKey(profile: profile, tab: UUID().uuidString)
        guard key.profile == profile, !key.tab.isEmpty, !seenKeys.contains(key) else { return nil }
        let page = ProductPage(key, screen: screen, now: clock())
        guard workspace.apply(.init(op: "open", id: key.tab), adding: page) else { return nil }
        seenKeys.insert(key)
        return page
    }

    func show(_ screen: ProductScreen) {
        if screen != .dashboard, let page = workspace.pages.first(where: { $0.screen == screen }) {
            select(page.key)
        } else {
            _ = newTab(screen)
        }
    }

    @discardableResult
    func addWorkspace(_ rawName: String, profile requested: String? = nil) -> ProductWorkspace? {
        let name = rawName.trimmingCharacters(in: .whitespacesAndNewlines)
        let owner = requested ?? profile
        guard !isPrivate, !name.isEmpty, owner == "test" || (simulated && !benchmark && owner == "work") else { return nil }
        let project = ProductWorkspace(String(name.prefix(48)), profile: owner)
        workspaces.append(project)
        switchWorkspace(project)
        return project
    }

    func switchWorkspace(_ target: ProductWorkspace) {
        guard workspaces.contains(where: { $0 === target }),
              target.profile == profile || (simulated && !isPrivate && !benchmark) else { return }
        if target.profile != profile {
            sidebar = false
            pinnedSidebar = false
            sidebarSection = .later
        }
        notice = nil
        workspace = target
        if !isPrivate { lastRegularWorkspace = target }
        if let page = current { activate(page) } else if !benchmark { _ = newTab() }
    }

    func select(_ key: PageKey) {
        // Cross-profile switches always go through the explicit workspace picker.
        guard key.profile == profile, let found = locate(key),
              found.space.apply(.init(op: "select", id: key.tab)) else { return }
        workspace = found.space
        if !isPrivate { lastRegularWorkspace = workspace }
        activate(found.page)
    }

    private func activate(_ page: ProductPage) {
        page.lastVisit = clock()
        if page.load == .unloaded { navigate(page, kind: .restore, to: page.url) }
    }

    private enum StripTarget {
        case tab(ProductTab)
        case foldedGroup(String)
    }

    private var stripTargets: [StripTarget] {
        var targets = sharedPins.map(StripTarget.tab)
        var seenFolded = Set<String>()
        for tab in workspace.tabs {
            if let group = tab.group, workspace.folded.contains(group) {
                if seenFolded.insert(group).inserted {
                    targets.append(.foldedGroup(group))
                }
                continue
            }
            targets.append(.tab(tab))
        }
        return targets
    }

    @discardableResult
    func selectStripPosition(_ number: Int) -> Bool {
        guard (1...9).contains(number) else { return false }
        let targets = stripTargets
        guard !targets.isEmpty else { return false }
        let index = number == 9 ? targets.count - 1 : number - 1
        guard targets.indices.contains(index) else { return false }
        switch targets[index] {
        case .tab(let tab):
            guard tab.active.key.profile == profile else { return false }
            select(tab.active.key)
            return true
        case .foldedGroup(let group):
            let target = (workspace.selected?.group == group ? workspace.selected : nil)
                ?? workspace.tabs.first { $0.group == group }
            guard let chosen = target, chosen.active.key.profile == profile,
                  workspace.apply(.init(op: "fold", group: group)) else { return false }
            select(chosen.active.key)
            return true
        }
    }

    func cycle(_ delta: Int) {
        guard workspace.apply(.init(op: "cycle", delta: delta)), let page = current else { return }
        if !isPrivate { lastRegularWorkspace = workspace }
        activate(page)
    }

    func reopenClosed(_ key: PageKey? = nil) {
        guard !isPrivate, !benchmark,
              let index = closed.firstIndex(where: { $0.key.profile == profile && (key == nil || $0.key == key) }) else {
            inform("No recently closed page is available to reopen.")
            return
        }
        if open(closed[index].url, force: true) != nil { closed.remove(at: index) }
    }

    func close(_ key: PageKey, entireTab: Bool = false, remember: Bool = false) {
        guard key.profile == profile, let found = locate(key) else { return }
        let pages = entireTab ? found.tab.pages : [found.page]
        let active = found.tab.active
        guard found.space.apply(.init(op: "close", id: key.tab, whole: entireTab), removing: pages) else { return }
        if remember && rememberHistory {
            for page in pages.sorted(by: { $0 !== active && $1 === active }) where
                page.screen == .web && page.protections.isEmpty && ProductAddress.web(page.url) == page.url {
                let deferred = page.load == .unloaded && page.needsRestore && page.restoreURL == page.url
                let ready = page.load == .ready && !page.reviewOnFailure &&
                    (canRestartReload?(page.key, page.generation, page.url) ?? simulated)
                if ready || deferred {
                    closed.insert(ProductVisit(key: page.key, title: page.title, url: page.url, time: clock()), at: 0)
                    if recentlyClosed.count > 25, let last = closed.lastIndex(where: { $0.key.profile == profile }) {
                        closed.remove(at: last)
                    }
                }
            }
        }
        for page in pages {
            if page.generation > 0 { emit(.close, page) }
            presented[page.key] = nil
        }
        if workspace === found.space {
            if current == nil && !benchmark { _ = newTab() }
            if let next = current, !visible.contains(where: { $0.key == focused }) { activate(next) }
        }
    }

    func split(with key: PageKey) {
        guard current?.screen == .web, key.profile == profile,
              let second = locate(key), second.space === workspace, second.page.screen == .web,
              workspace.apply(.init(op: "split", id: key.tab)) else {
            inform("Choose two unpinned pages in this workspace.")
            return
        }
        activate(second.page)
    }

    func unlink() {
        workspace.apply(.init(op: "unlink"))
    }

    func setKeep(_ keep: ProductKeep, for page: ProductPage) {
        guard page.screen == .web, page.key.profile == profile, locate(page.key)?.page === page else { return }
        if simulated || onKeepChange?(page.key, page.generation, keep.rawValue) == true {
            page.keep = keep
        } else {
            inform("This engine has not confirmed a memory policy change.")
        }
    }

    // Reconcile visibility after layout so a narrow pair only routes to its active pane.
    // Select a newly exposed peer first. Select the command target last.
    func flushCommands() -> [PageCommand] {
        if currentTab?.split == true {
            for page in visible where page.load == .unloaded && page.needsRestore {
                navigate(page, kind: .restore, to: page.url)
            }
        }
        let live = visible.filter { $0.generation > 0 && $0.load != .unloaded }
        let keys = Set(live.map(\.key))
        for key in presented.keys where !keys.contains(key) {
            if let page = locate(key)?.page, page.load != .unloaded { emit(.hide, page) }
        }
        var changed = focused != current?.key
        for page in live where page !== current && presented[page.key] != page.generation {
            emit(.select, page)
            changed = true
        }
        if let active = current, keys.contains(active.key), changed || presented[active.key] != active.generation {
            emit(.select, active)
        }
        presented = Dictionary(uniqueKeysWithValues: live.map { ($0.key, $0.generation) })
        focused = current?.key
        defer { queued.removeAll(keepingCapacity: true) }
        return queued
    }

    func emit(_ kind: PageCommand.Kind, _ page: ProductPage) {
        queued.append(PageCommand(kind: kind, key: page.key, generation: page.generation))
    }
}
