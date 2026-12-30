import SwiftUI
import TengpanKit

struct HistoryPage: View {
    @Environment(AppModel.self) private var m
    @State private var open: Set<String> = []
    @State private var ask: Receipt?
    @State private var focus: String?
    var body: some View {
        let freed = m.receipts.reduce(0) { $0 + $1.freed }, left = m.receipts.reduce(0) { $0 + $1.inTrash }
        PageScroll(focus: focus) {
            if m.receipts.isEmpty { Empty(icon: "clock.arrow.circlepath", title: "还没有清理记录", note: "每次清理都会留一份回执，能放回的可以在这里放回。") } else {
                HStack(spacing: 12) { stat("已释放", freed, Look.green, "checkmark.circle.fill"); stat("在废纸篓里，清空后释放", left, Look.orange, "trash.fill") }
                ForEach(Array(m.receipts.enumerated()), id: \.element.id) { i, r in card(r).rise(i) }
            }
        }.sheet(item: $ask) { EmptySheet(r: $0) }
        // 从 AI 助手过来：定位并展开那条记录。放回、清空都不替用户点
        .task(id: m.guide?.token) { if let g = m.guide, g.page == .history, m.receipts.contains(where: { $0.id == g.target }) { open.insert(g.target); focus = g.target } }
    }
    private func stat(_ n: String, _ v: UInt64, _ c: Color, _ icon: String) -> some View {
        Card { Label(n, systemImage: icon).font(.callout).foregroundStyle(c); Text(Fmt.size(v)).font(.system(size: 28, weight: .bold, design: .rounded)).monospacedDigit().contentTransition(.numericText()) }
    }
    private func card(_ r: Receipt) -> some View {
        Card(pad: 0) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) { Text("\(Fmt.date(r.at)) · \(r.by)").fontWeight(.medium); Text("\(r.entries.count) 项 · 用了 \(String(format: "%.1f", r.secs)) 秒").font(.caption).foregroundStyle(.secondary) }
                Spacer()
                if r.freed > 0 { VStack(alignment: .trailing) { Text(Fmt.size(r.freed)).monospacedDigit().fontWeight(.semibold); Text("已释放").font(.caption).foregroundStyle(Look.green) } }
                if r.inTrash > 0 { VStack(alignment: .trailing) { Text(Fmt.size(r.inTrash)).monospacedDigit().fontWeight(.semibold); Text("在废纸篓里").font(.caption).foregroundStyle(Look.orange) } }
                if r.canPutBack { Button("放回原处") { Task { await m.putBack(r) } } }
                if r.canEmpty { Button("清空…") { ask = r } }
                Button { withAnimation(.smooth) { if open.remove(r.id) == nil { open.insert(r.id) } } } label: { Image(systemName: "chevron.right").rotationEffect(.degrees(open.contains(r.id) ? 90 : 0)).foregroundStyle(.secondary).frame(width: 22, height: 28).contentShape(.rect) }.buttonStyle(.plain).accessibilityLabel("展开")
            }.padding(14).background(m.guide?.page == .history && m.guide?.target == r.id ? AnyShapeStyle(Look.purple.opacity(0.1)) : AnyShapeStyle(.clear))
            if open.contains(r.id) {
                ForEach(r.entries) { e in
                    Divider().padding(.leading, 14)
                    HStack { VStack(alignment: .leading, spacing: 1) { Text(e.name).lineLimit(1).truncationMode(.middle); Text(e.note.isEmpty ? "\(Fmt.home(e.path, m.home)) · \(e.actionLabel)" : e.note).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle) }; Spacer(); Text(Fmt.size(e.free)).monospacedDigit().foregroundStyle(.secondary); Tag(e.state.label, [.freed: Look.green, .emptied: Look.green, .inTrash: Look.orange, .failed: Look.red][e.state] ?? Look.gray) }.padding(.horizontal, 14).padding(.vertical, 7)
                }
            }
        }
    }
}

