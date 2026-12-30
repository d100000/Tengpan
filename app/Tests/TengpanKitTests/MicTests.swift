import Testing
@testable import TengpanKit

@Suite struct 麦克风排查 {
    let jump = MicDevice(id: 1, name: "Jump Desktop Microphone", kind: "virtual", inputs: 8, outputs: 8, isDefault: true)
    let hub = UsbDevice(name: "USB3 Gen2 Hub", hub: true)
    func usbMic(_ on: Bool = false, volume: Double? = 0.6, muted: Bool = false) -> MicDevice { MicDevice(id: 7, name: "Blue Yeti", kind: "usb", inputs: 2, isDefault: on, volume: volume, muted: muted) }
    func fixes(_ r: MicReport) -> [MicFix] { r.fixes }

    @Test func 接口上什么都没有就说问题在连接() {
        // 这台 Mac mini 现在的样子：只有远程桌面的虚拟输入，USB 上只有一个空集线器
        let r = MicDoctor.diagnose(MicFacts(devices: [jump, MicDevice(id: 2, name: "Mac mini扬声器", kind: "builtin", inputs: 0, outputs: 2)], usb: [hub], daemonUp: true, daemonPid: 180))
        #expect(r.state == "absent")
        #expect(r.checks.map(\.level) == [2, 0, 1])
        // 一个扩展坞在系统里常常是两个集线器（USB 2 和 USB 3 各一个），所以不报个数
        #expect(r.checks[0].text.contains("只有集线器") && !r.checks[0].text.contains("1 个"))
        #expect(r.detail.contains("Jump Desktop Microphone") && r.detail.contains("虚拟设备"))
        // 重启音频服务只作为最后的办法，不说它多半能解决
        #expect(r.fixes.first == .restart(likely: false))
        #expect(r.steps.contains { $0.contains("直接插到 Mac 机身") } && r.steps.contains { $0.contains("3.5 mm") })
    }
    @Test func 没有集线器就不提集线器_有机身麦克风就不提耳机孔() {
        let r = MicDoctor.diagnose(MicFacts(devices: [MicDevice(id: 3, name: "MacBook Pro麦克风", kind: "builtin", inputs: 1, isDefault: true)], usb: [UsbDevice(name: "USB Receiver")]))
        #expect(r.state == "absent")
        #expect(r.checks[0].text.contains("「USB Receiver」") && r.checks[0].text.contains("都没有音频功能"))
        #expect(!r.steps.contains { $0.contains("集线器") } && !r.steps.contains { $0.contains("3.5 mm") })
    }
    @Test func 连上了但音频服务没列出来就建议重启服务() {
        let r = MicDoctor.diagnose(MicFacts(devices: [jump], usb: [hub, UsbDevice(name: "Blue Yeti", audio: true)]))
        #expect(r.state == "stuck" && r.title.contains("「Blue Yeti」"))
        #expect(r.checks.map(\.level) == [0, 2, 1])
        #expect(r.fixes.first == .restart(likely: true))
    }
    @Test func 名字对不上但数量对得上就不算丢() {
        // 音频服务里的名字和 USB 上的产品名常常不一样
        let r = MicDoctor.diagnose(MicFacts(devices: [jump, MicDevice(id: 7, name: "Yeti Stereo Microphone", kind: "usb", inputs: 2)], usb: [UsbDevice(name: "Blue Microphones", audio: true)]))
        #expect(r.state == "unused")
    }
    @Test func 认到了没在用就给设为默认() {
        let r = MicDoctor.diagnose(MicFacts(devices: [jump, usbMic()], usb: [UsbDevice(name: "Blue Yeti", audio: true)]))
        #expect(r.state == "unused")
        #expect(r.fixes.first == .use(7, "Blue Yeti"))
        #expect(!r.fixes.contains(.restart(likely: true)) && !r.fixes.contains(.restart(likely: false)))
    }
    @Test func 静音和音量太低() {
        let quiet = MicDoctor.diagnose(MicFacts(devices: [usbMic(true, muted: true)], usb: [UsbDevice(name: "Blue Yeti", audio: true)]))
        #expect(quiet.state == "quiet" && quiet.fixes.first == .unmute(7, "Blue Yeti"))
        let low = MicDoctor.diagnose(MicFacts(devices: [usbMic(true, volume: 0.03)], usb: [UsbDevice(name: "Blue Yeti", audio: true)]))
        #expect(low.state == "quiet" && low.fixes.first == .louder(7, "Blue Yeti") && low.detail.contains("3%"))
        // 读不到音量的设备不当成音量低
        #expect(MicDoctor.diagnose(MicFacts(devices: [usbMic(true, volume: nil)], usb: [UsbDevice(name: "Blue Yeti", audio: true)])).state == "ok")
    }
    @Test func 一切正常时指向权限() {
        let r = MicDoctor.diagnose(MicFacts(devices: [usbMic(true)], usb: [UsbDevice(name: "Blue Yeti", audio: true)]))
        #expect(r.state == "ok" && r.checks.allSatisfy { $0.level == 0 } && r.fixes.first == .privacy)
        // 蓝牙耳机不经过 USB，也算外接
        let bt = MicDoctor.diagnose(MicFacts(devices: [MicDevice(id: 9, name: "AirPods Pro", kind: "bluetooth", inputs: 1, isDefault: true)], usb: []))
        #expect(bt.state == "ok" && bt.checks[0].level == 0)
    }
    @Test func 只有输出的USB设备不是麦克风() {
        let r = MicDoctor.diagnose(MicFacts(devices: [jump, MicDevice(id: 5, name: "USB DAC", kind: "usb", inputs: 0, outputs: 2)], usb: [UsbDevice(name: "USB DAC", audio: true)]))
        #expect(r.state == "absent" && r.detail.contains("「USB DAC」系统认到了，但它只有输出"))
    }
    @Test func 音频服务没在运行() {
        let r = MicDoctor.diagnose(MicFacts(devices: [], usb: [], daemonUp: false))
        #expect(r.state == "down" && r.fixes == [.restart(likely: true)])
    }
    @Test func 重启之后的结论() {
        let before = MicFacts(devices: [jump], usb: [UsbDevice(name: "Blue Yeti", audio: true)], daemonUp: true, daemonPid: 180)
        #expect(MicDoctor.after(before: before, now: MicFacts(devices: [jump, usbMic()], daemonUp: true, daemonPid: 900)).contains("新出现了输入设备「Blue Yeti」"))
        #expect(MicDoctor.after(before: before, now: MicFacts(devices: [jump], daemonUp: true, daemonPid: 900)).contains("问题不在音频服务"))
        #expect(MicDoctor.after(before: before, now: before).contains("没有被重启"))
        #expect(MicDoctor.after(before: before, now: MicFacts(devices: [], daemonUp: false)).contains("没有重新起来"))
    }
}
