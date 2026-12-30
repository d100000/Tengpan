import SwiftUI
import TengpanKit

enum Page: String, CaseIterable, Identifiable {
    case overview, assistant, clean, dev, map, big, organize, apps, mic, history, auto, settings
    var id: String { rawValue }
    var title: String {
        switch self {
        case .overview: "概览"
        case .assistant: "AI 助手"
        case .clean: "智能清理"
        case .dev: "开发者空间"
        case .map: "空间地图"
        case .big: "大文件"
        case .organize: "文件整理"
        case .apps: "应用"
        case .mic: "麦克风修复"
        case .history: "清理记录"
        case .auto: "自动化"
        case .settings: "设置"
        }
    }
    var icon: String {
        switch self {
        case .overview: "gauge.with.dots.needle.50percent"
        case .assistant: "sparkles"
        case .clean: "wand.and.sparkles"
        case .dev: "chevron.left.forwardslash.chevron.right"
        case .map: "square.grid.3x3.square"
        case .big: "doc.badge.ellipsis"
        case .organize: "folder"
        case .apps: "square.grid.2x2"
        case .mic: "mic.badge.xmark"
        case .history: "clock.arrow.circlepath"
        case .auto: "point.3.connected.trianglepath.dotted"
        case .settings: "gearshape"
        }
    }
}

struct ScanState { var phase = "scan"; var fraction = 0.0; var path = ""; var entries: UInt64 = 0; var bytes: UInt64 = 0; var moved = Date() }

/// 一次正在进行的清理，清理动画只看它。
@Observable final class Run {
    struct Piece: Identifiable { let id: String; let name, icon: String; let color: Color; let free: UInt64; var doneAt: Double?; var skipped = false; var part = 0.0 }
    enum Phase { case working, done, failed }
    let title: String
    let began = Date()
    var pieces: [Piece]
    var phase = Phase.working
    var receipt: Receipt?
    var error: String?
    let emptying: Bool
    init(title: String, pieces: [Piece], emptying: Bool = false) { (self.title, self.pieces, self.emptying) = (title, pieces, emptying) }
    /// 实际进度，按大小加权
    var real: Double {
        if phase == .done { return 1 }
        let w = pieces.map { max(Double($0.free), 1e7) }
        let s = w.reduce(0, +)
        return s == 0 ? 0 : min(zip(pieces, w).reduce(0) { $0 + ($1.0.doneAt != nil ? 1 : $1.0.part) * $1.1 } / s, 0.99)
    }
}

struct AIPreview: Identifiable { let id: UInt64; let label, body: String }
/// 对话里的一条。me：编号、时间、原话；work：查事实的步骤；answer：结构化回答；oops：出错，带着可以重试的问题
enum Msg: Identifiable {
    case me(String, Int, String), work(String, [String], Bool), answer(String, Answer), oops(String, Int, String, String?)
    var id: String { switch self { case .me(let i, _, _), .work(let i, _, _), .answer(let i, _), .oops(let i, _, _, _): i } }
    /// 要存到本机的样子；查事实的步骤不存
    var record: ChatRecord? {
        switch self {
        case .me(let i, let at, let s): ChatRecord(id: i, at: at, role: "me", text: s)
        case .answer(let i, let a): ChatRecord(id: i, at: a.at, role: "answer", answer: a)
        case .oops(let i, let at, let s, _): ChatRecord(id: i, at: at, role: "oops", text: s)
        case .work: nil
        }
    }
}

/// 从 AI 助手带到某个页面的引导：带了什么、下一步做什么、有哪些风险。它不替用户点任何执行按钮。
struct Guide: Equatable {
    let token = UUID()
    var page: Page
    /// 来自哪条回答的哪个按钮，执行完把结果写回去
    var msg, act, kind: String
    var lead, next: String
    var risks: [AnswerRisk] = []
    /// 要定位的清理项
    var ids: [String] = []
    /// 位置、应用路径或清理记录编号
    var target = ""
    var query: FindQuery?
    var dup = false
    var auto: Auto?
    var unclear: [String] = []
    /// 用户关掉了引导条；带过来的勾选还在，执行结果照样回到对话
    var hidden = false
}

