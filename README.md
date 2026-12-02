# FLaunchOS

用 Rust 编写的开源 macOS 启动台（Launchpad）复刻版，原生 AppKit + Core Animation 渲染，采用 macOS 26 的 **Liquid Glass** 材质。

> **纯 vibe coding，纯免费，永远免费。** 这是个人业余时间用 AI 辅助（vibe coding）写出来的开源小工具，
> 受够了这类小工具动不动就收费——FLaunchOS 不收钱、不打广告、不收集任何数据，MIT 协议随便改随便用。
> 如果它对你有帮助，去 GitHub 点个 Star 就够了。

## 功能

- 分页图标网格（默认 7×5，设置里可调 4–10 列、3–8 行），触控板双指滑动 / 鼠标滚轮 / ← → 翻页，带橡皮筋阻尼
- 拖动图标排序，其它图标实时让位；拖到屏幕边缘自动翻页
- 悬停在另一个图标上松手 → 合并成文件夹；文件夹可重命名、排序，把图标拖出弹层即可移出
- 直接打字即搜索，回车启动第一项
- 排布自动保存（`~/Library/Application Support/FLaunchOS/layout.json`），新装 / 卸载应用自动同步
- 多显示器：在鼠标所在屏幕出现；失去焦点自动收起；Esc 逐级退出
- **应用名称按系统语言本地化**：直接读取各 `.app` 包里的 `InfoPlist.loctable` / `InfoPlist.strings`（微信、飞书、日历等都显示中文名），而不是跟随进程语言的英文名
- **设置**（搜索框右侧的齿轮，果冻 Tab 分组）：通用（开机自启、固定到程序坞、快捷键）、布局（行列数 / 图标大小）、
  外观（背景模式：模糊背景 / 直接显示桌面、背景暗度、动画）、手势（滑动灵敏度 / 反转方向 / 滚轮翻页 / 双指捏合收起 / 触觉反馈 / 拖到边缘翻页延时）、
  管理（按名称重排、重新扫描、恢复隐藏、退出）
- **右键菜单**：打开 / 在 Finder 中显示 / 从启动台隐藏 / 卸载；文件夹可解散；文件夹内的应用可移出
- **卸载并清理残留**：列出应用本体与 `~/Library`、`/Library` 里的偏好、缓存、容器、登录项等，
  逐项勾选并显示体积；全部移到废纸篓，可恢复（规则见下文）
- 悬停放大、点击按压、出现 / 消失缩放动画、翻页触觉反馈
- 搜索框、页码胶囊、文件夹弹层使用 `NSGlassEffectView`（macOS 26+）；旧系统自动回退为毛玻璃

## 使用

| 操作 | 方式 |
|------|------|
| 呼出 / 收起 | `⌥⌘L`、`F4`，或固定到程序坞后点击图标 |
| 翻页 | 双指横滑、滚轮、`←` `→`、点击页码圆点、空白处横拖 |
| 搜索 | 直接打字 |
| 设置 | 点击搜索框右侧的齿轮 |
| 应用菜单 | 右键（或 Control+点击）图标 |
| 退出 | 设置 → 管理 → 退出，或 `⌘Q` |

## 构建

```bash
cargo run --release          # 直接运行
scripts/bundle.sh            # 生成 dist/ 下三个包（x86_64 / arm64 / 通用）
cargo test                   # 纯逻辑单元测试
```

需要 Xcode Command Line Tools 与 Rust 稳定版。把 `dist/FLaunchOS.app` 拖进“应用程序”，
然后在设置里打开“开机自动启动”（通过 `SMAppService` 注册）与“固定到程序坞”（直接读写 Dock 的 `persistent-apps`），
两者只有打包后的 .app 才能使用，`cargo run` 时对应开关会置灰。应用图标取自 `src/ui/icon/logo.png`，打包时自动生成 `.icns`。

## 发布 Release

