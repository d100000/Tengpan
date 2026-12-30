import SwiftUI
import TengpanKit

struct Ring: View, Animatable {
    var parts: [(Double, Color)]
    var grow: Double
    var width: CGFloat = 22
    var animatableData: Double { get { grow } set { grow = newValue } }
    var body: some View {
        ZStack {
            Circle().stroke(.quaternary, lineWidth: width)
            ForEach(parts.indices, id: \.self) { i in
                let a = parts[..<i].reduce(0) { $0 + $1.0 }
                Circle().trim(from: a * grow, to: max((a + parts[i].0) * grow - 0.004, a * grow))
                    .stroke(parts[i].1.gradient, style: .init(lineWidth: width, lineCap: .butt)).rotationEffect(.degrees(-90))
            }
        }.padding(width / 2)
    }
}

struct OverviewPage: View {
    @Environment(AppModel.self) private var m
    @State private var grow = 0.0
    @State private var story: String?
    @State private var telling = false
    @State private var showUnread = false

    var body: some View {
        PageScroll {
            if let o = m.ov { loaded(o) } else if m.scan == nil { Empty(icon: "internaldrive", title: "还没有扫描", note: "点右上角的「扫描」，只读取，不改动任何文件。") } else { first }
        }
        .onAppear { withAnimation(.smooth(duration: 1)) { grow = 1 } }
    }
    private var first: some View {
        VStack(spacing: 18) {
            ScanRing().frame(width: 220, height: 220)
            Text("正在读取这台 Mac").font(.title2.bold())
            Text("只读文件的大小和日期，不读内容，不改动任何东西").foregroundStyle(.secondary)
            TimelineView(.periodic(from: .now, by: 1)) { t in
                if let s = m.scan, s.phase == "scan", t.date.timeIntervalSince(s.moved) > 6 {
                    Label("停了一会儿，可能在等系统授权。请看看屏幕上有没有询问窗口，允许或不允许都会继续。", systemImage: "hand.raised").foregroundStyle(.orange)
                }
            }
        }.frame(maxWidth: .infinity, minHeight: 460)
    }

    @ViewBuilder private func loaded(_ o: Overview) -> some View {
        let t = Double(o.total), rebuild = o.free.safe - min(o.free.zero, o.free.safe)
        let shown = o.tiers.zero + o.tiers.rebuild
        let rest = o.used - min(o.free.safe + o.free.confirm, o.used)
        let parts: [(Double, Color)] = [(Double(o.free.zero) / t, Look.green), (Double(rebuild) / t, Look.blue), (Double(o.free.confirm) / t, Look.orange), (Double(rest) / t, Look.gray.opacity(0.55))]
        if m.hello?.sandbox == true {
            Card { HStack { IconTile(name: "testtube.2", color: Look.orange); VStack(alignment: .leading) { Text("测试模式，不是这台 Mac 的真实数据").fontWeight(.medium); Text("清理项目来自测试目录 \(m.home)，只有磁盘总容量和可用空间是真实的。").font(.caption).foregroundStyle(.secondary).lineLimit(2) } } }
        }
        HStack(spacing: 32) {
            ZStack {
                if m.scan != nil { ScanRing() } else {
                    Ring(parts: parts, grow: grow)
                    VStack(spacing: 2) {
                        Text(Fmt.gb(o.avail)).font(.system(size: 34, weight: .bold, design: .rounded)).monospacedDigit().contentTransition(.numericText(value: Double(o.avail)))
                        Text("GB 可用 / 共 \(Fmt.gb(o.total))").font(.caption).foregroundStyle(.secondary)
                    }
                }
            }.frame(width: 200, height: 200)
            VStack(alignment: .leading, spacing: 10) {
                Text("预计能安全腾出 \(Fmt.size(o.free.safe))").font(.system(size: 26, weight: .bold)).contentTransition(.numericText())
                if shown > o.free.safe + 100_000_000 { Text("在访达里看，这些内容占用 \(Fmt.size(shown))。其中 \(Fmt.size(shown - o.free.safe)) 和别处共用数据块，删了不会释放，所以没有算进来。").foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true) }
                VStack(alignment: .leading, spacing: 5) {
                    legend(Look.green, "零代价", o.free.zero, "清完什么都不用重做")
                    legend(Look.blue, "可重建", rebuild, "需要重新编译或安装")
                    legend(Look.orange, "需要你确认", o.free.confirm, "工具没法替你判断")
                }
                HStack {
                    Button { m.page = .clean } label: { Label("查看可清理的内容", systemImage: "wand.and.sparkles") }.buttonStyle(.glassProminent)
                    if m.aiReady && m.cfg.caps.tools { Button { m.page = .assistant } label: { Label("让 AI 出方案", systemImage: "sparkles") }.buttonStyle(.glass) }
                }.controlSize(.large).padding(.top, 4)
            }
        }.rise(0)

