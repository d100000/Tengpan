import AppKit
import SwiftUI
import TengpanKit

enum Look {
    static let blue = Color(light: 0x0088FF, dark: 0x0091FF), green = Color(light: 0x34C759, dark: 0x30D158)
    static let orange = Color(light: 0xFF8D28, dark: 0xFF9230), red = Color(light: 0xFF383C, dark: 0xFF4245)
    static let gray = Color(light: 0x8E8E93, dark: 0x8E8E93), purple = Color(nsColor: .systemPurple)
    static let cats: [(String, String, Color, String)] = [
        ("dev", "开发构建产物", Color(nsColor: .systemBlue), "hammer.fill"), ("cache", "缓存与残留", Color(nsColor: .systemTeal), "shippingbox.fill"),
        ("vm", "虚拟机与容器", Color(nsColor: .systemOrange), "cube.fill"), ("ai", "AI 工具数据", Color(nsColor: .systemPurple), "brain"),
        ("media", "媒体与成品", Color(nsColor: .systemPink), "film.fill"), ("src", "源代码与项目", Color(nsColor: .systemIndigo), "curlybraces"),
        ("app", "应用程序", Color(nsColor: .systemMint), "square.grid.2x2.fill"), ("own", "个人数据与工具链", Color(nsColor: .systemBrown), "person.fill"),
        ("rest", "系统数据与没读到的", Color(nsColor: .systemGray), "eye.slash.fill"), ("sys", "macOS 系统", Color(nsColor: .systemGray).opacity(0.55), "gearshape.fill"),
    ]
    static func cat(_ c: String?) -> Color { cats.first { $0.0 == c }?.2 ?? gray }
    static func icon(_ c: String) -> String { cats.first { $0.0 == c }?.3 ?? "folder.fill" }
    static func name(_ c: String) -> String { cats.first { $0.0 == c }?.1 ?? c }
    static func level(_ n: Int) -> Color { [blue, green, blue, orange][min(max(n, 0), 3)] }
    static func levelName(_ n: Int) -> String { ["", "零代价", "可重建", "需要你确认"][min(max(n, 0), 3)] }
}
extension Color {
    init(light: UInt32, dark: UInt32) {
        let c = { (v: UInt32) in NSColor(srgbRed: CGFloat(v >> 16 & 255) / 255, green: CGFloat(v >> 8 & 255) / 255, blue: CGFloat(v & 255) / 255, alpha: 1) }
        self.init(nsColor: NSColor(name: nil) { $0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? c(dark) : c(light) })
    }
}

/// 无描边的内嵌分组
struct Card<C: View>: View {
    var pad: CGFloat = 14
    @ViewBuilder var content: C
    var body: some View {
        VStack(alignment: .leading, spacing: 0) { content }.padding(pad).frame(maxWidth: .infinity, alignment: .leading)
            .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 14, style: .continuous))
    }
}

struct IconTile: View {
    let name: String
    let color: Color
    var size: CGFloat = 28
    var body: some View {
        Image(systemName: name).font(.system(size: size * 0.5, weight: .semibold)).foregroundStyle(.white)
            .frame(width: size, height: size).background(color.gradient, in: .rect(cornerRadius: size * 0.26, style: .continuous))
    }
}

struct CheckMark: View {
    let on: Bool
    var locked = false
    var body: some View {
        Image(systemName: locked ? "lock.circle.fill" : on ? "checkmark.circle.fill" : "circle")
            .font(.system(size: 18)).symbolRenderingMode(.palette)
            .foregroundStyle(on ? AnyShapeStyle(.white) : AnyShapeStyle(.tertiary), on ? AnyShapeStyle(Look.blue) : AnyShapeStyle(.quaternary))
            .contentTransition(.symbolEffect(.replace.offUp)).symbolEffect(.bounce, value: on)
            .accessibilityLabel(locked ? "不能选" : on ? "已选" : "未选")
    }
}

/// 可腾出和占用，两个数一起给
struct TwoSizes: View {
    let free, occ: UInt64
    var unknown = false
    var body: some View {
        VStack(alignment: .trailing, spacing: 1) {
            Text(unknown ? "清理后才知道" : "可腾出 \(Fmt.size(free))").font(.body.weight(.medium)).monospacedDigit().contentTransition(.numericText())
            Text("占用 \(Fmt.size(occ))").font(.caption).monospacedDigit()
                .foregroundStyle(!unknown && free * 10 < occ * 9 && occ - free > 20_000_000 ? AnyShapeStyle(Look.orange) : AnyShapeStyle(.secondary))
        }.fixedSize()
    }
}

