import SwiftUI
import TengpanKit

/// 清理动画：选中的项目绕着中心公转，清掉一项就沿螺旋线坠进去一项，全部完成后炸开、打勾。
/// 画面只跟随引擎的真实进度，不会比实际更快；删除本身不等动画。
struct CleanFX: View {
    @Environment(AppModel.self) private var m
    @Environment(\.accessibilityReduceMotion) private var calm
    let run: Run
    @State private var pace = Pace()
    @State private var falls: [String: Double] = [:]
    @State private var blast: Double?
    @State private var last = Date()

    private var finished: Bool { run.phase != .working && (blast != nil || calm || run.phase == .failed) }

    var body: some View {
        GeometryReader { g in
            let c = CGPoint(x: g.size.width / 2, y: g.size.height * 0.43)
            let R = min(g.size.width, g.size.height) * 0.36
            ZStack {
                Rectangle().fill(.black.opacity(0.94))
                RadialGradient(colors: [Color(red: 0.06, green: 0.13, blue: 0.36).opacity(0.95), Color(red: 0.05, green: 0.03, blue: 0.14).opacity(0.7), .clear], center: .init(x: 0.5, y: 0.43), startRadius: 10, endRadius: R * 2.3)
                if calm { quiet } else {
                    TimelineView(.animation) { tl in
                        let t = tl.date.timeIntervalSince(run.began)
                        ZStack {
                            Canvas(opaque: false, rendersAsynchronously: true) { ctx, size in draw(ctx, size, t, c, R) }
                            tiles(t, c, R)
                            core(t, R).position(c)
                        }
                        .onChange(of: tl.date) { _, d in tick(d, t) }
                    }
                }
                footer.frame(maxWidth: 560).position(x: g.size.width / 2, y: min(c.y + R * 1.22 + 74, g.size.height - 92))
            }
        }
        .environment(\.colorScheme, .dark).ignoresSafeArea()
        .accessibilityElement(children: .contain).accessibilityLabel(run.title)
    }

    /// 每帧把显示进度往实际进度推一点；已完成的项目按节奏一个接一个坠落。
    private func tick(_ d: Date, _ t: Double) {
        let dt = min(d.timeIntervalSince(last), 0.1)
        last = d
        pace.advance(to: run.real, dt: dt)
        let waiting = run.pieces.filter { $0.doneAt != nil && falls[$0.id] == nil }
        let gap = max(0.05, min(0.32, 1.6 / Double(max(run.pieces.count, 1))))
        if let p = waiting.first, t > 0.9, t - (falls.values.max() ?? 0) > gap { falls[p.id] = t }
        if run.phase == .done, blast == nil, pace.shown >= 0.999, falls.count == run.pieces.count, t - (falls.values.max() ?? 0) > 0.8 { withAnimation(.bouncy(duration: 0.6)) { blast = t } }
    }