@MainActor @Observable final class AppModel {
    var page = Page.overview
    var engine: Engine?
    var fatal: String?
    var hello: Hello?
    var ov: Overview?
    var scan: ScanState?
    var picked: Set<String> = []
    var est = Estimate()
    var run: Run?
    var receipts: [Receipt] = []
    var cfg = LLMConfig.off
    var hasKey = false
    /// 存在钥匙串里；没存但 hasKey 为真，说明是这次启动临时带入的
    var keySaved = false
    var usage: Usage?
    var preview: AIPreview?
    var toast: String?
    var chat: [Msg] = []
    var thinking = false
    var guide: Guide?
    /// 回到对话时要滚到的那条
    var focusMsg: String?
    /// 刚生成、还没逐块显示过的回答
    var freshAnswer: String?
    var models: [LLMModel] = []
    var modelsNote: String?
    var loadingModels = false
    /// 列表是从哪个接口取的，换了接口就要重新取
    @ObservationIgnored private var modelsFrom = ""
    var advice: Advice?
    var advising = false
    var autos: [Auto] = []
    var autoAsk: (Auto, Decision)?
    var confirmClean = false
    @ObservationIgnored @AppStorage("personal") var personal = false
    @ObservationIgnored private var estTask: Task<Void, Never>?

    var home: String { hello?.home ?? NSHomeDirectory() }
    var items: [Item] { ov?.items ?? [] }
    var aiOn: Bool { cfg.enabled }
    var aiReady: Bool { cfg.enabled && cfg.caps.ok && (hasKey || cfg.provider == "local") }
    func item(_ id: String) -> Item? { items.first { $0.id == id } }

    func start() async {
        guard engine == nil else { return }
        do {
            let env = ProcessInfo.processInfo.environment
            let bin = Bundle.main.bundleURL.appending(path: "Contents/Helpers/tengpan")
            let url = env["TENGPAN_ENGINE"].map { URL(fileURLWithPath: $0) } ?? bin
            let e = try Engine(binary: url)
            engine = e
            let h: Hello = try await e.call("hello")
            hello = h
            (cfg, hasKey) = (h.config, h.hasKey)
            if let r = h.recovered.first { say("上次清理被中断：\(r)") }
            await loadReceipts()
            await loadConfig()
            await loadChat()
            await rescan()
            Task { await autoLoop() }
        } catch { fatal = error.localizedDescription }
    }

    func say(_ s: String) {
        toast = s
        Task { try? await Task.sleep(for: .seconds(4)); if toast == s { withAnimation(.smooth) { toast = nil } } }
    }
    /// 出错就提示，不让任何一步静默失败
    func attempt<T>(_ f: () async throws -> T) async -> T? {
        do { return try await f() } catch { say(error.localizedDescription); return nil }
    }

    // MARK: 扫描
    func rescan(background: Bool = false) async {
        guard let engine, scan == nil, run == nil else { return }
        scan = ScanState()
        let o: Overview? = await attempt {
            try await engine.call("scan", ["personal": personal, "background": background]) { ev in
                let ph = ev.str("phase"), of = max(Double(ev.num("of")), 1)
                let st = ph == "scan"
                    ? ScanState(phase: ph, fraction: min(Double(ev.num("bytes")) / of, 1) * 0.55, path: ev.str("path"), entries: ev.num("entries"), bytes: ev.num("bytes"))
                    : ScanState(phase: ph, fraction: 0.55 + 0.45 * Double(ev.num("done")) / of, path: ev.str("path"))
                Task { @MainActor in if let old = self.scan { var st = st; if old.path == st.path, old.entries == st.entries, old.fraction == st.fraction { st.moved = old.moved }; self.scan = st } }
            }
        }
        // 先带回上次的 AI 分析（引擎会按这次扫描逐项核对），再一起显示
        let a = o == nil ? advice : await savedAdvice()
        withAnimation(.smooth(duration: 0.7)) { scan = nil; if let o { ov = o }; advice = a }
        if let o {
            // 默认只勾零代价的；之前的勾选里还在的保留
            let ids = Set(o.items.filter { $0.block == nil }.map(\.id))
            picked = picked.intersection(ids)
            if picked.isEmpty { picked = Set(o.items.filter { $0.level == 1 && $0.block == nil }.map(\.id)) }
            refreshEstimate()
        }
    }
    func cancelScan() { Task { try? await engine?.run("cancel") } }

