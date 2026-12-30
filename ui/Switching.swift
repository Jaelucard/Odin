import Foundation

enum ProductSource: String, CaseIterable, Hashable {
    case tabs = "Tabs", bookmarks = "Bookmarks", later = "Visit Later", history = "History", actions = "Commands"
}

enum ProductAction: String, CaseIterable, Hashable {
    case newTab = "New tab", library = "Open library", later = "Save for later"
    case toggleSidebar = "Show or hide Visit Later", overview = "Tab overview"
    case privateWindow = "New private simulation", settings = "Settings", history = "History"
    case split = "Split with another page", unlink = "Unlink panes", switchPane = "Switch pane"
    case resources = "Resources", newProject = "New workspace", workspaceStrip = "Show or hide workspace strip"
    case reload = "Reload page", bookmark = "Bookmark page", focus = "Focus address"
    case tabInfo = "Tab details", group = "New group", address = "View full address"
    case downloads = "Downloads", protection = "Site protection", find = "Find on page"
    var icon: String {
        switch self {
        case .newTab: return "plus"
        case .library, .toggleSidebar: return "books.vertical"
        case .later, .history: return "clock"
        case .privateWindow: return "eyeglasses"
        case .settings: return "gearshape"
        case .overview: return "square.grid.2x2"
        case .split, .unlink, .switchPane: return "rectangle.split.2x1"
        case .resources: return "gauge.with.dots.needle.50percent"
        case .newProject, .group: return "folder.badge.plus"
        case .workspaceStrip: return "rectangle.topthird.inset.filled"
        case .reload: return "arrow.clockwise"
        case .bookmark: return "star"
        case .focus, .find: return "magnifyingglass"
        case .tabInfo: return "info.circle"
        case .address: return "link"
        case .downloads: return "arrow.down.to.line"
        case .protection: return "shield"
        }
    }
}

enum ProductOverview: String, CaseIterable {
    case recent = "Recent + titles", large = "Large previews", compact = "Compact grid", sites = "Site stacks"
}

struct ProductPreferences {
    var minimumTabWidth: Double = 120
    var compactTitles = false
    var wrapAddress = false
    var separateAddresses = false
    var projectFirst = true
    var visitLaterButton = false
    var saveKey = "d"
    var overview: ProductOverview = .recent
    var showPinned = true
    var showRecent = true
    var pinned: [ProductAction] = [.library, .later, .overview, .settings]
    var sources = Set(ProductSource.allCases)
    var ranking = ProductSource.allCases
    var commands = [String: String]() // Explicitly entered local URL shortcuts only.
}

struct ProductResult {
    enum Destination {
        case page(PageKey), entry(UUID), visit(String), closed(PageKey), command(ProductAction), search(String)
    }
    let title: String
    let label: String
    let icon: String
    let destination: Destination
    let match: String
    init(_ title: String, _ label: String, _ icon: String, _ destination: Destination, extra: String = "") {
        self.title = title
        self.label = label
        self.icon = icon
        self.destination = destination
        match = [title, extra].joined(separator: " ")
    }
}

extension ProductSession {
    func available(_ action: ProductAction) -> Bool {
        switch action {
        case .privateWindow: return simulated && !isPrivate && !benchmark
        case .library, .toggleSidebar, .history, .newProject, .workspaceStrip: return !isPrivate && !benchmark
        case .later, .bookmark: return !isPrivate && !benchmark && current?.screen == .web
        case .split: return current?.screen == .web && currentTab?.split == false
        case .unlink, .switchPane: return currentTab?.split == true
        case .reload, .find, .protection: return current?.screen == .web
        default: return true
        }
    }

    func palette(_ raw: String, preferences prefs: ProductPreferences) -> [ProductResult] {
        let query = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        let recent = profilePages.sorted { $0.lastVisit > $1.lastVisit }
        func command(_ action: ProductAction) -> ProductResult {
            ProductResult(action.rawValue, "Command", action.icon, .command(action))
        }
        func page(_ item: ProductPage) -> ProductResult {
            let space = locate(item.key)?.space.name ?? workspace.name
            return ProductResult(item.title, "Switch · \(space)", item.symbol, .page(item.key), extra: item.url + " " + space)
        }
        if query.isEmpty {
            var results: [ProductResult] = []
            if prefs.showPinned && prefs.sources.contains(.actions) {
                results += prefs.pinned.filter(available).map(command)
            }
            if prefs.showRecent && prefs.sources.contains(.tabs) {
                results += recent.prefix(6).map(page)
            }
            return results
        }
        var results = [ProductResult]()
        for source in prefs.ranking where prefs.sources.contains(source) {
            var group = [ProductResult]()
            switch source {
            case .tabs: group = recent.map(page)
            case .later, .bookmarks:
                group = entries.filter { $0.bookmark == (source == .bookmarks) }.map {
                    ProductResult($0.title, source.rawValue, $0.icon, .entry($0.id),
                                  extra: ([$0.url, $0.folderPath] + $0.tags).joined(separator: " "))
                }
            case .history:
                var seen = Set<String>()
                group = recentlyClosed.map {
                    ProductResult($0.title, "Recently closed", "arrow.uturn.backward", .closed($0.key),
                                  extra: "Recently closed Reopen closed tab " + $0.url)
                }
                group += history.filter { seen.insert($0.url).inserted }.map {
                    ProductResult($0.title, source.rawValue, "clock", .visit($0.url), extra: $0.url)
                }
            case .actions:
                group = ProductAction.allCases.filter(available).map(command)
                for name in prefs.commands.keys.sorted() {
                    guard let url = prefs.commands[name] else { continue }
                    group.append(ProductResult(name, "Custom command", "bolt", .visit(url), extra: url))
                }
            }
            results += group.filter { $0.match.localizedCaseInsensitiveContains(query) }.prefix(40)
        }
        // Merely typing never dispatches a request or asks a suggestions service.
        if case .query = ProductAddress.parse(query) {
            results.append(ProductResult("Search the web for “\(query)”", provider?.rawValue ?? "Choose provider",
                                         "magnifyingglass", .search(query)))
        } else if case let .url(url) = ProductAddress.parse(query) {
            results.append(ProductResult(url, "Open address", "arrow.up.right", .visit(url)))
        }
        return results
    }

    func overviewTabs(_ query: String, layout: ProductOverview) -> [ProductTab] {
        let matches = workspace.tabs.filter { tab in
            query.isEmpty || tab.pages.contains { ($0.title + " " + $0.url).localizedCaseInsensitiveContains(query) }
        }
        switch layout {
        case .recent: return matches.sorted { $0.active.lastVisit > $1.active.lastVisit }
        case .sites: return matches.sorted { $0.active.host.localizedStandardCompare($1.active.host) == .orderedAscending }
        case .compact, .large: return matches
        }
    }
}