        if o.inTrash > 50_000_000 {
            Card { HStack { IconTile(name: "trash.fill", color: Look.orange); VStack(alignment: .leading) { Text("废纸篓里还有 \(Fmt.size(o.inTrash))").fontWeight(.medium); Text("是腾盘移进去的，清空后才会释放").font(.caption).foregroundStyle(.secondary) }; Spacer(); Button("查看") { m.page = .history } } }.rise(1)
        }
        VStack(alignment: .leading, spacing: 8) {
            Text("空间用在哪").font(.headline)
            Card {
                let cs = catRows(o)
                CatBar(cs: cs, grow: grow).frame(height: 20)
                LazyVGrid(columns: [.init(.adaptive(minimum: 190), alignment: .leading)], alignment: .leading, spacing: 7) {
                    ForEach(cs.indices, id: \.self) { i in
                        HStack(spacing: 6) { Circle().fill(cs[i].1).frame(width: 8, height: 8); Text(cs[i].0); Text(Fmt.size(cs[i].2)).foregroundStyle(.secondary).monospacedDigit() }.font(.callout)
                    }
                }.padding(.top, 12)
            }
        }.rise(2)

        if let c = o.change, !(c.categories.isEmpty && c.groups.isEmpty) { change(c).rise(3) }
        if !o.unknown.isEmpty {
            Card { HStack(alignment: .top) {
                IconTile(name: "questionmark.folder.fill", color: Look.purple)
                VStack(alignment: .leading, spacing: 2) {
                    Text("有 \(o.unknown.count) 个大目录规则库不认识，共 \(Fmt.size(o.unknown.reduce(0) { $0 + $1.size }))").fontWeight(.medium)
                    Text(o.unknown.prefix(4).map { Fmt.home($0.path, m.home) }.joined(separator: "、")).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                }
                Spacer()
                if m.aiReady { Button { m.page = .assistant; Task { await m.classify() } } label: { Label("让 AI 看看", systemImage: "sparkles") }.disabled(m.thinking) }
            } }.rise(4)
        }
        if !o.unread.isEmpty { unread(o).rise(5) }
        Text("扫描用了 \(String(format: "%.1f", o.secs)) 秒，读了 \(Fmt.count(o.entries)) 个条目\(o.stopped ? "，中途停止，结果不完整" : "")").font(.caption).foregroundStyle(.tertiary)
    }
    private func catRows(_ o: Overview) -> [(String, Color, UInt64)] {
        var out: [(String, Color, UInt64)] = []
        for c in Look.cats { if let v = o.cats[c.0], v > 0 { out.append((c.1, c.2, v)) } }
        return out
    }
    private func legend(_ c: Color, _ n: String, _ v: UInt64, _ d: String) -> some View {
        HStack(spacing: 7) { Circle().fill(c).frame(width: 9, height: 9); Text(n).fontWeight(.medium); Text(Fmt.size(v)).monospacedDigit().contentTransition(.numericText()); Text(d).foregroundStyle(.secondary) }.font(.callout)
    }
    private func change(_ c: Change) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("和 \(max(Int(c.days.rounded()), 1)) 天前相比").font(.headline)
            Card {
                let d = c.availableNowGb - c.availableBeforeGb
                Text(d < 0 ? "可用空间少了 \(String(format: "%.1f", -d)) GB" : "可用空间多了 \(String(format: "%.1f", d)) GB").fontWeight(.medium)
                FlowRow(c.groups.prefix(6).map { "\($0.name) \($0.changeGb > 0 ? "+" : "−")\(String(format: "%.1f", abs($0.changeGb))) GB" }).padding(.top, 8)
                if let story { Text(story).foregroundStyle(.secondary).padding(.top, 8).transition(.opacity) }
                else if m.aiReady { Button { telling = true; Task { let r: String? = await m.attempt { try await m.ai("ai_change", ["change": c.json]) }; withAnimation { story = r }; telling = false } } label: { Label(telling ? "正在写…" : "让 AI 说明", systemImage: "sparkles") }.disabled(telling).padding(.top, 8) }
            }
        }
    }
    private func unread(_ o: Overview) -> some View {
        Card {
            HStack { IconTile(name: "eye.slash.fill", color: Look.gray)
                VStack(alignment: .leading) { Text("有 \(o.unread.count) 个位置没读到").fontWeight(.medium); Text("没读到的不会算进结果，也不会被清理").font(.caption).foregroundStyle(.secondary) }
                Spacer()
                if !o.fda && !m.personal && m.hello?.sandbox == false { Button("读取桌面、文稿和下载") { m.personal = true; Task { await m.rescan() } }.help("系统会逐个询问你是否允许") }
                Button(showUnread ? "收起" : "查看") { withAnimation(.smooth) { showUnread.toggle() } }
            }
            if showUnread {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(o.unread.prefix(30), id: \.self) { u in HStack { Text(Fmt.home(u.path, m.home)).font(.callout.monospaced()).lineLimit(1).truncationMode(.middle); Spacer(); Text(u.why).font(.caption).foregroundStyle(.secondary) } }
                    if !o.fda { Link("打开系统设置授予「完全磁盘访问权限」", destination: URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")!).padding(.top, 6) }
                }.padding(.top, 10)
            }
        }
    }
}

