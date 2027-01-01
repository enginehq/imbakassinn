#!/bin/sh
# Draws site/public/app.png, the app's window on the website, from the scene "site" in src/main.rs.
# The page lays its own test card where the video goes, so nothing RÚV has made is shown.
set -eu
cd "$(dirname "$0")/.."
TZ=Atlantic/Reykjavik cargo run --locked -- --snap site/public/app.png --scene site
# The AirPlay button is macOS's own and only shows in a real window, so its symbol is drawn in here.
# Move it if the row of buttons changes.
swift - site/public/app.png <<'SWIFT'
import AppKit
let file = URL(fileURLWithPath: CommandLine.arguments[1])
let rep = NSBitmapImageRep(data: try Data(contentsOf: file))!
let canvas = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: rep.pixelsWide, pixelsHigh: rep.pixelsHigh, bitsPerSample: 8,
    samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
    bytesPerRow: 0, bitsPerPixel: 0)!.retagging(with: rep.colorSpace)!
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: canvas)
rep.draw(in: NSRect(x: 0, y: 0, width: rep.pixelsWide, height: rep.pixelsHigh))
let look = NSImage.SymbolConfiguration(pointSize: 31, weight: .medium).applying(.init(paletteColors: [.white]))
let symbol = NSImage(systemSymbolName: "airplay.audio", accessibilityDescription: nil)!.withSymbolConfiguration(look)!
let middle = NSPoint(x: 1523, y: CGFloat(rep.pixelsHigh) - 1062.5)
symbol.draw(in: NSRect(x: middle.x - symbol.size.width / 2, y: middle.y - symbol.size.height / 2,
                       width: symbol.size.width, height: symbol.size.height))
NSGraphicsContext.current!.flushGraphics()
try canvas.representation(using: .png, properties: [:])!.write(to: file)
SWIFT
