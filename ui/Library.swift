import Foundation
#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

enum LibrarySection: String, CaseIterable {
    case later = "Visit Later", bookmarks = "Bookmarks", suggested = "Suggested cleanup"
    var icon: String {
        switch self {
        case .later: return "clock"
        case .bookmarks: return "bookmark"
        case .suggested: return "sparkles"
        }
    }
}

enum LibraryOrder: String, CaseIterable {
    case frequency = "Most visited", name = "A to Z", recent = "Last visit"
}

struct SavedPage: Codable, Equatable {
    let id: UUID
    let profile: String
    let url: String
    var title: String
    let icon: String
    var lastVisit: Date
    var visits: Int
    var bookmark: Bool
    var permanent: Bool
    var folder: [String]
    var tags: [String]
    // Optional navigation hints only. Form bodies and page contents never enter this store.
    var scrollY: Double?
    var sourceKey: PageKey?
    var sourceGeneration: UInt64?
    var readIdentity: String?
    var history: [String]
    var folderPath: String { folder.joined(separator: "/") }

    init(profile: String, url: String, title: String, now: Date, bookmark: Bool = false,
         permanent: Bool = false, page: ProductPage? = nil) {
        id = UUID()
        self.profile = profile
        self.url = url
        self.title = title
        self.bookmark = bookmark
        self.permanent = permanent || bookmark
        icon = page?.symbol ?? "globe"
        lastVisit = page?.lastVisit ?? now
        visits = page?.visits ?? 0
        folder = []
        tags = []
        history = page?.history ?? []
        scrollY = page?.scrollY
        sourceKey = page?.key
        sourceGeneration = page?.generation
    }

    mutating func file(folder path: String, tags list: String) {
        folder = path.split(separator: "/").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        tags = list.split(separator: ",").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }.reduce(into: [String]()) { if !$0.contains($1) { $0.append($1) } }
    }
}

protocol ProductLibraryStore: AnyObject {
    func load() throws -> [SavedPage]
    func commit(_ records: [SavedPage]) throws
}

enum ProductStoreError: Error {
    case invalid, wrongProfile, unconfirmed, simulatedFailure
}

final class ProductFileLibrary: ProductLibraryStore {
    struct Archive: Codable {
        let version: Int
        let records: [SavedPage]
    }
    let file: URL

    init(file: URL) { self.file = file }

    static func testLibrary(simulated: Bool) -> ProductFileLibrary? {
        let manager = FileManager.default
        let directory: URL
        if simulated {
            directory = manager.temporaryDirectory.appendingPathComponent("Odin-Simulation-\(UUID().uuidString)", isDirectory: true)
        } else {
            guard let base = manager.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else { return nil }
            directory = base.appendingPathComponent("Odin/TestShell/test", isDirectory: true)
        }
        return ProductFileLibrary(file: directory.appendingPathComponent("library-v1.json"))
    }

    func load() throws -> [SavedPage] {
        guard FileManager.default.fileExists(atPath: file.path) else { return [] }
        let archive = try JSONDecoder().decode(Archive.self, from: Data(contentsOf: file))
        guard archive.version == 1, Set(archive.records.map(\.id)).count == archive.records.count,
              archive.records.allSatisfy({ ProductAddress.web($0.url) != nil && $0.visits >= 0 }) else {
            throw ProductStoreError.invalid
        }
        return archive.records
    }

    func commit(_ records: [SavedPage]) throws {
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        let data = try JSONEncoder().encode(Archive(version: 1, records: records))
        try data.write(to: file, options: .atomic)
        guard try Data(contentsOf: file) == data else { throw ProductStoreError.unconfirmed }
    }

    // The library is the single authoritative store for Visit Later. A link can
    // be saved without authorizing closure of its source view.
    func confirmsSave(key: PageKey, generation: UInt64, url: String) throws -> Bool {
        let handle = try FileHandle(forWritingTo: file)
        defer { try? handle.close() }
        try handle.synchronize()
        // Foundation can refuse FileHandle(forReadingFrom:) for an existing
        // directory on macOS. Sync the rename through its directory descriptor.
        #if canImport(Darwin) || canImport(Glibc)
        let directory = open(file.deletingLastPathComponent().path, O_RDONLY | O_DIRECTORY | O_CLOEXEC)
        guard directory >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        defer { _ = close(directory) }
        guard fsync(directory) == 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        #else
        throw ProductStoreError.unconfirmed
        #endif
        return try load().contains {
            $0.profile == key.profile && $0.sourceKey == key && $0.sourceGeneration == generation &&
            $0.url == url && !$0.bookmark
        }
    }
}

extension ProductSession {
    var entries: [SavedPage] { records.filter { $0.profile == profile } }