struct CatBar: View {
    let cs: [(String, Color, UInt64)]
    let grow: Double
    var body: some View {
        GeometryReader { g in
            let sum = max(cs.reduce(0.0) { $0 + Double($1.2) }, 1)
            let room = Double(g.size.width) - Double(cs.count - 1) * 2
            HStack(spacing: 2) {
                ForEach(cs.indices, id: \.self) { i in
                    RoundedRectangle(cornerRadius: 4).fill(cs[i].1.gradient)
                        .frame(width: CGFloat(max(room * Double(cs[i].2) / sum * grow, 2)))
                        .help("\(cs[i].0) \(Fmt.size(cs[i].2))")
                }
            }
        }
    }
}

struct FlowRow: View {
    let v: [String]
    init(_ v: [String]) { self.v = v }
    var body: some View { LazyVGrid(columns: [.init(.adaptive(minimum: 170), alignment: .leading)], alignment: .leading, spacing: 6) { ForEach(v, id: \.self) { Text($0).font(.caption).monospacedDigit().padding(.horizontal, 8).padding(.vertical, 3).background(.quaternary, in: .capsule) } } }
}

struct ScanRing: View {
    @Environment(AppModel.self) private var m
    @Environment(\.accessibilityReduceMotion) private var calm
    var body: some View {
        let s = m.scan ?? ScanState()
        ZStack {
            Circle().stroke(.quaternary, lineWidth: 14)
            Circle().trim(from: 0, to: s.fraction).stroke(AngularGradient(colors: [Look.blue.opacity(0.3), Look.blue], center: .center, startAngle: .zero, endAngle: .degrees(360 * max(s.fraction, 0.01))), style: .init(lineWidth: 14, lineCap: .round)).rotationEffect(.degrees(-90)).animation(.smooth(duration: 0.3), value: s.fraction)
            if !calm {
                TimelineView(.animation) { tl in
                    let t = tl.date.timeIntervalSinceReferenceDate
                    Circle().trim(from: 0, to: 0.16).stroke(LinearGradient(colors: [.clear, Look.blue.opacity(0.5)], startPoint: .leading, endPoint: .trailing), style: .init(lineWidth: 3, lineCap: .round)).padding(16).rotationEffect(.degrees(t * 160))
                }
            }
            VStack(spacing: 3) {
                Text("\(Int(s.fraction * 100))%").font(.system(size: 30, weight: .bold, design: .rounded)).monospacedDigit().contentTransition(.numericText())
                Text(s.phase == "scan" ? "读取文件大小" : "计算能腾出多少").font(.caption).foregroundStyle(.secondary)
                Text(s.path.split(separator: "/").last.map(String.init) ?? " ").font(.caption2).foregroundStyle(.tertiary).lineLimit(1).truncationMode(.middle).frame(maxWidth: 130)
            }
        }.padding(8)
    }
}
