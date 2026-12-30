import Foundation

// AI 助手的结构化回答。文字、按钮和风险都由引擎给出；这里只有显示用的判断，没有任何执行。

public struct AnswerStat: Codable, Hashable, Sendable { public var label, value: String }
public struct AnswerStep: Codable, Hashable, Sendable { public var text, page: String }
/// 内容块。kind：stats、points、table、items、steps、note、plan、guesses
public struct AnswerBlock: Codable, Hashable, Sendable {
    public var kind: String
    public var lines, ids, head: [String]
    public var rows: [[String]]
    public var stats: [AnswerStat]
    public var steps: [AnswerStep]
    public var plan: Plan?
    public var guesses: [Guess]
    public init(kind: String, lines: [String] = [], ids: [String] = [], head: [String] = [], rows: [[String]] = [], stats: [AnswerStat] = [], steps: [AnswerStep] = [], plan: Plan? = nil, guesses: [Guess] = []) {
        (self.kind, self.lines, self.ids, self.head, self.rows, self.stats, self.steps, self.plan, self.guesses) = (kind, lines, ids, head, rows, stats, steps, plan, guesses)
    }
}
public struct RiskObj: Codable, Hashable, Sendable {
    public var id, name: String
    public init(id: String, name: String) { (self.id, self.name) = (id, name) }
}
public struct AnswerRisk: Codable, Hashable, Identifiable, Sendable {
    public var code, text, tpl, by: String
    /// 3 高 2 中 1 低
    public var level: Int
    public var objs: [RiskObj]
    public var id: String { code + "\u{1f}" + text }
    public init(code: String, level: Int, text: String, tpl: String = "", objs: [RiskObj] = [], by: String = "规则") {
        (self.code, self.level, self.text, self.tpl, self.objs, self.by) = (code, level, text, tpl, objs, by)
    }
}
public struct AnswerAction: Codable, Hashable, Identifiable, Sendable {
    public var id, kind, label, page, target, name, next: String
    /// jump：跳转引导类，只把用户带到页面。risky：高风险，到页面后只定位，不预先勾选
    public var jump, risky, primary, dup: Bool
    public var ids, unclear: [String]
    public var query: FindQuery?
    public var auto: Auto?
    public init(id: String, kind: String, label: String, page: String = "", target: String = "", name: String = "", next: String = "", jump: Bool = false, risky: Bool = false, primary: Bool = false, dup: Bool = false, ids: [String] = [], unclear: [String] = [], query: FindQuery? = nil, auto: Auto? = nil) {
        (self.id, self.kind, self.label, self.page, self.target, self.name, self.next) = (id, kind, label, page, target, name, next)
        (self.jump, self.risky, self.primary, self.dup, self.ids, self.unclear, self.query, self.auto) = (jump, risky, primary, dup, ids, unclear, query, auto)
    }
}
/// 回答引用的清理项当时的样子
public struct ItemSnap: Codable, Hashable, Sendable {
    public var id, name: String
    public var occ, free: UInt64
    public init(id: String, name: String, occ: UInt64, free: UInt64) { (self.id, self.name, self.occ, self.free) = (id, name, occ, free) }
}
public struct ActResult: Codable, Hashable, Sendable {
    public var id, text: String
    public init(id: String, text: String) { (self.id, self.text) = (id, text) }
}

public struct Answer: Codable, Hashable, Sendable {
    public var at, scanAt: Int
    public var question, summary: String
    public var blocks: [AnswerBlock]
    public var actions: [AnswerAction]
    public var risks: [AnswerRisk]
    public var items: [ItemSnap]
    public var degraded: Bool
    // 下面是界面记的状态，引擎不给
    /// 点过的跳转按钮
    public var went: [String]?
    /// 在页面上执行完之后回到对话的一行结果
    public var results: [ActResult]?
    /// 方案里用户勾选的项；没动过就是引擎给的默认值
    public var picked: [String]?
    /// 重新打开应用后从本机记录里恢复的
    public var restored: Bool?
    public init(at: Int, scanAt: Int = 0, question: String = "", summary: String, blocks: [AnswerBlock] = [], actions: [AnswerAction] = [], risks: [AnswerRisk] = [], items: [ItemSnap] = [], degraded: Bool = false) {
        (self.at, self.scanAt, self.question, self.summary, self.blocks, self.actions, self.risks, self.items, self.degraded) = (at, scanAt, question, summary, blocks, actions, risks, items, degraded)
    }
}

/// 应用现在的状态，用来判断一条回答里的按钮还作不作数。
public struct Live: Sendable {
    public var scanAt: Int?
    public var items: [String: ItemSnap]
    public var receipts: [Receipt]
    public var scanning, cleaning: Bool
    public init(scanAt: Int?, items: [Item], receipts: [Receipt] = [], scanning: Bool = false, cleaning: Bool = false) {
        self.scanAt = scanAt
        self.items = Dictionary(items.map { ($0.id, ItemSnap(id: $0.id, name: $0.title, occ: $0.occ, free: $0.free)) }) { a, _ in a }
        (self.receipts, self.scanning, self.cleaning) = (receipts, scanning, cleaning)
    }
}

