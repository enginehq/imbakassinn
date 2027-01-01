// Draws assets/imbakassinn.icns. Run after changing the design: swift scripts/icon.swift
import AppKit

func color(_ hex: Int) -> NSColor {
    NSColor(srgbRed: CGFloat(hex >> 16 & 255) / 255, green: CGFloat(hex >> 8 & 255) / 255,
            blue: CGFloat(hex & 255) / 255, alpha: 1)
}

func box(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: CGFloat) -> NSBezierPath {
    NSBezierPath(roundedRect: NSRect(x: x, y: y, width: w, height: h), xRadius: r, yRadius: r)
}

func fill(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ hex: Int) {
    color(hex).setFill()
    NSRect(x: x, y: y, width: w, height: h).fill()
}

/// An old TV test card, on Apple's 1024 grid: an 824 tile with a margin around it, y pointing up.
func draw() {
    let black = 0x111216, white = 0xF7F2E4
    color(black).setFill()
    box(100, 100, 824, 824, 186).fill()

    NSGraphicsContext.saveGraphicsState()
    NSBezierPath(ovalIn: NSRect(x: 200, y: 200, width: 624, height: 624)).addClip()
    fill(200, 200, 624, 624, white)
    // Each bar runs on under the next one, so no seam shows between them.
    let bars = [white, 0xF7C927, 0x2CC0D4, 0x2FB35B, 0xDB429D, 0xE8412F, 0x2A49C8]
    let bar = 624 / CGFloat(bars.count)
    for (i, hex) in bars.enumerated() {
        let x = 200 + CGFloat(i) * bar
        fill(x, 424, 824 - x, 400, hex)
    }
    for i in [1, 3, 5] {
        fill(200 + CGFloat(i) * bar, 340, bar, 84, black)
    }
    NSGraphicsContext.restoreGraphicsState()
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