/// 清空不可恢复：确认之后还有 5 秒可以反悔。
struct EmptySheet: View {
    @Environment(AppModel.self) private var m
    @Environment(\.dismiss) private var dismiss
    let r: Receipt
    @State private var left: Int?
    @FocusState private var focus: Bool
    var body: some View {
        let v = r.entries.filter { $0.state == .inTrash }
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) { IconTile(name: "trash.fill", color: Look.red, size: 40); VStack(alignment: .leading) { Text("清空这 \(v.count) 项？").font(.system(size: 17, weight: .semibold)); Text("释放 \(Fmt.size(r.inTrash))，清空后拿不回来").foregroundStyle(.secondary) } }
            VStack(alignment: .leading, spacing: 5) { ForEach(v.prefix(8)) { Text("\($0.name)　\(Fmt.size($0.free))").lineLimit(1).truncationMode(.middle) }; if v.count > 8 { Text("还有 \(v.count - 8) 项").foregroundStyle(.secondary) } }.font(.callout)
            Text("只清空腾盘放进去的这几项，你自己扔进废纸篓的东西不动。").font(.callout).foregroundStyle(.secondary)
            HStack {
                if let left { Text("\(left) 秒后清空").monospacedDigit().foregroundStyle(Look.red).contentTransition(.numericText()) }
                Spacer()
                Button("取消") { dismiss() }.keyboardShortcut(.cancelAction).focused($focus)
                if left == nil { Button("清空这 \(v.count) 项") { withAnimation { left = 5 } }.buttonStyle(.borderedProminent).tint(Look.red) }
            }.controlSize(.large)
        }.padding(22).frame(width: 460).onAppear { focus = true }
        .task(id: left) {
            guard let n = left else { return }
            if n == 0 { dismiss(); await m.empty(r); return }
            try? await Task.sleep(for: .seconds(1))
            if !Task.isCancelled { withAnimation { left = n - 1 } }
        }
    }
}

struct AutoPage: View {
    @Environment(AppModel.self) private var m
    @State private var text = ""
    @State private var busy = false
    @State private var draft: Auto?
    @State private var unclear: [String] = []
    var body: some View {
        PageScroll {
            Text("规则在本机执行，只处理可安全清理的内容；7 天内改过的项目不碰，一次最多 40 GB。腾盘开着的时候才会运行。").foregroundStyle(.secondary)
            if m.aiReady {
                HStack { Image(systemName: "sparkles").foregroundStyle(Look.purple); TextField("一句话说清楚，例如：每周五晚上空间低于 30 GB 就清掉不用重做的缓存，超过 10 GB 先问我", text: $text).textFieldStyle(.plain).onSubmit(write); Button(busy ? "正在写…" : "写成规则", action: write).disabled(busy || text.isEmpty) }.padding(.leading, 14).padding(8).background(.quaternary.opacity(0.6), in: .capsule)
            }
            if m.autos.isEmpty { Empty(icon: "point.3.connected.trianglepath.dotted", title: "还没有规则", note: "新规则先试运行一次，看过结果再正式启用。") }
            ForEach(Array(m.autos.enumerated()), id: \.element.id) { i, a in
                Card { HStack(spacing: 12) {
                    IconTile(name: a.trigger == "low_space" ? "gauge.with.dots.needle.0percent" : "clock.fill", color: a.enabled ? Look.blue : Look.gray)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack { Text(a.name).fontWeight(.medium); if a.dryRun { Tag("试运行", Look.orange) } }
                        Text("\(a.when) · \(a.what)" + (a.freeBelowGb > 0 && a.trigger != "low_space" ? " · 可用低于 \(Int(a.freeBelowGb)) GB 才动" : "") + (a.action == "clean" ? a.askAboveGb > 0 ? " · 超过 \(Int(a.askAboveGb)) GB 先问" : " · 每次都问" : "")).font(.caption).foregroundStyle(.secondary)
                        if a.lastRun > 0 { Text("\(Fmt.ago(a.lastRun))：\(a.lastResult)").font(.caption).foregroundStyle(.secondary) }
                    }
                    Spacer()
                    if a.dryRun && a.lastRun > 0 { Button("正式启用") { var b = a; b.dryRun = false; Task { _ = await m.saveAuto(b) } } }
                    Button(a.dryRun ? "试运行" : "现在运行") { Task { await m.runAuto(a) } }.disabled(m.scan != nil)
                    Toggle("", isOn: .init(get: { a.enabled }, set: { v in var b = a; b.enabled = v; Task { _ = await m.saveAuto(b) } })).toggleStyle(.switch).labelsHidden()
                    Menu { Button("编辑…") { unclear = []; draft = a }; Button("删除", role: .destructive) { Task { _ = await m.attempt { try await m.engine!.run("auto_delete", ["auto_id": a.id]) }; await m.loadAutos() } } } label: { Image(systemName: "ellipsis") }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                } }.rise(i)
            }
            Button { unclear = []; draft = Auto() } label: { Label("手动新建", systemImage: "plus") }
        }
        .task {
            await m.loadAutos()
            // 从 AI 助手带着规则草稿过来：打开给用户核对，保存要他自己点。草稿是试运行、未开启的
            if let g = m.guide, g.page == .auto, let a = g.auto, draft == nil { unclear = g.unclear; draft = a }
        }
        .sheet(item: $draft) { AutoSheet(a: $0, unclear: unclear) }
    }
    private func write() { guard !busy, !text.isEmpty else { return }; busy = true; Task { if let d: AutoDraft = await m.attempt({ try await m.ai("ai_rule", ["text": text]) }) { unclear = d.unclear; var a = d.auto; a.enabled = true; draft = a; text = "" }; busy = false } }
}

