import SwiftUI
import TengpanKit

struct DevPage: View {
    @Environment(AppModel.self) private var m
    @State private var open: Set<String> = []
    var body: some View {
        let v = (m.ov?.projects ?? []).filter { p in p.items.contains { m.item($0) != nil } }
        PageScroll {
            if v.isEmpty { Empty(icon: "chevron.left.forwardslash.chevron.right", title: "没有可清理的项目", note: "这里列出有依赖或构建产物的项目。") } else {
                Text("只列依赖和构建产物，源代码不会动。闲置越久，清掉的代价越小。").foregroundStyle(.secondary)
                Card(pad: 0) {
                    ForEach(Array(v.enumerated()), id: \.element.id) { i, p in
                        let its = p.items.compactMap(m.item), can = its.filter { $0.block == nil }.map(\.id), all = !can.isEmpty && can.allSatisfy(m.picked.contains)
                        HStack(spacing: 12) {
                            CheckMark(on: all, locked: can.isEmpty)
                            IconTile(name: "curlybraces", color: p.idleDays < 7 ? Look.gray : Look.blue)
                            VStack(alignment: .leading, spacing: 1) { HStack { Text(p.name); if p.idleDays < 7 { Tag("最近在用", Look.orange) } }; Text("\(Fmt.idle(p.idleDays)) · \(its.count) 项 · 项目共 \(Fmt.size(p.size))").font(.caption).foregroundStyle(.secondary) }
                            Spacer()
                            TwoSizes(free: p.free, occ: p.occ)
                            Button { withAnimation(.smooth) { if open.remove(p.id) == nil { open.insert(p.id) } } } label: { Image(systemName: "chevron.right").rotationEffect(.degrees(open.contains(p.id) ? 90 : 0)).foregroundStyle(.secondary).frame(width: 22, height: 28).contentShape(.rect) }.buttonStyle(.plain).accessibilityLabel("展开")
                        }.padding(.horizontal, 14).padding(.vertical, 9).contentShape(.rect)
                        .onTapGesture { can.isEmpty ? m.say("\(p.name)：\(its.first?.block ?? "没有可清理的内容")") : m.setPicked(all ? m.picked.subtracting(can) : m.picked.union(can)) }.rise(i)
                        if open.contains(p.id) { ForEach(its) { x in ItemRow(x: x, open: false) {}.padding(.leading, 26) } }
                        if i < v.count - 1 { Divider().padding(.leading, 82) }
                    }
                }
            }
            Color.clear.frame(height: 64)
        }.overlay(alignment: .bottom) { if !m.picked.isEmpty && m.run == nil { SelectionBar().padding(.bottom, 18) } }
    }
}

