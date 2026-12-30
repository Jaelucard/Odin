import Foundation
#if canImport(AppKit)
import AppKit
#endif

// AppKit owns the window. Each page surface belongs to exactly one profile and tab.
struct PageKey: Codable, Hashable {
    let profile: String
    let tab: String
}

struct PageCommand: Codable {
    enum Kind: String, Codable {
        case open, navigate, select, close, unload, restore, back, forward, reload, resize, hide
    }
    let kind: Kind
    let key: PageKey
    let generation: UInt64
    var url: String? = nil
}

struct PageEvent: Codable {
    enum Outcome: String, Codable { case started, updated, succeeded, failed, unsupported }
    let command: PageCommand
    let outcome: Outcome
    var url: String? = nil
    var title: String? = nil
    var detail: String? = nil
}

@MainActor
protocol BrowserEngine: AnyObject {
    var onEvent: ((PageEvent) -> Void)? { get set }
    func send(_ command: PageCommand)
    #if canImport(AppKit)
    func surface(for key: PageKey) -> NSView?
    #endif
}

#if canImport(AppKit)
@MainActor
protocol ScriptableSurface: NSView {
    var linkRequest: ((_ point: CGPoint, _ background: Bool) -> Void)? { get set }
    func evaluate(_ script: String, completion: @escaping (String?) -> Void)
}
#endif
