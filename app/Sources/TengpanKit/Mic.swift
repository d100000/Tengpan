import Foundation

/// 系统音频服务列出来的一个设备。
public struct MicDevice: Equatable, Identifiable, Sendable {
    public let id: UInt32
    public let name, maker: String
    /// builtin 机身、usb、bluetooth 蓝牙、virtual 虚拟、aggregate 聚合、phone 用 iPhone 当麦克风、unknown 说不清、other 其它外接（雷雳、HDMI 等）
    public let kind: String
    /// 输入、输出的通道数；输入是 0 就不是麦克风
    public let inputs, outputs: Int
    public var isDefault: Bool
    /// 输入音量 0…1；设备不让读就是 nil
    public var volume: Double?
    public var muted: Bool
    public init(id: UInt32, name: String, maker: String = "", kind: String, inputs: Int, outputs: Int = 0, isDefault: Bool = false, volume: Double? = nil, muted: Bool = false) {
        (self.id, self.name, self.maker, self.kind, self.inputs, self.outputs, self.isDefault, self.volume, self.muted) = (id, name, maker, kind, inputs, outputs, isDefault, volume, muted)
    }
    /// 接在这台 Mac 上的外部设备
    public var external: Bool { ["usb", "bluetooth", "other"].contains(kind) }
    public var kindName: String { ["builtin": "机身自带", "usb": "USB", "bluetooth": "蓝牙", "virtual": "虚拟设备", "aggregate": "聚合设备", "phone": "iPhone", "unknown": "其它"][kind] ?? "外接" }
}

/// USB 这一层看到的一个设备，和音频服务认没认到它无关。
public struct UsbDevice: Equatable, Sendable {
    public let name: String
    /// 带音频功能
    public let audio: Bool
    public let hub: Bool
    public init(name: String, audio: Bool = false, hub: Bool = false) { (self.name, self.audio, self.hub) = (name, audio, hub) }
}

/// 排查用到的全部事实，都是只读拿到的。
public struct MicFacts: Equatable, Sendable {
    public var devices: [MicDevice]
    public var usb: [UsbDevice]
    /// 音频服务 coreaudiod 在不在运行
    public var daemonUp: Bool
    /// 它的进程号，用来判断重启有没有生效
    public var daemonPid: Int32
    public init(devices: [MicDevice] = [], usb: [UsbDevice] = [], daemonUp: Bool = true, daemonPid: Int32 = 0) { (self.devices, self.usb, self.daemonUp, self.daemonPid) = (devices, usb, daemonUp, daemonPid) }
    public var mics: [MicDevice] { devices.filter { $0.inputs > 0 } }
}

/// 一个可以点的修复动作。动作只由用户点，页面不替用户执行。
public enum MicFix: Equatable, Sendable {
    /// 把这个设备设成默认输入
    case use(UInt32, String)
    case unmute(UInt32, String)
    /// 把输入音量调到七成
    case louder(UInt32, String)
    /// 重启音频服务，要管理员密码，会打断所有声音。likely 表示这一步多半能解决问题
    case restart(likely: Bool)
    case soundSettings, privacy
}

/// 一层的检查结果。
public struct MicCheck: Equatable, Identifiable, Sendable {
    public let id: String
    public let name: String
    /// 0 正常、1 提醒、2 问题出在这里
    public let level: Int
    public let text: String
}

public struct MicReport: Equatable, Sendable {
    /// ok 正常、unused 认到了但没在用、quiet 静音或音量太低、stuck 连上了但音频服务没列出来、absent 系统没发现、down 音频服务没在运行
    public let state: String
    public let title, detail: String
    /// 从接口到系统输入，一层一层往上
    public let checks: [MicCheck]
    /// 按推荐顺序
    public let fixes: [MicFix]
    /// 要用户自己动手的步骤
    public let steps: [String]
}

