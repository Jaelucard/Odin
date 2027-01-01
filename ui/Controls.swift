import AppKit

@MainActor
enum ProductInk {
    static func color(_ rgb: Int) -> NSColor {
        NSColor(srgbRed: CGFloat((rgb >> 16) & 255) / 255, green: CGFloat((rgb >> 8) & 255) / 255,
                blue: CGFloat(rgb & 255) / 255, alpha: 1)
    }
    static let strip = color(0x202938)
    static let bar = color(0x354256)
    static let body = color(0x283346)
    static let panel = color(0x323F53)
    static let tile = color(0x42526A)
    static let ink = color(0xECF2FA)
    static let muted = color(0xC0CDDF)
    static let accent = color(0x92D5F0)
    static let selected = color(0x304F68)
    static let onAccent = color(0x132C3D)
    static let workspace = color(0x373C55)
    static let workspaceText = color(0xD4D6FF)
    static let blue = color(0xA5C9FF)
    static let amber = color(0xF8C788)
    static let coral = color(0xFFA68C)
    static let lavender = color(0xDDBFFF)
    static let purple = color(0x291E37)
    static let plum = color(0x463455)
    static var edge: NSColor {
        NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast ? muted : color(0x53647B)
    }
    static var contrast: Bool { NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast }
    static func symbol(_ name: String, size: CGFloat = 15) -> NSImage? {
        let image = NSImage(systemSymbolName: name, accessibilityDescription: nil)
            ?? NSImage(systemSymbolName: "circle", accessibilityDescription: nil)
        return image?.withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: size, weight: .medium))
    }
}

typealias Ink = ProductInk

@MainActor
extension NSView {
    func paint(_ fill: NSColor, radius: CGFloat = 0, border: NSColor? = nil, weight: CGFloat = 1) {
        wantsLayer = true
        layer?.backgroundColor = fill.cgColor
        layer?.cornerRadius = radius
        layer?.borderColor = border?.cgColor
        layer?.borderWidth = border == nil ? 0 : weight
        if radius > 0 { layer?.cornerCurve = .continuous }
    }

    func clearContents() { for child in subviews { child.removeFromSuperview() } }

    @discardableResult
    func place<T: NSView>(_ child: T, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) -> T {
        let rect = NSRect(x: x.rounded(), y: y.rounded(), width: max(0, w.rounded()), height: max(0, h.rounded()))
        if child.frame != rect { child.frame = rect }
        if child.superview !== self { addSubview(child) }
        return child
    }

    @discardableResult
    func panel(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat,
               _ fill: NSColor = .clear, radius: CGFloat = 0, border: NSColor? = nil) -> ProductBoard {
        let result = place(ProductBoard(), x, y, w, h)
        result.paint(fill, radius: radius, border: border)
        return result
    }

    @discardableResult
    func text(_ string: String, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat,
              size: CGFloat = 13, color: NSColor? = nil, weight: NSFont.Weight = .regular,
              align: NSTextAlignment = .left, wrap: Bool = false) -> NSTextField {
        let label = wrap ? NSTextField(wrappingLabelWithString: string) : NSTextField(labelWithString: string)
        label.font = NSFont.systemFont(ofSize: size, weight: weight)
        label.textColor = color ?? Ink.ink
        label.alignment = align
        label.lineBreakMode = wrap ? .byWordWrapping : .byTruncatingTail
        label.maximumNumberOfLines = wrap ? 0 : 1
        if !wrap { label.toolTip = string }
        let height = wrap ? h : min(h, ceil(size * 1.45))
        return place(label, x, y + (h - height) / 2, w, height)
    }

