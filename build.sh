#!/bin/sh
# 编译引擎和界面，生成 build/腾盘.app（ad-hoc 签名，只能在本机使用）
set -eu
cd "$(dirname "$0")"
(cd engine && cargo build --release --quiet) &
E=$!
(cd app && swift build -c release --quiet)
wait $E
APP="build/腾盘.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Helpers" "$APP/Contents/Resources"
cp app/Support/Info.plist "$APP/Contents/Info.plist"
cp app/.build/release/Tengpan "$APP/Contents/MacOS/Tengpan"
cp engine/target/release/tengpan "$APP/Contents/Helpers/tengpan"
if [ ! -f build/AppIcon.icns ]; then
  swift app/Support/icon.swift build/AppIcon.iconset
  iconutil -c icns build/AppIcon.iconset -o build/AppIcon.icns
fi
cp build/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
codesign --force --sign - --identifier app.tengpan.engine "$APP/Contents/Helpers/tengpan"
codesign --force --sign - "$APP"
codesign --verify --deep --strict "$APP"
echo "$PWD/$APP"
