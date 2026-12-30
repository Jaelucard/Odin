import Foundation

enum SharedShell {
    private struct Reply<T: Decodable>: Decodable {
        let value: T?
        let error: String?
    }

    fileprivate static func call<Request: Encodable, Value: Decodable>(_ request: Request) -> Value? {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        guard let input = try? encoder.encode(request),
              let reply = String(decoding: input, as: UTF8.self).withCString({ odin_shell_call($0) }) else { return nil }
        defer { odin_recovery_free(reply) }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        guard let result = try? decoder.decode(Reply<Value>.self, from: Data(String(cString: reply).utf8)),
              result.error == nil else { return nil }
        return result.value
    }

    struct Search: Decodable { let url: String? }

    static func linkScript(x: Double, y: Double) -> String? {
        struct Request: Encodable {
            let op = "link_script"
            let x, y: Double
        }
        struct Response: Decodable { let script: String }
        let reply: Response? = call(Request(x: x, y: y))
        return reply?.script
    }

    static func findScript(text: String, index: Int) -> String? {
        struct Request: Encodable {
            let op = "find_script"
            let text: String
            let index: Int
        }
        struct Response: Decodable { let script: String }
        let reply: Response? = call(Request(text: text, index: index))
        return reply?.script
    }

    static func address(_ text: String) -> Search? {
        struct Request: Encodable {
            let op = "address"
            let text: String
        }
        return call(Request(text: text))
    }

    static func search(_ text: String, using provider: String? = nil) -> Search? {
        struct Request: Encodable {
            let op = "search"
            let text: String
            let provider: String?
        }
        return call(Request(text: text, provider: provider))
    }

    static func title(_ active: String, peer: String) -> String {
        struct Request: Encodable {
            let op = "title"
            let active: String
            let peer: String
        }
        struct Result: Decodable { let title: String }
        guard active.utf8.count <= 65536, peer.utf8.count <= 65536 else { return active }
        let result: Result? = call(Request(active: active, peer: peer))
        return result?.title ?? active
    }

    static func layout(width: Double, split: Bool, ratio: Double, showLibrary: Bool) -> ProductLayout? {
        struct Request: Encodable {
            let op = "layout"
            let width: Double
            let split: Bool
            let ratio: Double
            let showLibrary: Bool
        }
        return call(Request(width: width.isFinite ? width : 0, split: split,
                            ratio: ratio.isFinite ? ratio : 0.5, showLibrary: showLibrary))
    }

    struct Decisions: Decodable {
        let archive: Bool
        let close: Bool
        let replayGet: Bool
    }

    static func safety(_ page: ProductPage, split: Bool = true, linkOnly: Bool = true,
                       persisted: Bool = false, confirmed: Bool = false, unchanged: Bool = false,
                       pendingGet: Bool = false, confirmedGet: Bool = false) -> Decisions? {
        struct Request: Encodable {
            let op = "safety"
            let ready, protected, automatic, split, linkOnly: Bool
            let persisted, confirmed, unchanged, pendingGet, confirmedGet: Bool
        }
        return call(Request(ready: page.load == .ready, protected: !page.protections.isEmpty,
                            automatic: page.keep == .automatic, split: split, linkOnly: linkOnly,
                            persisted: persisted, confirmed: confirmed, unchanged: unchanged,
                            pendingGet: pendingGet, confirmedGet: confirmedGet))
    }
}

struct ShellAction: Encodable {
    let op: String
    var id: String?
    var delta: Int?
    var whole: Bool?
    var group: String?
    var pin: ProductPin?
    var ratio: Double?
    var replacement: String?
    var target: String?
}

struct ShellState: Codable {
    struct Row: Codable {
        let pages: [String]
        let active: String
        var group: String?
        let pin: ProductPin
        let ratio: Double
    }

    var tabs: [Row]
    let selected: String?
    var folded: Set<String>

    init(_ space: ProductWorkspace) {
        tabs = space.tabs.map { tab in
            Row(pages: tab.pages.map { $0.key.tab }, active: tab.active.key.tab,
                group: tab.group, pin: tab.pin, ratio: tab.ratio)
        }
        selected = space.selected?.active.key.tab
        folded = space.folded
    }

    func applying(_ action: ShellAction) -> Self? {
        struct Request: Encodable {
            let op = "workspace"
            let state: ShellState
            let action: ShellAction
        }
        return SharedShell.call(Request(state: self, action: action))
    }
}

extension ProductWorkspace {
    func restore(_ saved: ShellState, pages: inout [String: ProductPage]) -> Bool {
        for id in saved.tabs.flatMap(\.pages) {
            guard let page = pages.removeValue(forKey: id) else { return false }
            tabs.append(ProductTab(page))
        }
        guard let commit = projection(saved) else { return false }
        commit()
        return true
    }

