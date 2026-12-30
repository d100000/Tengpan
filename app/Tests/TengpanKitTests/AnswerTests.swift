import Foundation
import Testing
@testable import TengpanKit

private func item(_ id: String, free: UInt64 = 5_000_000_000, tier: String = "safe") -> Item {
    let j = #"{"id":"\#(id)","group":"g","group_name":"缓存","name":"\#(id)","path":"/tmp/\#(id)","category":"cache","tier":"\#(tier)","stage":1,"action_label":"删除","immediate":true,"occ":\#(free),"occ_full":\#(free),"free":\#(free),"files":3,"why":"w","back":"b","warn":[],"is_dir":true,"learned":false}"#
    return try! Engine.decoder().decode(Item.self, from: Data(j.utf8))
}
private func receipt(_ id: String, _ state: String) -> Receipt {
    let j = #"{"id":"\#(id)","by":"你","at":1,"entries":[{"id":"e","name":"n","path":"/p","action_label":"a","back":"b","note":"","occ":1,"free":1,"files":1,"state":"\#(state)"}],"freed":0,"in_trash":1,"avail_before":0,"avail_after":0,"secs":0.1}"#
    return try! Engine.decoder().decode(Receipt.self, from: Data(j.utf8))
}
private let plan = Plan(text: "", overall: "", items: [PlanItem(id: "a", reason: "r", verdict: "同意", review: "", on: true), PlanItem(id: "b", reason: "r", verdict: "同意", review: "", on: true), PlanItem(id: "c", reason: "r", verdict: "同意", review: "", on: false)], free: 10, reviewed: true)
/// 一条带方案的回答：a、b 可安全清理，c 需确认
private func sample() -> Answer {
    Answer(at: 100, scanAt: 50, question: "腾点空间", summary: "可以腾出 ⟦10.0 GB⟧，**放心**清。", blocks: [AnswerBlock(kind: "points", lines: ["**缓存**会自动重建。"]), AnswerBlock(kind: "plan", plan: plan)],
        actions: [AnswerAction(id: "a1", kind: "go_clean", label: "去清理这 2 项，可腾出 10.0 GB", page: "clean", jump: true, primary: true, ids: ["a", "b"]),
                  AnswerAction(id: "a2", kind: "go_confirm", label: "去核对这 1 项", page: "clean", jump: true, risky: true, ids: ["c"]),
                  AnswerAction(id: "a3", kind: "go_empty", label: "去清理记录里处理", page: "history", target: "r1", jump: true, risky: true),
                  AnswerAction(id: "a4", kind: "rescan", label: "重新扫描")],
        risks: [AnswerRisk(code: "R02", level: 3, text: "「c」可能有你自己的文件或登录信息，清理前请先打开看一眼。", tpl: "{names}可能有你自己的文件或登录信息，清理前请先打开看一眼。", objs: [RiskObj(id: "c", name: "c")]),
                AnswerRisk(code: "R01", level: 3, text: "清空后不能放回，共 1 项、1 KB。"),
                AnswerRisk(code: "R07", level: 2, text: "这 2 项清掉后，用到时要重新下载或重新构建。", tpl: "这 {n} 项清掉后，用到时要重新下载或重新构建。", objs: [RiskObj(id: "a", name: "a"), RiskObj(id: "b", name: "b")]),
                AnswerRisk(code: "R11", level: 2, text: "复核对 1 项有异议，已取消勾选。", tpl: "复核对 {n} 项有异议，已取消勾选。", objs: [RiskObj(id: "b", name: "b")]),
                AnswerRisk(code: "R13", level: 1, text: "数字来自 10:00 的扫描，之后磁盘可能有变化。")],
        items: [ItemSnap(id: "a", name: "a", occ: 5_000_000_000, free: 5_000_000_000), ItemSnap(id: "b", name: "b", occ: 5_000_000_000, free: 5_000_000_000), ItemSnap(id: "c", name: "c", occ: 5_000_000_000, free: 5_000_000_000)])
}
private func live(_ ids: [String] = ["a", "b", "c"], at: Int? = 50, scanning: Bool = false, cleaning: Bool = false, receipts: [Receipt] = [receipt("r1", "in_trash")]) -> Live {
    Live(scanAt: at, items: ids.map { item($0, tier: $0 == "c" ? "confirm" : "safe") }, receipts: receipts, scanning: scanning, cleaning: cleaning)
}