    // MARK: 选择
    func toggle(_ i: Item) {
        guard i.block == nil else { return say("\(i.groupName)：\(i.block!)，不能清理") }
        withAnimation(.snappy) { if picked.remove(i.id) == nil { picked.insert(i.id) } }
        refreshEstimate()
    }
    func setPicked(_ s: Set<String>) { withAnimation(.snappy) { picked = s }; refreshEstimate() }
    func refreshEstimate() {
        estTask?.cancel()
        let ids = Array(picked)
        estTask = Task {
            try? await Task.sleep(for: .milliseconds(60))
            guard !Task.isCancelled, let e: Estimate = try? await engine?.call("estimate", ["ids": ids]), !Task.isCancelled else { return }
            withAnimation(.smooth(duration: 0.45)) { est = e }
        }
    }

    // MARK: 清理
    private func piece(_ i: Item) -> Run.Piece { .init(id: i.id, name: i.title, icon: Look.icon(i.category), color: Look.cat(i.category), free: i.free) }
    private func follow(_ r: Run) -> Engine.OnEvent {
        { ev in
            guard ev.kind == "item" else { return }
            let id = ev.str("item"), st = ev.str("state"), n = Double(ev.num("files")), of = max(Double(ev.num("of")), 1)
            Task { @MainActor in
                guard let k = r.pieces.firstIndex(where: { $0.id == id }) else { return }
                if st == "working" { r.pieces[k].part = min(n / of, 0.98) } else {
                    r.pieces[k].skipped = st == "skipped" || st == "failed"
                    r.pieces[k].doneAt = Date().timeIntervalSince(r.began)
                }
            }
        }
    }
    private func finish(_ r: Run, _ f: () async throws -> Receipt) async {
        do {
            let rec = try await f()
            for k in r.pieces.indices where r.pieces[k].doneAt == nil {
                r.pieces[k].skipped = rec.entries.first { $0.id == r.pieces[k].id }.map { $0.state == .skipped || $0.state == .failed } ?? false
                r.pieces[k].doneAt = Date().timeIntervalSince(r.began)
            }
            r.receipt = rec
            r.phase = .done
        } catch { (r.error, r.phase) = (error.localizedDescription, .failed) }
        await loadReceipts()
        if let v: Volume = try? await engine?.call("volume") {
            withAnimation(.smooth(duration: 0.8)) { ov?.avail = v.avail; ov?.used = v.used; ov?.inTrash = receipts.reduce(0) { $0 + $1.inTrash } }
        }
    }
    func clean(_ ids: [String], by: String = "你") async {
        guard let engine, run == nil else { return }
        let its = ids.compactMap(item)
        let r = Run(title: "正在清理 \(its.count) 项", pieces: its.map(piece))
        withAnimation(.smooth(duration: 0.5)) { run = r }
        await finish(r) { try await engine.call("clean", ["ids": ids, "by": by], on: follow(r)) }
        guard let rec = r.receipt else { return }
        let gone = Set(rec.entries.filter { $0.state == .freed || $0.state == .inTrash }.map(\.id))
        let a = await savedAdvice()
        withAnimation(.smooth) { ov?.items.removeAll { gone.contains($0.id) }; advice = a }
        picked.subtract(gone)
        refreshEstimate()
        if !gone.isEmpty { finishGuide(.clean, "已在智能清理页清理 \(gone.count) 项，腾出 \(Fmt.size(rec.freed))" + (rec.inTrash > 0 ? "，另有 \(Fmt.size(rec.inTrash)) 在废纸篓里" : "")) }
    }
    func trash(_ files: [(path: String, name: String, size: UInt64)], groups: [[String]] = [], icon: String = "doc.fill") async -> Bool {
        guard let engine, run == nil, !files.isEmpty else { return false }
        let r = Run(title: "正在移到废纸篓", pieces: files.map { .init(id: $0.path, name: $0.name, icon: icon, color: .blue, free: $0.size) })
        withAnimation(.smooth(duration: 0.5)) { run = r }
        await finish(r) { try await engine.call("trash_picked", ["paths": files.map(\.path), "groups": groups]) }
        if let rec = r.receipt, rec.entries.contains(where: { $0.state == .inTrash }) {
            finishGuide(.big, "已在大文件页把 \(rec.entries.filter { $0.state == .inTrash }.count) 个文件移到废纸篓，清空后腾出 \(Fmt.size(rec.inTrash))")
            finishGuide(.apps, "已在应用页卸载「\(files[0].name)」，已移到废纸篓，可以放回")
        }
        return r.receipt != nil
    }
    func empty(_ rec: Receipt) async {
        guard let engine, run == nil else { return }
        let r = Run(title: "正在清空", pieces: rec.entries.filter { $0.state == .inTrash }.map { .init(id: $0.id, name: $0.name, icon: "trash.fill", color: .orange, free: $0.free) }, emptying: true)
        withAnimation(.smooth(duration: 0.5)) { run = r }
        await finish(r) { try await engine.call("empty", ["receipt": rec.id], on: follow(r)) }
        if let done = r.receipt { finishGuide(.history, "已在清理记录页清空，腾出 \(Fmt.size(done.entries.filter { $0.state == .emptied }.reduce(0) { $0 + $1.free }))") }
    }
    func putBack(_ rec: Receipt) async {
        guard let engine, let r: Receipt = await attempt({ try await engine.call("put_back", ["receipt": rec.id]) }) else { return }
        await loadReceipts()
        let left = r.entries.filter { $0.state == .inTrash || $0.state == .moved }
        say(left.isEmpty ? "已放回原处，重新扫描后会再次列出" : "有 \(left.count) 项没能放回：\(left[0].note)")
        if left.isEmpty { finishGuide(.history, "已在清理记录页放回原处") }
        ov?.inTrash = receipts.reduce(0) { $0 + $1.inTrash }
    }
    func undoLast() { if let r = receipts.first(where: \.canPutBack) { Task { await putBack(r) } } }
    func loadReceipts() async { if let v: [Receipt] = try? await engine?.call("receipts") { withAnimation(.smooth) { receipts = v } } }

