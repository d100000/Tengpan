import Foundation

public enum Tier: String, Codable, Sendable { case safe, confirm }

public struct Item: Codable, Identifiable, Hashable, Sendable {
    public var id, group, groupName, name, path, category: String
    public var tier: Tier
    public var stage: Int
    public var actionLabel: String
    public var immediate: Bool
    public var occ, occFull, free, files: UInt64
    public var why, back: String
    public var freeNote, project, block: String?
    public var idleDays: Int?
    public var warn: [String]
    public var isDir, learned: Bool

    /// 零代价 1、可重建 2、需确认 3
    public var level: Int { tier == .confirm ? 3 : stage }
    /// 占用和可腾出差得多，要特别标出来
    public var title: String { name == groupName ? name : "\(groupName) · \(name)" }
    public var hasGap: Bool { free * 10 < occ * 9 && occ - free > 20_000_000 }
    /// 清掉多少由工具自己决定
    public var unknownFree: Bool { free == 0 && freeNote != nil && !hasGap || actionLabel.contains("prune") }
}

public struct Unread: Codable, Hashable, Sendable { public var path, why: String }
public struct Project: Codable, Identifiable, Hashable, Sendable {
    public var name, path: String
    public var size, free, occ: UInt64
    public var idleDays: Int
    public var items: [String]
    public var id: String { path }
}
public struct UnknownDir: Codable, Hashable, Identifiable, Sendable {
    public var path: String
    public var size: UInt64
    public var names: [String]
    public var id: String { path }
}
public struct Delta: Codable, Hashable, Sendable { public var name: String; public var changeGb: Double }
public struct Change: Codable, Hashable, Sendable {
    public var days, availableBeforeGb, availableNowGb: Double
    public var categories, groups: [Delta]
    public var json: [String: Any] {
        let d = { (v: [Delta]) in v.map { ["name": $0.name, "change_gb": $0.changeGb] as [String: Any] } }
        return ["days": days, "available_before_gb": availableBeforeGb, "available_now_gb": availableNowGb, "categories": d(categories), "groups": d(groups)]
    }
}
public struct Tiers: Codable, Hashable, Sendable { public var zero, rebuild, confirm: UInt64 }
public struct Frees: Codable, Hashable, Sendable { public var zero, rebuild, safe, confirm: UInt64 }
public struct Overview: Codable, Sendable {
    public var total, avail, used, entries, inTrash: UInt64
    public var at: Int
    public var secs: Double
    public var stopped, fda: Bool
    public var cats: [String: UInt64]
    public var tiers: Tiers
    public var free: Frees
    public var unread: [Unread]
    public var items: [Item]
    public var projects: [Project]
    public var unknown: [UnknownDir]
    public var change: Change?
}
public struct Volume: Codable, Sendable { public var total, avail, used: UInt64 }
public struct Estimate: Codable, Hashable, Sendable {
    public var free, occ, now, later, avail: UInt64
    public init(free: UInt64 = 0, occ: UInt64 = 0, now: UInt64 = 0, later: UInt64 = 0, avail: UInt64 = 0) {
        (self.free, self.occ, self.now, self.later, self.avail) = (free, occ, now, later, avail)
    }
}
public struct Check: Codable, Hashable, Sendable { public var id: String; public var why: String? }

public enum EntryState: String, Codable, Sendable {
    case started, freed, inTrash = "in_trash", moved, putBack = "put_back", emptied, skipped, failed
    public var label: String {
        switch self {
        case .started: "没有执行完"
        case .freed: "已释放"
        case .inTrash: "在废纸篓里"
        case .moved: "已移动"
        case .putBack: "已放回"
        case .emptied: "已清空"
        case .skipped: "已跳过"
        case .failed: "没有成功"
        }
    }
}
public struct Entry: Codable, Identifiable, Hashable, Sendable {
    public var id, name, path, actionLabel, back, note: String
    public var occ, free, files: UInt64
    public var state: EntryState
}
public struct Receipt: Codable, Identifiable, Hashable, Sendable {
    public var id, by: String
    public var at: Int
    public var entries: [Entry]
    public var freed, inTrash, availBefore, availAfter: UInt64
    public var secs: Double
    public var canPutBack: Bool { entries.contains { $0.state == .inTrash || $0.state == .moved } }
    public var canEmpty: Bool { entries.contains { $0.state == .inTrash } }
    public var skipped: [Entry] { entries.filter { $0.state == .skipped || $0.state == .failed } }
}