    @discardableResult
    func button(_ title: String, icon: String? = nil, help: String? = nil, x: CGFloat, y: CGFloat,
                w: CGFloat, h: CGFloat = 28, color: NSColor? = nil, fill: NSColor = .clear,
                border: NSColor? = nil, left: Bool = false, size: CGFloat = 12,
                action: @escaping () -> Void) -> ProductButton {
        let result = ProductButton(frame: .zero)
        result.configure(title, icon: icon, help: help ?? title, color: color ?? Ink.ink, fill: fill,
                         border: border, left: left, size: size, action: action)
        return place(result, x, y, w, h)
    }

    @discardableResult
    func icon(_ symbol: String, _ help: String, _ x: CGFloat, _ y: CGFloat,
              color: NSColor? = nil, fill: NSColor = .clear, action: @escaping () -> Void) -> ProductButton {
        button("", icon: symbol, help: help, x: x, y: y, w: 28, color: color, fill: fill, action: action)
    }

    @discardableResult
    func scroll(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat,
                document: NSView, horizontal: Bool = false) -> ProductScroll {
        let scroller = ProductScroll(frame: NSRect(x: x, y: y, width: max(0, w), height: max(0, h)))
        scroller.horizontal = horizontal
        // This window draws under the title bar. Letting AppKit apply a second
        // top inset here can leave only a sliver of the 40 pt tab lane visible.
        scroller.automaticallyAdjustsContentInsets = false
        scroller.contentInsets = NSEdgeInsets(top: 0, left: 0, bottom: 0, right: 0)
        scroller.drawsBackground = false
        scroller.borderType = .noBorder
        scroller.scrollerStyle = .overlay
        scroller.hasVerticalScroller = !horizontal
        scroller.hasHorizontalScroller = false
        scroller.autohidesScrollers = true
        place(scroller, x, y, w, h)
        scroller.documentView = document
        scroller.layoutSubtreeIfNeeded()
        return scroller
    }
}

@MainActor
class ProductBoard: NSView {
    override var isFlipped: Bool { true }
    var dragWindow = false
    var onClick: (() -> Void)?
    override var mouseDownCanMoveWindow: Bool { dragWindow }
    override func mouseDown(with event: NSEvent) {
        if dragWindow { window?.performDrag(with: event) } else { onClick?() }
    }
}

@MainActor
final class ProductScroll: NSScrollView {
    var horizontal = false
    func revealHorizontally(_ frame: NSRect) {
        let visible = contentView.bounds
        var x = visible.minX
        if frame.maxX > visible.maxX { x = frame.maxX - visible.width }
        if frame.minX < x { x = frame.minX }
        go(x: x)
    }
    func go(x: CGFloat = 0, y: CGFloat = 0) {
        guard let view = documentView else { return }
        let point = NSPoint(x: max(0, min(x, view.frame.width - contentSize.width)),
                            y: max(0, min(y, view.frame.height - contentSize.height)))
        contentView.scroll(to: point)
        reflectScrolledClipView(contentView)
    }
    override func scrollWheel(with event: NSEvent) {
        guard horizontal else { super.scrollWheel(with: event); return }
        let delta = abs(event.scrollingDeltaX) > abs(event.scrollingDeltaY) ? event.scrollingDeltaX : event.scrollingDeltaY
        go(x: contentView.bounds.origin.x - delta * (event.hasPreciseScrollingDeltas ? 1 : 24))
    }
}

@MainActor
final class ProductButton: NSButton, NSDraggingSource {
    static let tabType = NSPasteboard.PasteboardType("org.odin.local-tab")
    private var invoke: (() -> Void)?
    private var idle = NSColor.clear
    private var hover: NSTrackingArea?
    var dragToken: String?
    var receiveTab: ((String) -> Bool)? {
        didSet { registerForDraggedTypes([Self.tabType, .URL]) }
    }
    var receiveURL: ((String) -> Bool)?
    var context: (() -> NSMenu)?

