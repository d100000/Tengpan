import CoreGraphics
import Foundation
import Testing
@testable import TengpanKit

@Suite struct 格式 {
    @Test func 大小() {
        #expect(Fmt.size(0) == "0")
        #expect(Fmt.size(500) == "1 KB")
        #expect(Fmt.size(85_000_000) == "85 MB")
        #expect(Fmt.size(99_950_000) == "0.1 GB")
        #expect(Fmt.size(26_660_000_000) == "26.7 GB")
    }
    @Test func 路径和时间() {
        #expect(Fmt.home("/Users/a/x", "/Users/a") == "~/x")
        #expect(Fmt.home("/Users/ab/x", "/Users/a") == "/Users/ab/x")
        #expect(Fmt.ago(100, now: 100 + 7200) == "2 小时前")
        #expect(Fmt.ago(0) == "未知")
    }
}

@Suite struct 方块地图 {
    @Test(arguments: [[5.0, 3, 2, 1], [100, 1, 1, 1, 0], Array(repeating: 1, count: 40), [7]])
    func 面积等于占比且不重叠(_ v: [Double]) {
        let r = CGRect(x: 10, y: 20, width: 600, height: 400)
        let out = Treemap.layout(v, in: r)
        let sum = v.reduce(0, +)
        for (a, b) in zip(v, out) {
            #expect(abs(Double(b.width * b.height) - a / sum * 240_000) < 1)
            if a > 0 { #expect(r.insetBy(dx: -0.01, dy: -0.01).contains(b)) }
        }
        for i in out.indices { for j in out.indices where i < j {
            let x = out[i].intersection(out[j])
            #expect(x.isNull || x.width * x.height < 0.01)
        } }
    }
    @Test func 空的不出错() {
        #expect(Treemap.layout([], in: .zero).isEmpty)
        #expect(Treemap.layout([0, 0], in: CGRect(x: 0, y: 0, width: 9, height: 9)) == [.zero, .zero])
    }
}

@Suite struct 清理动画 {
    let c = CGPoint(x: 400, y: 300)
    @Test func 粒子始终在范围内() {
        for i in 0..<300 { for t in stride(from: 0.0, to: 20, by: 0.37) {
            let d = Vortex.dust(i, t: t, center: c, outer: 300, core: 60, power: 1)
            let r = hypot(d.p.x - c.x, d.p.y - c.y)
            #expect(r.isFinite && r <= 301 && r >= 60 * 0.81 && (0...1).contains(d.alpha))
        } }
    }
    @Test func 清掉的落入中心_跳过的弹开() {
        let gone = Vortex.tile(2, of: 6, t: 9, done: 5, skipped: false, center: c, radius: 200)
        #expect(hypot(gone.p.x - c.x, gone.p.y - c.y) < 1 && gone.alpha == 0)
        let skip = Vortex.tile(2, of: 6, t: 9, done: 5, skipped: true, center: c, radius: 200)
        #expect(hypot(skip.p.x - c.x, skip.p.y - c.y) > 160 && skip.alpha > 0.3)
    }
    @Test func 坠落从原位开始不跳变() {
        let a = Vortex.tile(1, of: 5, t: 5, done: nil, skipped: false, center: c, radius: 200).p
        let b = Vortex.tile(1, of: 5, t: 5, done: 5, skipped: false, center: c, radius: 200).p
        #expect(hypot(a.x - b.x, a.y - b.y) < 6)
    }
    @Test func 火花会熄灭() { #expect((0..<200).allSatisfy { Vortex.spark($0, t: 2.1, center: c, reach: 300).alpha == 0 }) }
    @Test func 进度不超前于实际() {
        var p = Pace()
        p.advance(to: 0.1, dt: 10)
        #expect(p.shown == 0.1)
        p.advance(to: 1, dt: 0.24)
        #expect(abs(p.shown - 0.2) < 1e-9)
    }
}

@Suite struct 规则文案 {
    @Test func 时间和内容() {
        var a = Auto()
        #expect(a.when == "每周五 20:00" && a.what == "清理 · 零代价缓存")
        a.trigger = "low_space"
        #expect(a.when == "可用空间低于 30 GB 时")
    }
    @Test func 新规则默认试运行() { #expect(Auto().dryRun) }
}

/// 真的启动引擎，在临时目录里走一遍扫描、清理、放回。
@Suite struct 引擎通信 {
    static let bin = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appending(path: "../../../engine/target/release/tengpan").standardizedFileURL
    @Test(.enabled(if: FileManager.default.isExecutableFile(atPath: bin.path))) func 完整流程() async throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appending(path: "tengpan-swift-\(UUID().uuidString)")
        defer { try? fm.removeItem(at: root) }
        let nm = root.appending(path: "work/shop/node_modules/a")
        let cache = root.appending(path: "Library/Caches/com.demo.tool")
        for d in [nm, cache] { try fm.createDirectory(at: d, withIntermediateDirectories: true) }
        try Data("{}".utf8).write(to: root.appending(path: "work/shop/package.json"))
        try Data((0..<300_000).map { UInt8(truncatingIfNeeded: $0 &* 31) }).write(to: nm.appending(path: "x.js"))
        try Data((0..<200_000).map { UInt8(truncatingIfNeeded: $0 &* 17) }).write(to: cache.appending(path: "x"))
        var env = ProcessInfo.processInfo.environment
        env["TENGPAN_ROOT"] = root.path
        let e = try Engine(binary: Self.bin, environment: env)
        defer { e.stop() }
        let h: Hello = try await e.call("hello")
        #expect(h.sandbox)
        let o: Overview = try await e.call("scan")
        #expect(o.items.count == 2 && o.free.safe > 0)
        let ids = o.items.map(\.id)
        let est: Estimate = try await e.call("estimate", ["ids": ids])
        #expect(est.now > 0 && est.later > 0)
        let r: Receipt = try await e.call("clean", ["ids": ids])
        #expect(r.skipped.isEmpty && r.canPutBack && !fm.fileExists(atPath: nm.path))
        let b: Receipt = try await e.call("put_back", ["receipt": r.id])
        #expect(!b.canPutBack && fm.fileExists(atPath: cache.appending(path: "x").path))
        await #expect(throws: EngineError.self) { let _: Receipt = try await e.call("clean", ["ids": ["不存在"]]) }
        let autos: [Auto] = try await e.call("autos")
        #expect(autos.isEmpty)
        let saved: Auto = try await e.call("auto_save", ["auto": try Engine.object(Auto())])
        #expect(!saved.id.isEmpty && saved.dryRun)
        let none = try await e.call("ai_advice", as: Advice?.self)
        #expect(none == nil, "没分析过时是空，不是报错")
        let cfg: ConfigReply = try await e.call("config")
        #expect(!cfg.config.enabled)
        let m: MapLevel = try await e.call("map")
        #expect(!m.nodes.isEmpty)
    }
}

@Suite struct AIReplies {
    @Test func modelsAreGroupedByVendor() {
        let v = ["qwen3-max", "gpt-6", "claude-opus-5-6", "claude-haiku-5-5", "anthropic/claude-x", "o3-mini", "my-own"].map { LLMModel(id: $0, name: $0, chat: true) }
        let g = LLMModel.grouped(v)
        #expect(g.map(\.0) == ["Claude", "OpenAI", "通义千问", "其他"])
        #expect(g[0].1.count == 3 && g[1].1.count == 2)
        #expect(g.flatMap(\.1).count == v.count, "一个都不能漏")
    }
    @Test func adviceDecodesAndPicksOnlyClean() throws {
        let j = #"{"summary":"a","first":"b","keep":"c","habit":"d","items":[{"id":"x","verdict":"可以清","reason":"r"},{"id":"y","verdict":"不能清","reason":"r"}],"free":10,"after":60,"skipped":2,"at":1000,"fresh":3,"gone":0,"changed":1}"#
        let a = try JSONDecoder().decode(Advice.self, from: Data(j.utf8))
        #expect(a.go == ["x"] && a.after == 60)
        #expect(a.since(now: 1000 + 7200) == "2 小时前分析，之后1 项有变化、新增 3 项，可以重新分析")
    }
}