public struct MapNode: Codable, Hashable, Identifiable, Sendable {
    public var name, path: String
    public var size, free: UInt64
    public var newest: Int
    public var dir, more: Bool
    public var tier, cat, item: String?
    public var id: String { path.isEmpty ? "其他" : path }
}
public struct MapLevel: Codable, Hashable, Sendable { public var path: String; public var total: UInt64; public var nodes: [MapNode] }

public struct FileRow: Codable, Hashable, Identifiable, Sendable {
    public var path, name, kind: String
    public var size: UInt64
    public var mtime: Int
    public var id: String { path }
}
public struct DupGroup: Codable, Hashable, Identifiable, Sendable {
    public var size: UInt64
    public var files: [FileRow]
    public var keep: Int
    public var shared: [Bool]
    public var id: String { files.first?.path ?? "" }
}
public struct Leftover: Codable, Hashable, Sendable {
    public var path: String
    public var size: UInt64
    public init(from d: Decoder) throws {
        var c = try d.unkeyedContainer()
        path = try c.decode(String.self)
        size = try c.decode(UInt64.self)
    }
    public func encode(to e: Encoder) throws {
        var c = e.unkeyedContainer()
        try c.encode(path)
        try c.encode(size)
    }
}
public struct AppInfo: Codable, Hashable, Identifiable, Sendable {
    public var name, path, bundleId, version: String
    public var size: UInt64
    public var lastUsed: String?
    public var running, apple: Bool
    public var leftovers: [Leftover]
    public var id: String { path }
    public var leftoverSize: UInt64 { leftovers.reduce(0) { $0 + $1.size } }
}
public struct MoveRow: Codable, Hashable, Identifiable, Sendable {
    public var from, to, kind: String
    public var size: UInt64
    public var id: String { from }
}