推一个 `v*` 标签，GitHub Actions（`.github/workflows/release.yml`）会自动在 macOS runner 上执行 `scripts/bundle.sh`，
分别打包 **Intel（x86_64）** 与 **Apple Silicon（arm64）** 两个独立版本，压缩后作为 Release 附件发布
（`FLaunchOS-vX.Y.Z-intel-macos.zip`、`FLaunchOS-vX.Y.Z-apple-silicon-macos.zip`，解压即得对应 `.app`），
并自动生成 release notes：

```bash
git tag v0.2.0
git push origin v0.2.0
```

目前是 ad-hoc 签名（仅本机即开即用）；用户下载后首次打开可能要先在“隐私与安全性”里放行，正式分发再换 Developer ID 签名与公证。

## 卸载规则

规则写在 `src/catalog/uninstall.rs`，参照 [Homebrew Cask 的 `zap` 清单](https://docs.brew.sh/Cask-Cookbook#stanza-zap)
与 Pearcleaner / AppCleaner 一类开源工具的搜索位置：`Application Support`、`Caches`、`Preferences`、
`Containers`、`Group Containers`、`Saved Application State`、`HTTPStorages`、`WebKit`、`Cookies`、`Logs`、
`LaunchAgents`，以及 `/Library` 下的 `LaunchDaemons`、`PrivilegedHelperTools`。

为避免误删，匹配是**保守**的：

- 以 Bundle ID 的已知变体精确匹配（不是前缀），不会牵连同一厂商的其它应用；
- 只有 `Application Support` / `Caches` / `Logs` 允许按应用名匹配，且要求完全同名、至少 3 个字符；
- `/System`、`com.apple.*` 与 FLaunchOS 自身拒绝卸载；
- 只移到废纸篓；无权限的文件（root 所有）才先收起启动台、再交给 Finder 弹出系统授权。

## 代码结构

```
src/
├── catalog/          数据层（无 UI 依赖，可单测）
│   ├── scanner.rs        扫描 .app，读取名称
│   ├── layout.rs         排布模型：排序、合并文件夹、解散……
│   ├── store.rs          JSON 持久化
│   └── app_catalog.rs    把安装列表和排布合在一起，搜索
├── settings/         设置模型（取值范围 / 默认值 / JSON 持久化）与快捷键预设
├── system/           系统服务：废纸篓、开机自启(SMAppService)、固定到程序坞、触觉反馈、结束进程、后台写盘
├── ui/
│   ├── grid/             分页网格（核心）
│   │   ├── geometry.rs / paging.rs / drag.rs   纯数学，可单测
│   │   ├── tile.rs           单个图标的 CALayer 结构
│   │   ├── state.rs / interaction.rs           图层状态与交互
│   │   └── view.rs           AppKit 外壳（NSView 子类）
│   ├── glass.rs          Liquid Glass 封装（含旧系统回退）与顶部光泽胶囊
│   ├── search_bar.rs / page_dots.rs / folder_panel.rs
│   ├── settings_panel.rs / settings_tabs.rs / jelly_tabs.rs / uninstall_panel.rs / form.rs / menu_kit.rs / toast.rs
│   ├── controller/       把数据层与视图粘合
│   └── overlay_window.rs / app_delegate.rs
└── hotkey.rs         Carbon 全局快捷键
```

## 性能设计

- 图标全部是 `CALayer`，位图缓存为 `CGImage`，由 GPU 合成；翻页只平移一个长条图层；
  刷新时复用未变化的图标图层、只重建增删项，拖拽让位只动画受影响的少数图标。
- 图标分批在 run loop 中预热，首次显示时已经就绪；窗口常驻后台，呼出只是一次淡入。
- 布局与设置经后台线程异步落盘，不阻塞主线程；release 构建启用 fat LTO，universal 二进制约 1.2 MB，空闲时无定时器、无轮询。

## 已知限制

- 没有触控板“五指捏合”手势（需要私有 API `MultitouchSupport`）；目前的“捏合”是系统公开的双指缩放手势。
- 文件夹内没有页码圆点（超过 15 个应用时可以滑动翻页）。
- 未做 Developer ID 签名与公证；他人下载后需要在“隐私与安全性”中放行。