    func configure(_ label: String, icon: String?, help: String, color: NSColor, fill: NSColor,
                   border: NSColor?, left: Bool, size: CGFloat, action: @escaping () -> Void) {
        isBordered = false
        setButtonType(.momentaryChange)
        focusRingType = .exterior
        imagePosition = icon == nil ? .noImage : (label.isEmpty ? .imageOnly : .imageLeading)
        if let icon = icon { image = Ink.symbol(icon) }
        alignment = left ? .left : .center
        lineBreakMode = .byTruncatingTail
        font = .systemFont(ofSize: size, weight: .medium)
        attributedTitle = NSAttributedString(string: label, attributes: [
            .foregroundColor: color, .font: NSFont.systemFont(ofSize: size, weight: .medium)
        ])
        contentTintColor = color
        toolTip = help
        // The borderless control is the single named button, including when
        // its visible content is an icon or a separately drawn row.
        setAccessibilityRole(.button)
        setAccessibilityElement(true)
        setAccessibilityLabel(help)
        idle = fill
        paint(fill, radius: 7, border: border)
        target = self
        self.action = #selector(pressed)
        invoke = action
    }

    @objc private func pressed() { invoke?() }
    override func accessibilityPerformPress() -> Bool {
        guard isEnabled, !isHiddenOrHasHiddenAncestor, let window = window, window.isVisible,
              window.attachedSheet == nil, let action = action, let target = target else { return false }
        // A press can rebuild and detach this button synchronously. Send exactly
        // once and return AppKit's dispatch result, even if the sender is replaced.
        return sendAction(action, to: target)
    }

    override func menu(for event: NSEvent) -> NSMenu? { context?() ?? super.menu(for: event) }
    override func updateTrackingAreas() {
        if let existing = hover { removeTrackingArea(existing) }
        let area = NSTrackingArea(rect: .zero, options: [.activeInKeyWindow, .inVisibleRect, .mouseEnteredAndExited],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        hover = area
        super.updateTrackingAreas()
    }
    override func mouseEntered(with event: NSEvent) {
        if isEnabled { layer?.backgroundColor = (idle.blended(withFraction: 0.12, of: Ink.muted) ?? Ink.tile).cgColor }
    }
    override func mouseExited(with event: NSEvent) { layer?.backgroundColor = idle.cgColor }

    override func mouseDown(with event: NSEvent) {
        guard let token = dragToken, !event.modifierFlags.contains(.control) else { super.mouseDown(with: event); return }
        while let next = NSApp.nextEvent(matching: [.leftMouseUp, .leftMouseDragged], until: .distantFuture,
                                         inMode: .eventTracking, dequeue: true) {
            if next.type == .leftMouseUp {
                if bounds.contains(convert(next.locationInWindow, from: nil)) { performClick(nil) }
                return
            }
            let offset = next.locationInWindow
            if hypot(offset.x - event.locationInWindow.x, offset.y - event.locationInWindow.y) < 4 { continue }
            let item = NSPasteboardItem()
            item.setString(token, forType: Self.tabType)
            let drag = NSDraggingItem(pasteboardWriter: item)
            drag.setDraggingFrame(bounds, contents: Ink.symbol("rectangle.on.rectangle", size: 22))
            beginDraggingSession(with: [drag], event: next, source: self)
            return
        }
    }

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .withinApplication ? .move : []
    }
    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        if sender.draggingPasteboard.string(forType: Self.tabType) != nil && receiveTab != nil { return .move }
        if sender.draggingPasteboard.string(forType: .URL) != nil && receiveURL != nil { return .copy }
        return []
    }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        if let token = sender.draggingPasteboard.string(forType: Self.tabType) { return receiveTab?(token) ?? false }
        if let url = sender.draggingPasteboard.string(forType: .URL) { return receiveURL?(url) ?? false }
        return false
    }
}

@MainActor
final class ProductField: NSTextField, NSTextFieldDelegate {
    var submit: ((String) -> Void)?
    var change: ((String) -> Void)?
    var onFocus: (() -> Void)?
    var onBlur: (() -> Void)?
    var escape: (() -> Void)?
    var move: ((Int) -> Void)?

