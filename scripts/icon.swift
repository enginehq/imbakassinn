// Draws assets/imbakassinn.icns. Run after changing the design: swift scripts/icon.swift
import AppKit

func color(_ hex: Int) -> NSColor {
    NSColor(srgbRed: CGFloat(hex >> 16 & 255) / 255, green: CGFloat(hex >> 8 & 255) / 255,
            blue: CGFloat(hex & 255) / 255, alpha: 1)
}

func box(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: CGFloat) -> NSBezierPath {
    NSBezierPath(roundedRect: NSRect(x: x, y: y, width: w, height: h), xRadius: r, yRadius: r)
}

/// On Apple's 1024 grid: an 824 tile with a margin around it, y pointing up.
func draw() {
    let tile = box(100, 100, 824, 824, 186)
    NSGradient(starting: color(0x17171A), ending: color(0x3A3A40))!.draw(in: tile, angle: 90)

    // Stand, then the screen above it.
    color(0xE8E8EC).setFill()
    box(392, 262, 240, 36, 18).fill()
    box(212, 346, 600, 384, 60).fill()
    NSGradient(starting: color(0x0B6FB8), ending: color(0x3DB8F5))!
        .draw(in: box(240, 374, 544, 328, 36), angle: 90)

    let play = NSBezierPath()
    play.move(to: NSPoint(x: 456, y: 446))
    play.line(to: NSPoint(x: 456, y: 630))
    play.line(to: NSPoint(x: 610, y: 538))
    play.close()
    play.lineWidth = 36
    play.lineJoinStyle = .round
    NSColor.white.set()
    play.fill()
    play.stroke()

    // The live dot, cut out of the screen's corner.
    color(0x2D2D32).setFill()
    NSBezierPath(ovalIn: NSRect(x: 702, y: 620, width: 184, height: 184)).fill()
    color(0xFF3B30).setFill()
    NSBezierPath(ovalIn: NSRect(x: 730, y: 648, width: 128, height: 128)).fill()
}

func png(_ size: Int) -> Data {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0)!.retagging(with: .sRGB)!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    NSGraphicsContext.current!.cgContext.scaleBy(x: CGFloat(size) / 1024, y: CGFloat(size) / 1024)
    draw()
    NSGraphicsContext.current!.flushGraphics()
    return rep.representation(using: .png, properties: [:])!
}

let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
let set = FileManager.default.temporaryDirectory.appendingPathComponent("imbakassinn-\(getpid()).iconset")
try FileManager.default.createDirectory(at: set, withIntermediateDirectories: true)
for points in [16, 32, 128, 256, 512] {
    try png(points).write(to: set.appendingPathComponent("icon_\(points)x\(points).png"))
    try png(points * 2).write(to: set.appendingPathComponent("icon_\(points)x\(points)@2x.png"))
}
let tool = Process()
tool.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
tool.arguments = ["-c", "icns", set.path, "-o", root.appendingPathComponent("assets/imbakassinn.icns").path]
try tool.run()
tool.waitUntilExit()
try FileManager.default.removeItem(at: set)
exit(tool.terminationStatus)
