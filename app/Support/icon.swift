// 画应用图标：swift icon.swift <输出的 iconset 目录> [配色]　或　swift icon.swift --sheet <png>
// 造型：一个圆盘（磁盘），右上角被「腾」出一块，腾出的那块是绿色，和应用里「可腾出」的颜色一致。
import AppKit
import SwiftUI
func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor { CGColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255, blue: CGFloat(hex & 0xff) / 255, alpha: a) }
let sp = CGColorSpace(name: CGColorSpace.sRGB)!
func grad(_ cs: [CGColor]) -> CGGradient { CGGradient(colorsSpace: sp, colors: cs as CFArray, locations: nil)! }
struct Theme { var bg: [CGColor], gloss: CGFloat, ring: [CGColor], track: CGColor, chip: [CGColor], spark: CGColor, shade: CGColor }
let themes: [String: Theme] = [
    "sky": Theme(bg: [rgb(0x52C7FF), rgb(0x2C7DFF), rgb(0x5B3CEB)], gloss: 0.30, ring: [rgb(0xFFFFFF), rgb(0xD9E6FF)], track: rgb(0xFFFFFF, 0.20), chip: [rgb(0xA6FFD6), rgb(0x2FE3A0)], spark: rgb(0xFFFFFF), shade: rgb(0x0A1A6B, 0.40)),
    "night": Theme(bg: [rgb(0x2C3350), rgb(0x171B2C), rgb(0x0B0D17)], gloss: 0.12, ring: [rgb(0x6AD6FF), rgb(0x3A86FF), rgb(0x7C5CFF)], track: rgb(0xFFFFFF, 0.10), chip: [rgb(0x9BFFD0), rgb(0x22D991)], spark: rgb(0xFFFFFF), shade: rgb(0x000000, 0.55)),
    "light": Theme(bg: [rgb(0xFFFFFF), rgb(0xF0F5FF), rgb(0xD9E6FF)], gloss: 0.0, ring: [rgb(0x45B4FF), rgb(0x2B6CFF)], track: rgb(0x2B6CFF, 0.13), chip: [rgb(0x5BEBAE), rgb(0x12C27C)], spark: rgb(0x7C5CFF), shade: rgb(0x1B3FA8, 0.28)),
]
let deg = CGFloat.pi / 180
/// 系统图标的底板：824 见方、连续圆角
func plate() -> CGPath { Path(roundedRect: CGRect(x: 100, y: 100, width: 824, height: 824), cornerRadius: 185.4, style: .continuous).cgPath }
func arc(_ o: CGPoint, _ r: CGFloat, _ a: CGFloat, _ b: CGFloat, _ w: CGFloat) -> CGPath {
    let p = CGMutablePath()
    p.addArc(center: o, radius: r, startAngle: a * deg, endAngle: b * deg, clockwise: false)
    return p.copy(strokingWithWidth: w, lineCap: .round, lineJoin: .round, miterLimit: 10)
}
func star(_ o: CGPoint, _ r: CGFloat) -> CGPath {
    let p = CGMutablePath(), k = r * 0.16
    p.move(to: CGPoint(x: o.x, y: o.y + r))
    p.addQuadCurve(to: CGPoint(x: o.x + r, y: o.y), control: CGPoint(x: o.x + k, y: o.y + k))
    p.addQuadCurve(to: CGPoint(x: o.x, y: o.y - r), control: CGPoint(x: o.x + k, y: o.y - k))
    p.addQuadCurve(to: CGPoint(x: o.x - r, y: o.y), control: CGPoint(x: o.x - k, y: o.y - k))
    p.addQuadCurve(to: CGPoint(x: o.x, y: o.y + r), control: CGPoint(x: o.x - k, y: o.y + k))
    return p
}
/// 在 1024 的坐标里画一个完整的图标
func paint(_ c: CGContext, _ t: Theme) {
    let pl = plate()
    c.saveGState(); c.setShadow(offset: CGSize(width: 0, height: -12), blur: 28, color: rgb(0, 0.30)); c.addPath(pl); c.setFillColor(t.bg[1]); c.fillPath(); c.restoreGState()
    c.saveGState(); c.addPath(pl); c.clip()
    c.drawLinearGradient(grad(t.bg), start: CGPoint(x: 250, y: 924), end: CGPoint(x: 780, y: 100), options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
    if t.gloss > 0 { c.drawRadialGradient(grad([rgb(0xFFFFFF, t.gloss), rgb(0xFFFFFF, 0)]), startCenter: CGPoint(x: 330, y: 860), startRadius: 0, endCenter: CGPoint(x: 330, y: 860), endRadius: 600, options: []) }
    c.drawLinearGradient(grad([rgb(0, 0), rgb(0, 0.10)]), start: CGPoint(x: 512, y: 400), end: CGPoint(x: 512, y: 100), options: [])
    let o = CGPoint(x: 498, y: 490), R: CGFloat = 226, W: CGFloat = 98, mid: CGFloat = 52
    // 整圈的底
    c.addPath(arc(o, R, 0, 360, W)); c.setFillColor(t.track); c.fillPath()
    // 还占着的部分
    let used = arc(o, R, mid + 47, mid + 360 - 47, W)
    c.saveGState(); c.setShadow(offset: CGSize(width: 0, height: -14), blur: 30, color: t.shade); c.addPath(used); c.setFillColor(t.ring[0]); c.fillPath(); c.restoreGState()
    c.saveGState(); c.addPath(used); c.clip(); c.drawLinearGradient(grad(t.ring), start: CGPoint(x: o.x - 120, y: o.y + R + 50), end: CGPoint(x: o.x + 120, y: o.y - R - 50), options: [.drawsBeforeStartLocation, .drawsAfterEndLocation]); c.restoreGState()
    // 腾出来的一块：沿缺口方向飘出去
    let lift: CGFloat = 62, d = CGPoint(x: cos(mid * deg), y: sin(mid * deg))
    let chip = arc(CGPoint(x: o.x + lift * d.x, y: o.y + lift * d.y), R, mid - 19, mid + 19, W * 0.86)
    c.saveGState(); c.setShadow(offset: CGSize(width: 0, height: -12), blur: 26, color: t.shade); c.addPath(chip); c.setFillColor(t.chip[1]); c.fillPath(); c.restoreGState()
    c.saveGState(); c.addPath(chip); c.clip(); c.drawLinearGradient(grad(t.chip), start: CGPoint(x: o.x + 120, y: o.y + 380), end: CGPoint(x: o.x + 330, y: o.y + 120), options: [.drawsBeforeStartLocation, .drawsAfterEndLocation]); c.restoreGState()
    // AI 的星光
    c.setFillColor(t.spark)
    c.addPath(star(CGPoint(x: 800, y: 800), 62)); c.addPath(star(CGPoint(x: 852, y: 660), 26)); c.addPath(star(CGPoint(x: 668, y: 868), 20)); c.fillPath()
    c.restoreGState()
}
func bitmap(_ w: Int, _ h: Int, _ f: (CGContext) -> Void) -> Data {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    f(NSGraphicsContext.current!.cgContext)
    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])!
}
func icon(_ px: Int, _ t: Theme) -> Data { bitmap(px, px) { c in c.scaleBy(x: CGFloat(px) / 1024, y: CGFloat(px) / 1024); paint(c, t) } }
func put(_ c: CGContext, _ t: Theme, _ x: CGFloat, _ y: CGFloat, _ size: CGFloat) { c.saveGState(); c.translateBy(x: x, y: y); c.scaleBy(x: size / 1024, y: size / 1024); paint(c, t); c.restoreGState() }

