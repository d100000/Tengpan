// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "Tengpan",
    platforms: [.macOS(.v26)],
    targets: [
        .target(name: "TengpanKit", swiftSettings: [.swiftLanguageMode(.v5)]),
        .executableTarget(name: "Tengpan", dependencies: ["TengpanKit"], swiftSettings: [.swiftLanguageMode(.v5)]),
        // 用 ../test.sh 运行：没有 Xcode 时要在命令行给出测试框架的位置
        .testTarget(name: "TengpanKitTests", dependencies: ["TengpanKit"], swiftSettings: [.swiftLanguageMode(.v5)]),
    ]
)