    // MARK: AI
    func loadConfig() async {
        guard let c: ConfigReply = try? await engine?.call("config") else { return }
        (cfg, hasKey, keySaved, usage) = (c.config, c.hasKey, c.keySaved, c.usage)
        pruneChat()
    }
    /// 保留天数改短之后，超出的对话马上不再显示；文件里的由引擎删
    func pruneChat() {
        let keep = Int(Date().timeIntervalSince1970) - cfg.chatDays * 86400
        if chat.contains(where: { ($0.record?.at ?? .max) < keep }) { withAnimation(.smooth) { chat.removeAll { ($0.record?.at ?? .max) < keep } } }
    }
    static func api(_ c: LLMConfig) -> String { c.provider + " " + c.baseUrl }
    func needModels(_ c: LLMConfig) -> Bool { c.enabled && (hasKey || c.provider == "local") && modelsFrom != Self.api(c) && !loadingModels }
    /// 换到另一家的地址后先不自动获取，免得把原来的密钥发过去
    func holdModels(_ c: LLMConfig) { (models, modelsNote, modelsFrom) = ([], "换了地址，确认密钥后点刷新", Self.api(c)) }
    func loadModels(_ c: LLMConfig) async {
        guard let engine, !loadingModels else { return }
        (loadingModels, modelsNote, modelsFrom) = (true, nil, Self.api(c))
        do { let v: [LLMModel] = try await engine.call("ai_models", ["config": try Engine.object(c)]); withAnimation(.smooth) { models = v } }
        catch { withAnimation(.smooth) { models = []; modelsNote = error.localizedDescription } }
        loadingModels = false
    }
    func testAPI(_ step: @escaping @MainActor (TestStep) -> Void) async -> Bool {
        let r: Caps? = await attempt {
            try await engine!.call("ai_test") { ev in
                guard ev.kind == "test_step", let d = ev["step"] as? [String: Any] else { return }
                let s = TestStep(title: d["title"] as? String ?? "", state: d["state"] as? String ?? "", text: d["text"] as? String ?? "", ms: d["ms"] as? Int ?? 0)
                Task { @MainActor in step(s) }
            }
        }
        await loadConfig()
        return r != nil
    }
    func analyze() async {
        guard !advising, let at = ov?.at else { return }
        withAnimation(.smooth) { advising = true }
        let a: Advice? = await attempt { try await ai("ai_analyze") }
        // 分析期间列表可能已经变了，这时按现在的列表重新核对
        let now = a == nil ? advice : ov?.at == at ? a : await savedAdvice()
        withAnimation(.smooth) { advising = false; advice = now }
    }
    /// 存在本机的上次分析，不联网
    private func savedAdvice() async -> Advice? { (try? await engine?.call("ai_advice", as: Advice?.self)) ?? nil }
    func takeAdvice() {
        guard let a = advice else { return }
        let ok = Set(items.filter { $0.block == nil }.map(\.id))
        withAnimation(.smooth) { setPicked(ok.intersection(a.go)) }
    }
    private func aiEvents(_ step: (@MainActor (String) -> Void)? = nil) -> Engine.OnEvent {
        { ev in
            Task { @MainActor in
                if ev.kind == "ai_preview" { self.preview = AIPreview(id: ev.num("ask"), label: ev.str("label"), body: ev.str("body")) }
                if ev.kind == "note" { self.say(ev.str("text")) }
                if ev.kind == "ai_step" { step?(ev.str("text")) }
            }
        }
    }
    func answerPreview(_ ok: Bool) {
        guard let p = preview else { return }
        preview = nil
        Task { try? await engine?.run("ai_reply", ["ask": p.id, "send": ok]) }
    }
    func ai<T: Decodable>(_ cmd: String, _ args: [String: Any] = [:]) async throws -> T {
        guard let engine else { throw EngineError("引擎没有在运行") }
        defer { Task { await loadConfig() } }
        return try await engine.call(cmd, args, on: aiEvents())
    }
    // MARK: AI 助手的对话
    private var now: Int { Int(Date().timeIntervalSince1970) }
    var live: Live { Live(scanAt: ov?.at, items: items, receipts: receipts, scanning: scan != nil, cleaning: run != nil) }
    /// 对话里发给引擎的命令都从这里走：只放行读、问和存对话记录，清理、清空、放回、整理一律到不了
    private func chatCall<T: Decodable>(_ cmd: String, _ args: [String: Any] = [:], on: Engine.OnEvent? = nil) async throws -> T {
        try ChatRules.check(cmd)
        guard let engine else { throw EngineError("引擎没有在运行") }
        return try await engine.call(cmd, args, on: on)
    }
    private func keep(_ x: Msg) {
        guard let r = x.record, let o = try? Engine.object(r) else { return }
        Task { do { let _: Bool? = try await chatCall("chat_put", ["msg": o]) } catch { say("这条对话没能保存到本机：\(error.localizedDescription)") } }
    }
    private func post(_ x: Msg) {
        // 回答直接加进去，不带入场动画：卡片自己会逐段淡入，带动画时页面定位到回答开头会算偏
        if case .answer = x { chat.append(x) } else { withAnimation(.smooth) { chat.append(x) } }
        keep(x)
    }
    func loadChat() async {
        guard let v: ChatLoad = try? await chatCall("chat_load") else { return }
        chat = v.messages.compactMap(\.value).compactMap { r in
            switch r.role {
            case "me": .me(r.id, r.at, r.text ?? "")
            // 重新打开后，旧回答里的跳转按钮不再作数
            case "answer": r.answer.map { var a = $0; a.restored = true; return .answer(r.id, a) }
            case "oops": .oops(r.id, r.at, r.text ?? "", nil)
            default: nil
            }
        }
    }
    func clearChat() async {
        guard !thinking, await attempt({ let r: Bool? = try await chatCall("chat_clear"); return r ?? true }) != nil else { return }
        withAnimation(.smooth) { chat = [] }
        guide = nil
    }
    /// 归类卡上的「记住：这个能清」：只写一条「需确认」规则，不动磁盘
    func learn(_ path: String, why: String) async -> Bool {
        guard await attempt({ let r: Rule = try await chatCall("learn", ["path": path, "why": why]); return r }) != nil else { return false }
        say("已写成规则，下次扫描会列在「需要你确认」里")
        return true
    }
    func answer(_ id: String) -> Answer? { for case .answer(id, let a) in chat { return a }; return nil }
    /// 改一条回答里界面记的状态（勾选、已前往、执行结果），并存回本机
    func update(_ id: String, _ f: (inout Answer) -> Void) {
        guard let k = chat.firstIndex(where: { $0.id == id }), case .answer(_, var a) = chat[k] else { return }
        f(&a)
        withAnimation(.smooth) { chat[k] = .answer(id, a) }
        keep(chat[k])
    }
    /// 问一次：查事实的步骤实时显示，回答生成完整后才出现
    private func converse(_ said: String, _ first: String?, _ retry: String?, _ args: [String: Any]) async {
        guard !thinking else { return }
        let w = UUID().uuidString
        thinking = true
        post(.me(UUID().uuidString, now, said))
        var steps = first.map { [$0] } ?? []
        withAnimation(.smooth) { chat.append(.work(w, steps, false)) }
        let put: @MainActor (Bool) -> Void = { done in
            if let k = self.chat.firstIndex(where: { $0.id == w }) { withAnimation(.smooth) { self.chat[k] = .work(w, steps, done) } }
        }
        do {
            let a: Answer = try await chatCall("ai_answer", args, on: aiEvents { s in if steps.last != s { steps.append(s); put(false) } })
            put(true)
            let id = UUID().uuidString
            freshAnswer = id
            post(.answer(id, a))
        } catch {
            put(true)
            post(.oops(UUID().uuidString, now, error.localizedDescription, retry))
        }
        thinking = false
        await loadConfig()
    }
    func ask(_ goal: String) async {
        let goal = goal.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !thinking, !goal.isEmpty else { return }
        // 没有扫描结果时不去问模型：只有结论和「开始扫描」
        guard ov != nil else {
            post(.me(UUID().uuidString, now, goal))
            let id = UUID().uuidString
            freshAnswer = id
            return post(.answer(id, Answer(at: now, question: goal, summary: "现在还没有扫描结果。先扫描一次，我才能根据这台 Mac 的实际情况回答。", actions: [AnswerAction(id: "a1", kind: "rescan", label: "开始扫描", primary: true)])))
        }
        await converse(goal, nil, goal, ["kind": "ask", "goal": goal])
    }
    func classify() async {
        await converse("看看那些规则库不认识的目录", "把 \(ov?.unknown.count ?? 0) 个目录的名字、大小和条目名脱敏后发给归类模型", nil, ["kind": "classify"])
    }
    /// 点了回答里的一个按钮。就地完成类在这里做完；跳转引导类只把用户带到页面，执行要在页面上确认
    func act(_ a: AnswerAction, in msg: String) {
        guard let ans = answer(msg) else { return }
        switch ans.state(a, live) {
        case .busy, .stale, .done: return
        case .ready, .went: break
        }
        switch a.kind {
        case "reveal": reveal(a.target)
        case "rescan":
            Task {
                await rescan()
                if let o = ov, o.at != ans.scanAt { update(msg) { $0.results = ($0.results ?? []) + [ActResult(id: a.id, text: "已重新扫描，现在可用 \(Fmt.size(o.avail))")] } }
            }
        case "explain": Task { await converse("「\(a.name)」是什么？", "把这个目录的名字、大小和条目名脱敏后发给模型", nil, ["kind": "explain", "path": a.target]) }
        case "classify": Task { await classify() }
        default: if a.jump { go(a, in: msg, ans) }
        }
    }
    private func go(_ a: AnswerAction, in msg: String, _ ans: Answer) {
        guard let pg = Page(rawValue: a.page) else { return }
        let on = ans.nowPicked(live)
        var g = Guide(page: pg, msg: msg, act: a.id, kind: a.kind, lead: "", next: a.next, risks: ans.risks(for: a, picked: on), ids: a.ids.filter { item($0) != nil }, target: a.target, query: a.query, dup: a.dup, auto: a.auto, unclear: a.unclear)
        switch a.kind {
        case "go_clean":
            // 带着勾选过去，但不点「清理」：那一步要用户自己确认
            let ids = on.filter { item($0)?.block == nil }
            setPicked(ids)
            g.lead = ids.isEmpty ? "没有替你勾选，请逐项核对" : "已为你勾选 \(ids.count) 项"
            if !ids.isEmpty { Task { if let e: Estimate = try? await chatCall("estimate", ["ids": Array(ids)]), guide?.token == g.token { guide?.lead = "已为你勾选 \(ids.count) 项，可腾出 \(Fmt.size(e.free))" } } }
        case "go_confirm": g.lead = "没有替你勾选，请逐项核对这 \(g.ids.count) 项"
        case "go_big": g.lead = a.dup ? "已打开重复文件" : a.query.map { "已按条件筛选：\($0.text)" } ?? "已打开大文件列表"
        case "go_organize": g.lead = "已列出整理方案"
        case "go_uninstall": g.lead = "已定位到「\(a.name)」"
        case "go_put_back": g.lead = "已定位到\(a.name)的清理记录"
        case "go_empty": g.lead = "已定位到\(a.name)的清理记录，没有替你选任何操作"
        case "go_auto": g.lead = a.auto == nil ? "请在这里写下你想要的规则" : "已把规则草稿填好，默认是试运行、未开启"
        default: g.lead = "已打开\(pg.title)"
        }
        update(msg) { if $0.went?.contains(a.id) != true { $0.went = ($0.went ?? []) + [a.id] } }
        withAnimation(.smooth) { guide = g; page = pg }
    }
    /// 在页面上执行完了：把结果写回那条回答的按钮上
    func finishGuide(_ pg: Page, _ text: String) {
        guard let g = guide, g.page == pg, page == pg else { return }
        update(g.msg) { $0.results = ($0.results ?? []).filter { $0.id != g.act } + [ActResult(id: g.act, text: text)] }
        withAnimation(.smooth) { guide = nil }
    }
    func backToChat() {
        focusMsg = guide?.msg
        withAnimation(.smooth) { page = .assistant }
    }
    func explain(_ path: String) async throws -> String { try await ai("ai_explain", ["path": path]) }