struct MapPage: View {
    @Environment(AppModel.self) private var m
    @State private var level: MapLevel?
    @State private var by = "tier"
    @State private var sel: MapNode?
    @State private var said: String?
    @State private var asking = false
    @State private var from: UnitPoint = .center
    var body: some View {
        VStack(spacing: 12) {
            HStack {
                ScrollView(.horizontal, showsIndicators: false) { HStack(spacing: 4) { ForEach(crumbs, id: \.1) { n, p in Button(n) { load(p, .center) }.buttonStyle(.borderless); if p != level?.path { Image(systemName: "chevron.compact.right").foregroundStyle(.tertiary) } } } }
                Spacer()
                Picker("着色", selection: $by.animation(.smooth)) { Text("能不能清").tag("tier"); Text("类型").tag("cat"); Text("多久没动").tag("age") }.pickerStyle(.segmented).fixedSize()
            }
            HStack(spacing: 14) {
                GeometryReader { g in
                    let ns = level?.nodes ?? [], rs = Treemap.layout(ns.map { Double($0.size) }, in: CGRect(origin: .zero, size: g.size))
                    ZStack(alignment: .topLeading) {
                        ForEach(Array(ns.enumerated()), id: \.element.id) { i, n in
                            let r = rs[i].insetBy(dx: 1.5, dy: 1.5)
                            if r.width > 3 && r.height > 3 { tile(n, r).frame(width: r.width, height: r.height).offset(x: r.minX, y: r.minY) }
                        }
                    }.id(level?.path).transition(.scale(scale: 0.86, anchor: from).combined(with: .opacity))
                }.overlay { if level == nil { m.ov == nil ? AnyView(Empty(icon: "square.grid.3x3.square", title: "还没有扫描结果", note: "扫描后这里会显示空间分布。")) : AnyView(ProgressView()) } }
                inspector.frame(width: 230)
            }
            HStack(spacing: 14) { ForEach(legend, id: \.0) { n, c in HStack(spacing: 5) { RoundedRectangle(cornerRadius: 3).fill(c).frame(width: 11, height: 11); Text(n) } }; Spacer(); Text("双击进入文件夹") }.font(.caption).foregroundStyle(.secondary)
        }.padding(.horizontal, 24).padding(.bottom, 18).padding(.top, 6)
        .task(id: m.ov?.at) {
            guard m.ov != nil else { return }
            // 从 AI 助手带着一个位置过来：打开它所在的那一层并选中它
            if let g = m.guide, g.page == .map, !g.target.isEmpty, level == nil { load((g.target as NSString).deletingLastPathComponent, .center, pick: g.target) } else { load(level?.path ?? "", .center) }
        }
    }
    private var legend: [(String, Color)] { by == "tier" ? [("零代价", Look.green), ("可重建", Look.blue), ("需确认", Look.orange), ("不能清或没判断，底部蓝色是能清的比例", Look.gray)] : by == "cat" ? Look.cats.prefix(5).map { ($0.1, $0.2) } + [("其他", Look.gray)] : [("一周内", Look.red), ("一个月内", Look.orange), ("三个月内", Look.blue), ("更久", Look.gray)] }
    private var crumbs: [(String, String)] {
        guard let p = level?.path else { return [] }
        guard p.hasPrefix(m.home) else { return [(p, p)] }
        var out = [("个人目录", m.home)], cur = m.home
        for c in p.dropFirst(m.home.count).split(separator: "/") { cur += "/" + c; out.append((String(c), cur)) }
        return out
    }
    private func color(_ n: MapNode) -> Color {
        switch by {
        case "tier": return ["zero": Look.green, "rebuild": Look.blue, "confirm": Look.orange][n.tier ?? ""] ?? Look.gray
        case "cat": return n.cat.map(Look.cat) ?? Look.gray
        default: let d = (Int(Date().timeIntervalSince1970) - n.newest) / 86400; return n.newest == 0 ? Look.gray : d < 7 ? Look.red : d < 30 ? Look.orange : d < 90 ? Look.blue : Look.gray
        }
    }
    private func tile(_ n: MapNode, _ r: CGRect) -> some View {
        let on = sel?.id == n.id
        return RoundedRectangle(cornerRadius: min(8, r.width / 4, r.height / 4), style: .continuous).fill(color(n).gradient.opacity(on ? 1 : 0.8))
            // 整个文件夹不能清，但里面有能清的：从底部按比例填色
            .overlay(alignment: .bottom) { if by == "tier", n.tier == nil, n.free > 0, n.size > 0 { Rectangle().fill(Look.blue.opacity(0.75)).frame(height: max(r.height * min(CGFloat(n.free) / CGFloat(n.size), 1), 2)).allowsHitTesting(false) } }
            .clipShape(.rect(cornerRadius: min(8, r.width / 4, r.height / 4), style: .continuous))
            .overlay(alignment: .topLeading) { if r.width > 56 && r.height > 30 { VStack(alignment: .leading, spacing: 0) { Text(n.name).font(.caption.weight(.semibold)).lineLimit(1); if r.height > 44 { Text(Fmt.size(n.size)).font(.caption2).opacity(0.85) } }.foregroundStyle(.white).padding(7).shadow(color: .black.opacity(0.25), radius: 1) } }
            .overlay { if on { RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(.primary, lineWidth: 2) } }
            .contentShape(.rect).onTapGesture(count: 2) { if n.dir && n.more { load(n.path, UnitPoint(x: r.midX / 800, y: r.midY / 600)) } }
            .simultaneousGesture(TapGesture().onEnded { withAnimation(.snappy) { sel = n; said = nil } }).help("\(n.name) \(Fmt.size(n.size))")
            .accessibilityElement().accessibilityLabel("\(n.name) \(Fmt.size(n.size))").accessibilityAddTraits(.isButton)
    }
    private var inspector: some View {
        Card {
            if let n = sel {
                Text(n.name).font(.headline).lineLimit(2)
                Text(Fmt.size(n.size)).font(.system(size: 26, weight: .bold, design: .rounded)).monospacedDigit()
                if !n.path.isEmpty {
                    Text(Fmt.home(n.path, m.home)).font(.caption.monospaced()).foregroundStyle(.secondary).textSelection(.enabled)
                    if n.newest > 0 { Text("最近改动：\(Fmt.ago(n.newest))").font(.callout).padding(.top, 6) }
                    if n.free > 0 { Text("里面能清的部分，预计腾出 \(Fmt.size(n.free))").font(.callout).foregroundStyle(n.free * 2 < n.size && n.tier != nil ? AnyShapeStyle(Look.orange) : AnyShapeStyle(.primary)).padding(.top, 2) }
                    VStack(alignment: .leading, spacing: 8) {
                        if let i = n.item.flatMap(m.item) { Button(m.picked.contains(i.id) ? "从清理里移除" : "加入清理") { m.toggle(i) }.buttonStyle(.borderedProminent) }
                        if n.dir && n.more { Button("进入") { load(n.path, .center) } }
                        Button("在访达中显示") { reveal(n.path) }
                        if m.aiReady && n.dir { Button { asking = true; Task { let r = await m.attempt { try await m.explain(n.path) }; withAnimation { said = r }; asking = false } } label: { Label(asking ? "正在问…" : "让 AI 解释", systemImage: "sparkles") }.disabled(asking) }
                    }.padding(.top, 10)
                    if let said { Text(said).font(.callout).foregroundStyle(.secondary).padding(.top, 10).transition(.opacity) }
                }
            } else { Text("点一个色块看详情").foregroundStyle(.secondary) }
            Spacer(minLength: 0)
        }.frame(maxHeight: .infinity, alignment: .top)
    }
    private func load(_ p: String, _ a: UnitPoint, pick: String? = nil) {
        Task {
            guard let l: MapLevel = await m.attempt({ try await m.engine!.call("map", ["path": p]) }) else { return }
            from = a
            withAnimation(.smooth(duration: 0.45)) { level = l; sel = pick.flatMap { q in l.nodes.first { $0.path == q } }; said = nil }
        }
    }
}

