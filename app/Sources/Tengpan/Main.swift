import SwiftUI
import TengpanKit

final class Delegate: NSObject, NSApplicationDelegate {
    var model: AppModel?
    func applicationShouldTerminateAfterLastWindowClosed(_ s: NSApplication) -> Bool { true }
    func applicationShouldTerminate(_ s: NSApplication) -> NSApplication.TerminateReply {
        MainActor.assumeIsolated {
            guard let r = model?.run, r.phase == .working else { model?.engine?.stop(); return .terminateNow }
            // 正在清理时先等这一次做完，不留半截
            Task { while r.phase == .working { try? await Task.sleep(for: .milliseconds(200)) }; model?.engine?.stop(); s.reply(toApplicationShouldTerminate: true) }
            return .terminateLater
        }
    }
}

@main struct TengpanApp: App {
    @NSApplicationDelegateAdaptor private var delegate: Delegate
    @State private var m = AppModel()
    @AppStorage("appearance") private var look = "auto"
    var body: some Scene {
        Window("腾盘", id: "main") {
            Root().environment(m).frame(minWidth: 900, minHeight: 620)
                .onChange(of: look, initial: true) { NSApp.appearance = look == "dark" ? NSAppearance(named: .darkAqua) : look == "light" ? NSAppearance(named: .aqua) : nil }.task { delegate.model = m; await m.start() }
        }
        .defaultSize(width: 1120, height: 760).windowToolbarStyle(.unified)
        .commands {
            CommandGroup(replacing: .undoRedo) { Button("放回最近一次清理") { m.undoLast() }.keyboardShortcut("z").disabled(!m.receipts.contains(where: \.canPutBack) || m.run != nil) }
            CommandGroup(replacing: .appSettings) { Button("设置…") { m.page = .settings }.keyboardShortcut(",") }
            CommandGroup(replacing: .newItem) { Button("重新扫描") { Task { await m.rescan() } }.keyboardShortcut("r").disabled(m.scan != nil || m.run != nil) }
        }
        MenuBarExtra {
            Text(m.ov.map { "可用 \(Fmt.size($0.avail))" } ?? "还没有扫描")
            if let o = m.ov { Text("预计能安全腾出 \(Fmt.size(o.free.safe))") }
            Divider()
            Button("打开腾盘") { NSApp.activate(); NSApp.windows.first { $0.canBecomeMain }?.makeKeyAndOrderFront(nil) }
            Button("退出") { NSApp.terminate(nil) }
        } label: { Image(systemName: (m.ov?.avail ?? .max) < 15_000_000_000 ? "externaldrive.badge.exclamationmark" : "internaldrive") }
    }
}