public struct Caps: Codable, Hashable, Sendable {
    public var testedAt: Int
    public var ok, structured, tools: Bool
    public var steps: [TestStep]
}
public struct TestStep: Codable, Hashable, Identifiable, Sendable {
    public var title, state, text: String
    public var ms: Int
    public var id: String { title }
    public init(title: String, state: String, text: String, ms: Int) { (self.title, self.state, self.text, self.ms) = (title, state, text, ms) }
}
public struct LLMModel: Codable, Hashable, Identifiable, Sendable {
    public var id, name: String
    public var chat: Bool
    public init(id: String, name: String, chat: Bool) { (self.id, self.name, self.chat) = (id, name, chat) }
    /// 按厂商分组，常见的在前
    public static func grouped(_ v: [LLMModel]) -> [(String, [LLMModel])] {
        let known = [("Claude", ["claude"]), ("OpenAI", ["gpt", "chatgpt", "o1", "o3", "o4"]), ("Gemini", ["gemini", "gemma"]), ("DeepSeek", ["deepseek"]), ("通义千问", ["qwen", "qwq"]), ("Kimi", ["kimi", "moonshot"]), ("智谱", ["glm"]), ("豆包", ["doubao"]), ("Llama", ["llama"]), ("Mistral", ["mistral", "mixtral"]), ("Grok", ["grok"])]
        let vendor = { (id: String) -> String in
            let s = id.lowercased().split(separator: "/").last.map(String.init) ?? id
            return known.first { $0.1.contains { s.hasPrefix($0) } }?.0 ?? "其他"
        }
        let g = Dictionary(grouping: v) { vendor($0.id) }
        return (known.map(\.0) + ["其他"]).compactMap { k in g[k].map { (k, $0) } }
    }
}
public struct AdviceItem: Codable, Hashable, Identifiable, Sendable { public var id, verdict, reason: String }
public struct Advice: Codable, Hashable, Sendable {
    public var summary, first, keep, habit: String
    public var items: [AdviceItem]
    public var free, after: UInt64
    public var at: Int
    /// 当时没分析的、分析后新出现的、已经不在的、内容变了结论作废的
    public var skipped, fresh, gone, changed: Int
    public static let kinds = ["可以清", "先留着", "要你确认", "不能清", "没有结论"]
    public var go: [String] { items.filter { $0.verdict == "可以清" }.map(\.id) }
    /// 分析时间，以及从那以后列表变了多少
    public func since(now: Int = Int(Date().timeIntervalSince1970)) -> String {
        let d = [changed > 0 ? "\(changed) 项有变化" : nil, fresh > 0 ? "新增 \(fresh) 项" : nil, gone > 0 ? "\(gone) 项已不在列表里" : nil].compactMap { $0 }
        let old = now - at > 7 * 86400
        return Fmt.ago(at, now: now) + "分析" + (d.isEmpty ? "" : "，之后" + d.joined(separator: "、")) + (old || !d.isEmpty ? "，可以重新分析" : "")
    }
}
public struct LLMConfig: Codable, Hashable, Sendable {
    public var enabled: Bool
    public var provider, baseUrl, modelSmall, modelBig, send: String
    public var preview: Bool
    public var monthlyTokens: UInt64
    /// AI 助手的对话记录在本机保留几天
    public var chatDays: Int
    public var caps: Caps
    public static let off = LLMConfig(enabled: false, provider: "anthropic", baseUrl: "https://api.anthropic.com", modelSmall: "claude-haiku-5-5", modelBig: "claude-sonnet-5-6", send: "meta", preview: false, monthlyTokens: 2_000_000, chatDays: 15, caps: Caps(testedAt: 0, ok: false, structured: false, tools: false, steps: []))
}
public struct Usage: Codable, Hashable, Sendable { public var month: String; public var input, output, calls: UInt64 }
public struct ConfigReply: Codable, Sendable { public var config: LLMConfig; public var hasKey, keySaved: Bool; public var usage: Usage }
public struct Hello: Codable, Sendable {
    public var home, data: String
    public var sandbox, fda, hasKey: Bool
    public var total, avail, used: UInt64
    public var recovered: [String]
    public var config: LLMConfig
}

public struct PlanItem: Codable, Hashable, Identifiable, Sendable {
    public var id, reason, verdict, review: String
    public var on: Bool
}
public struct Plan: Codable, Hashable, Sendable {
    public var text, overall: String
    public var items: [PlanItem]
    public var free: UInt64
    public var reviewed: Bool
}
public struct Part: Codable, Hashable, Sendable { public var name, guess, deletable: String }
public struct Guess: Codable, Hashable, Identifiable, Sendable {
    public var path, whatItIs, category, tier, confidence: String
    public var size: UInt64
    public var sensitive: Bool
    public var parts: [Part]
    public var id: String { path }
}
public struct Guesses: Codable, Sendable { public var items: [Guess] }

public struct Auto: Codable, Hashable, Identifiable, Sendable {
    public var id, name, trigger: String
    public var weekday, hour: Int
    public var freeBelowGb, askAboveGb: Double
    public var scope: [String]
    public var action: String
    public var neverTouch: [String]
    public var enabled, dryRun: Bool
    public var lastRun: Int
    public var lastResult: String

