import CoreGraphics
import Foundation

/// 清理动画的运动计算。全部是「时间 → 位置」的纯函数，不积累状态，掉帧也不会跑偏。
public enum Vortex {
    /// 稳定的伪随机数，0..<1
    public static func rnd(_ i: Int, _ salt: Int) -> Double {
        var x = UInt64(bitPattern: Int64(i &* 73_856_093 ^ salt &* 19_349_663)) &+ 0x9E37_79B9_7F4A_7C15
        x = (x ^ (x >> 30)) &* 0xBF58_476D_1CE4_E5B9
        x = (x ^ (x >> 27)) &* 0x94D0_49BB_1331_11EB
        return Double((x ^ (x >> 31)) >> 11) / Double(1 << 53)
    }
    public static func smooth(_ x: Double) -> Double { let t = min(max(x, 0), 1); return t * t * (3 - 2 * t) }

    public struct Dot { public var p, tail: CGPoint; public var alpha, size, heat: Double }

    /// 被吸进中心的粒子：越靠近中心转得越快，最后落在核心边缘。
    public static func dust(_ i: Int, t: Double, center c: CGPoint, outer: Double, core: Double, power: Double) -> Dot {
        let speed = 0.10 + 0.16 * rnd(i, 1)
        let at = { (t: Double) -> (CGPoint, Double) in
            let life = (t * speed * (0.6 + 0.4 * power) + rnd(i, 2)).truncatingRemainder(dividingBy: 1)
            let r = core + (outer * (0.55 + 0.45 * rnd(i, 3)) - core) * pow(1 - life, 1.7)
            let a = rnd(i, 4) * 2 * .pi + 5.2 * pow(life, 2.2) * 2 + t * 0.35 + 90 / (r + 30)
            // 压扁一点，像一个倾斜的盘面
            return (CGPoint(x: c.x + cos(a) * r, y: c.y + sin(a) * r * 0.82), life)
        }
        let (p, life) = at(t)
        let (q, l2) = at(t - 0.045)
        return Dot(p: p, tail: l2 > life ? p : q, alpha: sin(min(life * 1.04, 1) * .pi) * (0.35 + 0.65 * life) * power, size: 0.8 + 1.9 * rnd(i, 5) * (1 - life * 0.5), heat: life)
    }

    public struct Tile { public var p: CGPoint; public var scale, alpha, spin: Double }

    /// 项目图标：先在外圈缓慢公转，清掉的那一刻沿螺旋线坠入中心；被跳过的往外弹开。
    public static func tile(_ i: Int, of n: Int, t: Double, done: Double?, skipped: Bool, center c: CGPoint, radius: Double) -> Tile {
        let a0 = Double(i) / Double(max(n, 1)) * 2 * .pi - .pi / 2
        let enter = smooth((t - 0.05 * Double(i)) / 0.7)
        let end = done ?? t
        let a = a0 + end * 0.22
        guard let done else {
            let r = radius * (1.5 - 0.5 * enter) + sin(t * 1.3 + Double(i)) * 5
            return Tile(p: CGPoint(x: c.x + cos(a) * r, y: c.y + sin(a) * r * 0.82), scale: 0.5 + 0.5 * enter, alpha: enter, spin: 0)
        }
        let k = min(max((t - done) / (skipped ? 0.7 : 0.85), 0), 1)
        if skipped {
            let r = radius * (1 + 0.16 * smooth(k))
            return Tile(p: CGPoint(x: c.x + cos(a) * r, y: c.y + sin(a) * r * 0.82), scale: 1 - 0.18 * k, alpha: 1 - 0.55 * k, spin: 0)
        }
        let e = k * k * k
        let r = radius * (1 - e) , w = a + 3.4 * e
        return Tile(p: CGPoint(x: c.x + cos(w) * r, y: c.y + sin(w) * r * 0.82), scale: 1 - 0.9 * e, alpha: k > 0.96 ? 0 : 1, spin: 2.6 * e)
    }

    /// 完成时向外炸开的火花，带阻力和一点下坠。
    public static func spark(_ i: Int, t: Double, center c: CGPoint, reach: Double) -> Dot {
        let life = 0.9 + 1.1 * rnd(i, 11)
        let k = min(max(t / life, 0), 1)
        let a = rnd(i, 12) * 2 * .pi, v = reach * (0.35 + 0.75 * pow(rnd(i, 13), 0.7))
        let at = { (k: Double) in CGPoint(x: c.x + cos(a) * v * (1 - pow(1 - k, 3.2)), y: c.y + sin(a) * v * (1 - pow(1 - k, 3.2)) + 70 * k * k) }
        return Dot(p: at(k), tail: at(max(k - 0.035, 0)), alpha: t < 0 || k >= 1 ? 0 : pow(1 - k, 1.4), size: 1.2 + 2.4 * rnd(i, 14), heat: rnd(i, 15))
    }
}

/// 显示用的进度：真正的删除可能几十毫秒就完成，动画按自己的节奏追上去，但绝不超前于实际进度。
public struct Pace: Sendable {
    public var shown = 0.0
    public init() {}
    public mutating func advance(to real: Double, dt: Double, minSeconds: Double = 2.4) {
        shown = min(real, shown + dt / minSeconds)
    }
}