struct Root: View {
    @Environment(AppModel.self) private var m
    /// 引导条的实际高度
    @State private var guideH: CGFloat = 0
    var body: some View {
        @Bindable var m = m
        NavigationSplitView {
            List(selection: Binding(get: { Optional(m.page) }, set: { if let p = $0 { m.page = p } })) {
                row(.overview)
                if m.aiOn { row(.assistant) }
                Section("清理") { row(.clean, m.picked.isEmpty ? nil : "\(m.picked.count)"); row(.dev) }
                Section("找大户") { row(.map); row(.big); row(.organize); row(.apps) }
                Section("修复") { row(.mic) }
                Section("管理") { row(.history); row(.auto); row(.settings) }
            }.navigationSplitViewColumnWidth(min: 180, ideal: 200, max: 240)
            .safeAreaInset(edge: .bottom) { if let o = m.ov { meter(o) } }
        } detail: {
            let tip = m.guide.flatMap { $0.page == m.page && !$0.hidden && m.run == nil ? $0 : nil }
            Group {
                switch m.page {
                case .overview: OverviewPage()
                case .assistant: AssistantPage()
                case .clean: CleanPage()
                case .dev: DevPage()
                case .map: MapPage()
                case .big: BigPage()
                case .organize: OrganizePage()
                case .apps: AppsPage()
                case .mic: MicPage()
                case .history: HistoryPage()
                case .auto: AutoPage()
                case .settings: SettingsPage()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity).id(m.page).transition(.opacity.combined(with: .offset(y: 8))).animation(.smooth(duration: 0.36), value: m.page)
            // 引导条浮在页面上方，页面按它的实际高度让出位置。不能把它排进布局（VStack 或 safeAreaInset）：
            // 分栏会按内容「最窄时的高度」定窗口的最小高度，引导条里的长文字会把这个高度撑到比窗口还高，整个窗口的内容就被顶出去了
            .safeAreaPadding(.top, tip == nil ? 0 : guideH)
            .overlay(alignment: .top) { if let tip { GuideBar(g: tip).onGeometryChange(for: CGFloat.self) { $0.size.height } action: { guideH = $0 } } }
            .navigationTitle(m.page.title)
            .toolbar {
                if m.hello?.sandbox == true { ToolbarItem { Tag("沙盒", Look.orange).padding(.horizontal, 6) } }
                ToolbarItem { if m.scan != nil { Button { m.cancelScan() } label: { Label("停止", systemImage: "stop.fill") }.help("停止扫描，保留已经读到的") } else { Button { Task { await m.rescan() } } label: { Label("扫描", systemImage: "arrow.clockwise") }.help("重新扫描，只读取不改动").disabled(m.run != nil) } }
            }
        }
        .overlay { if let r = m.run { CleanFX(run: r).transition(.opacity) } }
        .toolbar(m.run != nil ? .hidden : .automatic, for: .windowToolbar)
        .overlay(alignment: .top) { if let t = m.toast { Text(t).padding(.horizontal, 16).padding(.vertical, 10).glassEffect(.regular, in: .capsule).padding(.top, 10).frame(maxWidth: 620).transition(.move(edge: .top).combined(with: .opacity)) } }
        .animation(.bouncy(duration: 0.4), value: m.toast)
        .sheet(isPresented: $m.confirmClean) { CleanSheet() }
        .sheet(item: Binding(get: { m.preview }, set: { if $0 == nil { m.answerPreview(false) } })) { PreviewSheet(p: $0) }
        .alert("腾盘启动不了", isPresented: .constant(m.fatal != nil)) { Button("退出") { NSApp.terminate(nil) } } message: { Text(m.fatal ?? "") }
        .alert(m.autoAsk.map { "「\($0.0.name)」要清理 \($0.1.ids.count) 项" } ?? "", isPresented: Binding(get: { m.autoAsk != nil }, set: { if !$0 { m.autoAsk = nil } }), presenting: m.autoAsk) { x in
            Button("取消", role: .cancel) {}
            Button("清理") { Task { await m.clean(x.1.ids, by: "自动化 · \(x.0.name)") } }
        } message: { Text("预计腾出 \(Fmt.size($0.1.free))。\($0.1.why)") }
        .onChange(of: m.cfg.enabled) { _, on in if !on && m.page == .assistant { m.page = .overview } }
        // 离开被带去的页面，引导就结束
        .onChange(of: m.page) { _, p in if let g = m.guide, g.page != p { m.guide = nil } }
    }
    private func row(_ p: Page, _ badge: String? = nil) -> some View { Label(p.title, systemImage: p.icon).badge(badge.map(Text.init)).tag(p) }
    private func meter(_ o: Overview) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            GeometryReader { g in ZStack(alignment: .leading) { Capsule().fill(.quaternary); Capsule().fill((o.avail < 15_000_000_000 ? Look.orange : Look.blue).gradient).frame(width: g.size.width * CGFloat(o.used) / CGFloat(max(o.total, 1))) } }.frame(height: 6)
            Text("可用 \(Fmt.size(o.avail))" + (o.inTrash > 50_000_000 ? " · 废纸篓 \(Fmt.size(o.inTrash))" : "")).font(.caption).foregroundStyle(.secondary).monospacedDigit().contentTransition(.numericText())
        }.padding(.horizontal, 16).padding(.bottom, 14)
    }
}