    func filteredEntries(_ section: LibrarySection, query: String, order: LibraryOrder) -> [SavedPage] {
        guard section != .suggested else { return [] }
        let matching = entries.filter { item in
            item.bookmark == (section == .bookmarks) &&
                (query.isEmpty || ([item.title, item.url, item.folderPath] + item.tags)
                    .joined(separator: " ").localizedCaseInsensitiveContains(query))
        }
        return matching.sorted { a, b in
            switch order {
            case .frequency where a.visits != b.visits: return a.visits > b.visits
            case .recent where a.lastVisit != b.lastVisit: return a.lastVisit > b.lastVisit
            default: return a.title.localizedStandardCompare(b.title) == .orderedAscending
            }
        }
    }

    var suggestions: [ProductPage] {
        guard !isPrivate else { return [] }
        let threshold = clock().addingTimeInterval(-3 * 24 * 60 * 60)
        return profilePages.filter { page in
            page.screen == .web && page.load == .ready && !page.excluded && page.keep == .automatic &&
            page.protections.isEmpty && page.lastVisit <= threshold &&
            (page.dismissedAt == nil || page.dismissedAt! <= threshold) &&
            !visible.contains(where: { $0 === page }) && locate(page.key)?.tab.split == false &&
            !entries.contains(where: { $0.url == page.url && !$0.bookmark })
        }.sorted { $0.lastVisit < $1.lastVisit }
    }

    @discardableResult
    func persist(_ candidate: [SavedPage]) -> Bool {
        guard !isPrivate, !benchmark, let store = libraryStore, libraryReadError == nil else {
            inform(libraryReadError ?? "Saving is unavailable in this window.")
            return false
        }
        do {
            if simulated && failNextWrite {
                failNextWrite = false
                throw ProductStoreError.simulatedFailure
            }
            // Avoid silently overwriting another test window's commit or a damaged file.
            guard try store.load() == records else { throw ProductStoreError.unconfirmed }
            try store.commit(candidate)
            guard try store.load() == candidate else { throw ProductStoreError.unconfirmed }
            records = candidate
            return true
        } catch {
            inform("Could not confirm the save. The original page or entry is still here.")
            return false
        }
    }

    func editEntry(_ id: UUID, mutation: (inout SavedPage) -> Void) {
        guard let index = records.firstIndex(where: { $0.id == id && $0.profile == profile }) else { return }
        var next = records
        mutation(&next[index])
        _ = persist(next)
    }

    func removeEntry(_ id: UUID) {
        guard entries.contains(where: { $0.id == id }) else { return }
        if persist(records.filter { $0.id != id }) {
            for page in profilePages where page.savedID == id {
                page.savedID = nil
                if page.load == .ready { page.failure = nil }
                if case .retry(let key) = notice?.action, key == page.key { notice = nil }
            }
        }
    }

    @discardableResult
    func saveLink(_ address: String, title: String? = nil, bookmark: Bool = false) -> Bool {
        guard let url = ProductAddress.web(address) else {
            inform("Use an HTTP or HTTPS link without sign-in details.")
            return false
        }
        if entries.contains(where: { $0.bookmark == bookmark && $0.url == url }) {
            inform("This link is already saved.", action: .library)
            return true
        }
        let label = title?.isEmpty == false ? title! : (URLComponents(string: url)?.host ?? url)
        let entry = SavedPage(profile: profile, url: url, title: label, now: clock(), bookmark: bookmark)
        guard persist(records + [entry]) else { return false }
        inform(bookmark ? "Bookmark saved." : "Saved to Visit Later.", action: .library)
        return true
    }

    @discardableResult
    func savePage(_ page: ProductPage, linkOnly: Bool = false) -> Bool {
        guard page.key.profile == profile, let origin = locate(page.key), origin.page === page,
              page.screen == .web, let url = ProductAddress.web(page.url) else { return false }
        guard !origin.tab.split else { inform("Unlink the two panes before saving one."); return false }
        let key = page.key
        let generation = page.generation
        let safeCandidate = SharedShell.safety(page, split: origin.tab.split, linkOnly: linkOnly)?.archive == true
        if entries.contains(where: { !$0.bookmark && $0.url == url }) {
            inform("Already in Visit Later. The original tab is still open.", action: .library)
            return false
        }
        var item = SavedPage(profile: profile, url: url, title: page.title, now: clock(), page: safeCandidate ? page : nil)
        if safeCandidate { item.readIdentity = readIdentity?(key, generation, url) }
        guard persist(records + [item]) else { return false }
        var release = false
        if safeCandidate {
            do {
                if let confirm = confirmArchive { release = try confirm(key, generation, url) }
                else { release = simulated }
            } catch { release = false }
        }
        // Confirmation may synchronously trigger navigation, edits, a split or a profile switch.
        let found = locate(key)
        let unchanged = key.profile == profile && found?.page === page && page.generation == generation && page.url == url
        let approved = release && item.readIdentity == readIdentity?(key, generation, url) &&
            SharedShell.safety(page, split: found?.tab.split ?? true, linkOnly: linkOnly,
                                                    persisted: records.contains(item), confirmed: release,
                                                    unchanged: unchanged)?.close == true
        if approved { close(key) }
        if approved && locate(key) == nil {
            inform("Saved to Visit Later.", action: .library)
        } else {
            inform("Link saved. The page stays open to protect your work.", action: .library)
        }
        return true
    }

