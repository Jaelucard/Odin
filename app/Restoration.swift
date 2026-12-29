#if PRODUCT && RECOVERY
import Foundation

/// Restores page shells before any view is mounted. The disk store alone
/// reserves generations for automatic starts and later user selections.
@MainActor
final class LiveSession {
    private struct DiskSessionSnapshot: Decodable {
        let session: RestartPlan.Session
    }

    typealias CanReplay = (PageKey, UInt64, String) -> Bool
    private let state: ProductSession
    private let disk: DiskRecovery
    private let canReplay: CanReplay
    private let origin: String?
    private let sessionFile: URL?
    private var starts = [PageKey: PageCommand]()
    // Keep the confirmed GET and its original title throughout an interrupted
    // or failed restore. A redirect in progress must never become a restart URL.
    private var originals = [PageKey: RestartPlan.Page.Record]()
    private var dispatched = [PageKey: UInt64]()
    private var change: DispatchWorkItem?
    private var pendingSince: Date?
    private var retryFailures = 0
    private var saving = false
    private var closing = false
    private var failureNoticeID: UUID?
    var debounceInterval: TimeInterval = 0.6
    var retryBaseInterval: TimeInterval = 0.5
    var retryCapInterval: TimeInterval = 8.0
    var now: () -> Date = Date.init
    var onNoticeChange: (() -> Void)?

    var hasPendingCheckpoint: Bool { pendingSince != nil }
    var scheduledRetryCount: Int { retryFailures }

    static func backoffDelay(failures: Int, base: TimeInterval = 0.5, cap: TimeInterval = 8.0) -> TimeInterval {
        let shift = min(max(failures, 0), 4)
        return min(base * Double(1 << shift), cap)
    }

    init(state: ProductSession, disk: DiskRecovery, origin: String?, sessionFile: URL? = nil,
         canReplay: @escaping CanReplay) {
        self.state = state
        self.disk = disk
        self.origin = origin
        self.sessionFile = sessionFile
        self.canReplay = canReplay
        state.confirmReopenSession = { [weak self] key, generation, url in
            guard let self else { return false }
            return try self.confirmReopenSession(key: key, generation: generation, url: url)
        }
    }

    func resume() throws {
        guard !state.isPrivate, !state.benchmark, state.profile == "test",
              state.profilePages.allSatisfy({ $0.screen == .dashboard && $0.generation == 0 })
        else { throw LaunchError("Session requires an unused test window") }
        let plan = try disk.restart()
        guard !plan.session.pages.isEmpty else { return }
        for page in plan.session.pages {
            let record = page.record
            guard record.key.profile == state.profile, record.generation > 0,
                  ProductAddress.web(record.url) == record.url,
                  origin.map({ record.url.hasPrefix($0 + "/page/") }) ?? true
            else { throw LaunchError("Unsafe session address. No pages opened.") }
        }
        for command in plan.starts {
            guard command.kind == .restore, command.generation > 1,
                  plan.session.pages.contains(where: {
                      $0.record.key == command.key && $0.navigation == "get" &&
                      $0.record.url == command.url && $0.record.generation == command.generation
                  }) else { throw LaunchError("Invalid restore reservation") }
            starts[command.key] = command
        }
        let dashboard = state.currentTab
        if plan.session.selected != nil {
            for tab in state.workspace.tabs {
                guard state.workspace.apply(.init(op: "close", id: tab.active.key.tab, whole: true),
                                            removing: tab.pages) else { throw LaunchError("Cannot prepare session tabs") }
            }
        }
        for saved in plan.session.pages {
            let record = saved.record
            guard let page = state.newTab(.web, key: record.key) else {
                throw LaunchError("Duplicate session page")
            }
            page.url = record.url
            page.title = record.title.isEmpty ? page.host : record.title
            page.generation = record.generation
            page.keep = saved.keep == "keepRunning" ? .running : (saved.keep == "keepLoaded" ? .loaded : .automatic)
            if saved.pinned {
                guard let tab = state.currentTab, state.workspace.pin(tab, as: .project) else {
                    throw LaunchError("Cannot restore a pinned tab")
                }
            }
            page.restoreURL = record.url
            page.needsRestore = true
            if saved.navigation == "get" { originals[record.key] = record }
            if starts[record.key] != nil {
                page.generation -= 1
                state.navigate(page, kind: .restore, to: record.url)
            } else if saved.navigation == "get" {
                page.load = .unloaded
            } else {
                // Offer the address only. This path cannot replay a form, even on Retry.
                page.load = .failed
                page.protections.insert(ProductPage.unverifiedNavigation)
                page.failure = "Odin kept the address. The previous request and any form text cannot be restored."
            }
        }
        guard let key = plan.session.selected ?? dashboard?.active.key, key.profile == state.profile,
              state.workspace.apply(.init(op: "select", id: key.tab)) else {
            throw LaunchError("Cannot restore the selected tab")
        }
    }

    func authorize(_ command: PageCommand) throws {
        guard command.kind == .restore, let page = state.locate(command.key)?.page,
              page.needsRestore, page.restoreURL == command.url, page.generation == command.generation,
              let original = originals[command.key], original.url == command.url,
              command.generation > (dispatched[command.key] ?? 0) else {
            throw LaunchError("No repeatable session address")
        }
        let expected = try starts[command.key] ?? disk.activate(
            command.key, generation: command.generation, background: state.current?.key != command.key)
        guard expected.key == command.key, expected.kind == .restore,
              expected.generation == command.generation, expected.url == command.url else {
            throw LaunchError("The saved session changed")
        }
        starts[command.key] = nil
        dispatched[command.key] = command.generation
    }

