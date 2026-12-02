#!/usr/bin/env bash
# 把 release 二进制打包成 FLaunchOS.app，可直接拖进“应用程序”。
#
# 用法：scripts/bundle.sh            # 产物位于 dist/FLaunchOS.app
set -euo pipefail

cd "$(dirname "$0")/.."
APP="dist/FLaunchOS.app"
VERSION="$(cargo pkgid | sed 's/.*[#@]//')"
# 尊重 CARGO_TARGET_DIR 等配置，向 cargo 询问真正的产物目录。
TARGET="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import sys,json;print(json.load(sys.stdin)["target_directory"])')"

# 通用二进制（Apple Silicon + Intel）：缺少目标时退回到当前架构。
if rustup target list --installed 2>/dev/null | grep -q x86_64-apple-darwin \
   && rustup target list --installed | grep -q aarch64-apple-darwin; then
  cargo build --release --target aarch64-apple-darwin
  cargo build --release --target x86_64-apple-darwin
  mkdir -p "$TARGET/universal"
  lipo -create -output "$TARGET/universal/flaunchos" \
    "$TARGET/aarch64-apple-darwin/release/flaunchos" \
    "$TARGET/x86_64-apple-darwin/release/flaunchos"
  BINARY="$TARGET/universal/flaunchos"
else
  cargo build --release
  BINARY="$TARGET/release/flaunchos"
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp "$BINARY" "$APP/Contents/MacOS/FLaunchOS"

# 应用图标：先排成系统认可的圆角方形（否则 macOS 26/27 会加一圈灰色底板），再打包成 .icns。
ICON_SRC="$(mktemp).png"
python3 scripts/compose_icon.py src/ui/icon/logo.png "$ICON_SRC"
ICONSET="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$ICONSET" "$APP/Contents/Resources"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$ICON_SRC" --out "$ICONSET/icon_${size}x${size}.png" >/dev/null
  sips -z "$((size * 2))" "$((size * 2))" "$ICON_SRC" --out "$ICONSET/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"

# 声明中文与英文资源目录，让系统的本地化接口（如文件显示名、右键菜单）跟随系统语言。
mkdir -p "$APP/Contents/Resources/zh-Hans.lproj" "$APP/Contents/Resources/en.lproj"

cat > "$APP/Contents/Info.plist" <<PLIST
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

# 临时签名（ad-hoc），保证本机可直接运行；分发给他人需要 Developer ID 签名与公证。
codesign --force --deep --sign - "$APP"
# 通知 LaunchServices / Finder 刷新 .app 的图标缓存，避免原地重建后显示成空白图标。
touch "$APP"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$APP" >/dev/null 2>&1 || true
echo "已生成 $APP"