    // MARK: 自动化
    func loadAutos() async { if let a: [Auto] = try? await engine?.call("autos") { withAnimation(.smooth) { autos = a } } }
    func saveAuto(_ a: Auto) async -> Bool {
        guard let engine else { return false }
        let r: Auto? = await attempt { try await engine.call("auto_save", ["auto": try Engine.object(a)]) }
        await loadAutos()
        if let r { finishGuide(.auto, "已在自动化页保存规则「\(r.name)」" + (r.dryRun ? "，先试运行" : "")) }
        return r != nil
    }
    func runAuto(_ a: Auto, confirmed: Bool = false) async {
        guard let engine, scan == nil, run == nil else { return }
        guard let r: AutoRun = await attempt({ try await engine.call("auto_run", ["auto_id": a.id, "confirmed": confirmed]) }) else { return }
        await loadAutos()
        if r.needsConfirm { autoAsk = (a, r.decision) } else { say("\(a.name)：\(r.result)") }
        if r.receipt != nil { await loadReceipts(); await rescan() }
    }
    /// 应用开着时每分钟看一次有没有到点的规则
    private func autoLoop() async {
        await loadAutos()
        while !Task.isCancelled {
            try? await Task.sleep(for: .seconds(60))
            guard run == nil, scan == nil, let ids: [String] = try? await engine?.call("auto_due"), !ids.isEmpty else { continue }
            await rescan(background: true)
            for a in autos where ids.contains(a.id) { await runAuto(a) }
        }
    }
}
