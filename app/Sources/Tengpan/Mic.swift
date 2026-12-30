import AVFoundation
import CoreAudio
import IOKit
import SwiftUI
import TengpanKit

/// 读声音设备、USB 设备和音频服务的状态，以及三个修复动作。读是只读的；动作只在用户点了按钮之后才调。
enum MicProbe {
    private static let sys = AudioObjectID(kAudioObjectSystemObject)
    private static func addr(_ s: AudioObjectPropertySelector, _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal, _ el: UInt32 = kAudioObjectPropertyElementMain) -> AudioObjectPropertyAddress { .init(mSelector: s, mScope: scope, mElement: el) }
    private static func value<T>(_ id: AudioObjectID, _ s: AudioObjectPropertySelector, _ zero: T, scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal, el: UInt32 = kAudioObjectPropertyElementMain) -> T? {
        var a = addr(s, scope, el), v = zero, n = UInt32(MemoryLayout<T>.size)
        guard AudioObjectHasProperty(id, &a) else { return nil }
        return withUnsafeMutablePointer(to: &v) { AudioObjectGetPropertyData(id, &a, 0, nil, &n, $0) } == noErr ? v : nil
    }
    private static func put<T>(_ id: AudioObjectID, _ s: AudioObjectPropertySelector, _ v: T, scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal, el: UInt32 = kAudioObjectPropertyElementMain) -> Bool {
        var a = addr(s, scope, el), v = v
        guard AudioObjectHasProperty(id, &a) else { return false }
        return withUnsafePointer(to: &v) { AudioObjectSetPropertyData(id, &a, 0, nil, UInt32(MemoryLayout<T>.size), $0) } == noErr
    }
    private static func text(_ id: AudioObjectID, _ s: AudioObjectPropertySelector) -> String {
        var a = addr(s), v: Unmanaged<CFString>?, n = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
        guard withUnsafeMutablePointer(to: &v, { AudioObjectGetPropertyData(id, &a, 0, nil, &n, $0) }) == noErr, let v else { return "" }
        return (v.takeRetainedValue() as String).trimmingCharacters(in: .whitespaces)
    }
    private static func channels(_ id: AudioObjectID, _ scope: AudioObjectPropertyScope) -> Int {
        var a = addr(kAudioDevicePropertyStreamConfiguration, scope), n: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(id, &a, 0, nil, &n) == noErr, n > 0 else { return 0 }
        let p = UnsafeMutableRawPointer.allocate(byteCount: Int(n), alignment: MemoryLayout<AudioBufferList>.alignment)
        defer { p.deallocate() }
        guard AudioObjectGetPropertyData(id, &a, 0, nil, &n, p) == noErr else { return 0 }
        return UnsafeMutableAudioBufferListPointer(p.assumingMemoryBound(to: AudioBufferList.self)).reduce(0) { $0 + Int($1.mNumberChannels) }
    }
    /// 输入音量在主声道上，或者在第一个声道上
    private static let volumeAt: [UInt32] = [kAudioObjectPropertyElementMain, 1]

    static func devices() -> [MicDevice] {
        var a = addr(kAudioHardwarePropertyDevices), n: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(sys, &a, 0, nil, &n) == noErr, n > 0 else { return [] }
        var ids = [AudioDeviceID](repeating: 0, count: Int(n) / MemoryLayout<AudioDeviceID>.size)
        guard AudioObjectGetPropertyData(sys, &a, 0, nil, &n, &ids) == noErr else { return [] }
        let cur = value(sys, kAudioHardwarePropertyDefaultInputDevice, AudioDeviceID(0)) ?? 0
        return ids.map { id in
            let kind = switch value(id, kAudioDevicePropertyTransportType, UInt32(0)) ?? 0 {
            case kAudioDeviceTransportTypeBuiltIn: "builtin"
            case kAudioDeviceTransportTypeUSB: "usb"
            case kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE: "bluetooth"
            case kAudioDeviceTransportTypeVirtual: "virtual"
            case kAudioDeviceTransportTypeAggregate: "aggregate"
            case kAudioDeviceTransportTypeContinuityCaptureWired, kAudioDeviceTransportTypeContinuityCaptureWireless: "phone"
            case kAudioDeviceTransportTypeUnknown: "unknown"
            default: "other"
            }
            let vol = volumeAt.lazy.compactMap { value(id, kAudioDevicePropertyVolumeScalar, Float32(0), scope: kAudioDevicePropertyScopeInput, el: $0) }.first
            return MicDevice(id: id, name: text(id, kAudioObjectPropertyName), maker: text(id, kAudioObjectPropertyManufacturer), kind: kind,
                             inputs: channels(id, kAudioDevicePropertyScopeInput), outputs: channels(id, kAudioDevicePropertyScopeOutput), isDefault: id == cur,
                             volume: vol.map(Double.init), muted: (value(id, kAudioDevicePropertyMute, UInt32(0), scope: kAudioDevicePropertyScopeInput) ?? 0) != 0)
        }
    }

