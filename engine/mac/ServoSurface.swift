import AppKit
import CoreGraphics

struct ServoViewport: Equatable {
    let width: UInt32
    let height: UInt32
    let scale: Float

    init(size: CGSize, scale: CGFloat) {
        self.scale = Float(scale)
        width = UInt32(max(1, min(16_384, (size.width * scale).rounded())))
        height = UInt32(max(1, min(16_384, (size.height * scale).rounded())))
    }
}

@MainActor
final class ServoSurface: NSView, ScriptableSurface {
    let key: PageKey
    weak var owner: ServoEngine?
    var linkRequest: ((CGPoint, Bool) -> Void)?
    private var linkButtons = Set<Int>()
    private var image: CGImage?
    private var mouseTracking: NSTrackingArea?

    init(key: PageKey, owner: ServoEngine) {
        self.key = key
        self.owner = owner
        super.init(frame: NSRect(x: 0, y: 0, width: 960, height: 640))
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel("Servo page")
    }

    required init?(coder: NSCoder) { nil }
    override var acceptsFirstResponder: Bool { true }
    override var isOpaque: Bool { true }

    var viewport: ServoViewport {
        ServoViewport(size: bounds.size, scale: window?.backingScaleFactor ?? 1)
    }

    func evaluate(_ script: String, completion: @escaping (String?) -> Void) {
        guard let owner else { completion(nil); return }
        owner.evaluate(script, for: key) { completion(try? $0.get()) }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { owner?.attached(self) }
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        owner?.resized(self)
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        owner?.resized(self)
    }

    override func becomeFirstResponder() -> Bool {
        guard super.becomeFirstResponder() else { return false }
        owner?.focused(self, true)
        return true
    }

    override func resignFirstResponder() -> Bool {
        guard super.resignFirstResponder() else { return false }
        owner?.focused(self, false)
        return true
    }

    func clear() {
        image = nil
        layer?.contents = nil
        needsDisplay = true
    }

