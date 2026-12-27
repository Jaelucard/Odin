// Build-only AppKit artwork. Draw at every requested size so Finder and the
// Dock never need an installed font, a network request or a runtime renderer.
import AppKit

func color(_ value: Int) -> NSColor {
    NSColor(srgbRed: CGFloat(value >> 16) / 255, green: CGFloat((value >> 8) & 255) / 255,
            blue: CGFloat(value & 255) / 255, alpha: 1)
}

func artwork(pixels: Int) throws -> Data {
    let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels,
                                   bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                   colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    let graphics = NSGraphicsContext(bitmapImageRep: bitmap)!
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = graphics
    let context = graphics.cgContext
    let scale = CGFloat(pixels) / 1024
    context.scaleBy(x: scale, y: scale)
    context.clear(CGRect(x: 0, y: 0, width: 1024, height: 1024))
    let tile = NSBezierPath(roundedRect: NSRect(x: 96, y: 96, width: 832, height: 832),
                            xRadius: 190, yRadius: 190)
    NSGradient(starting: color(0x15181D), ending: color(0x333A43))!.draw(in: tile, angle: 78)
    if pixels > 32 {
        color(0x434A54).setStroke()
        tile.lineWidth = 4
        tile.stroke()
    }
    let ring = NSBezierPath(ovalIn: NSRect(x: 220, y: 220, width: 584, height: 584))
    let radius: CGFloat = pixels <= 32 ? 184 : 196
    ring.appendOval(in: NSRect(x: 512 - radius, y: 512 - radius, width: 2 * radius, height: 2 * radius))
    ring.windingRule = .evenOdd
    NSGradient(starting: color(0x57CCA8), ending: color(0xBDFFE6))!.draw(in: ring, angle: 64)

    // The small faceted needle stays inside the counter of the O.
    let left = NSPoint(x: 447, y: 546), right = NSPoint(x: 577, y: 478)
    func facet(_ tip: NSPoint, _ fill: Int) {
        let path = NSBezierPath()
        path.move(to: left)
        path.line(to: tip)
        path.line(to: right)
        path.close()
        color(fill).setFill()
        path.fill()
    }
    facet(NSPoint(x: 590, y: 660), 0xECFFF9)
    facet(NSPoint(x: 434, y: 364), 0x75DABC)
    guard let png = bitmap.representation(using: .png, properties: [:]) else {
        throw CocoaError(.fileWriteUnknown)
    }
    return png
}

let output = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
for size in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let name = "icon_\(size)x\(size)" + (scale == 2 ? "@2x" : "") + ".png"
        try artwork(pixels: size * scale).write(to: output.appendingPathComponent(name), options: .atomic)
    }
}