    /// USB 这一层接着什么。带音频接口（接口类别 1）的算音频设备，和音频服务认没认到它无关。
    static func usb() -> [UsbDevice] {
        func each(_ cls: String, _ f: (io_object_t) -> Void) {
            var it: io_iterator_t = 0
            guard IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching(cls), &it) == KERN_SUCCESS else { return }
            defer { IOObjectRelease(it) }
            while case let o = IOIteratorNext(it), o != 0 { f(o); IOObjectRelease(o) }
        }
        func prop(_ o: io_object_t, _ k: String) -> Any? { IORegistryEntryCreateCFProperty(o, k as CFString, kCFAllocatorDefault, 0)?.takeRetainedValue() }
        func entry(_ o: io_object_t) -> UInt64 { var id: UInt64 = 0; IORegistryEntryGetRegistryEntryID(o, &id); return id }
        var audio = Set<UInt64>()
        each("IOUSBHostInterface") { i in
            guard (prop(i, "bInterfaceClass") as? Int) == 1 else { return }
            // 往上找到这个接口所属的设备
            var at = i, hold: [io_object_t] = []
            for _ in 0..<4 {
                var p: io_registry_entry_t = 0
                guard IORegistryEntryGetParentEntry(at, kIOServicePlane, &p) == KERN_SUCCESS else { break }
                hold.append(p); at = p
                if IOObjectConformsTo(p, "IOUSBHostDevice") != 0 { audio.insert(entry(p)); break }
            }
            hold.forEach { IOObjectRelease($0) }
        }
        var out: [UsbDevice] = []
        each("IOUSBHostDevice") { d in
            let name = ((prop(d, "USB Product Name") ?? prop(d, "kUSBProductString")) as? String)?.trimmingCharacters(in: .whitespaces) ?? ""
            out.append(UsbDevice(name: name.isEmpty ? "没有名字的 USB 设备" : name, audio: audio.contains(entry(d)), hub: (prop(d, "bDeviceClass") as? Int) == 9))
        }
        return out
    }

    private static func run(_ tool: String, _ args: [String]) -> (code: Int32, out: String, err: String) {
        let p = Process(), o = Pipe(), e = Pipe()
        (p.executableURL, p.arguments, p.standardOutput, p.standardError) = (URL(fileURLWithPath: tool), args, o, e)
        guard (try? p.run()) != nil else { return (-1, "", "启动不了 \(tool)") }
        let (a, b) = (o.fileHandleForReading.readDataToEndOfFile(), e.fileHandleForReading.readDataToEndOfFile())
        p.waitUntilExit()
        return (p.terminationStatus, String(decoding: a, as: UTF8.self), String(decoding: b, as: UTF8.self))
    }

    static func read() async -> MicFacts {
        await Task.detached {
            let pid = Int32(run("/usr/bin/pgrep", ["-x", "coreaudiod"]).out.split(separator: "\n").first.map(String.init) ?? "") ?? 0
            return MicFacts(devices: devices(), usb: usb(), daemonUp: pid > 0, daemonPid: pid)
        }.value
    }

    static func use(_ id: UInt32) -> Bool { put(sys, kAudioHardwarePropertyDefaultInputDevice, AudioDeviceID(id)) }
    static func unmute(_ id: UInt32) -> Bool { put(id, kAudioDevicePropertyMute, UInt32(0), scope: kAudioDevicePropertyScopeInput) }
    static func louder(_ id: UInt32) -> Bool { volumeAt.contains { put(id, kAudioDevicePropertyVolumeScalar, Float32(0.7), scope: kAudioDevicePropertyScopeInput, el: $0) } }

    /// 重启音频服务。密码由系统自己的窗口来问，腾盘看不到。结束进程后系统会自动把它拉起来，后面再补一次启动以防万一。
    static func restartAudio() async -> (cancelled: Bool, err: String) {
        let script = "do shell script \"/usr/bin/killall coreaudiod; /bin/sleep 1; /bin/launchctl kickstart system/com.apple.audio.coreaudiod; exit 0\" with prompt \"腾盘要重启系统的音频服务。所有声音会中断几秒。\" with administrator privileges"
        let r = await Task.detached { run("/usr/bin/osascript", ["-e", script]) }.value
        return (r.err.contains("-128"), r.code == 0 ? "" : r.err.trimmingCharacters(in: .whitespacesAndNewlines))
    }
}