    init(_ placeholder: String, size: CGFloat = 13) {
        super.init(frame: .zero)
        delegate = self
        placeholderAttributedString = NSAttributedString(string: placeholder, attributes: [.foregroundColor: Ink.muted])
        font = .systemFont(ofSize: size)
        isBezeled = false
        isBordered = false
        isEditable = true
        isSelectable = true
        drawsBackground = false
        usesSingleLineMode = true
        cell?.isScrollable = true
        lineBreakMode = .byTruncatingTail
        textColor = Ink.ink
        focusRingType = .exterior
        setAccessibilityRole(.textField)
        setAccessibilityElement(true)
        setAccessibilityLabel(placeholder)
    }
    required init?(coder: NSCoder) { fatalError("Programmatic field") }
    func controlTextDidChange(_ obj: Notification) { change?(stringValue) }
    override func becomeFirstResponder() -> Bool {
        onFocus?()
        return super.becomeFirstResponder()
    }
    func controlTextDidEndEditing(_ obj: Notification) { onBlur?() }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        if selector == #selector(NSResponder.insertNewline(_:)), let submit = submit {
            submit(stringValue)
            return true
        }
        if selector == #selector(NSResponder.cancelOperation(_:)), let escape = escape {
            escape()
            return true
        }
        if selector == #selector(NSResponder.moveUp(_:)), let move = move { move(-1); return true }
        if selector == #selector(NSResponder.moveDown(_:)), let move = move { move(1); return true }
        return false
    }
}

@MainActor
final class ProductMenuItem: NSMenuItem {
    private var handler: (() -> Void)?
    init(_ label: String, action: @escaping () -> Void) {
        super.init(title: label, action: nil, keyEquivalent: "")
        target = self
        self.action = #selector(pressed)
        handler = action
    }
    required init(coder: NSCoder) { fatalError("Programmatic menu") }
    @objc private func pressed() { handler?() }
}

@MainActor
extension NSMenu {
    @discardableResult
    func choice(_ title: String, checked: Bool = false, enabled: Bool = true, icon: String? = nil,
                _ action: @escaping () -> Void = {}) -> NSMenuItem {
        autoenablesItems = false
        let item = ProductMenuItem(title, action: action)
        if let icon = icon { item.image = Ink.symbol(icon, size: 14) }
        item.state = checked ? .on : .off
        item.isEnabled = enabled
        addItem(item)
        return item
    }
    func branch(_ title: String) -> NSMenu {
        let submenu = NSMenu(title: title)
        choice(title) {}.submenu = submenu
        return submenu
    }
    func divider() { addItem(.separator()) }
    func present(from view: NSView) {
        popUp(positioning: nil, at: NSPoint(x: 0, y: view.isFlipped ? view.bounds.maxY + 4 : -4), in: view)
    }
}

// A contour pattern drawn at display scale, inspired by the workspace artwork.
@MainActor
final class ProductContour: ProductBoard {
    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        let origin = NSPoint(x: bounds.width * 0.68, y: bounds.height * 0.6)
        for index in 1...31 {
            let line = NSBezierPath()
            let radius = CGFloat(index) * 7
            for step in 0...100 {
                let t = CGFloat(step) * .pi / 50
                let r = radius * (1 + 0.09 * cos(4 * t + CGFloat(index) / 22) + 0.06 * sin(7 * t))
                let x = r * cos(t)
                let y = 0.67 * r * sin(t)
                let point = NSPoint(x: origin.x + 0.9 * x + 0.42 * y, y: origin.y - 0.42 * x + 0.9 * y)
                if step == 0 { line.move(to: point) } else { line.line(to: point) }
            }
            Ink.accent.withAlphaComponent(index.isMultiple(of: 5) ? 0.22 : 0.1).setStroke()
            line.lineWidth = 0.75
            line.stroke()
        }
    }
}