public enum MicDoctor {
    static func same(_ a: String, _ b: String) -> Bool {
        let (x, y) = (a.lowercased().filter { !$0.isWhitespace }, b.lowercased().filter { !$0.isWhitespace })
        return !x.isEmpty && !y.isEmpty && (x.contains(y) || y.contains(x))
    }
    static func names(_ v: [String]) -> String { v.map { "「\($0)」" }.joined() }

    /// 判断卡在哪一层，给出对应的修法。不改任何东西。
    public static func diagnose(_ f: MicFacts) -> MicReport {
        let mics = f.mics, ext = mics.filter(\.external), cur = mics.first(where: \.isDefault)
        let plugged = f.usb.filter { !$0.hub }, usbAudio = plugged.filter(\.audio), hubs = f.usb.filter(\.hub).count
        let seen = f.devices.filter { $0.kind == "usb" }
        // USB 上有音频设备，音频服务里却找不到它
        let lost = seen.count >= usbAudio.count ? [] : usbAudio.filter { u in !seen.contains { same($0.name, u.name) } }
        // 认到了，但它只有输出（USB 音箱、解码器）
        let mute = usbAudio.filter { u in !lost.contains(u) && !ext.contains { same($0.name, u.name) } && seen.contains { same($0.name, u.name) && $0.inputs == 0 } }

        let link: MicCheck = {
            if !usbAudio.isEmpty { return MicCheck(id: "link", name: "接口", level: 0, text: "USB 上看到了带音频功能的设备：\(names(usbAudio.map(\.name)))。") }
            if !ext.isEmpty { return MicCheck(id: "link", name: "接口", level: 0, text: "外接的输入设备已经连上：\(names(ext.map(\.name)))。") }
            let what = plugged.isEmpty ? (hubs > 0 ? "USB 上只有集线器（扩展坞），上面没有接着任何设备。" : "USB 上没有接着任何设备。") : "USB 上接着\(names(plugged.map(\.name)))，都没有音频功能。"
            return MicCheck(id: "link", name: "接口", level: 2, text: what + "系统在这一层就没有看到麦克风。")
        }()
        let service: MicCheck = !f.daemonUp ? MicCheck(id: "service", name: "音频服务", level: 2, text: "系统的音频服务没有在运行，所有声音设备都用不了。")
            : !lost.isEmpty ? MicCheck(id: "service", name: "音频服务", level: 2, text: "\(names(lost.map(\.name)))已经连上，音频服务却没有把它列出来。")
            : MicCheck(id: "service", name: "音频服务", level: 0, text: "正在运行，列出了 \(f.devices.count) 个声音设备。")
        let input: MicCheck = {
            guard let c = cur else { return MicCheck(id: "input", name: "系统输入", level: mics.isEmpty ? 2 : 1, text: mics.isEmpty ? "系统里一个输入设备都没有。" : "系统没有选定默认的输入设备。") }
            let what = "现在用的输入是「\(c.name)」（\(c.kindName)）"
            if c.kind == "virtual" { return MicCheck(id: "input", name: "系统输入", level: 1, text: what + "。它是软件虚拟出来的，转发别处的声音，不是接在这台 Mac 上的麦克风。") }
            if c.muted { return MicCheck(id: "input", name: "系统输入", level: 2, text: what + "，它被静音了。") }
            if let v = c.volume, v < 0.1 { return MicCheck(id: "input", name: "系统输入", level: 2, text: what + "，输入音量只有 \(Int((v * 100).rounded()))%。") }
            return MicCheck(id: "input", name: "系统输入", level: 0, text: what + "。")
        }()
        let checks = [link, service, input]
        let replug = "把麦克风拔下来，等 5 秒再插上。这个页面每两秒自动刷新一次，系统认到了会立刻显示在这里。"

        if !f.daemonUp {
            return MicReport(state: "down", title: "系统的音频服务没有在运行", detail: "它不运行时，麦克风、扬声器都不会出现。重启它一般就能恢复。", checks: checks, fixes: [.restart(likely: true)], steps: [])
        }
        if !lost.isEmpty {
            return MicReport(state: "stuck", title: "\(names(lost.map(\.name)))连上了，但系统没有把它当成声音设备", detail: "接口这一层是通的，卡在音频服务。重启音频服务让它重新认一遍设备，多半能解决。", checks: checks, fixes: [.restart(likely: true), .soundSettings], steps: [replug + "先试这一步，不用输密码。"])
        }
        if ext.isEmpty {
            var steps = [replug]
            if hubs > 0 { steps.append("现在有集线器或扩展坞。把麦克风直接插到 Mac 机身的接口上试一次：集线器供电不足或接触不良时，设备不会出现。") }
            steps.append("换一根线、换一个接口再试。有条件的话把麦克风插到另一台电脑上，确认它本身是好的。")
            if !mics.contains(where: { $0.kind == "builtin" }) { steps.append("如果麦克风插的是 3.5 mm 耳机孔：系统里现在没有机身自带的输入设备，耳机孔上的麦克风没有被识别成输入。可以改用 USB 麦克风或 USB 声卡。") }
            steps.append("如果是蓝牙耳机的麦克风：先在系统设置的「蓝牙」里确认它已经连接。")
            var detail = "问题出在连接这一层，不在声音设置里。" + (mute.isEmpty ? "" : "\(names(mute.map(\.name)))系统认到了，但它只有输出，没有麦克风。")
            if let c = cur, c.kind == "virtual" { detail += "现在的默认输入「\(c.name)」是虚拟设备，不是接在这台 Mac 上的麦克风。" }
            return MicReport(state: "absent", title: "系统没有发现外接麦克风", detail: detail, checks: checks, fixes: [.restart(likely: false), .soundSettings], steps: steps)
        }
        guard let c = cur, c.external else {
            return MicReport(state: "unused", title: "系统已经认到\(names(ext.map(\.name)))，只是现在用的不是它", detail: cur.map { "现在的输入是「\($0.name)」。把外接麦克风设成默认输入就可以用了。" } ?? "系统还没有选定输入设备。把外接麦克风设成默认输入就可以用了。", checks: checks, fixes: ext.map { .use($0.id, $0.name) } + [.soundSettings], steps: [])
        }
        if c.muted { return MicReport(state: "quiet", title: "「\(c.name)」被静音了", detail: "系统认到了它，也在用它，只是输入被静音，所以收不到声音。", checks: checks, fixes: [.unmute(c.id, c.name), .soundSettings], steps: []) }
        if let v = c.volume, v < 0.1 { return MicReport(state: "quiet", title: "「\(c.name)」的输入音量太低", detail: "系统认到了它，也在用它，但输入音量只有 \(Int((v * 100).rounded()))%，基本收不到声音。", checks: checks, fixes: [.louder(c.id, c.name), .soundSettings], steps: []) }
        return MicReport(state: "ok", title: "「\(c.name)」在系统里是正常的", detail: "系统认到了它，正在用它，没有静音。可以在下面试一下有没有声音进来。如果只是某一个应用收不到声音，多半是它没有麦克风权限，或者它自己的设置里选了别的输入。", checks: checks, fixes: [.privacy, .soundSettings], steps: [])
    }

    /// 重启音频服务之后，和重启前比一比，给一句结论。
    public static func after(before: MicFacts, now: MicFacts) -> String {
        let old = Set(before.mics.map(\.name)), new = now.mics.filter { !old.contains($0.name) }
        if !now.daemonUp { return "音频服务没有重新起来。重启这台 Mac 可以恢复。" }
        if now.daemonPid == before.daemonPid && before.daemonUp { return "音频服务没有被重启（可能是取消了，或者系统没有允许）。" }
        if !new.isEmpty { return "音频服务已重启，新出现了输入设备\(names(new.map(\.name)))。" }
        return now.mics.contains(where: \.external) ? "音频服务已重启，输入设备和重启前一样。" : "音频服务已重启，还是没有看到外接麦克风。问题不在音频服务，在连接这一层：请按上面的步骤检查线、接口和麦克风本身。"
    }
}
