import Foundation

struct PolicyTab: Codable {
    let key: PageKey
    var generation: UInt64
    var url: String
    var title = ""
    var visible = false
    var activity = "unknown"
    var protection = ["uncertain"]
    var load = "loading"
    var navigation = "unknown"
    var lastInteractionMs: UInt64 = 0
    var keep: String? = "automatic"
    var pinned = false
    var readIdentity: String?
}

struct RestartPlan: Decodable {
    struct Page: Decodable {
        struct Record: Decodable {
            let key: PageKey
            let generation: UInt64
            let url, title: String
        }
        let record: Record
        let navigation: String
        let keep: String?
        let pinned: Bool
    }
    struct Session: Decodable {
        let pages: [Page]
        let selected: PageKey?
    }
    let session: Session
    let starts: [PageCommand]
    #if PRODUCT
    let workspace: ProductDesktop?
    #endif
}

@MainActor
protocol RecoveryPort: AnyObject {
    func pressure(_ level: String, tabs: [PolicyTab]) throws -> PageCommand?
    func archive(_ tab: PolicyTab) throws -> Bool
    func authorize(_ command: PageCommand) throws -> Bool
    func confirm(_ event: PageEvent, intended: Bool, readIdentity: String?) throws -> Bool
    func cancel(_ key: PageKey)
}

#if RECOVERY
@MainActor
final class DiskRecovery: RecoveryPort {
    private static func call(_ params: [String: Any]) throws -> Any {
        let wire = try JSONSerialization.data(withJSONObject: params)
        let reply = String(decoding: wire, as: UTF8.self).withCString { odin_recovery_call($0) }
        guard let reply else { throw LaunchError("Recovery store unavailable") }
        defer { odin_recovery_free(reply) }
        let json = try JSONSerialization.jsonObject(with: Data(String(cString: reply).utf8))
        guard let object = json as? [String: Any], let value = object["value"] else {
            let reason = (json as? [String: String])?["error"] ?? "Invalid recovery reply"
            throw LaunchError(reason)
        }
        return value
    }

    private func encode<T: Encodable>(_ value: T) throws -> Any {
        try JSONSerialization.jsonObject(with: JSONEncoder().encode(value))
    }

    init(root: URL, enabled: Bool) throws {
        _ = try Self.call(["op": "start", "root": root.path, "enabled": enabled])
    }

    func stop() { _ = try? Self.call(["op": "stop"]) }

    func checkpoint(_ tabs: [PolicyTab], selected: PageKey?, workspace: [String: Any]? = nil) throws {
        var payload: [String: Any] = ["op": "checkpointTabs", "tabs": try encode(tabs)]
        if let selected { payload["selected"] = try encode(selected) }
        if let workspace { payload["workspace"] = workspace }
        guard try Self.call(payload) as? Bool == true else { throw LaunchError("Session save failed") }
    }

    func restart() throws -> RestartPlan {
        let reply = try Self.call(["op": "restart"])
        return try JSONDecoder().decode(RestartPlan.self, from: JSONSerialization.data(withJSONObject: reply))
    }

    func activate(_ key: PageKey, generation: UInt64? = nil, background: Bool = false) throws -> PageCommand {
        var request: [String: Any] = ["op": "activate", "key": try encode(key)]
        if let generation { request["generation"] = generation }
        if background { request["background"] = true }
        let reply = try Self.call(request)
        return try JSONDecoder().decode(PageCommand.self, from: JSONSerialization.data(withJSONObject: reply))
    }

    func pressure(_ level: String, tabs: [PolicyTab]) throws -> PageCommand? {
        let reply = try Self.call(["op": "pressure", "pressure": level, "tabs": encode(tabs)])
        if reply is NSNull { return nil }
        return try JSONDecoder().decode(PageCommand.self, from: JSONSerialization.data(withJSONObject: reply))
    }

    func archive(_ tab: PolicyTab) throws -> Bool {
        try Self.call(["op": "archive", "tab": encode(tab)]) as? Bool == true
    }

    func authorize(_ command: PageCommand) throws -> Bool {
        let reply = try Self.call(["op": "restore", "command": encode(command)])
        let saved = try JSONDecoder().decode(PageCommand.self, from: JSONSerialization.data(withJSONObject: reply))
        return saved.key == command.key && saved.generation == command.generation
            && saved.url == command.url && saved.kind == .restore
    }

    func releasedPages() throws -> [RestartPlan.Page.Record] {
        let reply = try Self.call(["op": "releases"])
        return try JSONDecoder().decode([RestartPlan.Page.Record].self, from: JSONSerialization.data(withJSONObject: reply))
    }

    func confirm(_ event: PageEvent, intended: Bool, readIdentity: String?) throws -> Bool {
        var request: [String: Any] = ["op": "confirm", "event": try encode(event), "confirmed": intended]
        if let readIdentity { request["readIdentity"] = readIdentity }
        let reply = try Self.call(request)
        return reply as? String == "consumed"
    }

    func cancel(_ key: PageKey) {
        _ = try? Self.call(["op": "cancel", "key": encode(key)])
    }
}
#endif