    // MARK: 粒子
    private func draw(_ ctx: GraphicsContext, _ size: CGSize, _ t: Double, _ c: CGPoint, _ R: Double) {
        var ctx = ctx
        for i in 0..<90 {
            let p = CGPoint(x: Vortex.rnd(i, 21) * size.width, y: Vortex.rnd(i, 22) * size.height)
            let a = 0.12 + 0.3 * abs(sin(t * (0.3 + Vortex.rnd(i, 23)) + Double(i)))
            ctx.fill(Path(ellipseIn: CGRect(x: p.x, y: p.y, width: 1.4, height: 1.4)), with: .color(.white.opacity(a)))
        }
        ctx.blendMode = .plusLighter
        let b = blast.map { t - $0 }
        let power = (b.map { max(1 - $0 / 0.5, 0) } ?? 1) * Vortex.smooth(t / 1.2)
        let coreR = R * 0.40
        if power > 0 {
            let cols = run.pieces.isEmpty ? [Look.blue] : run.pieces.prefix(12).map(\.color)
            for i in 0..<620 {
                let d = Vortex.dust(i, t: t + 40, center: c, outer: R * 1.75, core: coreR, power: 1)
                guard d.alpha > 0.03 else { continue }
                var p = Path(); p.move(to: d.tail); p.addLine(to: d.p)
                let col: Color = d.heat > 0.72 ? .white : d.heat > 0.4 ? Color(red: 0.45, green: 0.78, blue: 1) : cols[i % cols.count]
                ctx.stroke(p, with: .color(col.opacity(d.alpha * power * 0.85)), style: .init(lineWidth: d.size, lineCap: .round))
            }
            // 坠落时迸出的碎屑
            for (n, x) in run.pieces.enumerated() where !x.skipped {
                guard let at = falls[x.id], t - at < 0.95, t > at else { continue }
                for j in 0..<26 {
                    let k = Double(j) / 26 * 0.16
                    let s = Vortex.tile(n, of: run.pieces.count, t: t - k, done: at, skipped: false, center: c, radius: R * 1.12)
                    let w = 11 * (Vortex.rnd(n * 40 + j, 31) - 0.5), h = 11 * (Vortex.rnd(n * 40 + j, 32) - 0.5)
                    let r = 2.6 * (1 - k / 0.18)
                    ctx.fill(Path(ellipseIn: CGRect(x: s.p.x + w - r / 2, y: s.p.y + h - r / 2, width: r, height: r)), with: .color(x.color.opacity(0.8 * (1 - k / 0.17))))
                }
            }
        }
        if let b {
            // 白闪、两圈冲击波、火花
            let f = max(1 - b / 0.35, 0)
            if f > 0 { ctx.fill(Path(ellipseIn: CGRect(x: c.x - R, y: c.y - R, width: R * 2, height: R * 2)), with: .radialGradient(.init(colors: [.white.opacity(0.9 * f), Look.blue.opacity(0.4 * f), .clear]), center: c, startRadius: 0, endRadius: R)) }
            for (delay, col) in [(0.0, Color.white), (0.12, Color(red: 0.4, green: 0.9, blue: 0.75))] {
                let k = min(max((b - delay) / 1.1, 0), 1)
                guard k > 0, k < 1 else { continue }
                let r = coreR + R * 1.9 * (1 - pow(1 - k, 3))
                ctx.stroke(Path(ellipseIn: CGRect(x: c.x - r, y: c.y - r * 0.9, width: r * 2, height: r * 1.8)), with: .color(col.opacity(0.7 * pow(1 - k, 2))), lineWidth: 1 + 9 * (1 - k))
            }
            let tint: [Color] = [.white, Color(red: 0.4, green: 0.9, blue: 0.6), Color(red: 0.4, green: 0.75, blue: 1), Color(red: 1, green: 0.8, blue: 0.4)]
            for i in 0..<260 {
                let d = Vortex.spark(i, t: b, center: c, reach: R * 1.7)
                guard d.alpha > 0.02 else { continue }
                var p = Path(); p.move(to: d.tail); p.addLine(to: d.p)
                ctx.stroke(p, with: .color(tint[Int(d.heat * 3.99)].opacity(d.alpha)), style: .init(lineWidth: d.size, lineCap: .round))
            }
        }
    }

    // MARK: 公转的项目
    private func tiles(_ t: Double, _ c: CGPoint, _ R: Double) -> some View {
        ForEach(Array(run.pieces.prefix(28).enumerated()), id: \.element.id) { i, x in
            let s = Vortex.tile(i, of: min(run.pieces.count, 28), t: t, done: falls[x.id], skipped: x.skipped, center: c, radius: R * 1.12)
            let away = blast.map { min(max((t - $0) / 0.4, 0), 1) } ?? 0
            IconTile(name: x.skipped ? "forward.fill" : x.icon, color: x.skipped ? .gray : x.color, size: run.pieces.count > 14 ? 30 : 40)
                .shadow(color: x.color.opacity(0.7), radius: 12).rotationEffect(.radians(s.spin)).scaleEffect(s.scale).opacity(s.alpha * (1 - away)).position(s.p)
        }.allowsHitTesting(false)
    }

    // MARK: 中心
    private func core(_ t: Double, _ R: Double) -> some View {
        let d = R * 0.8, done = blast != nil
        return ZStack {
            Circle().fill(RadialGradient(colors: [.black, .black, Color(red: 0.02, green: 0.05, blue: 0.16)], center: .center, startRadius: 0, endRadius: d / 2))
            Circle().stroke(AngularGradient(colors: [.white, Color(red: 0.35, green: 0.75, blue: 1), .purple.opacity(0.5), .clear, .clear, Color(red: 0.35, green: 0.75, blue: 1), .white], center: .center), lineWidth: 5).blur(radius: 2.5).rotationEffect(.radians(t * 2.1)).opacity(done ? 0 : 1)
            Circle().stroke(.white.opacity(0.13), lineWidth: 7).padding(9)
            Circle().trim(from: 0, to: done ? 1 : pace.shown).stroke(done ? AnyShapeStyle(Color(red: 0.3, green: 0.9, blue: 0.5).gradient) : AnyShapeStyle(LinearGradient(colors: [Color(red: 0.45, green: 0.85, blue: 1), Look.blue], startPoint: .top, endPoint: .bottom)), style: .init(lineWidth: 7, lineCap: .round)).rotationEffect(.degrees(-90)).padding(9).shadow(color: done ? .green : Look.blue, radius: 9)
            if done {
                Tick().trim(from: 0, to: min(max((t - (blast ?? t)) / 0.5, 0), 1)).stroke(.white, style: .init(lineWidth: 9, lineCap: .round, lineJoin: .round)).frame(width: d * 0.36, height: d * 0.28).shadow(color: .green, radius: 14)
            } else {
                VStack(spacing: 0) {
                    Text(Fmt.gb(UInt64(Double(run.pieces.reduce(0) { $0 + $1.free }) * pace.shown))).font(.system(size: d * 0.24, weight: .bold, design: .rounded)).monospacedDigit()
                    Text("GB").font(.system(size: d * 0.085, weight: .semibold, design: .rounded)).foregroundStyle(.white.opacity(0.6))
                }.foregroundStyle(.white)
            }
        }.frame(width: d, height: d).scaleEffect(done ? 1 : 1 + 0.018 * sin(t * 5))
    }