struct Tag: View {
    let text: String
    let color: Color
    init(_ t: String, _ c: Color) { (text, color) = (t, c) }
    var body: some View { Text(text).font(.caption2.weight(.semibold)).foregroundStyle(color).padding(.horizontal, 6).padding(.vertical, 2).background(color.opacity(0.14), in: .capsule).fixedSize() }
}

struct Empty: View {
    let icon, title, note: String
    var body: some View { ContentUnavailableView(title, systemImage: icon, description: Text(note)).frame(maxWidth: .infinity, minHeight: 260) }
}

struct PageScroll<C: View>: View {
    var spacing: CGFloat = 18
    /// 要滚到的那一行
    var focus: String? = nil
    @ViewBuilder var content: C
    var body: some View {
        ScrollViewReader { sp in
            ScrollView { VStack(alignment: .leading, spacing: spacing) { content }.padding(.horizontal, 24).padding(.vertical, 18).frame(maxWidth: 980, alignment: .leading).frame(maxWidth: .infinity) }
                .scrollEdgeEffectStyle(.soft, for: .top)
                .onChange(of: focus, initial: true) { _, f in
                    guard let f else { return }
                    // 等这一页的内容排好再滚。不指定对齐位置：已经看得见就不动，看不见才滚到刚好露出来
                    Task { try? await Task.sleep(for: .milliseconds(450)); withAnimation(.smooth) { sp.scrollTo(f) } }
                }
        }
    }
}

/// 从 AI 助手带过来时，页面顶部的引导条：带了什么、下一步做什么、有哪些风险。它不替用户点任何执行按钮。
struct GuideBar: View {
    @Environment(AppModel.self) private var m
    let g: Guide
    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            IconTile(name: "sparkles", color: Look.purple)
            VStack(alignment: .leading, spacing: 3) {
                Text("来自 AI 助手：\(g.lead)").fontWeight(.semibold).contentTransition(.numericText())
                if !g.next.isEmpty { Text(g.next).font(.callout).foregroundStyle(.secondary) }
                if !g.risks.isEmpty {
                    VStack(alignment: .leading, spacing: 3) {
                        ForEach(g.risks) { r in HStack(alignment: .firstTextBaseline, spacing: 5) { Image(systemName: "exclamationmark.triangle.fill").font(.system(size: 9.5)); Text(r.text).fixedSize(horizontal: false, vertical: true) } }
                    }.font(.system(size: 11)).foregroundStyle(Look.red).padding(.top, 2).accessibilityElement(children: .contain).accessibilityLabel("风险提示，共 \(g.risks.count) 条")
                }
            }
            Spacer(minLength: 8)
            Button("回到对话") { m.backToChat() }
            Button { withAnimation(.smooth) { m.guide?.hidden = true } } label: { Image(systemName: "xmark").frame(width: 18, height: 18) }.buttonStyle(.borderless).help("关闭引导，带过来的勾选保留").accessibilityLabel("关闭引导")
        }
        .padding(12).glassEffect(.regular, in: .rect(cornerRadius: 16)).frame(maxWidth: 980).padding(.horizontal, 24).padding(.top, 8).frame(maxWidth: .infinity)
        .transition(.move(edge: .top).combined(with: .opacity))
    }
}

/// 逐行错开淡入
struct Rise: ViewModifier {
    let i: Int
    @State private var on = false
    @Environment(\.accessibilityReduceMotion) private var calm
    func body(content: Content) -> some View {
        content.opacity(on ? 1 : 0).offset(y: on || calm ? 0 : 10)
            .onAppear { withAnimation(.smooth(duration: 0.4).delay(calm ? 0 : min(Double(i), 14) * 0.028)) { on = true } }
    }
}
extension View {
    func rise(_ i: Int) -> some View { modifier(Rise(i: i)) }
    func rowDivider(_ show: Bool = true, inset: CGFloat = 0) -> some View { overlay(alignment: .bottom) { if show { Divider().padding(.leading, inset) } } }
}

func reveal(_ path: String) { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)]) }

struct RevealButton: View {
    let path: String
    var body: some View { Button { reveal(path) } label: { Image(systemName: "magnifyingglass.circle") }.buttonStyle(.borderless).help("在访达中显示").accessibilityLabel("在访达中显示") }
}
