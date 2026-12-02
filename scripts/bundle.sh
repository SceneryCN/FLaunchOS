#!/usr/bin/env bash
# 把 release 二进制分别打包成 Intel（x86_64）与 Apple Silicon（arm64）两个 .app，可直接拖进“应用程序”。
#
# 用法：scripts/bundle.sh            # 产物位于 dist/
#   dist/FLaunchOS-intel.app          （Intel Mac）
#   dist/FLaunchOS-apple-silicon.app  （M 系列芯片）
#   dist/FLaunchOS.app                （两架构的通用版本，本地方便用）
set -euo pipefail

cd "$(dirname "$0")/.."
DIST="dist"
VERSION="$(cargo pkgid | sed 's/.*[#@]//')"
# 尊重 CARGO_TARGET_DIR 等配置，向 cargo 询问真正的产物目录。
TARGET="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import sys,json;print(json.load(sys.stdin)["target_directory"])')"

# 组装一个 .app 包：二进制 + 图标 + Info.plist，ad-hoc 签名。
build_app() {
  local name="$1" binary="$2"
  local app="$DIST/$name"
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS"
  cp "$binary" "$app/Contents/MacOS/FLaunchOS"

  # 应用图标：先排成系统认可的圆角方形（否则 macOS 26/27 会加一圈灰色底板），再打包成 .icns。
  local icon_src iconset
  icon_src="$(mktemp).png"
  python3 scripts/compose_icon.py src/ui/icon/logo.png "$icon_src"
  iconset="$(mktemp -d)/AppIcon.iconset"
  mkdir -p "$iconset" "$app/Contents/Resources"
  local size
  for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$icon_src" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$((size * 2))" "$((size * 2))" "$icon_src" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"

  # 声明中文与英文资源目录，让系统的本地化接口（如文件显示名、右键菜单）跟随系统语言。
  mkdir -p "$app/Contents/Resources/zh-Hans.lproj" "$app/Contents/Resources/en.lproj"

  cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>zh-Hans</string>
  <key>CFBundleLocalizations</key>
  <array>
    <string>zh-Hans</string>
    <string>zh_CN</string>
    <string>zh-Hant</string>
    <string>en</string>
  </array>
  <key>CFBundleExecutable</key><string>FLaunchOS</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleIdentifier</key><string>dev.flaunchos.app</string>
  <key>CFBundleName</key><string>FLaunchOS</string>
  <key>CFBundleDisplayName</key><string>FLaunchOS</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <!-- 菜单栏常驻程序：不显示 Dock 图标 -->
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

  # 临时签名（ad-hoc），注意分发需要 Developer ID 签名与公证。
  codesign --force --deep --sign - "$app"
  # 通知 LaunchServices / Finder 刷新 .app 的图标缓存，避免原地重建后显示成空白图标。
  touch "$app"
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$app" >/dev/null 2>&1 || true
  echo "已生成 $app"
}

if rustup target list --installed 2>/dev/null | grep -q x86_64-apple-darwin \
   && rustup target list --installed | grep -q aarch64-apple-darwin; then
  cargo build --release --target aarch64-apple-darwin
  cargo build --release --target x86_64-apple-darwin
  mkdir -p "$TARGET/universal"
  lipo -create -output "$TARGET/universal/flaunchos" \
    "$TARGET/aarch64-apple-darwin/release/flaunchos" \
    "$TARGET/x86_64-apple-darwin/release/flaunchos"
  # 两个独立架构包 + 一个通用包。
  build_app "FLaunchOS-apple-silicon.app" "$TARGET/aarch64-apple-darwin/release/flaunchos"
  build_app "FLaunchOS-intel.app" "$TARGET/x86_64-apple-darwin/release/flaunchos"
  build_app "FLaunchOS.app" "$TARGET/universal/flaunchos"
else
  # 只有一个目标可用时退回到当前架构，生成单个包。
  cargo build --release
  build_app "FLaunchOS.app" "$TARGET/release/flaunchos"
fi