struct BigPage: View {
    @Environment(AppModel.self) private var m
    @State private var tab = "big"
    @State private var files: [FileRow]?
    @State private var dups: [DupGroup]?
    @State private var busy = false
    @State private var on: Set<String> = []
    @State private var q = ""
    @State private var found: FindReply?
    @State private var ask = false
    private var rows: [FileRow] { found?.files ?? files ?? [] }
    private var chosen: [FileRow] { (tab == "big" ? rows : (dups ?? []).flatMap(\.files)).filter { on.contains($0.path) } }
    var body: some View {
        PageScroll {
            HStack {
                Picker("", selection: $tab) { Text("大文件").tag("big"); Text("重复文件").tag("dup") }.pickerStyle(.segmented).labelsHidden().fixedSize()
                Spacer()
                if tab == "big" && m.aiReady { HStack { Image(systemName: "sparkles").foregroundStyle(Look.purple); TextField("例如：上个月导出的、超过 100 MB 的视频", text: $q).textFieldStyle(.plain).onSubmit(find); if busy { ProgressView().controlSize(.small) } }.padding(.horizontal, 12).padding(.vertical, 7).background(.quaternary.opacity(0.6), in: .capsule).frame(maxWidth: 380) }
            }
            if let f = found, tab == "big" { HStack { Text("条件：\(f.query.text)，找到 \(f.files.count) 个").foregroundStyle(.secondary); Button("清除") { withAnimation { found = nil } }.buttonStyle(.link) } }
            if m.ov == nil { Empty(icon: "doc.badge.ellipsis", title: "还没有扫描结果", note: "先扫描一次。") }
            else if tab == "big" { big } else { dup }
            Color.clear.frame(height: 60)
        }
        .overlay(alignment: .bottom) { if !chosen.isEmpty && m.run == nil { HStack(spacing: 14) { Text("已选 \(chosen.count) 个，\(Fmt.size(chosen.reduce(0) { $0 + $1.size }))").monospacedDigit(); Button("移到废纸篓…") { ask = true }.buttonStyle(.glassProminent).controlSize(.large) }.padding(.leading, 20).padding(8).glassEffect(.regular, in: .capsule).padding(.bottom, 18) } }
        .task(id: m.ov?.at) {
            on = []; found = nil; dups = nil
            guard m.ov != nil else { return }
            files = await m.attempt { try await m.engine!.call("big") }
            // 从 AI 助手带着条件过来：按那个条件筛好，勾选和删除仍然由用户自己来
            guard let g = m.guide, g.page == .big else { return }
            if g.dup { tab = "dup" } else if let q = g.query, let o = try? Engine.object(q) {
                let r: FindReply? = await m.attempt { try await m.engine!.call("find", ["query": o]) }
                withAnimation(.smooth) { found = r ?? found }
            }
        }
        .task(id: tab) { if tab == "dup" && dups == nil && m.ov != nil { dups = await m.attempt { try await m.engine!.call("dups") } } }
        .confirmationDialog("把 \(chosen.count) 个文件移到废纸篓？", isPresented: $ask) { Button("移到废纸篓", role: .destructive) { go() }; Button("取消", role: .cancel) {} } message: { Text("可以在「清理记录」里放回。清空后才释放空间。") }
    }
    @ViewBuilder private var big: some View {
        if files == nil { ProgressView().frame(maxWidth: .infinity, minHeight: 200) } else if rows.isEmpty { Empty(icon: "doc", title: "没有找到", note: "换个条件试试。") } else {
            Text("你自己的文件里超过 50 MB 的。应用、依赖和缓存不在这里。").foregroundStyle(.secondary)
            Card(pad: 0) { ForEach(Array(rows.enumerated()), id: \.element.id) { i, f in row(f, locked: false, note: Fmt.home(f.path, m.home)).rowDivider(i < rows.count - 1, inset: 44).rise(i) } }
        }
    }
    @ViewBuilder private var dup: some View {
        if let dups {
            if dups.isEmpty { Empty(icon: "doc.on.doc", title: "没有重复文件", note: "比较的是 1 MB 以上、内容完全相同的文件。") }
            ForEach(Array(dups.enumerated()), id: \.element.id) { i, g in
                Card(pad: 0) {
                    HStack { Text("\(g.files.count) 份相同，每份 \(Fmt.size(g.size))").fontWeight(.medium); Spacer(); Button("选中多余的") { on.formUnion(g.files.indices.filter { $0 != g.keep && !g.shared[$0] }.map { g.files[$0].path }) }.buttonStyle(.link) }.padding(.horizontal, 14).padding(.vertical, 9).rowDivider()
                    ForEach(Array(g.files.enumerated()), id: \.element.id) { k, f in row(f, locked: k == g.keep, note: Fmt.home(f.path, m.home) + (k == g.keep ? " · 建议保留" : g.shared[k] ? " · 和保留的那份共用数据，删了不会释放" : "")) }
                }.rise(i)
            }
        } else { VStack { ProgressView(); Text("正在比较内容").foregroundStyle(.secondary) }.frame(maxWidth: .infinity, minHeight: 200) }
    }
    private func row(_ f: FileRow, locked: Bool, note: String) -> some View {
        HStack(spacing: 11) {
            CheckMark(on: on.contains(f.path), locked: locked)
            VStack(alignment: .leading, spacing: 1) { Text(f.name).lineLimit(1).truncationMode(.middle); Text(note).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle) }
            Spacer()
            Text(f.kind).font(.caption).foregroundStyle(.secondary)
            Text(Fmt.ago(f.mtime)).font(.caption).foregroundStyle(.secondary).frame(width: 70, alignment: .trailing)
            Text(Fmt.size(f.size)).monospacedDigit().frame(width: 70, alignment: .trailing)
            RevealButton(path: f.path)
        }.padding(.horizontal, 14).padding(.vertical, 7).contentShape(.rect).onTapGesture { if !locked { withAnimation(.snappy) { if on.remove(f.path) == nil { on.insert(f.path) } } } }
    }
    private func find() { guard !busy, !q.isEmpty else { return }; busy = true; Task { let r: FindReply? = await m.attempt { try await m.ai("ai_find", ["text": q]) }; withAnimation(.smooth) { found = r ?? found }; busy = false } }
    private func go() {
        let c = chosen, gs = tab == "dup" ? (dups ?? []).map { $0.files.map(\.path) } : []
        Task { if await m.trash(c.map { ($0.path, $0.name, $0.size) }, groups: gs) { on = []; await m.rescan() } }
    }
}