@MainActor @Observable final class MicModel {
    var facts: MicFacts?
    /// 正在重启音频服务
    var busy = false
    /// 上一个动作的结果
    var note: String?
    var report: MicReport? { facts.map(MicDoctor.diagnose) }

    /// 返回这一次新出现的外接麦克风
    @discardableResult func refresh() async -> [String] {
        let f = await MicProbe.read()
        guard f != facts else { return [] }
        let old = Set((facts?.mics ?? f.mics).map(\.name))
        withAnimation(.smooth) { facts = f }
        return f.mics.filter { $0.external && !old.contains($0.name) }.map(\.name)
    }
    func restart() async {
        guard let before = facts, !busy else { return }
        (busy, note) = (true, nil)
        defer { busy = false }
        let r = await MicProbe.restartAudio()
        if r.cancelled { note = "已取消，没有重启音频服务。"; return }
        // 等服务重新起来，再等两秒让它把设备列全
        var now = before
        for _ in 0..<12 {
            try? await Task.sleep(for: .seconds(1))
            now = await MicProbe.read()
            if now.daemonUp && now.daemonPid != before.daemonPid && !now.devices.isEmpty { break }
        }
        try? await Task.sleep(for: .seconds(2))
        now = await MicProbe.read()
        withAnimation(.smooth) { facts = now }
        note = (r.err.isEmpty ? "" : "系统返回了错误：\(r.err)。") + MicDoctor.after(before: before, now: now)
    }
    func apply(_ ok: Bool, _ done: String) async { note = ok ? done : "没有改成：这个设备不让改这一项。请到系统的声音设置里调整。"; await refresh() }
}

/// 试音：只看音量大小。声音写到 /dev/null，不保存。
@MainActor @Observable final class MicMeter {
    enum State { case idle, asking, denied, on, failed }
    var state = State.idle
    var level = 0.0
    var heard = false
    private var rec: AVAudioRecorder?
    private var tick: Task<Void, Never>?
    func start() async {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .denied, .restricted: state = .denied; return
        case .notDetermined:
            state = .asking
            guard await AVCaptureDevice.requestAccess(for: .audio) else { state = .denied; return }
        default: break
        }
        let set: [String: Any] = [AVFormatIDKey: Int(kAudioFormatAppleLossless), AVSampleRateKey: 44100.0, AVNumberOfChannelsKey: 1, AVEncoderAudioQualityKey: AVAudioQuality.min.rawValue]
        guard let r = try? AVAudioRecorder(url: URL(fileURLWithPath: "/dev/null"), settings: set) else { state = .failed; return }
        r.isMeteringEnabled = true
        guard r.record() else { state = .failed; return }
        (rec, state, heard, level) = (r, .on, false, 0)
        tick = Task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(60))
                r.updateMeters()
                let db = Double(r.averagePower(forChannel: 0))
                level = max(0, min(1, (db + 60) / 60))
                if db > -40 { heard = true }
            }
        }
    }
    func stop() {
        tick?.cancel(); tick = nil
        rec?.stop(); rec = nil
        if state == .on { state = .idle }
        level = 0
    }
}