    private func projection(_ state: ShellState, adding: ProductPage? = nil, removing: [ProductPage] = [],
                            moving: ProductTab? = nil) -> (() -> Void)? {
        var available = [String: ProductPage]()
        var owners = [String: ProductTab]()
        for tab in tabs {
            for page in tab.pages {
                guard page.key.profile == profile, available[page.key.tab] == nil else { return nil }
                available[page.key.tab] = page
                owners[page.key.tab] = tab
            }
        }
        if let page = adding {
            guard page.key.profile == profile, available[page.key.tab] == nil else { return nil }
            available[page.key.tab] = page
            owners[page.key.tab] = moving
        }
        for page in removing {
            guard available.removeValue(forKey: page.key.tab) === page else { return nil }
        }
        var retained = Set<UUID>()
        var rows = [(tab: ProductTab, pages: [ProductPage], active: ProductPage, row: ShellState.Row)]()
        var selection: ProductTab?
        for row in state.tabs {
            let members = row.pages.compactMap { available.removeValue(forKey: $0) }
            guard (1...2).contains(members.count), members.count == row.pages.count,
                  let first = members.first, let active = members.first(where: { $0.key.tab == row.active }),
                  (0...1).contains(row.ratio) else { return nil }
            let tab: ProductTab
            if let owner = owners[first.key.tab], retained.insert(owner.id).inserted { tab = owner }
            else { tab = ProductTab(first) }
            rows.append((tab, members, active, row))
            if row.active == state.selected { selection = tab }
        }
        guard available.isEmpty, (state.selected == nil) == rows.isEmpty,
              (selection == nil) == rows.isEmpty else { return nil }
        return {
            for (tab, pages, active, row) in rows {
                tab.pages = pages
                tab.active = active
                tab.group = row.group
                tab.pin = row.pin
                tab.ratio = row.ratio
            }
            self.tabs = rows.map { $0.tab }
            self.selected = selection
            self.folded = state.folded
        }
    }

    @discardableResult
    func apply(_ action: ShellAction, adding: ProductPage? = nil, removing: [ProductPage] = []) -> Bool {
        guard let next = ShellState(self).applying(action),
              let commit = projection(next, adding: adding, removing: removing) else { return false }
        commit()
        return true
    }

    func transfer(_ tab: ProductTab, to other: ProductWorkspace) -> Bool {
        struct Request: Encodable {
            let op = "transfer"
            let source, destination: ShellState
            let id: String
        }
        struct Pair: Decodable {
            let source, destination: ShellState
        }
        guard other !== self, other.profile == profile, tabs.contains(where: { $0 === tab }) else { return false }
        let request = Request(source: ShellState(self), destination: ShellState(other), id: tab.active.key.tab)
        guard let pair: Pair = SharedShell.call(request),
              let remove = projection(pair.source, removing: [tab.active]),
              let insert = other.projection(pair.destination, adding: tab.active, moving: tab) else { return false }
        remove()
        insert()
        return true
    }

    func renameGroup(_ name: String, to raw: String?) -> Bool {
        apply(.init(op: "rename_group", group: name.precomposedStringWithCanonicalMapping,
                    replacement: raw?.precomposedStringWithCanonicalMapping))
    }

    func drop(_ source: ProductTab, on destination: ProductTab) -> Bool {
        guard tabs.contains(where: { $0 === source }), tabs.contains(where: { $0 === destination }) else { return false }
        return apply(.init(op: "drop_tab", id: source.active.key.tab, target: destination.active.key.tab))
    }
}

struct ProductDesktop: Codable {
    struct Project: Codable {
        let name: String
        let space: ShellState
    }

    let projects: [Project]
    let active: Int
    let provider: String?
    let showHistory: Bool
    let compactTitles: Bool
    let separateAddresses: Bool
    let minimumTabWidth: Int
    let strip: Bool

    enum CodingKeys: String, CodingKey {
        case projects, active, provider, strip
        case showHistory = "show_history"
        case compactTitles = "compact_titles"
        case separateAddresses = "separate_addresses"
        case minimumTabWidth = "minimum_tab_width"
    }

    init(_ state: ProductSession) {
        projects = state.profileSpaces.map { Project(name: $0.name, space: ShellState($0)) }
        active = state.profileSpaces.firstIndex { $0 === state.workspace } ?? 0
        provider = state.provider?.rawValue
        showHistory = state.rememberHistory
        compactTitles = state.preferences.compactTitles
        separateAddresses = state.preferences.separateAddresses
        minimumTabWidth = Int(state.preferences.minimumTabWidth)
        strip = state.strip
    }

    func restore(in state: ProductSession, selected: PageKey?) -> Bool {
        guard projects.indices.contains(active), !state.isPrivate, !state.benchmark else { return false }
        var available = [String: ProductPage]()
        for page in state.profilePages where page.screen == .web {
            available[page.key.tab] = page
        }
        var spaces = [ProductWorkspace]()
        for project in projects {
            let space = ProductWorkspace(project.name, profile: state.profile)
            guard space.restore(project.space, pages: &available) else { return false }
            spaces.append(space)
        }
        guard available.isEmpty, selected == nil || spaces[active].selected?.active.key == selected else { return false }
        state.workspaces = spaces
        state.workspace = spaces[active]
        state.lastRegularWorkspace = state.workspace
        state.provider = provider.flatMap(ProductProvider.init(rawValue:))
        state.rememberHistory = showHistory
        state.preferences.compactTitles = compactTitles
        state.preferences.separateAddresses = separateAddresses
        state.preferences.minimumTabWidth = Double(minimumTabWidth)
        state.strip = strip
        if selected == nil { _ = state.newTab() }
        return true
    }
}