struct OrganizePage: View {
    @Environment(AppModel.self) private var m
    @State private var v: [MoveRow]?
    @State private var off: Set<String> = []
    var body: some View {
        let go = (v ?? []).filter { !off.contains($0.from) }
        PageScroll {
            Text("只看「下载」和「桌面」最外层的文件，按类型移到同一个文件夹里的分类。今天动过的、没下载完的不碰，不覆盖同名文件，移完可以放回。").foregroundStyle(.secondary)
            if v == nil { VStack(spacing: 12) { Empty(icon: "folder.badge.gearshape", title: "先看方案", note: "系统会询问是否允许读取「下载」和「桌面」。"); Button("查看方案") { load() }.buttonStyle(.glassProminent).controlSize(.large) }.frame(maxWidth: .infinity) }
            else if v!.isEmpty { Empty(icon: "folder", title: "没有需要整理的文件", note: "没有符合条件的文件，或者没有读取权限。") }
            ForEach(Dictionary(grouping: v ?? [], by: \.kind).sorted { $0.value.count > $1.value.count }, id: \.key) { k, fs in
                VStack(alignment: .leading, spacing: 8) {
                    Text("\(k) · \(fs.count) 个").font(.headline)
                    Card(pad: 0) { ForEach(fs) { f in HStack(spacing: 11) { CheckMark(on: !off.contains(f.from)); Text((f.from as NSString).lastPathComponent).lineLimit(1).truncationMode(.middle); Image(systemName: "arrow.right").foregroundStyle(.tertiary); Text(Fmt.home((f.to as NSString).deletingLastPathComponent, m.home)).foregroundStyle(.secondary).lineLimit(1); Spacer(); Text(Fmt.size(f.size)).monospacedDigit().foregroundStyle(.secondary) }.padding(.horizontal, 14).padding(.vertical, 7).contentShape(.rect).onTapGesture { if off.remove(f.from) == nil { off.insert(f.from) } }.rowDivider(f.id != fs.last?.id, inset: 44) } }
                }
            }
            if !go.isEmpty { Button("移动 \(go.count) 个文件") { apply(go) }.buttonStyle(.glassProminent).controlSize(.large) }
        }
        // 从 AI 助手过来：直接列出方案，移动仍然要用户点
        .task { if m.guide?.page == .organize && v == nil { load() } }
    }
    private func load() { Task { let r: [MoveRow]? = await m.attempt { try await m.engine!.call("organize") }; withAnimation(.smooth) { v = r } } }
    private func apply(_ g: [MoveRow]) { Task { if let r: Receipt = await m.attempt({ try await m.engine!.call("organize_apply", ["paths": g.map(\.from)]) }) { let n = r.entries.filter { $0.state == .moved }.count; m.say("移动了 \(n) 个文件" + (n < r.entries.count ? "，跳过 \(r.entries.count - n) 个" : "") + "，可以在清理记录里放回"); if n > 0 { m.finishGuide(.organize, "已在文件整理页移动 \(n) 个文件，可以在清理记录里放回") }; await m.loadReceipts(); load() } } }
}

