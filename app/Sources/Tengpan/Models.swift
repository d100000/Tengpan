import SwiftUI
import TengpanKit

/// 选模型：列表从接口自动获取，可以搜索；列表里没有时也能直接用输入的名字。
struct ModelPicker: View {
    @Environment(AppModel.self) private var m
    let title, hint: String
    @Binding var pick: String
    @State private var open = false
    var body: some View {
        LabeledContent {
            Button { open = true } label: {
                HStack(spacing: 6) { Text(pick.isEmpty ? "选择模型" : pick).lineLimit(1).truncationMode(.middle); Image(systemName: "chevron.up.chevron.down").imageScale(.small).foregroundStyle(.secondary) }
            }
            .popover(isPresented: $open, arrowEdge: .bottom) { ModelList(pick: $pick, open: $open) }
            .accessibilityLabel("\(title)：\(pick)")
        } label: { Text(title); Text(hint) }
    }
}

private struct ModelList: View {
    @Environment(AppModel.self) private var m
    @Binding var pick: String
    @Binding var open: Bool
    @State private var q = ""
    @State private var all = false
    @FocusState private var typing: Bool
    private var word: String { q.trimmingCharacters(in: .whitespaces) }
    private var shown: [LLMModel] { m.models.filter { (all || $0.chat || $0.id == pick) && (word.isEmpty || $0.id.localizedCaseInsensitiveContains(word) || $0.name.localizedCaseInsensitiveContains(word)) } }
    var body: some View {
        let groups = LLMModel.grouped(shown), hidden = m.models.count { !$0.chat }
        VStack(spacing: 0) {
            HStack { Image(systemName: "magnifyingglass").foregroundStyle(.secondary); TextField("搜索，或输入模型名", text: $q).textFieldStyle(.plain).multilineTextAlignment(.leading).labelsHidden().focused($typing).onSubmit { if let x = shown.first(where: { $0.id == word }) ?? (shown.count == 1 ? shown.first : nil) { use(x.id) } else if !word.isEmpty { use(word) } } }.padding(12)
            Divider()
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 1) {
                    if !word.isEmpty && !m.models.contains(where: { $0.id == word }) { row(word, "直接使用这个名字", icon: "character.cursor.ibeam") }
                    ForEach(groups, id: \.0) { g in
                        Text(g.0).font(.caption).foregroundStyle(.secondary).padding(.horizontal, 10).padding(.top, 8).padding(.bottom, 2)
                        ForEach(g.1) { x in row(x.id, x.name == x.id ? nil : x.name) }
                    }
                    if m.models.isEmpty { Text(m.modelsNote ?? (m.loadingModels ? "正在获取模型列表…" : "还没有获取模型列表")).font(.callout).foregroundStyle(.secondary).padding(14) }
                }.padding(6)
            }
            Divider()
            HStack {
                if hidden > 0 { Toggle("也列出画图、语音等 \(hidden) 个", isOn: $all).toggleStyle(.checkbox).font(.callout) } else { Text("共 \(m.models.count) 个").font(.callout).foregroundStyle(.secondary) }
                Spacer()
                if m.loadingModels { ProgressView().controlSize(.small) }
                Button("刷新") { Task { await m.loadModels(m.cfg) } }.controlSize(.small).disabled(m.loadingModels)
            }.padding(10)
        }.frame(width: 360, height: 380).onAppear { typing = true }
    }
    private func use(_ s: String) { pick = s; open = false }
    private func row(_ id: String, _ note: String?, icon: String? = nil) -> some View {
        ModelRow(id: id, note: note, icon: icon, on: id == pick) { use(id) }
    }
}
private struct ModelRow: View {
    let id: String, note: String?, icon: String?, on: Bool
    let go: () -> Void
    @State private var hover = false
    var body: some View {
        Button(action: go) {
            HStack(spacing: 8) {
                Image(systemName: icon ?? "checkmark").opacity(icon != nil || on ? 1 : 0).frame(width: 16).foregroundStyle(Look.blue)
                VStack(alignment: .leading, spacing: 0) { Text(id).lineLimit(1).truncationMode(.middle); if let note { Text(note).font(.caption).foregroundStyle(.secondary) } }
                Spacer(minLength: 0)
            }.padding(.horizontal, 10).padding(.vertical, 5).background(hover ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: .rect(cornerRadius: 6)).contentShape(.rect)
        }.buttonStyle(.plain).onHover { hover = $0 }.accessibilityAddTraits(on ? .isSelected : [])
    }
}

/// 接口测试的结果，每做完一步就多一行。
struct TestSteps: View {
    let steps: [TestStep]
    let busy: Bool
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(steps) { s in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Image(systemName: ["ok": "checkmark.circle.fill", "warn": "exclamationmark.circle.fill"][s.state] ?? "xmark.circle.fill").foregroundStyle(["ok": Look.green, "warn": Look.orange][s.state] ?? Look.red)
                    Text(s.title).fixedSize()
                    Text(s.text).foregroundStyle(.secondary).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 8)
                    if s.ms > 0 { Text(s.ms < 1000 ? "\(s.ms) 毫秒" : String(format: "%.1f 秒", Double(s.ms) / 1000)).foregroundStyle(.tertiary).monospacedDigit().fixedSize() }
                }.accessibilityElement(children: .combine).transition(.move(edge: .top).combined(with: .opacity))
            }
            if busy { HStack(spacing: 8) { ProgressView().controlSize(.small); Text(steps.isEmpty ? "正在连接…" : "正在测下一步…").foregroundStyle(.secondary) } }
        }.font(.callout).frame(maxWidth: .infinity, alignment: .leading)
    }
}