struct MicPage: View {
    @Environment(AppModel.self) private var m
    @State private var mic = MicModel()
    @State private var meter = MicMeter()
    @State private var askRestart = false
    var body: some View {
        PageScroll {
            if let f = mic.facts, let r = mic.report {
                verdict(r).rise(0)
                group("卡在哪一层", "从接口到系统输入，一层一层往上查。每两秒自动刷新。") {
                    ForEach(Array(r.checks.enumerated()), id: \.element.id) { i, c in
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            Image(systemName: ["checkmark.circle.fill", "exclamationmark.circle.fill", "xmark.circle.fill"][c.level]).foregroundStyle([Look.green, Look.orange, Look.red][c.level]).accessibilityLabel(["正常", "提醒", "问题在这里"][c.level])
                            Text(c.name).fontWeight(.medium).frame(width: 64, alignment: .leading)
                            Text(c.text).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 0)
                        }.padding(.horizontal, 14).padding(.vertical, 11).rowDivider(i < r.checks.count - 1, inset: 14)
                    }
                }.rise(1)
                if !r.steps.isEmpty {
                    group("请按顺序试", "这几步要你自己动手，腾盘替不了。") {
                        ForEach(Array(r.steps.enumerated()), id: \.offset) { i, s in
                            HStack(alignment: .firstTextBaseline, spacing: 10) {
                                Text("\(i + 1)").font(.callout.weight(.semibold)).monospacedDigit().foregroundStyle(.secondary).frame(width: 18)
                                Text(s).fixedSize(horizontal: false, vertical: true)
                                Spacer(minLength: 0)
                            }.padding(.horizontal, 14).padding(.vertical, 10).rowDivider(i < r.steps.count - 1, inset: 42)
                        }
                    }.rise(2)
                }
                group("系统现在的输入设备", f.mics.isEmpty ? "" : "系统认到的、能当麦克风用的设备。") {
                    if f.mics.isEmpty { Text("一个都没有。").foregroundStyle(.secondary).padding(14) }
                    ForEach(Array(f.mics.enumerated()), id: \.element.id) { i, d in
                        HStack(spacing: 10) {
                            IconTile(name: d.kind == "virtual" ? "waveform" : d.kind == "bluetooth" ? "headphones" : "mic.fill", color: d.external ? Look.blue : Look.gray)
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 6) { Text(d.name).fontWeight(.medium).lineLimit(1); Tag(d.kindName, d.external ? Look.blue : Look.gray); if d.isDefault { Tag("正在用", Look.green) }; if d.muted { Tag("已静音", Look.red) } }
                                Text([d.maker, "\(d.inputs) 个输入声道", d.volume.map { "输入音量 \(Int(($0 * 100).rounded()))%" } ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                            }
                            Spacer(minLength: 8)
                            if !d.isDefault { Button("设为默认输入") { Task { await mic.apply(MicProbe.use(d.id), "已把「\(d.name)」设成默认输入。") } }.controlSize(.small) }
                        }.padding(.horizontal, 14).padding(.vertical, 10).rowDivider(i < f.mics.count - 1, inset: 52)
                    }
                }.rise(3)
                let plugged = f.usb.filter { !$0.hub }, hubs = f.usb.count - plugged.count
                group("USB 上接着的设备", plugged.isEmpty ? "" : "系统在 USB 这一层看到的，和声音设置无关。" + (hubs > 0 ? "另外接着集线器（扩展坞）。" : "")) {
                    if plugged.isEmpty { Text(hubs > 0 ? "只有集线器（扩展坞），上面没有接着设备。麦克风插上后会出现在这里。" : "没有。麦克风插上后会出现在这里。").foregroundStyle(.secondary).padding(14) }
                    ForEach(Array(plugged.enumerated()), id: \.offset) { i, u in
                        HStack(spacing: 10) { Image(systemName: u.audio ? "mic" : "cable.connector").foregroundStyle(.secondary).frame(width: 20); Text(u.name).lineLimit(1); if u.audio { Tag("带音频功能", Look.blue) }; Spacer(minLength: 0) }
                            .padding(.horizontal, 14).padding(.vertical, 10).rowDivider(i < plugged.count - 1, inset: 44)
                    }
                }.rise(4)
                test(f).rise(5)
            } else { ProgressView().frame(maxWidth: .infinity, minHeight: 260) }
        }
        .task {
            while !Task.isCancelled {
                let fresh = await mic.refresh()
                if !fresh.isEmpty { m.say("系统认到了「\(fresh.joined(separator: "」「"))」") }
                try? await Task.sleep(for: .seconds(2))
            }
        }
        .onDisappear { meter.stop() }
        // 换了输入设备，原来的试音就不算数了
        .onChange(of: mic.facts?.mics.first(where: \.isDefault)?.id) { meter.stop() }
        .alert("重启音频服务？", isPresented: $askRestart) {
            Button("取消", role: .cancel) {}
            Button("重启") { meter.stop(); Task { await mic.restart() } }
        } message: {
            Text("所有声音会中断几秒：正在进行的通话、录音和播放都会断一下，远程桌面的声音也会断，有的应用要重新打开才恢复。\n\n接下来 macOS 会让你输入这台 Mac 的管理员密码。密码由系统处理，腾盘看不到。")
        }
    }

    private func verdict(_ r: MicReport) -> some View {
        let bad = ["stuck", "down"].contains(r.state), fine = r.state == "ok"
        return Card {
            HStack(alignment: .top, spacing: 12) {
                IconTile(name: fine ? "mic.fill" : "mic.slash.fill", color: fine ? Look.green : bad ? Look.red : Look.orange, size: 36)
                VStack(alignment: .leading, spacing: 4) {
                    Text(r.title).font(.title3.weight(.semibold)).fixedSize(horizontal: false, vertical: true)
                    Text(r.detail).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
            }
            HStack(spacing: 8) {
                ForEach(Array(r.fixes.enumerated()), id: \.offset) { i, x in
                    if i == 0, strong(x) { button(x).buttonStyle(.borderedProminent) } else { button(x) }
                }
                if mic.busy { ProgressView().controlSize(.small); Text("等你在系统的窗口里输入密码…").font(.callout).foregroundStyle(.secondary) }
            }.padding(.top, 12).disabled(mic.busy)
            if r.fixes.contains(.restart(likely: false)) {
                Text("重启音频服务解决的是「连上了却不显示」。现在系统在接口这一层就没有看到设备，这一步多半帮不上，放在最后试。").font(.caption).foregroundStyle(.secondary).padding(.top, 8).fixedSize(horizontal: false, vertical: true)
            }
            if let n = mic.note { Label(n, systemImage: "info.circle.fill").font(.callout).foregroundStyle(Look.blue).padding(.top, 10).fixedSize(horizontal: false, vertical: true).transition(.opacity) }
        }
    }
    private func strong(_ x: MicFix) -> Bool { switch x { case .use, .unmute, .louder, .restart(likely: true): true; default: false } }
    @ViewBuilder private func button(_ x: MicFix) -> some View {
        switch x {
        case let .use(id, name): Button("把「\(name)」设为默认输入") { Task { await mic.apply(MicProbe.use(id), "已把「\(name)」设成默认输入。") } }
        case let .unmute(id, name): Button("取消静音") { Task { await mic.apply(MicProbe.unmute(id), "已取消「\(name)」的静音。") } }
        case let .louder(id, name): Button("把输入音量调到 70%") { Task { await mic.apply(MicProbe.louder(id), "已把「\(name)」的输入音量调到 70%。") } }
        case .restart: Button("重启音频服务…") { askRestart = true }
        case .soundSettings: Button("打开声音设置") { open("x-apple.systempreferences:com.apple.Sound-Settings.extension") }
        case .privacy: Button("打开麦克风权限设置") { open("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone") }
        }
    }
    private func open(_ s: String) { if let u = URL(string: s) { NSWorkspace.shared.open(u) } }

    private func test(_ f: MicFacts) -> some View {
        let cur = f.mics.first(where: \.isDefault)
        return group("试一下", "看看现在用的输入设备有没有声音进来。只显示音量大小，不录音、不保存。") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 10) {
                    if meter.state == .on { Button("停止") { meter.stop() } } else { Button("开始试音") { Task { await meter.start() } }.disabled(cur == nil || meter.state == .asking || mic.busy) }
                    Text(cur.map { "试的是「\($0.name)」" } ?? "系统没有选定输入设备，试不了。").font(.callout).foregroundStyle(.secondary).lineLimit(1)
                }
                if meter.state == .on {
                    GeometryReader { g in ZStack(alignment: .leading) { Capsule().fill(.quaternary); Capsule().fill((meter.heard ? Look.green : Look.gray).gradient).frame(width: max(6, g.size.width * meter.level)).animation(.linear(duration: 0.06), value: meter.level) } }.frame(height: 8).accessibilityLabel("输入音量").accessibilityValue("\(Int(meter.level * 100))%")
                    Text(meter.heard ? "有声音进来了，这个麦克风是通的。" : "对着麦克风说句话。一直没有动静，说明没有声音进到这个设备。").font(.callout).foregroundStyle(meter.heard ? AnyShapeStyle(Look.green) : AnyShapeStyle(.secondary))
                }
                if meter.state == .denied {
                    HStack(spacing: 10) { Text("腾盘没有麦克风权限，试不了音。到系统设置里打开后再试。").font(.callout).foregroundStyle(Look.orange); Button("打开麦克风权限设置") { open("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone") }.controlSize(.small) }
                }
                if meter.state == .failed { Text("没能开始试音：这个输入设备现在打不开。").font(.callout).foregroundStyle(Look.orange) }
            }.padding(14)
        }
    }
    private func group<C: View>(_ title: String, _ note: String, @ViewBuilder _ content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 8) { Text(title).font(.headline); if !note.isEmpty { Text(note).font(.callout).foregroundStyle(.secondary) } }
            Card(pad: 0) { content() }
        }
    }
}