    private func buildCheckpointMetadata() -> ([PolicyTab], PageKey?) {
        var metadata = [PolicyTab]()
        for page in state.profilePages where page.generation > 0 && page.screen == .web {
            let original = page.needsRestore ? originals[page.key] : nil
            let pending = original.flatMap { $0.url == page.restoreURL ? $0 : nil }
            let address = pending?.url ?? page.url
            guard ProductAddress.web(address) == address else { continue }
            let confirmed = pending == nil && page.protections.isEmpty && page.load == .ready &&
                canReplay(page.key, page.generation, address)
            let replay = SharedShell.safety(page, pendingGet: pending != nil, confirmedGet: confirmed)?.replayGet == true
            var tab = PolicyTab(key: page.key, generation: page.generation,
                                url: address, title: pending?.title ?? page.title)
            tab.navigation = replay ? "get" : "unknown"
            tab.keep = page.keep == .running ? "keepRunning" : (page.keep == .loaded ? "keepLoaded" : "automatic")
            tab.pinned = state.locate(page.key)?.tab.pin != ProductPin.none
            metadata.append(tab)
        }
        let selected = metadata.first { $0.key == state.current?.key }?.key
        return (metadata, selected)
    }

    private func confirmDiskRecord(key: PageKey, generation: UInt64, url: String) throws -> Bool {
        guard let sessionFile else { return true }
        let data = try Data(contentsOf: sessionFile)
        let snapshot = try JSONDecoder().decode(DiskSessionSnapshot.self, from: data)
        return snapshot.session.pages.contains {
            $0.record.key == key && $0.record.generation == generation && $0.record.url == url
        }
    }

    private func markCheckpointSucceeded() {
        pendingSince = nil
        retryFailures = 0
        change?.cancel()
        change = nil
        if let id = failureNoticeID, state.notice?.id == id {
            state.notice = nil
            failureNoticeID = nil
            onNoticeChange?()
        }
    }

    private func makeWorkItem() -> DispatchWorkItem {
        weak var weakWork: DispatchWorkItem?
        let work = DispatchWorkItem { [weak self] in
            self?.save(from: weakWork)
        }
        weakWork = work
        return work
    }

    private func scheduleRetry() {
        guard !closing else { return }
        let delay = Self.backoffDelay(failures: retryFailures, base: retryBaseInterval, cap: retryCapInterval)
        retryFailures = min(retryFailures + 1, 16)
        change?.cancel()
        let work = makeWorkItem()
        change = work
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }

    private func recordCheckpointFailure(_ error: Error, notify: Bool) {
        pendingSince = pendingSince ?? now()
        // A directory sync may fail after the replacement is already visible.
        FileHandle.standardError.write(Data("Odin session: \(error.localizedDescription)\n".utf8))
        if notify {
            state.inform("Could not confirm the session save. Recent changes may be lost on restart.")
            failureNoticeID = state.notice?.id
            onNoticeChange?()
        }
        scheduleRetry()
    }

    func checkpoint() throws {
        guard !state.isPrivate, !state.benchmark, state.profile == "test" else { return }
        let (metadata, selected) = buildCheckpointMetadata()
        try disk.checkpoint(metadata, selected: selected)
        markCheckpointSucceeded()
    }

    func confirmReopenSession(key: PageKey, generation: UInt64, url: String) throws -> Bool {
        guard !closing, !state.isPrivate, !state.benchmark, state.profile == "test", !saving else { return false }
        saving = true
        defer { saving = false }
        let (metadata, selected) = buildCheckpointMetadata()
        guard metadata.contains(where: { $0.key == key && $0.generation == generation && $0.url == url }) else {
            return false
        }
        do {
            try disk.checkpoint(metadata, selected: selected)
            guard try confirmDiskRecord(key: key, generation: generation, url: url) else {
                throw LaunchError("Reopened page was not confirmed in the saved session")
            }
            markCheckpointSucceeded()
            return true
        } catch {
            recordCheckpointFailure(error, notify: false)
            throw error
        }
    }

    func schedule() {
        guard !closing else { return }
        pendingSince = pendingSince ?? now()
        if change != nil { return }
        let work = makeWorkItem()
        change = work
        DispatchQueue.main.asyncAfter(deadline: .now() + debounceInterval, execute: work)
    }

    private func save(from item: DispatchWorkItem? = nil) {
        if let item {
            if change === item { change = nil }
            if item.isCancelled { return }
        } else {
            change = nil
        }
        guard !saving else { return }
        saving = true
        defer { saving = false }
        do {
            try checkpoint()
        } catch {
            recordCheckpointFailure(error, notify: true)
        }
    }

    func prepareClose(choose: (Error) -> SessionCloseChoice) -> Bool {
        if closing { return true }
        if saving { return false }
        saving = true
        defer { saving = false }
        change?.cancel()
        change = nil
        while true {
            do {
                try checkpoint()
                closing = true
                return true
            } catch {
                pendingSince = pendingSince ?? now()
                FileHandle.standardError.write(Data("Odin session: \(error.localizedDescription)\n".utf8))
                switch choose(error) {
                case .retry:
                    continue
                case .stay:
                    state.inform("Could not confirm the session save. Recent changes may be lost on restart.")
                    failureNoticeID = state.notice?.id
                    scheduleRetry()
                    onNoticeChange?()
                    return false
                case .closeAnyway:
                    closing = true
                    change?.cancel()
                    change = nil
                    return true
                }
            }
        }
    }

    func finish() {
        guard !closing else { return }
        closing = true
        change?.cancel()
        change = nil
        save()
    }
}
#endif
