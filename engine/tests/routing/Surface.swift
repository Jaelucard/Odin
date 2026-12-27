import AppKit

struct ServoViewport: Equatable {
    var width: UInt32 = 1000
    var height: UInt32 = 640
    var scale: Float = 1
}

@MainActor
final class ServoSurface: NSView {
    let key: PageKey
    weak var owner: ServoEngine?
    var viewport = ServoViewport()

    init(key: PageKey, owner: ServoEngine) {
        self.key = key
        self.owner = owner
        super.init()
    }

    func clear() {}
    func present(_ frame: OdinFrame) -> Bool { true }
}