let a = CommandLine.arguments
if a.count > 2, a[1] == "--sheet" {
    // 对比图：每种配色的大图，加上程序坞和列表里的小尺寸
    let names = a.count > 3 ? Array(a[3...]) : ["sky", "night", "light"]
    let d = bitmap(520 * names.count, 660) { c in
        c.setFillColor(rgb(0xECECEC)); c.fill(CGRect(x: 0, y: 0, width: 520 * names.count, height: 660))
        c.setFillColor(rgb(0x2A2A2E)); c.fill(CGRect(x: 0, y: 0, width: 520 * names.count, height: 130))
        for (i, n) in names.enumerated() {
            let x = CGFloat(i) * 520, t = themes[n]!
            put(c, t, x + 10, 150, 500)
            put(c, t, x + 90, 20, 96); put(c, t, x + 220, 36, 64); put(c, t, x + 320, 52, 32); put(c, t, x + 390, 60, 16)
        }
    }
    try d.write(to: URL(fileURLWithPath: a[2]))
} else {
    let out = URL(fileURLWithPath: a[1]), t = themes[a.count > 2 ? a[2] : "sky"]!
    try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
    for s in [16, 32, 128, 256, 512] {
        try icon(s, t).write(to: out.appending(path: "icon_\(s)x\(s).png"))
        try icon(s * 2, t).write(to: out.appending(path: "icon_\(s)x\(s)@2x.png"))
    }
}