    // The CGDataProvider retains the owned pixel buffer until the last
    // AppKit draw releases it, independently of the WebView's lifetime.
    func present(_ frame: OdinFrame) -> Bool {
        guard let pixels = frame.bytes else { return false }
        let width = Int(frame.width), height = Int(frame.height)
        let count = width * height * 4
        guard let provider = CGDataProvider(
            dataInfo: nil, data: pixels, size: count,
            releaseData: { _, data, size in
                odin_free_pixels(data.assumingMemoryBound(to: UInt8.self), size)
            }
        ) else {
            odin_free_pixels(pixels, count)
            return false
        }
        guard let next = CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
            bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
            provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent
        ) else { return false }
        image = next
        needsDisplay = true
        return true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        context.setFillColor(NSColor.white.cgColor)
        context.fill(dirtyRect)
        if let image { context.draw(image, in: bounds) }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let mouseTracking { removeTrackingArea(mouseTracking) }
        let area = NSTrackingArea(
            rect: .zero, options: [.inVisibleRect, .activeInKeyWindow, .mouseMoved, .mouseEnteredAndExited],
            owner: self, userInfo: nil
        )
        addTrackingArea(area)
        mouseTracking = area
    }

    private func modifiers(_ event: NSEvent) -> UInt32 {
        var mask: UInt32 = 0
        if event.modifierFlags.contains(.shift) { mask |= UInt32(ODIN_SHIFT) }
        if event.modifierFlags.contains(.control) { mask |= UInt32(ODIN_CONTROL) }
        if event.modifierFlags.contains(.option) { mask |= UInt32(ODIN_ALT) }
        if event.modifierFlags.contains(.command) { mask |= UInt32(ODIN_META) }
        return mask
    }

    private func pointer(_ event: NSEvent, _ action: Int32, button: UInt16 = 0) {
        let local = convert(event.locationInWindow, from: nil)
        // NSView is bottom-left in points. Servo accepts top-left CSS pixels.
        let point = CGPoint(x: local.x - bounds.minX, y: bounds.maxY - local.y)
        if action == ODIN_DOWN {
            window?.makeFirstResponder(self)
            linkButtons.remove(event.buttonNumber)
            #if PRODUCT
            let menu = event.type == .rightMouseDown ||
                (event.type == .leftMouseDown && event.modifierFlags.contains(.control))
            let background = event.buttonNumber == 2 ||
                (event.type == .leftMouseDown && event.modifierFlags.contains(.command))
            if menu || background {
                linkButtons.insert(event.buttonNumber)
                linkRequest?(point, !menu)
                return
            }
            #endif
        } else if action == ODIN_UP, linkButtons.remove(event.buttonNumber) != nil {
            return
        }
        var dx: CGFloat = 0, dy: CGFloat = 0
        if action == ODIN_WHEEL {
            let unit: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 40
            dx = -event.scrollingDeltaX * unit
            dy = -event.scrollingDeltaY * unit
        }
        owner?.pointer(self, action, point, button, dx, dy, modifiers(event))
    }

    override func mouseMoved(with event: NSEvent) { pointer(event, ODIN_MOVE) }
    override func mouseEntered(with event: NSEvent) { pointer(event, ODIN_MOVE) }
    override func mouseExited(with event: NSEvent) { pointer(event, ODIN_LEAVE) }
    override func mouseDragged(with event: NSEvent) { pointer(event, ODIN_MOVE) }
    override func mouseDown(with event: NSEvent) { pointer(event, ODIN_DOWN) }
    override func mouseUp(with event: NSEvent) { pointer(event, ODIN_UP) }
    override func rightMouseDown(with event: NSEvent) { pointer(event, ODIN_DOWN, button: 2) }
    override func rightMouseUp(with event: NSEvent) { pointer(event, ODIN_UP, button: 2) }
    override func otherMouseDown(with event: NSEvent) { pointer(event, ODIN_DOWN, button: 1) }
    override func otherMouseUp(with event: NSEvent) { pointer(event, ODIN_UP, button: 1) }
    override func scrollWheel(with event: NSEvent) { pointer(event, ODIN_WHEEL) }

    private func keyboard(_ event: NSEvent, down: Bool) {
        let name = Self.namedKeys[event.keyCode]
        guard let value = name ?? event.characters, !value.isEmpty else { return }
        let code = Self.physicalKeys[event.keyCode] ?? name ?? "Unidentified"
        owner?.keyboard(self, down, value, code, modifiers(event), event.isARepeat)
    }

    override func keyDown(with event: NSEvent) { keyboard(event, down: true) }
    override func keyUp(with event: NSEvent) { keyboard(event, down: false) }

    // Mac virtual key codes denote physical positions. The printable key
    // value comes from NSEvent.characters, including the active layout.
    private static let namedKeys: [UInt16: String] = [
        36: "Enter", 48: "Tab", 51: "Backspace", 53: "Escape", 76: "Enter",
        115: "Home", 116: "PageUp", 117: "Delete", 119: "End", 121: "PageDown",
        123: "ArrowLeft", 124: "ArrowRight", 125: "ArrowDown", 126: "ArrowUp"
    ]
    private static let physicalKeys: [UInt16: String] = [
        0: "KeyA", 1: "KeyS", 2: "KeyD", 3: "KeyF", 4: "KeyH", 5: "KeyG",
        6: "KeyZ", 7: "KeyX", 8: "KeyC", 9: "KeyV", 11: "KeyB", 12: "KeyQ",
        13: "KeyW", 14: "KeyE", 15: "KeyR", 16: "KeyY", 17: "KeyT", 18: "Digit1",
        19: "Digit2", 20: "Digit3", 21: "Digit4", 22: "Digit6", 23: "Digit5",
        24: "Equal", 25: "Digit9", 26: "Digit7", 27: "Minus", 28: "Digit8",
        29: "Digit0", 30: "BracketRight", 31: "KeyO", 32: "KeyU", 33: "BracketLeft",
        34: "KeyI", 35: "KeyP", 37: "KeyL", 38: "KeyJ", 39: "Quote", 40: "KeyK",
        41: "Semicolon", 42: "Backslash", 43: "Comma", 44: "Slash", 45: "KeyN",
        46: "KeyM", 47: "Period", 49: "Space", 50: "Backquote", 76: "NumpadEnter"
    ]
}
