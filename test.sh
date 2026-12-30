#!/bin/sh
# 跑全部测试。引擎和界面的测试同时跑，都只在临时目录里进行。
set -u
cd "$(dirname "$0")"
F=/Library/Developer/CommandLineTools/Library/Developer/Frameworks
L=/Library/Developer/CommandLineTools/Library/Developer/usr/lib
LOG=$(mktemp -d)
(cd engine && cargo build --release --quiet) || exit 1
(cd engine && cargo test >"$LOG/engine" 2>&1; echo $? >"$LOG/engine.code") &
(
  cd app
  # 没装 Xcode 时，测试框架在命令行工具里，要指明位置，否则 swift test 会一个都不跑还显示成功
  if [ -d "$F" ] && ! xcode-select -p | grep -q Xcode; then
    swift test -Xswiftc -F -Xswiftc $F -Xlinker -F -Xlinker $F -Xlinker -rpath -Xlinker $F -Xlinker -rpath -Xlinker $L
  else swift test; fi >"$LOG/app" 2>&1; echo $? >"$LOG/app.code"
) &
wait
grep -E "^test result|FAILED|panicked|^error" "$LOG/engine"
grep -E "Test run with|✘|error:" "$LOG/app" || { echo "界面测试没有执行"; exit 1; }
[ "$(cat "$LOG/engine.code")" = 0 ] && [ "$(cat "$LOG/app.code")" = 0 ] && echo "全部通过" || { echo "有失败，日志在 $LOG"; exit 1; }