struct AppsPage: View {
    @Environment(AppModel.self) private var m
    @State private var v: [AppInfo]?
    @State private var ask: AppInfo?
    @State private var focus: String?
    var body: some View {
        PageScroll(focus: focus) {
            Text("卸载会把应用和名字与应用编号完全一致的残留一起移到废纸篓，可以放回。系统自带的和正在运行的不能卸载。").foregroundStyle(.secondary)
            if m.ov == nil { Empty(icon: "square.grid.2x2", title: "还没有扫描结果", note: "先扫描一次。") } else if let v {
                Card(pad: 0) { ForEach(Array(v.enumerated()), id: \.element.id) { i, a in
                    HStack(spacing: 12) {
                        Image(nsImage: NSWorkspace.shared.icon(forFile: a.path)).resizable().frame(width: 32, height: 32)
                        VStack(alignment: .leading, spacing: 1) { Text(a.name); Text([a.version, a.lastUsed.map { "上次打开 \($0)" } ?? "没有打开记录", a.leftovers.isEmpty ? nil : "残留 \(Fmt.size(a.leftoverSize))"].compactMap { $0 }.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary) }
                        Spacer()
                        Text(Fmt.size(a.size)).monospacedDigit().foregroundStyle(.secondary)
                        Button(a.apple ? "系统自带" : a.running ? "正在运行" : "卸载…") { ask = a }.disabled(a.apple || a.running).frame(width: 84)
                    }.padding(.horizontal, 14).padding(.vertical, 8).background(m.guide?.page == .apps && m.guide?.target == a.path ? AnyShapeStyle(Look.purple.opacity(0.1)) : AnyShapeStyle(.clear)).rowDivider(i < v.count - 1, inset: 58).rise(i)
                } }
            } else { ProgressView().frame(maxWidth: .infinity, minHeight: 200) }
        }
        .task(id: m.ov?.at) {
            guard m.ov != nil else { return }
            v = await m.attempt { try await m.engine!.call("apps") }
            // 从 AI 助手过来：定位到那个应用，卸载仍然要用户点
            if let g = m.guide, g.page == .apps, v?.contains(where: { $0.path == g.target }) == true { focus = g.target }
        }
        .confirmationDialog("卸载「\(ask?.name ?? "")」？", isPresented: .init(get: { ask != nil }, set: { if !$0 { ask = nil } }), presenting: ask) { a in
            Button("移到废纸篓", role: .destructive) { Task { if await m.trash([(a.path, a.name, a.size)] + a.leftovers.map { ($0.path, ($0.path as NSString).lastPathComponent, $0.size) }, icon: "square.grid.2x2.fill") { v = await m.attempt { try await m.engine!.call("apps") } } } }
            Button("取消", role: .cancel) {}
        } message: { a in Text(a.leftovers.isEmpty ? "没有找到残留文件。" : "同时移走：\n" + a.leftovers.map { Fmt.home($0.path, m.home) }.joined(separator: "\n")) }
    }
}
