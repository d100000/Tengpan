import SwiftUI
import TengpanKit

struct CleanPage: View {
    @Environment(AppModel.self) private var m
    @State private var open: Set<String> = []
    /// 只看 AI 给的某一种结论
    @State private var only: String?
    @State private var focus: String?
    private var shown: [Item] {
        guard let only, let a = m.advice else { return m.items }
        let ids = Set(a.items.filter { $0.verdict == only }.map(\.id))
        return m.items.filter { ids.contains($0.id) }
    }
    var body: some View {
        PageScroll(focus: focus) {
            if m.items.isEmpty {
                Empty(icon: "checkmark.seal", title: m.scan == nil ? "没有可以清理的内容" : "正在扫描", note: m.scan == nil ? "重新扫描可以更新结果。" : "扫描完成后，结果会出现在这里。")
            }
            if m.aiOn && !m.items.isEmpty { AdviceCard(only: $only) }
            ForEach(1...3, id: \.self) { lv in
                let v = shown.filter { $0.level == lv }
                if !v.isEmpty { section(lv, v) }
            }
            Color.clear.frame(height: 64)
        }
        .overlay(alignment: .bottom) { if !m.picked.isEmpty && m.run == nil { SelectionBar().padding(.bottom, 18).transition(.move(edge: .bottom).combined(with: .opacity)) } }
        .animation(.bouncy(duration: 0.45), value: m.picked.isEmpty)
        // 从 AI 助手带着清理项过来：定位到它们；「需确认」的展开给用户核对，不替他勾
        .task(id: m.guide?.token) {
            guard let g = m.guide, g.page == .clean, !g.ids.isEmpty else { return }
            only = nil
            if g.kind == "go_confirm" { open.formUnion(g.ids) }
            focus = g.ids.first
        }
    }
    private func section(_ lv: Int, _ v: [Item]) -> some View {
        let can = v.filter { $0.block == nil }.map(\.id)
        let all = !can.isEmpty && can.allSatisfy(m.picked.contains)
        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Text(Look.levelName(lv)).font(.headline)
                Text(["", "清完什么都不用重做", "代价是重新编译或安装", "工具没法替你判断，默认不选"][lv] + " · 占用 \(Fmt.size(v.reduce(0) { $0 + $1.occ }))").font(.callout).foregroundStyle(.secondary)
                Spacer()
                if lv < 3 && !can.isEmpty { Button(all ? "取消全选" : "全选") { m.setPicked(all ? m.picked.subtracting(can) : m.picked.union(can)) }.buttonStyle(.link) }
            }
            Card(pad: 0) { ForEach(Array(v.enumerated()), id: \.element.id) { i, x in ItemRow(x: x, open: open.contains(x.id)) { withAnimation(.smooth(duration: 0.34)) { if open.remove(x.id) == nil { open.insert(x.id) } } }.rowDivider(i < v.count - 1, inset: 82).rise(i) } }
        }
    }
}

struct ItemRow: View {
    @Environment(AppModel.self) private var m
    let x: Item
    let open: Bool
    let flip: () -> Void
    @State private var said: String?
    @State private var asking = false
    @State private var hover = false
    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                CheckMark(on: m.picked.contains(x.id), locked: x.block != nil)
                IconTile(name: Look.icon(x.category), color: Look.cat(x.category))
                VStack(alignment: .leading, spacing: 1) {
                    HStack(spacing: 6) { Text(x.title).lineLimit(1).truncationMode(.middle); if x.learned { Tag("你教的规则", Look.purple) } }
                    Text(x.block.map { "不能清理：\($0)" } ?? x.warn.first ?? ([x.why, x.idleDays.map(Fmt.idle)].compactMap { $0 }.joined(separator: " · "))).font(.caption).foregroundStyle(x.block != nil || !x.warn.isEmpty ? AnyShapeStyle(Look.orange) : AnyShapeStyle(.secondary)).lineLimit(1)
                    if let a = m.advice?.items.first(where: { $0.id == x.id }), x.block == nil { (Text(a.verdict).foregroundStyle(Look.verdict(a.verdict)).fontWeight(.medium) + Text(" · " + a.reason).foregroundStyle(.secondary)).font(.caption).lineLimit(open ? nil : 1).accessibilityLabel("AI 结论：\(a.verdict)，\(a.reason)") }
                }
                Spacer(minLength: 8)
                TwoSizes(free: x.free, occ: x.occ, unknown: x.unknownFree)
                Button(action: flip) { Image(systemName: "chevron.right").rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(.secondary).frame(width: 22, height: 28).contentShape(.rect) }.buttonStyle(.plain).accessibilityLabel(open ? "收起" : "展开")
            }
            .padding(.horizontal, 14).padding(.vertical, 9).background(hover ? AnyShapeStyle(.quaternary.opacity(0.6)) : m.guide?.ids.contains(x.id) == true ? AnyShapeStyle(Look.purple.opacity(0.1)) : AnyShapeStyle(.clear)).contentShape(.rect)
            .onTapGesture { m.toggle(x) }.onHover { hover = $0 }
            if open {
                Grid(alignment: .topLeading, horizontalSpacing: 14, verticalSpacing: 6) {
                    line("位置", Fmt.home(x.path, m.home), mono: true)
                    line("为什么列出", x.why)
                    if let n = x.freeNote { line("空间", "占用 \(Fmt.size(x.occ))，\(x.unknownFree ? "" : "预计腾出 \(Fmt.size(x.free))。")\(n)") }
                    line("清理方式", x.actionLabel + (x.immediate ? "" : "，清空后才释放"))
                    line("拿回来", x.back)
                    line("文件数", Fmt.count(x.files))
                    ForEach(x.warn, id: \.self) { line("注意", $0) }
                    if let said { line("AI 说明", said) }
                }.font(.callout).padding(.leading, 82).padding(.trailing, 16)
                HStack {
                    Button("在访达中显示") { reveal(x.path) }
                    if m.aiReady && said == nil { Button { asking = true; Task { let r = await m.attempt { try await m.explain(x.path) }; withAnimation { said = r }; asking = false } } label: { Label(asking ? "正在问…" : "让 AI 解释", systemImage: "sparkles") }.disabled(asking) }
                }.controlSize(.small).padding(.leading, 82).padding(.vertical, 10)
            }
        }
    }
    private func line(_ k: String, _ v: String, mono: Bool = false) -> some View {
        GridRow { Text(k).foregroundStyle(.secondary).fixedSize(); Text(v).font(mono ? .callout.monospaced() : .callout).textSelection(.enabled).fixedSize(horizontal: false, vertical: true) }
    }
}