public enum ActState: Equatable, Sendable {
    /// 可用
    case ready
    /// 暂不可用，带原因
    case busy(String)
    /// 已前往，再点一次回到那个页面
    case went
    /// 已完成，文字是执行结果
    case done(String)
    /// 已失效，带原因
    case stale(String)
}

public struct TextRun: Equatable, Sendable {
    public var text: String
    public var bold, accent: Bool
}

extension Answer {
    public var plan: Plan? { blocks.lazy.compactMap(\.plan).first }
    /// 方案里能在对话中勾选的项：只有可安全清理的。「需确认」的要到页面上核对后自己勾
    public var togglable: Set<String> { Set(actions.first { $0.kind == "go_clean" }?.ids ?? []) }
    public var defaultPicked: [String] { (plan?.items ?? []).filter(\.on).map(\.id) }
    public func nowPicked(_ live: Live) -> Set<String> { Set(picked ?? defaultPicked).intersection(togglable).intersection(live.items.keys) }

    /// 内容块逐个出现：结论是第 0 步，之后每块一步，最后一步是操作区和风险区。
    public var lastStage: Int { blocks.count + 1 }
    /// 风险区显示出来之前，按钮不能点。
    public func canAct(stage: Int) -> Bool { stage >= lastStage }

    public func state(_ a: AnswerAction, _ live: Live) -> ActState {
        if let r = results?.first(where: { $0.id == a.id }) { return .done(r.text) }
        if a.jump && restored == true { return .stale("这是重新打开应用之前的回答，数据可能已经变了") }
        switch a.kind {
        case "go_put_back", "go_empty":
            let r = live.receipts.first { $0.id == a.target }
            if a.kind == "go_empty" ? r?.canEmpty != true : r?.canPutBack != true { return .stale(a.kind == "go_empty" ? "这次清理的内容已经不在废纸篓里" : "这次清理已经放回或清空") }
        default:
            if !a.ids.isEmpty {
                guard let at = live.scanAt else { return .stale("现在没有扫描结果") }
                let now = a.ids.compactMap { live.items[$0] }
                if now.isEmpty { return .stale(a.ids.count == 1 ? "这一项已经清理过" : "这几项已经清理过") }
                if at != scanAt && changed(a.ids, live) { return .stale("重新扫描后，引用的清理项有变化") }
            }
        }
        if a.kind != "go_page" && a.kind != "reveal" {
            if live.scanning { return .busy("正在扫描，完成后可用") }
            if live.cleaning { return .busy("正在清理，完成后可用") }
        }
        return went?.contains(a.id) == true ? .went : .ready
    }
    /// 重新扫描后，引用的清理项少了，或者大小明显变了。
    private func changed(_ ids: [String], _ live: Live) -> Bool {
        ids.contains { id in
            guard let was = items.first(where: { $0.id == id }) else { return false }
            guard let now = live.items[id] else { return true }
            let gap = now.free > was.free ? now.free - was.free : was.free - now.free
            return gap > max(was.free / 20, 10_000_000)
        }
    }
    /// 有按钮失效了：提示用户可以按最新数据重新回答
    public func outdated(_ live: Live) -> Bool {
        actions.contains { if case .stale = state($0, live) { true } else { false } }
    }

    /// 和引擎用的是同一套填法。
    public static func fill(_ tpl: String, _ objs: [RiskObj]) -> String {
        var ns: [String] = []
        for o in objs where !ns.contains(o.name) { ns.append(o.name) }
        let names = ns.count <= 2 ? ns.map { "「\($0)」" }.joined() : "「\(ns[0])」「\(ns[1])」等 \(ns.count) 个"
        return tpl.replacingOccurrences(of: "{n}", with: "\(objs.count)").replacingOccurrences(of: "{names}", with: names)
    }
    /// 按当前勾选显示的风险：取消勾选的项不再计入；一条风险的对象都取消了，这条就不显示。
    public func risks(picked: Set<String>) -> [AnswerRisk] {
        let can = togglable
        return risks.compactMap { r in
            guard r.code != "R11", r.objs.contains(where: { can.contains($0.id) }) else { return r }
            let left = r.objs.filter { !can.contains($0.id) || picked.contains($0.id) }
            if left.isEmpty { return nil }
            var x = r
            x.objs = left
            if !r.tpl.isEmpty { x.text = Answer.fill(r.tpl, left) }
            return x
        }
    }
    /// 回答卡片上显示的风险：按当前勾选算，再去掉已经不成立的。
    /// 现在只有一种：废纸篓里的内容已经放回或清空，「清空后不能放回」就不用再提。重新打开后的旧回答原样保留。
    public func risks(picked: Set<String>, live: Live) -> [AnswerRisk] {
        let rs = risks(picked: picked), empties = actions.filter { $0.kind == "go_empty" }
        guard restored != true, !empties.isEmpty, empties.allSatisfy({ if case .stale = state($0, live) { true } else { false } }) else { return rs }
        return rs.filter { $0.code != "R01" }
    }
    /// 跟着一个跳转按钮带到页面上的风险，高的在前。
    public func risks(for a: AnswerAction, picked: Set<String>) -> [AnswerRisk] {
        let codes: Set<String>
        switch a.kind {
        case "go_clean", "go_confirm": codes = ["R02", "R05", "R06", "R07", "R08", "R10", "R11", "R12", "R13", "R14", "AI"]
        case "go_empty": codes = ["R01"]
        case "go_auto": codes = ["R03"]
        case "go_uninstall": codes = ["R06", "R09"]
        case "go_big", "go_organize": codes = ["R13", "R14"]
        default: codes = []
        }
        let ids = Set(a.ids)
        return risks(picked: picked).filter { r in
            guard codes.contains(r.code) else { return false }
            // 指向别的清理项的风险不带过去
            let named = r.objs.filter { !$0.id.isEmpty }
            return ids.isEmpty || named.isEmpty || named.contains { ids.contains($0.id) }
        }.sorted { $0.level > $1.level }
    }