struct AutoSheet: View {
    @Environment(AppModel.self) private var m
    @Environment(\.dismiss) private var dismiss
    @State var a: Auto
    let unclear: [String]
    @State private var never = ""
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(a.id.isEmpty ? "新规则" : "编辑规则").font(.system(size: 17, weight: .semibold))
            if !unclear.isEmpty { VStack(alignment: .leading, spacing: 3) { Text("还有没说清的，请看一下：").fontWeight(.medium); ForEach(unclear, id: \.self) { Text("· \($0)") } }.font(.callout).foregroundStyle(Look.orange) }
            Form {
                TextField("名字", text: $a.name)
                Picker("什么时候", selection: $a.trigger) { Text("每周").tag("weekly"); Text("每天").tag("daily"); Text("空间不足时").tag("low_space"); Text("手动").tag("manual") }
                if a.trigger == "weekly" { Picker("星期", selection: $a.weekday) { ForEach(1..<8) { Text("周" + ["一", "二", "三", "四", "五", "六", "日"][$0 - 1]).tag($0) } } }
                if a.trigger == "weekly" || a.trigger == "daily" { Picker("几点", selection: $a.hour) { ForEach(0..<24) { Text(String(format: "%02d:00", $0)).tag($0) } } }
                TextField("可用空间低于（GB，0 为不看）", value: $a.freeBelowGb, format: .number.grouping(.never))
                Section("清理范围") { scope("零代价缓存", "zero_cost"); scope("可重建的构建产物和依赖", "rebuildable"); scope("安装包残留", "installers") }
                Picker("做什么", selection: $a.action) { Text("清理").tag("clean"); Text("只报告").tag("report"); Text("提醒我").tag("remind") }
                TextField("超过多少 GB 先问（0 为每次都问）", value: $a.askAboveGb, format: .number.grouping(.never))
                TextField("不碰的名字（用逗号分开）", text: $never)
            }.formStyle(.grouped).scrollContentBackground(.hidden).frame(height: 430)
            HStack { Spacer(); Button("取消") { dismiss() }.keyboardShortcut(.cancelAction); Button("保存") { a.neverTouch = never.split { ",，、".contains($0) }.map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }; if a.trigger != "weekly" { a.weekday = max(a.weekday, 1) }; Task { if await m.saveAuto(a) { dismiss() } } }.buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction) }.controlSize(.large)
        }.padding(22).frame(width: 500).onAppear { never = a.neverTouch.joined(separator: "，") }
    }
    private func scope(_ n: String, _ k: String) -> some View { Toggle(n, isOn: .init(get: { a.scope.contains(k) }, set: { if $0 { a.scope.append(k) } else { a.scope.removeAll { $0 == k } } })) }
}

