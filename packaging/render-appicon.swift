import AppKit
import CoreGraphics

let S: CGFloat = 1024
let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil,
    pixelsWide: Int(S),
    pixelsHigh: Int(S),
    bitsPerSample: 8,
    samplesPerPixel: 4,
    hasAlpha: true,
    isPlanar: false,
    colorSpaceName: .deviceRGB,
    bytesPerRow: 0,
    bitsPerPixel: 0
)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
let ctx = NSGraphicsContext.current!.cgContext
ctx.setAllowsAntialiasing(true)
ctx.setShouldAntialias(true)
ctx.translateBy(x: 0, y: S)
ctx.scaleBy(x: 1, y: -1)

func color(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(
        srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
        green: CGFloat((hex >> 8) & 0xFF) / 255,
        blue: CGFloat(hex & 0xFF) / 255,
        alpha: a
    )
}

let inset: CGFloat = 44
let base = CGRect(x: inset, y: inset, width: S - inset * 2, height: S - inset * 2)
let squircle = CGPath(roundedRect: base, cornerWidth: 232, cornerHeight: 232, transform: nil)

// Base: near-black with a soft top-to-bottom lift.
ctx.saveGState()
ctx.addPath(squircle)
ctx.clip()
let bg = CGGradient(
    colorsSpace: CGColorSpace(name: CGColorSpace.sRGB),
    colors: [color(0x242424), color(0x141414), color(0x0D0D0D)] as CFArray,
    locations: [0, 0.55, 1]
)!
ctx.drawLinearGradient(bg, start: CGPoint(x: 0, y: inset), end: CGPoint(x: 0, y: S - inset), options: [])

// Very faint canvas grid.
ctx.setStrokeColor(color(0xFFFFFF, 0.035))
ctx.setLineWidth(2)
var gx: CGFloat = inset
while gx <= S - inset {
    ctx.move(to: CGPoint(x: gx, y: inset))
    ctx.addLine(to: CGPoint(x: gx, y: S - inset))
    gx += 72
}
var gy: CGFloat = inset
while gy <= S - inset {
    ctx.move(to: CGPoint(x: inset, y: gy))
    ctx.addLine(to: CGPoint(x: S - inset, y: gy))
    gy += 72
}
ctx.strokePath()
ctx.restoreGState()

// Inner rim.
ctx.addPath(squircle)
ctx.setStrokeColor(color(0xFFFFFF, 0.10))
ctx.setLineWidth(3)
ctx.strokePath()

// Page in its own rotated frame.
ctx.saveGState()
ctx.translateBy(x: S / 2 + 8, y: S / 2 + 18)
ctx.rotate(by: -6 * .pi / 180)

let pw: CGFloat = 456
let ph: CGFloat = 592
let r: CGFloat = 40
let fold: CGFloat = 116
let page = CGMutablePath()
page.move(to: CGPoint(x: -pw/2 + r, y: -ph/2))
page.addLine(to: CGPoint(x: pw/2 - fold, y: -ph/2))
page.addLine(to: CGPoint(x: pw/2, y: -ph/2 + fold))
page.addLine(to: CGPoint(x: pw/2, y: ph/2 - r))
page.addArc(tangent1End: CGPoint(x: pw/2, y: ph/2), tangent2End: CGPoint(x: pw/2 - r, y: ph/2), radius: r)
page.addLine(to: CGPoint(x: -pw/2 + r, y: ph/2))
page.addArc(tangent1End: CGPoint(x: -pw/2, y: ph/2), tangent2End: CGPoint(x: -pw/2, y: ph/2 - r), radius: r)
page.addLine(to: CGPoint(x: -pw/2, y: -ph/2 + r))
page.addArc(tangent1End: CGPoint(x: -pw/2, y: -ph/2), tangent2End: CGPoint(x: -pw/2 + r, y: -ph/2), radius: r)
page.closeSubpath()

ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: 16), blur: 34, color: color(0x000000, 0.42))
ctx.addPath(page)
ctx.setFillColor(color(0xF2EEE4))
ctx.fillPath()
ctx.restoreGState()

// Fold.
let foldPath = CGMutablePath()
foldPath.move(to: CGPoint(x: pw/2 - fold, y: -ph/2))
foldPath.addLine(to: CGPoint(x: pw/2, y: -ph/2 + fold))
foldPath.addLine(to: CGPoint(x: pw/2 - fold, y: -ph/2 + fold))
foldPath.closeSubpath()
ctx.addPath(foldPath)
ctx.setFillColor(color(0xD8D2C5))
ctx.fillPath()
ctx.addPath(foldPath)
ctx.setStrokeColor(color(0x000000, 0.10))
ctx.setLineWidth(2)
ctx.strokePath()

// Text lines. The first is linked.
func line(_ y: CGFloat, _ w: CGFloat, _ c: CGColor) {
    let rect = CGRect(x: -170, y: y, width: w, height: 24)
    ctx.addPath(CGPath(roundedRect: rect, cornerWidth: 12, cornerHeight: 12, transform: nil))
    ctx.setFillColor(c)
    ctx.fillPath()
}
line(-100, 286, color(0x2F6BFF))
line(-34, 240, color(0x272727))
line(30, 172, color(0x272727))

// A completed task anchors the lower half of the page.
let box = CGRect(x: -170, y: 146, width: 34, height: 34)
ctx.addPath(CGPath(roundedRect: box, cornerWidth: 9, cornerHeight: 9, transform: nil))
ctx.setStrokeColor(color(0x272727))
ctx.setLineWidth(5)
ctx.strokePath()
let check = CGMutablePath()
check.move(to: CGPoint(x: -161, y: 163))
check.addLine(to: CGPoint(x: -153, y: 171))
check.addLine(to: CGPoint(x: -141, y: 154))
ctx.addPath(check)
ctx.setStrokeColor(color(0x2F6BFF))
ctx.setLineWidth(5)
ctx.setLineCap(.round)
ctx.setLineJoin(.round)
ctx.strokePath()
line(153, 164, color(0x272727))

// Cursor-like accent bar.
let bar = CGRect(x: -202, y: -112, width: 12, height: 160)
ctx.addPath(CGPath(roundedRect: bar, cornerWidth: 6, cornerHeight: 6, transform: nil))
ctx.setFillColor(color(0x2F6BFF))
ctx.fillPath()

ctx.restoreGState()

// A canvas node sits just off the page's lower-right, connected by a hairline.
ctx.saveGState()
ctx.setStrokeColor(color(0x2F6BFF, 0.9))
ctx.setLineWidth(7)
ctx.setLineCap(.round)
ctx.move(to: CGPoint(x: 686, y: 688))
ctx.addLine(to: CGPoint(x: 760, y: 744))
ctx.strokePath()
ctx.setFillColor(color(0x2F6BFF))
ctx.fillEllipse(in: CGRect(x: 742, y: 726, width: 72, height: 72))
ctx.setFillColor(color(0xF2EEE4))
ctx.fillEllipse(in: CGRect(x: 761, y: 745, width: 34, height: 34))
ctx.restoreGState()

NSGraphicsContext.restoreGraphicsState()
let data = rep.representation(using: .png, properties: [:])!
let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "packaging/AppIcon-1024.png"
try! data.write(to: URL(fileURLWithPath: out))
print("wrote \(out)")
