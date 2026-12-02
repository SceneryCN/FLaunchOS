//! FLaunchOS —— 用 Rust 重写的 macOS 启动台，采用 Liquid Glass 材质。
//!
//! 启动流程：创建应用 → 构建控制器（扫描应用、装配界面）→ 注册全局快捷键 → 显示 → 进入事件循环。

mod catalog;
mod hotkey;
mod settings;
mod system;
mod ui;

use objc2_app_kit::{NSAppearance, NSAppearanceNameDarkAqua, NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::MainThreadMarker;

use ui::app_delegate::AppDelegate;
use ui::Controller;

fn main() {
    let mtm = MainThreadMarker::new().expect("AppKit 必须在主线程运行");
    let app = NSApplication::sharedApplication(mtm);

    // Accessory：不在 Dock 显示图标、不抢菜单栏，纯粹作为后台常驻的启动台。
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    // 启动台始终是深色界面，输入框、占位符等系统控件的颜色才会正确。
    // SAFETY: 读取系统提供的外观名称常量。
    app.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());

    let controller = Controller::new(mtm);
    controller.prepare();

    let reopen_target = controller.clone();
    let _delegate = AppDelegate::install(mtm, &app, move || reopen_target.show());

    // 全局快捷键由设置决定，所以交给控制器按设置注册，之后在设置面板里可以随时改。
    let hotkey_target = controller.clone();
    controller.attach_hotkeys(hotkey::HotkeyManager::install(move || hotkey_target.toggle()));

    controller.show();
    app.run();
}