struct SettingsPage: View {
    @Environment(AppModel.self) private var m
    @State private var c = LLMConfig.off
    @State private var key = ""
    @State private var testing = false
    @State private var live: [TestStep] = []
    @State private var address = ""
    @State private var showLog = false
    @State private var wipe = false
    @State private var rules: RulesReply?
    @AppStorage("appearance") private var look = "auto"
    var body: some View {
        Form {
            Section { Toggle("启用 AI", isOn: $c.enabled) } header: { Text("AI 模型") } footer: { Text("关闭后应用完全不联网，清理功能照常可用。") }
            Section("接口") {
                Picker("服务商", selection: Binding(get: { c.provider }, set: { swapProvider($0) })) { Text("Claude 接口").tag("anthropic"); Text("OpenAI 兼容接口").tag("openai"); Text("本机模型").tag("local") }
                LabeledContent("接口地址") { HStack { TextField("", text: $address, prompt: Text("https://")).labelsHidden().onSubmit { useAddress() }; if address != c.baseUrl { Button("使用这个地址") { useAddress() } } } }
                LabeledContent("API 密钥") { HStack { SecureField("", text: $key, prompt: Text(m.keySaved ? "已保存在钥匙串里" : m.hasKey ? "只在这次运行有效" : "粘贴密钥")).labelsHidden(); Button("保存") { saveKey() }.disabled(key.isEmpty); if m.hasKey && !m.keySaved && key.isEmpty { Button("存进钥匙串") { keepKey() }.buttonStyle(.borderedProminent) }; if m.keySaved { Button("清除") { Task { _ = await m.attempt { try await m.engine!.run("key_clear") }; await m.loadConfig() } } } } }
                // 页面上别的都是绿的，这件事不单独说出来就会被当成已经配好了
                if m.hasKey && !m.keySaved { Label("密钥还没保存。现在能用，是因为这次启动时临时带了密钥；退出后再打开，AI 就用不了了。点「存进钥匙串」记住它。", systemImage: "exclamationmark.triangle.fill").font(.callout).foregroundStyle(Look.orange).fixedSize(horizontal: false, vertical: true) }
                LabeledContent("模型列表") {
                    HStack {
                        if m.loadingModels { ProgressView().controlSize(.small); Text("正在获取…").foregroundStyle(.secondary) }
                        else if let n = m.modelsNote { Text(n).foregroundStyle(Look.orange) }
                        else if !m.models.isEmpty { Text("已获取 \(m.models.count) 个").foregroundStyle(.secondary) }
                        else { Text(m.hasKey || c.provider == "local" ? "还没有获取" : "填好密钥后自动获取").foregroundStyle(.secondary) }
                        Button("刷新") { Task { await m.loadModels(c) } }.disabled(m.loadingModels || !c.enabled || address != c.baseUrl)
                    }
                }
                ModelPicker(title: "归类模型", hint: "认目录、解释文件。选便宜、快的就够", pick: $c.modelSmall)
                ModelPicker(title: "对话与规划模型", hint: "综合分析、出方案、复核。选能力强的", pick: $c.modelBig)
                HStack {
                    Button(testing ? "正在测试…" : "测试接口") { test() }.disabled(testing || !c.enabled || address != c.baseUrl)
                    if m.cfg.caps.testedAt == 0 && !testing && c.enabled { Text("改过设置后要测试通过，AI 才能用").font(.callout).foregroundStyle(Look.orange) }
                    Spacer()
                    if m.cfg.caps.testedAt > 0 && !testing { Label(m.cfg.caps.ok ? "\(Fmt.ago(m.cfg.caps.testedAt))测试通过" : "测试没有通过", systemImage: m.cfg.caps.ok ? "checkmark.circle.fill" : "xmark.circle.fill").foregroundStyle(m.cfg.caps.ok ? Look.green : Look.red) }
                }
                if testing || !m.cfg.caps.steps.isEmpty { TestSteps(steps: testing ? live : m.cfg.caps.steps, busy: testing) }
            }.disabled(testing)
            Section {
                Picker("发送范围", selection: $c.send) { Text("不发送").tag("none"); Text("仅元数据").tag("meta"); Text("含配置摘要").tag("config") }
                Toggle("每次发送前先给我看", isOn: $c.preview)
                TextField("每月用量上限（token，0 为不限）", value: $c.monthlyTokens, format: .number.grouping(.never))
                if let u = m.usage { LabeledContent("本月已用", value: "\(u.input + u.output) token，\(u.calls) 次请求") }
                Button("查看请求日志") { showLog = true }
            } header: { Text("隐私和用量") } footer: { Text("元数据指目录名、大小、修改时间和十几个条目名。项目名、工作树名和用户名会先换成占位符，文件内容不会发送。「含配置摘要」会多发 package.json 里的说明和脚本名。如果接口是第三方中转，对方能看到发出去的内容。") }
            Section {
                Stepper("保留 \(c.chatDays) 天", value: $c.chatDays, in: 1...365)
                Button("清空对话记录", role: .destructive) { wipe = true }.disabled(m.chat.isEmpty || m.thinking)
            } header: { Text("AI 助手的对话记录") } footer: { Text("对话只保存在这台 Mac 上，不上传，里面没有 API 密钥。超过保留天数的会自动删除。重新打开腾盘后还能看到之前的回答，但旧回答里的跳转按钮不再作数，需要重新提问。") }
            Section("扫描") {
                LabeledContent("完全磁盘访问权限") { HStack { Text(m.ov?.fda ?? m.hello?.fda ?? false ? "已授予" : "没有授予").foregroundStyle(.secondary); Link("打开系统设置", destination: URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")!) } }
                Toggle("读取桌面、文稿和下载", isOn: .init(get: { m.personal }, set: { m.personal = $0 }))
            }
            Section("外观") { Picker("界面外观", selection: $look) { Text("跟随系统").tag("auto"); Text("浅色").tag("light"); Text("深色").tag("dark") } }
            Section("你教的规则") {
                if let r = rules?.learned, !r.isEmpty { ForEach(r) { x in HStack { VStack(alignment: .leading) { Text(x.name).font(.callout.monospaced()); Text(x.why).font(.caption).foregroundStyle(.secondary) }; Spacer(); Button("忘记") { Task { _ = await m.attempt { try await m.engine!.run("forget", ["rule": x.id]) }; await loadRules() } } } }; Button("在访达中显示规则文件") { reveal(rules!.file) } } else { Text("还没有。在「AI 助手」里确认过的目录会记在这里。").foregroundStyle(.secondary) }
                Text("另有 \(rules?.builtin.count ?? 0) 条内置规则").foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped).frame(maxWidth: 760).frame(maxWidth: .infinity)
        .onAppear { c = m.cfg; address = c.baseUrl }.task { await loadRules(); if m.needModels(c) { await m.loadModels(c) } }
        .onChange(of: c.enabled) { _, on in if on && m.needModels(c) { Task { await m.loadModels(c) } } }
        .onChange(of: c) { _, v in if v != m.cfg { save(v) } }
        .sheet(isPresented: $showLog) { LogSheet() }
        .confirmationDialog("清空全部对话记录？", isPresented: $wipe) { Button("清空", role: .destructive) { Task { await m.clearChat() } }; Button("取消", role: .cancel) {} } message: { Text("只删除这台 Mac 上保存的对话，不影响扫描结果和清理记录。") }
    }
    private func loadRules() async { rules = await m.attempt { try await m.engine!.call("rules") } }
    /// 边改边存；地址还没填完时先不打扰
    @State private var saver: Task<Void, Never>?
    private func save(_ v: LLMConfig) { saver?.cancel(); saver = Task { try? await Task.sleep(for: .milliseconds(700)); if !Task.isCancelled { await store(v) } } }
    @discardableResult private func store(_ v: LLMConfig) async -> Bool { guard let r: LLMConfig = await m.attempt({ try await m.engine!.call("config_set", ["config": try Engine.object(v)]) }) else { return false }; m.cfg = r; c.caps = r.caps; m.pruneChat(); return true }
    private func keepKey() { Task { if await m.attempt({ try await m.engine!.run("key_keep") }) != nil { await m.loadConfig(); m.say("密钥已存进钥匙串") } } }
    private func saveKey() { let k = key; key = ""; Task { if await m.attempt({ try await m.engine!.run("key_set", ["key": k]) }) != nil { await m.loadConfig(); m.say("密钥已存进钥匙串"); if c.enabled { await m.loadModels(c) } } } }
    /// 地址要按回车或点按钮才生效：边打边连会把密钥发到没写完的地址去
    private func useAddress() { let a = address.trimmingCharacters(in: .whitespaces); address = a; guard a != c.baseUrl else { return }; c.baseUrl = a; Task { saver?.cancel(); if await store(c) { await m.loadModels(c) } } }
    private func swapProvider(_ p: String) {
        guard p != c.provider else { return }
        let std = ["anthropic": "https://api.anthropic.com", "openai": "https://api.openai.com", "local": "http://localhost:11434/v1"]
        var n = c
        n.provider = p
        // 原来是默认地址，或者在本机和联网之间换，才跟着换地址；同一个中转站换格式时地址不动
        let moved = std.values.contains(c.baseUrl) || p == "local" || c.provider == "local"
        if moved { n.baseUrl = std[p]! }
        (c, address) = (n, n.baseUrl)
        // 换了地址就等用户自己点刷新，不把原来的密钥自动发给另一家
        if !moved || p == "local" { Task { await m.loadModels(n) } } else { m.holdModels(n) }
    }
    private func test() {
        (testing, live) = (true, [])
        Task { saver?.cancel(); if await store(c) { _ = await m.testAPI { s in withAnimation(.smooth) { live.append(s) } }; c.caps = m.cfg.caps }; withAnimation(.smooth) { testing = false } }
    }
}

struct LogSheet: View {
    @Environment(AppModel.self) private var m
    @Environment(\.dismiss) private var dismiss
    @State private var v: [LogRow] = []
    @State private var sel: Int?
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack { Text("请求日志").font(.system(size: 17, weight: .semibold)); Text("只存在这台 Mac 上").foregroundStyle(.secondary); Spacer(); Button("清空日志") { Task { _ = await m.attempt { try await m.engine!.run("ai_log_clear") }; v = [] } }.disabled(v.isEmpty); Button("完成") { dismiss() }.keyboardShortcut(.defaultAction) }
            HSplitView {
                List(v, selection: $sel) { r in VStack(alignment: .leading) { Text("\(r.label) · \(r.status)"); Text("\(Fmt.date(r.at)) · \(r.model)").font(.caption).foregroundStyle(.secondary) }.tag(r.id) }.frame(minWidth: 220)
                ScrollView { if let r = v.first(where: { $0.id == sel }) { VStack(alignment: .leading, spacing: 10) { Text("输入 \(r.input)，输出 \(r.output) token").foregroundStyle(.secondary); Text("发出去的").bold(); Text(r.sent); Text("收到的").bold(); Text(r.got) }.font(.callout.monospaced()).textSelection(.enabled).padding(12).frame(maxWidth: .infinity, alignment: .leading) } else { Text("选一条看内容").foregroundStyle(.secondary).padding(40) } }.frame(minWidth: 420)
            }
        }.padding(20).frame(width: 820, height: 560)
        .task {
            guard let a = await m.attempt({ try await m.engine!.raw("ai_log") }) as? [[String: Any]] else { return }
            v = a.enumerated().map { i, x in
                let s = (try? JSONSerialization.data(withJSONObject: x["sent"] ?? [:], options: [.prettyPrinted, .withoutEscapingSlashes])).flatMap { String(data: $0, encoding: .utf8) } ?? ""
                let calls = (x["calls"] as? [Any]).flatMap { $0.isEmpty ? nil : try? JSONSerialization.data(withJSONObject: $0, options: [.prettyPrinted]) }.flatMap { String(data: $0, encoding: .utf8) } ?? ""
                return LogRow(id: i, at: x["at"] as? Int ?? 0, label: x["label"] as? String ?? "", model: x["model"] as? String ?? "", status: x["error"] == nil ? "完成" : "失败", sent: s, got: (x["error"] as? String ?? x["got"] as? String ?? "") + calls, input: x["input"] as? Int ?? 0, output: x["output"] as? Int ?? 0)
            }
        }
    }
}

struct PreviewSheet: View {
    @Environment(AppModel.self) private var m
    let p: AIPreview
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("要发出去的内容 · \(p.label)").font(.system(size: 17, weight: .semibold))
            Text("发到 \(m.cfg.baseUrl)。项目名和用户名已经换成占位符。").foregroundStyle(.secondary)
            ScrollView { Text(p.body).font(.callout.monospaced()).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding(12) }.background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))
            HStack { Spacer(); Button("不发送") { m.answerPreview(false) }.keyboardShortcut(.cancelAction); Button("发送") { m.answerPreview(true) }.buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction) }.controlSize(.large)
        }.padding(20).frame(width: 640, height: 520).interactiveDismissDisabled()
    }
}