    private var quiet: some View {
        VStack(spacing: 16) {
            if run.phase == .working { ProgressView(value: run.real).frame(width: 260) } else { Image(systemName: run.phase == .done ? "checkmark.circle.fill" : "exclamationmark.triangle.fill").font(.system(size: 64)).foregroundStyle(run.phase == .done ? Look.green : Look.orange) }
        }.offset(y: -60)
    }

    // MARK: 文字和按钮
    @ViewBuilder private var footer: some View {
        if finished { result.transition(.opacity.combined(with: .offset(y: 14))) } else {
            // 文字跟着画面走：图块落进去才算数
            let left = run.pieces.filter { calm ? $0.doneAt == nil : falls[$0.id] == nil }
            VStack(spacing: 5) {
                Text(run.title).font(.title2.bold())
                Text(left.first?.name ?? "收尾中").foregroundStyle(.white.opacity(0.6)).lineLimit(1).truncationMode(.middle)
                Text("\(run.pieces.count - left.count) / \(run.pieces.count)").font(.callout).monospacedDigit().foregroundStyle(.white.opacity(0.45))
            }.foregroundStyle(.white)
        }
    }
    private var result: some View {
        VStack(spacing: 8) {
            if let r = run.receipt {
                // 回执是累计的；清空时只说这一次释放了多少
                let freed = run.emptying ? r.entries.filter { e in e.state == .emptied && run.pieces.contains { $0.id == e.id } }.reduce(0) { $0 + $1.free } : r.freed
                let moved = r.freed == 0 && r.inTrash > 0, none = r.freed == 0 && r.inTrash == 0
                Text(none ? "这次什么都没有清" : moved ? "已移到废纸篓" : "已释放 \(Fmt.size(freed))").font(.system(size: 34, weight: .bold, design: .rounded))
                Text(line(r, moved)).foregroundStyle(.white.opacity(0.7)).multilineTextAlignment(.center)
                if !r.skipped.isEmpty {
                    Text("跳过 \(r.skipped.count) 项：" + r.skipped.prefix(3).map { "\($0.name)（\($0.note)）" }.joined(separator: "；") + (r.skipped.count > 3 ? " 等" : "")).font(.callout).foregroundStyle(Look.orange).lineLimit(3).multilineTextAlignment(.center)
                }
                HStack(spacing: 10) {
                    if r.canPutBack { Button("放回废纸篓里的") { close(); Task { await m.putBack(r) } }.buttonStyle(.glass) }
                    Button("查看记录") { close(); m.page = .history }.buttonStyle(.glass)
                    Button("完成") { close() }.buttonStyle(.glassProminent).keyboardShortcut(.defaultAction)
                }.controlSize(.large).padding(.top, 10)
            } else {
                Text("没有执行").font(.title.bold())
                Text(run.error ?? "").foregroundStyle(.white.opacity(0.7)).multilineTextAlignment(.center)
                Button("知道了") { close() }.buttonStyle(.glassProminent).controlSize(.large).keyboardShortcut(.defaultAction).padding(.top, 10)
            }
        }.foregroundStyle(.white)
    }
    private func line(_ r: Receipt, _ moved: Bool) -> String {
        let a = "现在可用 \(Fmt.size(m.ov?.avail ?? r.availAfter))"
        if run.emptying || r.inTrash == 0 { return a }
        return moved ? "\(Fmt.size(r.inTrash)) 在废纸篓里，清空后才释放。\(a)" : "另有 \(Fmt.size(r.inTrash)) 在废纸篓里，清空后才释放。\(a)"
    }
    private func close() { withAnimation(.smooth(duration: 0.4)) { m.run = nil } }
}

struct Tick: Shape {
    func path(in r: CGRect) -> Path { Path { p in p.move(to: CGPoint(x: r.minX, y: r.midY)); p.addLine(to: CGPoint(x: r.minX + r.width * 0.36, y: r.maxY)); p.addLine(to: CGPoint(x: r.maxX, y: r.minY)) } }
}
