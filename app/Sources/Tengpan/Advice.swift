import SwiftUI
import TengpanKit

/// 「智能清理」顶上的 AI 综合分析：先给总体意见，再按结论筛选。只给建议，清理仍由用户勾选确认。
struct AdviceCard: View {
    @Environment(AppModel.self) private var m
    @Binding var only: String?
    var body: some View {
        Card {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 12) {
                    IconTile(name: "sparkles", color: Look.purple)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(m.advice == nil ? "让 AI 综合分析" : "AI 清理意见").font(.headline)
                        Text(sub).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                    Spacer(minLength: 8)
                    if m.advising { ProgressView().controlSize(.small) }
                    else if !m.aiReady { Button("去设置") { m.page = .settings } }
                    else if m.advice == nil { Button("开始分析") { Task { only = nil; await m.analyze() } }.buttonStyle(.borderedProminent) }
                    else { Button("重新分析") { Task { only = nil; await m.analyze() } } }
                }
                if let a = m.advice, !m.advising {
                    Divider()
                    Grid(alignment: .topLeading, horizontalSpacing: 16, verticalSpacing: 9) {
                        row("总体情况", a.summary); row("先清什么", a.first); row("先别动", a.keep); row("以后怎么少占", a.habit)
                    }
                    HStack(spacing: 8) {
                        ForEach(Advice.kinds, id: \.self) { k in
                            let n = a.items.count { $0.verdict == k }
                            if n > 0 { Button { withAnimation(.smooth) { only = only == k ? nil : k } } label: { HStack(spacing: 5) { Circle().fill(Look.verdict(k)).frame(width: 7, height: 7); Text("\(k) \(n)").monospacedDigit() }.padding(.horizontal, 10).padding(.vertical, 5).background(only == k ? AnyShapeStyle(Look.verdict(k).opacity(0.18)) : AnyShapeStyle(.quaternary.opacity(0.6)), in: .capsule).contentShape(.capsule) }.buttonStyle(.plain).accessibilityAddTraits(only == k ? .isSelected : []).help(only == k ? "显示全部" : "只看这一类") }
                        }
                        Spacer(minLength: 8)
                        if !a.go.isEmpty {
                            Text("合计腾出 \(Fmt.size(a.free))，清空废纸篓后可用 \(Fmt.size(a.after))").font(.callout).foregroundStyle(.secondary).monospacedDigit()
                            Button("勾选「可以清」的") { m.takeAdvice() }
                        }
                    }
                }
            }
        }
    }
    private var sub: String {
        if m.advising { return "正在结合占用、闲置天数和正在运行的应用逐项判断，大约要半分钟到一分钟" }
        if let a = m.advice { return a.since() + "。只是建议，不会自动清理" + (a.skipped > 0 ? "。另有 \(a.skipped) 个很小的项没有分析" : "") }
        if !m.aiReady { return m.cfg.caps.testedAt == 0 ? "接口还没有测试，测试通过后就能用" : "接口还不能用，请到设置里检查" }
        return "逐项说明哪些能清、哪些先留着、哪些不能清，并给出总体意见。项目名和用户名会先换成代号再发送"
    }
    @ViewBuilder private func row(_ k: String, _ v: String) -> some View {
        if !v.isEmpty { GridRow { Text(k).foregroundStyle(.secondary).fixedSize(); Text(v).textSelection(.enabled).fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading) } }
    }
}

extension Look {
    static func verdict(_ v: String) -> Color { ["可以清": green, "先留着": blue, "要你确认": orange, "不能清": red][v] ?? gray }
}