struct SelectionBar: View {
    @Environment(AppModel.self) private var m
    var body: some View {
        GlassEffectContainer {
            HStack(spacing: 14) {
                Text("已选 \(m.picked.count) 项").foregroundStyle(.secondary).contentTransition(.numericText())
                VStack(alignment: .leading, spacing: 0) {
                    Text("可腾出 \(Fmt.size(m.est.free))").font(.headline).monospacedDigit().contentTransition(.numericText())
                    Text("占用 \(Fmt.size(m.est.occ)) · 清理后立即可用 \(Fmt.size(m.est.avail + m.est.now))").font(.caption).foregroundStyle(.secondary).monospacedDigit().contentTransition(.numericText())
                }
                Button("取消选择") { m.setPicked([]) }.buttonStyle(.borderless)
                Button("清理…") { m.confirmClean = true }.buttonStyle(.glassProminent).controlSize(.large).keyboardShortcut(.return, modifiers: .command)
            }.padding(.leading, 20).padding(.trailing, 8).padding(.vertical, 8).glassEffect(.regular.interactive(), in: .capsule)
        }.fixedSize()
    }
}

/// 动手前的预览：先让引擎把每一项重新核对一遍，会被跳过的提前说。
struct CleanSheet: View {
    @Environment(AppModel.self) private var m
    @Environment(\.dismiss) private var dismiss
    @State private var checks: [String: String]?
    @State private var est = Estimate()
    @FocusState private var cancel: Bool
    private var v: [Item] { m.items.filter { m.picked.contains($0.id) }.sorted { $0.free > $1.free } }
    private var go: [Item] { v.filter { checks?[$0.id] == nil } }
    var body: some View {
        let now = go.filter(\.immediate), later = go.filter { !$0.immediate }
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) { IconTile(name: "wand.and.sparkles", color: Look.blue, size: 40); VStack(alignment: .leading) { Text("清理 \(go.count) 项，预计腾出 \(Fmt.size(est.free))").font(.system(size: 17, weight: .semibold)).contentTransition(.numericText()); Text("其中 \(Fmt.size(est.now)) 立即释放，\(Fmt.size(est.later)) 进废纸篓").foregroundStyle(.secondary) } }
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(v) { x in
                        let why = checks?[x.id]
                        HStack(spacing: 10) {
                            if checks == nil { ProgressView().controlSize(.small).frame(width: 18) } else { Image(systemName: why == nil ? "checkmark.circle.fill" : "forward.circle.fill").foregroundStyle(why == nil ? Look.green : Look.orange) }
                            VStack(alignment: .leading, spacing: 1) { Text(x.title).lineLimit(1).truncationMode(.middle); Text(why.map { "会跳过：\($0)" } ?? x.actionLabel).font(.caption).foregroundStyle(why == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(Look.orange)).lineLimit(1) }
                            Spacer()
                            Text(x.unknownFree ? "—" : Fmt.size(x.free)).monospacedDigit().foregroundStyle(.secondary)
                        }.padding(.horizontal, 12).padding(.vertical, 7).rowDivider(x.id != v.last?.id, inset: 40)
                    }
                }.background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))
            }.frame(maxHeight: 280)
            VStack(alignment: .leading, spacing: 4) {
                if !now.isEmpty { Label("\(now.count) 项直接清掉，不能放回，但都能重建。", systemImage: "arrow.clockwise") }
                if !later.isEmpty { Label("\(later.count) 项移到废纸篓，可以放回，清空后才释放。", systemImage: "trash") }
                if est.occ > est.free + 100_000_000 { Label("占用 \(Fmt.size(est.occ))，差额是和别处共用的数据块。", systemImage: "square.on.square") }
            }.font(.callout).foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction).focused($cancel)
                Button("清理 \(go.count) 项") { let ids = go.map(\.id); dismiss(); Task { await m.clean(ids) } }.buttonStyle(.borderedProminent).disabled(checks == nil || go.isEmpty)
            }.controlSize(.large)
        }
        .padding(22).frame(width: 520)
        .task {
            (cancel, est) = (true, m.est)
            let c: [Check]? = await m.attempt { try await m.engine!.call("check", ["ids": Array(m.picked)]) }
            withAnimation(.smooth) { checks = Dictionary((c ?? []).compactMap { k in k.why.map { (k.id, $0) } }) { a, _ in a } }
            if c == nil { return dismiss() }
            if let e: Estimate = try? await m.engine?.call("estimate", ["ids": go.map(\.id)]) { withAnimation(.smooth) { est = e } }
        }
    }
}
