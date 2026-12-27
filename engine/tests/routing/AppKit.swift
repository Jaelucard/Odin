// Linux test double. Only the focus and bounds used by ServoEngine are modeled.
@_exported import Foundation

@MainActor
public class NSWindow {
    public weak var firstResponder: NSView?

    @discardableResult public func makeFirstResponder(_ target: NSView?) -> Bool {
        firstResponder = target
        return true
    }
}

@MainActor
open class NSView {
    public init() {}
    public var window: NSWindow? = NSWindow()
    public var bounds = CGRect(x: 0, y: 0, width: 1000, height: 640)
    public var isHiddenOrHasHiddenAncestor = false
    public func setAccessibilityLabel(_ label: String) {}
}
