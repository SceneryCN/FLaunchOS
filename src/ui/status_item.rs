//! 菜单栏图标：因为程序没有 Dock 图标，这里是用户找回它、退出它的入口。

use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem};
use objc2_foundation::{MainThreadMarker, NSString};

use super::action_target::ActionTarget;

/// `NSStatusBar` 的可变宽度常量（-1.0）。
const VARIABLE_LENGTH: f64 = -1.0;
/// 菜单栏图标边长（点）：菜单栏高 24（刘海屏）/ 22，取 22 让图标几乎撑满。
const MENU_BAR_ICON: f64 = 22.0;

pub struct StatusItem {
    // 状态栏项目被释放就会从菜单栏消失；菜单项对 target 是弱引用，也必须持有。
    _item: Retained<NSStatusItem>,
    _targets: Vec<Retained<ActionTarget>>,
}

impl StatusItem {
    pub fn install(mtm: MainThreadMarker, on_show: impl Fn() + 'static, on_quit: impl Fn() + 'static) -> Self {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(VARIABLE_LENGTH);

        if let Some(button) = item.button(mtm) {
            // 优先使用品牌图标；资源异常时退回系统符号。
            let image = super::assets::menu_bar_image(MENU_BAR_ICON).or_else(|| {
                NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &NSString::from_str("square.grid.3x3.fill"),
                    None,
                )
            });
            button.setImage(image.as_deref());
        }

        let menu = NSMenu::new(mtm);
        let targets = vec![
            add_menu_item(mtm, &menu, "显示启动台", on_show),
            add_menu_item(mtm, &menu, "退出 FLaunchOS", on_quit),
        ];
        item.setMenu(Some(&menu));

        Self { _item: item, _targets: targets }
    }
}

fn add_menu_item(mtm: MainThreadMarker, menu: &NSMenu, title: &str, action: impl Fn() + 'static) -> Retained<ActionTarget> {
    let target = ActionTarget::new(mtm, action);
    // SAFETY: `fire:` 由 `ActionTarget` 实现，签名是单个 sender 参数的动作方法。
    let item = unsafe {
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(ActionTarget::selector()),
            &NSString::from_str(""),
        );
        item.setTarget(Some(&target));
        item
    };
    menu.addItem(&item);
    target
}
