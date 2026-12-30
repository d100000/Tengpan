import CoreGraphics

/// 方块地图布局（squarified）：尽量让每一块接近正方形。面积严格等于占比。
public enum Treemap {
    public static func layout(_ values: [Double], in rect: CGRect) -> [CGRect] {
        var out = [CGRect](repeating: .zero, count: values.count)
        let idx = values.indices.filter { values[$0] > 0 }.sorted { values[$0] > values[$1] }
        let sum = idx.reduce(0) { $0 + values[$1] }
        guard sum > 0, rect.width > 0, rect.height > 0 else { return out }
        let k = Double(rect.width * rect.height) / sum
        var r = rect, i = 0
        while i < idx.count {
            let side = Double(min(r.width, r.height))
            guard side > 0 else { break }
            var row: [Double] = [], best = Double.infinity, n = i
            while n < idx.count {
                let a = values[idx[n]] * k
                let w = worst(row + [a], side)
                if w > best { break }
                row.append(a)
                best = w
                n += 1
            }
            let s = row.reduce(0, +), thick = s / side
            var at = 0.0
            for (j, a) in row.enumerated() {
                let len = a / thick
                out[idx[i + j]] = r.width >= r.height
                    ? CGRect(x: r.minX, y: r.minY + at, width: thick, height: len)
                    : CGRect(x: r.minX + at, y: r.minY, width: len, height: thick)
                at += len
            }
            if r.width >= r.height { r.origin.x += thick; r.size.width = max(r.width - thick, 0) } else { r.origin.y += thick; r.size.height = max(r.height - thick, 0) }
            i = n
        }
        return out
    }
    private static func worst(_ row: [Double], _ side: Double) -> Double {
        let s = row.reduce(0, +), m = side * side
        return max(m * row.max()! / (s * s), s * s / (m * row.min()!))
    }
}