    func reopen(_ id: UUID) {
        guard !isPrivate, let item = entries.first(where: { $0.id == id }) else { return }
        if let existing = profilePages.first(where: { $0.savedID == id }) {
            select(existing.key)
            // The page may now contain a draft, even if its original response
            // could not be verified. Selecting the entry is never a reload.
            if existing.load != .loading {
                inform("This saved page is already open. Retry keeps the current view intact.", action: .retry(existing.key))
            }
            return
        }
        // A pre-existing live tab is not proof that the saved page was recovered.
        if let duplicate = workspace.pages.first(where: { $0.url == item.url && $0.load == .ready }) {
            select(duplicate.key)
            inform("This page is open. The saved entry is unchanged.", action: .copy(item.url))
            return
        }
        openSaved(item)
    }

    func openSaved(_ item: SavedPage, replacingAttempt previous: ProductPage? = nil) {
        guard !isPrivate, item.profile == profile, entries.contains(item),
              let page = newTab(.web) else { return }
        if let previous = previous, previous.savedID == item.id {
            previous.savedID = nil
            if previous.load == .ready { previous.failure = nil }
            notice = nil
        }
        page.title = item.title
        page.savedID = item.id
        navigate(page, kind: .open, to: item.url)
    }

    func confirmsEntry(_ item: SavedPage, key: PageKey, generation: UInt64, url: String) -> Bool {
        if let identity = item.readIdentity {
            return readIdentity?(key, generation, url) == identity
        }
        return confirmReopen?(key, generation, url) ?? simulated
    }

    // Only an exact success for the intended navigation may consume an entry.
    // A 200 response at a sign-in page, a redirect or a missing content check is not enough.
    func finishReopen(_ page: ProductPage, command: PageCommand, actual: String, ambiguous: Bool) {
        guard let id = page.savedID, let index = records.firstIndex(where: { $0.id == id }),
              records[index].profile == page.key.profile, command.key == page.key,
              command.generation == page.generation, command.url == records[index].url else { return }
        let entry = records[index]
        let matching = actual == entry.url && !ambiguous
        let verified = matching && page.protections.isEmpty && confirmsEntry(entry, key: page.key, generation: command.generation, url: actual)
        guard locate(page.key)?.page === page, page.generation == command.generation, page.savedID == id,
              page.url == actual, page.load == .ready, records.indices.contains(index), records[index] == entry else { return }
        guard verified && page.protections.isEmpty else {
            page.failure = "The returned content could not be confirmed. Your saved entry is still in the library."
            if page.key.profile == profile { inform(page.failure!, action: .retry(page.key)) }
            return
        }
        let temporary = !entry.permanent && !entry.bookmark
        if temporary {
            var durable = false
            var sessionWriteFailed = false
            do {
                if let confirmSession = confirmReopenSession {
                    durable = try confirmSession(page.key, command.generation, actual)
                } else {
                    durable = simulated
                }
            } catch {
                durable = false
                sessionWriteFailed = true
            }
            guard locate(page.key)?.page === page, page.generation == command.generation, page.savedID == id,
                  page.url == actual, page.load == .ready, records.indices.contains(index), records[index] == entry else { return }
            guard page.protections.isEmpty else {
                page.failure = "The returned content could not be confirmed. Your saved entry is still in the library."
                if page.key.profile == profile { inform(page.failure!, action: .retry(page.key)) }
                return
            }
            guard durable else {
                let message = "The page opened, but session changes could not be confirmed. The saved entry was kept."
                page.failure = message
                var noticeID: UUID?
                if page.key.profile == profile {
                    inform(message, action: .retry(page.key))
                    noticeID = notice?.id
                }
                if sessionWriteFailed {
                    onReopenSessionFailure?(page, entry.id, command.generation, actual, message, noticeID)
                }
                return
            }
            let stillVerified = confirmsEntry(entry, key: page.key, generation: command.generation, url: actual)
            guard locate(page.key)?.page === page, page.generation == command.generation, page.savedID == id,
                  page.url == actual, page.load == .ready, records.indices.contains(index), records[index] == entry else { return }
            guard stillVerified && page.protections.isEmpty else {
                page.failure = "The returned content could not be confirmed. Your saved entry is still in the library."
                if page.key.profile == profile { inform(page.failure!, action: .retry(page.key)) }
                return
            }
        }
        var next = records
        if !temporary {
            next[index].visits += 1
            next[index].lastVisit = clock()
        } else {
            next.remove(at: index)
        }
        // If the owner changed while a request was in flight, leave its records untouched.
        guard page.key.profile == profile else { return }
        guard persist(next) else {
            page.failure = "The page opened, but the library update failed. The saved entry was kept."
            return
        }
        page.savedID = nil
        if !pinnedSidebar && current === page { sidebar = false }
    }
}
