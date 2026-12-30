import Foundation

public struct EngineError: LocalizedError, Sendable {
    public let message: String
    public init(_ m: String) { message = m }
    public var errorDescription: String? { message }
}

public struct EngineEvent: Sendable {
    public let id: Int
    public let kind: String
    public let raw: Data
    public subscript(_ k: String) -> Any? { (try? JSONSerialization.jsonObject(with: raw) as? [String: Any])?[k] }
    public func str(_ k: String) -> String { self[k] as? String ?? "" }
    public func num(_ k: String) -> UInt64 { (self[k] as? NSNumber)?.uint64Value ?? 0 }
}

/// 和引擎进程通信。界面自己没有任何删除代码。
public final class Engine: @unchecked Sendable {
    public typealias OnEvent = @Sendable (EngineEvent) -> Void
    private let proc = Process()
    private let input = Pipe(), output = Pipe()
    private let lock = NSLock()
    private var next = 0
    private var waiting: [Int: CheckedContinuation<Data, Error>] = [:]
    private var events: [Int: OnEvent] = [:]
    private var buffer = Data()
    private var dead = false

    public init(binary: URL, environment: [String: String]? = nil) throws {
        signal(SIGPIPE, SIG_IGN)
        proc.executableURL = binary
        proc.arguments = ["serve"]
        if let environment { proc.environment = environment }
        proc.standardInput = input
        proc.standardOutput = output
        proc.standardError = FileHandle.nullDevice
        output.fileHandleForReading.readabilityHandler = { [weak self] h in
            let d = h.availableData
            if d.isEmpty { h.readabilityHandler = nil; self?.close() } else { self?.feed(d) }
        }
        try proc.run()
    }

    /// 关闭输入后引擎会自己收尾退出；正在清理时会先清完手上那一次。
    public func stop() { try? input.fileHandleForWriting.close() }

    private func close() {
        lock.lock()
        dead = true
        let w = waiting.values
        waiting = [:]
        events = [:]
        lock.unlock()
        w.forEach { $0.resume(throwing: EngineError("引擎已退出，请重新打开腾盘")) }
    }

    private func feed(_ d: Data) {
        lock.lock()
        buffer.append(d)
        var lines: [Data] = []
        while let i = buffer.firstIndex(of: 10) {
            lines.append(buffer.subdata(in: buffer.startIndex..<i))
            buffer.removeSubrange(buffer.startIndex...i)
        }
        lock.unlock()
        for l in lines {
            // 先只取信封，正文按需解码，避免大回复解析两遍
            guard let e = try? JSONDecoder().decode(Envelope.self, from: l) else { continue }
            if let k = e.ev {
                lock.lock(); let f = events[e.id]; lock.unlock()
                f?(EngineEvent(id: e.id, kind: k, raw: l))
            } else {
                lock.lock()
                let c = waiting.removeValue(forKey: e.id)
                events[e.id] = nil
                lock.unlock()
                if e.ok == true { c?.resume(returning: l) } else { c?.resume(throwing: EngineError(e.error ?? "引擎没有说明原因")) }
            }
        }
    }
    private struct Envelope: Decodable { var id: Int; var ev: String?; var ok: Bool?; var error: String? }
    private struct Reply<T: Decodable>: Decodable { var data: T }

    private func send(_ cmd: String, _ args: [String: Any], _ on: OnEvent?) async throws -> Data {
        try await withCheckedThrowingContinuation { c in
            lock.lock()
            next += 1
            let id = next
            var q = args
            q["cmd"] = cmd
            q["id"] = id
            guard !dead, let d = try? JSONSerialization.data(withJSONObject: q) else {
                lock.unlock()
                return c.resume(throwing: EngineError("引擎没有在运行"))
            }
            waiting[id] = c
            events[id] = on
            do { try input.fileHandleForWriting.write(contentsOf: d + [10]); lock.unlock() } catch {
                waiting[id] = nil
                lock.unlock()
                c.resume(throwing: EngineError("引擎没有在运行"))
            }
        }
    }

    public static func decoder() -> JSONDecoder {
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        return d
    }
    public static func object<T: Encodable>(_ v: T) throws -> Any {
        let e = JSONEncoder()
        e.keyEncodingStrategy = .convertToSnakeCase
        return try JSONSerialization.jsonObject(with: e.encode(v))
    }

    public func call<T: Decodable>(_ cmd: String, _ args: [String: Any] = [:], as: T.Type = T.self, on: OnEvent? = nil) async throws -> T {
        let d = try await send(cmd, args, on)
        do { return try Self.decoder().decode(Reply<T>.self, from: d).data } catch { throw EngineError("读不懂引擎的回复（\(cmd)）：\(error)") }
    }
    public func run(_ cmd: String, _ args: [String: Any] = [:]) async throws { _ = try await send(cmd, args, nil) }
    public func raw(_ cmd: String, _ args: [String: Any] = [:]) async throws -> Any {
        let o = try JSONSerialization.jsonObject(with: try await send(cmd, args, nil)) as? [String: Any]
        return o?["data"] ?? NSNull()
    }
}