    /// 把一段文字拆成普通、加粗和强调三种。⟦⟧ 里是结论中最关键的数字。
    public static func runs(_ s: String) -> [TextRun] {
        var out: [TextRun] = [], cur = "", bold = false, accent = false
        func flush() { if !cur.isEmpty { out.append(TextRun(text: cur, bold: bold, accent: accent)); cur = "" } }
        var i = s.startIndex
        while i < s.endIndex {
            if s[i...].hasPrefix("**") { flush(); bold.toggle(); i = s.index(i, offsetBy: 2); continue }
            if s[i] == "⟦" { flush(); accent = true } else if s[i] == "⟧" { flush(); accent = false } else { cur.append(s[i]) }
            i = s.index(after: i)
        }
        flush()
        return out
    }
    public static func plain(_ s: String) -> String { runs(s).map(\.text).joined() }

    /// 复制整条回答用的纯文本，风险提示也带上。name 给出清理项现在的名字。
    public func plainText(picked: Set<String>, name: (String) -> String?) -> String {
        func title(_ id: String) -> String { name(id) ?? items.first { $0.id == id }?.name ?? "已经清理过的一项" }
        var v = [Answer.plain(summary)]
        for b in blocks {
            switch b.kind {
            case "stats": v.append(b.stats.map { "\($0.label)：\($0.value)" }.joined(separator: "　"))
            case "points": v.append(b.lines.map { "· " + Answer.plain($0) }.joined(separator: "\n"))
            case "table": v.append(([b.head] + b.rows).map { $0.map(Answer.plain).joined(separator: " | ") }.joined(separator: "\n"))
            case "items": v.append(b.ids.map { "· " + title($0) }.joined(separator: "\n"))
            case "steps": v.append(b.steps.enumerated().map { "\($0 + 1). " + Answer.plain($1.text) }.joined(separator: "\n"))
            case "note": v.append(b.lines.map(Answer.plain).joined(separator: "\n"))
            case "plan": v.append((b.plan?.items ?? []).map { "\(picked.contains($0.id) ? "☑" : "☐") \(title($0.id))" + ($0.reason.isEmpty ? "" : "：\($0.reason)") }.joined(separator: "\n"))
            case "guesses": v.append(b.guesses.map { "· \($0.path)：\($0.whatItIs)" }.joined(separator: "\n"))
            default: break
            }
        }
        let rs = risks(picked: picked)
        if !rs.isEmpty { v.append("风险提示\n" + rs.map { "· " + $0.text }.joined(separator: "\n")) }
        return v.filter { !$0.isEmpty }.joined(separator: "\n\n")
    }
}

/// 对话里的按钮能让引擎做什么。
public enum ChatRules {
    /// 只有读、问、记一条规则和存对话记录
    public static let allowed: Set<String> = ["ai_answer", "scan", "estimate", "learn", "chat_load", "chat_put", "chat_clear"]
    /// 会改动磁盘或开启自动执行的命令：只能在各自的页面上由用户确认后发出
    public static let changing: Set<String> = ["clean", "empty", "put_back", "trash_picked", "organize_apply", "auto_run", "auto_save", "auto_delete"]
    public static func check(_ cmd: String) throws {
        guard allowed.contains(cmd) else { throw EngineError("对话里不能执行「\(cmd)」，请到对应的页面上操作") }
    }
}

/// 存在本机的一条对话。role：me、answer、oops
public struct ChatRecord: Codable, Sendable {
    public var id, role: String
    public var at: Int
    public var text: String?
    public var answer: Answer?
    public init(id: String, at: Int, role: String, text: String? = nil, answer: Answer? = nil) { (self.id, self.at, self.role, self.text, self.answer) = (id, at, role, text, answer) }
}
/// 有一条读不懂不影响其余的
public struct Lossy<T: Decodable & Sendable>: Decodable, Sendable {
    public var value: T?
    public init(from d: Decoder) throws { value = try? T(from: d) }
}
public struct ChatLoad: Decodable, Sendable {
    public var days: Int
    public var messages: [Lossy<ChatRecord>]
}