    public init(name: String = "新规则") {
        (id, self.name, trigger, weekday, hour) = ("", name, "weekly", 5, 20)
        (freeBelowGb, askAboveGb, scope, action) = (30, 10, ["zero_cost"], "clean")
        (neverTouch, enabled, dryRun, lastRun, lastResult) = ([], true, true, 0, "")
    }
    public var when: String {
        let h = String(format: "%02d:00", hour)
        switch trigger {
        case "weekly": return "每周\(["", "一", "二", "三", "四", "五", "六", "日"][min(max(weekday, 0), 7)]) \(h)"
        case "daily": return "每天 \(h)"
        case "low_space": return "可用空间低于 \(Int(freeBelowGb)) GB 时"
        default: return "手动运行"
        }
    }
    public var what: String {
        let n = ["zero_cost": "零代价缓存", "rebuildable": "可重建的产物", "installers": "安装包残留"]
        let s = scope.compactMap { n[$0] }.joined(separator: "、")
        return ["clean": "清理", "report": "只报告", "remind": "提醒我"][action, default: ""] + " · " + s
    }
}
public struct AutoDraft: Codable, Sendable { public var auto: Auto; public var unclear: [String] }
public struct Decision: Codable, Hashable, Sendable { public var due: Bool; public var ids: [String]; public var free: UInt64; public var ask: Bool; public var why: String }
public struct AutoRun: Codable, Sendable { public var decision: Decision; public var result: String; public var dryRun, needsConfirm: Bool; public var receipt: Receipt? }

public struct FindQuery: Codable, Hashable, Sendable {
    public var kinds, nameContains: [String]
    public var minMb, maxMb, withinDays, olderThanDays: Double
    public var text: String {
        var v: [String] = []
        if !kinds.isEmpty { v.append(kinds.joined(separator: "、")) }
        if !nameContains.isEmpty { v.append("名字含「\(nameContains.joined(separator: "」或「"))」") }
        if minMb > 0 { v.append("大于 \(Fmt.size(UInt64(minMb * 1e6)))") }
        if maxMb > 0 { v.append("小于 \(Fmt.size(UInt64(maxMb * 1e6)))") }
        if withinDays > 0 { v.append("\(Int(withinDays)) 天内改过") }
        if olderThanDays > 0 { v.append("\(Int(olderThanDays)) 天以前") }
        return v.isEmpty ? "没有限定条件" : v.joined(separator: " · ")
    }
}
public struct FindReply: Codable, Sendable { public var query: FindQuery; public var files: [FileRow] }

public struct Rule: Codable, Hashable, Identifiable, Sendable {
    public var id, name, why, back, action: String
    public var tier: Tier
}
public struct RulesReply: Codable, Sendable { public var learned, builtin: [Rule]; public var file: String }
public struct LogRow: Identifiable, Hashable, Sendable {
    public let id: Int
    public let at: Int
    public let label, model, status, sent, got: String
    public let input, output: Int
    public init(id: Int, at: Int, label: String, model: String, status: String, sent: String, got: String, input: Int, output: Int) {
        (self.id, self.at, self.label, self.model, self.status) = (id, at, label, model, status)
        (self.sent, self.got, self.input, self.output) = (sent, got, input, output)
    }
}

public enum Fmt {
    public static func size(_ b: UInt64) -> String {
        let d = Double(b)
        if d >= 99_950_000 { return String(format: "%.1f GB", d / 1e9) }
        if d >= 1_000_000 { return String(format: "%.0f MB", d / 1e6) }
        return b == 0 ? "0" : String(format: "%.0f KB", max(d / 1e3, 1))
    }
    public static func gb(_ b: UInt64) -> String { String(format: "%.1f", Double(b) / 1e9) }
    public static func home(_ p: String, _ home: String) -> String { p == home ? "~" : p.hasPrefix(home + "/") ? "~" + p.dropFirst(home.count) : p }
    public static func ago(_ t: Int, now: Int = Int(Date().timeIntervalSince1970)) -> String {
        let s = max(now - t, 0)
        if t == 0 { return "未知" }
        if s < 60 { return "刚刚" }
        if s < 3600 { return "\(s / 60) 分钟前" }
        if s < 86400 { return "\(s / 3600) 小时前" }
        if s < 86400 * 60 { return "\(s / 86400) 天前" }
        return "\(s / 86400 / 30) 个月前"
    }
    public static func idle(_ d: Int) -> String { d == 0 ? "今天改过" : "\(d) 天没动" }
    public static func date(_ t: Int) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "zh_CN")
        f.dateFormat = "M月d日 HH:mm"
        return f.string(from: Date(timeIntervalSince1970: TimeInterval(t)))
    }
    public static func count(_ n: UInt64) -> String { n >= 10000 ? String(format: "%.1f 万", Double(n) / 1e4) : "\(n)" }
}
