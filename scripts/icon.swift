// Draws assets/imbakassinn.icns, and .ico and .png for Windows. Run after changing the design: swift scripts/icon.swift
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

/// `whole` fills the picture with the tile, as Windows has no margin around its icons.
func png(_ size: Int, whole: Bool = false) -> Data {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0)!.retagging(with: .sRGB)!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    NSGraphicsContext.current!.cgContext.scaleBy(x: CGFloat(size) / 1024, y: CGFloat(size) / 1024)
    if whole {
        NSGraphicsContext.current!.cgContext.scaleBy(x: 1024 / 824, y: 1024 / 824)
        NSGraphicsContext.current!.cgContext.translateBy(x: -100, y: -100)
    }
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

// A list of the pictures, and then the pictures themselves.
let sizes = [16, 20, 24, 32, 40, 48, 64, 256]
let pictures = sizes.map { png($0, whole: true) }
func bytes(_ value: Int, _ count: Int) -> Data { Data((0..<count).map { UInt8(value >> ($0 * 8) & 255) }) }
var ico = bytes(0, 2) + bytes(1, 2) + bytes(sizes.count, 2)
var place = 6 + 16 * sizes.count
for (size, picture) in zip(sizes, pictures) {
    ico += bytes(size, 1) + bytes(size, 1) + bytes(0, 2) + bytes(1, 2) + bytes(32, 2)
    ico += bytes(picture.count, 4) + bytes(place, 4)
    place += picture.count
}
for picture in pictures { ico += picture }
try ico.write(to: root.appendingPathComponent("assets/imbakassinn.ico"))
try pictures.last!.write(to: root.appendingPathComponent("assets/imbakassinn.png"))
exit(tool.terminationStatus)