@Suite struct 回答里的按钮 {
    @Test func 风险区出来之前不能点() {
        let a = sample()
        #expect(a.lastStage == 3)
        #expect(!a.canAct(stage: 0) && !a.canAct(stage: 2) && a.canAct(stage: 3))
        #expect(Answer(at: 1, summary: "只有结论").canAct(stage: 1) && !Answer(at: 1, summary: "只有结论").canAct(stage: 0))
    }
    @Test func 五种状态() {
        var a = sample()
        let go = a.actions[0]
        #expect(a.state(go, live()) == .ready)
        #expect(a.state(go, live(scanning: true)) == .busy("正在扫描，完成后可用"))
        #expect(a.state(go, live(cleaning: true)) == .busy("正在清理，完成后可用"))
        a.went = ["a1"]
        #expect(a.state(go, live()) == .went, "去过了还能再去")
        a.results = [ActResult(id: "a1", text: "已在智能清理页清理 2 项，腾出 10.0 GB")]
        #expect(a.state(go, live()) == .done("已在智能清理页清理 2 项，腾出 10.0 GB"))
        #expect(a.state(a.actions[1], live()) == .ready, "一个按钮完成不影响别的")
    }
    @Test func 数据变了就失效() {
        let a = sample(), go = a.actions[0]
        #expect(a.state(go, live(["c"])) == .stale("这几项已经清理过"), "引用的清理项都清掉了")
        #expect(a.state(go, live(["a", "c"])) == .ready, "没重新扫描、还剩一项时仍然可用")
        #expect(a.state(go, live(["a", "c"], at: 60)) == .stale("重新扫描后，引用的清理项有变化"), "重新扫描后少了一项")
        #expect(a.state(go, live(at: 60)) == .ready, "重新扫描后没变化，按钮还作数")
        let grown = Live(scanAt: 60, items: [item("a", free: 9_000_000_000), item("b")])
        #expect(a.state(go, grown) == .stale("重新扫描后，引用的清理项有变化"), "大小明显变了")
        #expect(a.state(go, live(at: nil)) == .stale("现在没有扫描结果"))
        #expect(a.state(a.actions[2], live()) == .ready)
        #expect(a.state(a.actions[2], live(receipts: [receipt("r1", "emptied")])) == .stale("这次清理的内容已经不在废纸篓里"))
        #expect(a.state(a.actions[2], live(receipts: [])) == .stale("这次清理的内容已经不在废纸篓里"))
        #expect(a.outdated(live(["c"])) && !a.outdated(live()))
    }
    @Test func 重新打开后旧的跳转按钮不作数() {
        var a = sample()
        a.restored = true
        for x in a.actions where x.jump { if case .stale = a.state(x, live()) {} else { Issue.record("\(x.kind) 应该失效") } }
        #expect(a.state(a.actions[3], live()) == .ready, "就地完成的还能用")
        #expect(a.outdated(live()))
    }
    @Test func 只有可安全清理的能在对话里勾() {
        var a = sample()
        #expect(a.togglable == ["a", "b"])
        #expect(a.nowPicked(live()) == ["a", "b"], "默认是引擎给的勾选")
        a.picked = ["a", "c", "zzz"]
        #expect(a.nowPicked(live()) == ["a"], "「需确认」的和不存在的勾不上")
        #expect(a.nowPicked(live(["b", "c"])) == [], "清掉的不算")
    }
    @Test func 对话里发不出会改动磁盘的命令() throws {
        #expect(ChatRules.allowed.isDisjoint(with: ChatRules.changing))
        for c in ["clean", "empty", "put_back", "trash_picked", "organize_apply", "auto_run", "auto_save", "auto_delete", "key_set", "config_set"] { #expect(throws: EngineError.self) { try ChatRules.check(c) } }
        try ChatRules.check("ai_answer")
        // 对话页的代码里也不出现这些出口：执行只在各自的页面上
        let dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appending(path: "../../Sources/Tengpan")
        let page = try String(contentsOf: dir.appending(path: "Assistant.swift"), encoding: .utf8)
        for bad in ["m.clean(", "m.trash(", "m.empty(", "m.putBack(", "m.runAuto(", "m.saveAuto(", "organize_apply", "trash_picked", "confirmClean", "engine!", "m.engine"] { #expect(!page.contains(bad), "对话页不该出现 \(bad)") }
        let model = try String(contentsOf: dir.appending(path: "AppModel.swift"), encoding: .utf8)
        let from = try #require(model.range(of: "// MARK: AI 助手的对话")), to = try #require(model.range(of: "func explain(_ path: String)"))
        let chat = String(model[from.lowerBound..<to.lowerBound])
        for bad in ["engine.call(\"clean\"", "await clean(", "await trash(", "await empty(", "await putBack(", "saveAuto(", "runAuto(", "confirmClean = true"] { #expect(!chat.contains(bad), "对话逻辑不该出现 \(bad)") }
        #expect(chat.contains("try ChatRules.check(cmd)"))
    }
}

@Suite struct 回答里的风险 {
    @Test func 取消勾选后风险跟着变() {
        let a = sample()
        let all = a.risks(picked: ["a", "b"])
        #expect(all.count == 5 && all.first { $0.code == "R07" }?.text == "这 2 项清掉后，用到时要重新下载或重新构建。")
        let one = a.risks(picked: ["a"])
        #expect(one.first { $0.code == "R07" }?.text == "这 1 项清掉后，用到时要重新下载或重新构建。")
        let none = a.risks(picked: [])
        #expect(!none.contains { $0.code == "R07" }, "对象都取消了，这条就不显示")
        #expect(none.contains { $0.code == "R02" } && none.contains { $0.code == "R13" }, "不随勾选变的照常显示")
        #expect(none.first { $0.code == "R11" }?.objs.count == 1, "复核的异议不因为没勾就消失")
    }
    @Test func 放回之后不再提清空的风险() {
        var a = sample()
        #expect(a.risks(picked: ["a", "b"], live: live()).contains { $0.code == "R01" })
        let back = live(receipts: [receipt("r1", "put_back")])
        #expect(!a.risks(picked: ["a", "b"], live: back).contains { $0.code == "R01" }, "内容已经放回，清空这件事做不了了")
        #expect(a.risks(picked: ["a", "b"], live: back).count == 4, "别的风险不受影响")
        a.restored = true
        #expect(a.risks(picked: ["a", "b"], live: back).contains { $0.code == "R01" }, "重新打开后的旧回答原样保留")
    }
    @Test func 带到页面上的风险() {
        let a = sample()
        #expect(a.risks(for: a.actions[0], picked: ["a", "b"]).map(\.code) == ["R07", "R11", "R13"], "指向别的清理项的不带过去")
        #expect(a.risks(for: a.actions[1], picked: ["a", "b"]).map(\.code) == ["R02", "R13"], "高风险在前")
        #expect(a.risks(for: a.actions[2], picked: []).map(\.code) == ["R01"])
        #expect(a.risks(for: a.actions[3], picked: []).isEmpty)
    }
    @Test func 模板和引擎填法一致() {
        let o = (1...4).map { RiskObj(id: "\($0)", name: "项\($0)") }
        #expect(Answer.fill("{names}，共 {n} 项", Array(o.prefix(1))) == "「项1」，共 1 项")
        #expect(Answer.fill("{names}", Array(o.prefix(2))) == "「项1」「项2」")
        #expect(Answer.fill("{names}", o) == "「项1」「项2」等 4 个")
        #expect(Answer.fill("这 {n} 项：{names}", []) == "这 0 项：")
    }
    @Test func 没有风险就没有风险区() {
        #expect(Answer(at: 1, summary: "x").risks(picked: []).isEmpty)
        #expect(!Answer(at: 1, summary: "x").plainText(picked: []) { _ in nil }.contains("风险提示"))
    }
}

@Suite struct 回答的文字 {
    @Test func 加粗和强调() {
        #expect(Answer.runs("可以腾出 ⟦10.0 GB⟧，**放心**清。") == [TextRun(text: "可以腾出 ", bold: false, accent: false), TextRun(text: "10.0 GB", bold: false, accent: true), TextRun(text: "，", bold: false, accent: false), TextRun(text: "放心", bold: true, accent: false), TextRun(text: "清。", bold: false, accent: false)])
        #expect(Answer.plain("a **b** ⟦c⟧") == "a b c")
        #expect(Answer.runs("") == [])
    }
    @Test func 复制成纯文本带着风险() {
        let t = sample().plainText(picked: ["a"]) { $0 == "a" ? "Go 构建缓存" : nil }
        #expect(t.hasPrefix("可以腾出 10.0 GB，放心清。"))
        #expect(t.contains("· 缓存会自动重建。") && t.contains("☑ Go 构建缓存：r") && t.contains("☐ b：r"))
        #expect(t.contains("风险提示\n· 「c」可能有你自己的文件") && t.contains("这 1 项清掉后"))
        #expect(!t.contains("**") && !t.contains("⟦"))
    }
    @Test func 读得懂引擎给的回答并能存回去() throws {
        let j = #"{"at":10,"scan_at":9,"question":"q","summary":"s","degraded":false,"items":[{"id":"a","name":"n","occ":2,"free":1}],"risks":[{"code":"R15","level":1,"text":"t","tpl":"","objs":[],"by":"规则"}],"blocks":[{"kind":"table","lines":[],"ids":[],"head":["h"],"rows":[["c"]],"stats":[],"steps":[],"plan":null,"guesses":[]},{"kind":"steps","lines":[],"ids":[],"head":[],"rows":[],"stats":[],"steps":[{"text":"去看看","page":"map"}],"plan":null,"guesses":[]}],"actions":[{"id":"a1","kind":"go_big","label":"去看大文件","page":"big","target":"","name":"","next":"n","jump":true,"risky":false,"primary":true,"dup":false,"ids":[],"query":{"kinds":["视频"],"name_contains":[],"min_mb":100.0,"max_mb":0.0,"within_days":0.0,"older_than_days":0.0},"auto":null,"unclear":[]}]}"#
        var a = try Engine.decoder().decode(Answer.self, from: Data(j.utf8))
        #expect(a.scanAt == 9 && a.actions[0].query?.minMb == 100 && a.blocks[1].steps[0].page == "map" && a.went == nil)
        (a.went, a.picked) = (["a1"], ["a"])
        // 存进对话记录再读回来，一个字段都不丢
        let o = try Engine.object(ChatRecord(id: "m1", at: 10, role: "answer", answer: a))
        let back = try Engine.decoder().decode(ChatRecord.self, from: JSONSerialization.data(withJSONObject: o))
        #expect(back.answer == a)
        let load = try Engine.decoder().decode(ChatLoad.self, from: JSONSerialization.data(withJSONObject: ["days": 15, "messages": [o, ["id": "坏的"], ["id": "m2", "at": 3, "role": "me", "text": "你好"]]]))
        #expect(load.messages.compactMap(\.value).map(\.id) == ["m1", "m2"], "有一条读不懂不影响其余的")
    }
}

/// 真的启动引擎：对话记录存取、没有扫描和没配 AI 时的回答。
@Suite struct 对话记录 {
    static let bin = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appending(path: "../../../engine/target/release/tengpan").standardizedFileURL
    @Test(.enabled(if: FileManager.default.isExecutableFile(atPath: bin.path))) func 存在本机并按天数过期() async throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appending(path: "tengpan-chat-\(UUID().uuidString)")
        defer { try? fm.removeItem(at: root) }
        try fm.createDirectory(at: root.appending(path: "Library/Caches/com.demo.tool"), withIntermediateDirectories: true)
        var env = ProcessInfo.processInfo.environment
        env["TENGPAN_ROOT"] = root.path
        let now = Int(Date().timeIntervalSince1970)
        var a = sample()
        a.at = now
        do {
            let e = try Engine(binary: Self.bin, environment: env)
            defer { e.stop() }
            let h: Hello = try await e.call("hello")
            #expect(h.sandbox && h.config.chatDays == 15)
            try await e.run("chat_put", ["msg": try Engine.object(ChatRecord(id: "old", at: now - 16 * 86400, role: "me", text: "很久以前"))])
            try await e.run("chat_put", ["msg": try Engine.object(ChatRecord(id: "q", at: now, role: "me", text: "腾点空间"))])
            try await e.run("chat_put", ["msg": try Engine.object(ChatRecord(id: "r", at: now, role: "answer", answer: a))])
            await #expect(throws: EngineError.self) { let _: Answer = try await e.call("ai_answer", ["kind": "ask", "goal": "x"]) }
        }
        // 重新启动引擎，等于重新打开应用
        let e = try Engine(binary: Self.bin, environment: env)
        defer { e.stop() }
        let v: ChatLoad = try await e.call("chat_load")
        let got = v.messages.compactMap(\.value)
        #expect(v.days == 15 && got.map(\.id) == ["q", "r"], "超过 15 天的不在了")
        #expect(got[1].answer == a, "回答原样读回")
        try await e.run("chat_clear")
        let none: ChatLoad = try await e.call("chat_load")
        #expect(none.messages.isEmpty)
    }
}
