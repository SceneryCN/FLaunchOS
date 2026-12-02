//! 右键菜单的小工具：用闭包添加菜单项，并保管它们的 target。

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSMenu, NSMenuItem, NSView};
use objc2_foundation::{MainThreadMarker, NSString};

use super::action_target::ActionTarget;

pub struct MenuBuilder {
    mtm: MainThreadMarker,
    menu: Retained<NSMenu>,
    targets: Vec<Retained<ActionTarget>>,
}

impl MenuBuilder {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let menu = NSMenu::new(mtm);
        // 我们自己控制每一项是否可用，不让 AppKit 按 responder chain 自动禁用。
        menu.setAutoenablesItems(false);
        Self { mtm, menu, targets: Vec::new() }
    }

    pub fn item(mut self, title: &str, enabled: bool, action: impl Fn() + 'static) -> Self {
        let target = ActionTarget::new(self.mtm, action);
        // SAFETY: `fire:` 由 `ActionTarget` 实现，签名是单 sender 参数的动作方法。
        let item = unsafe {
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(self.mtm),
                &NSString::from_str(title),
                Some(ActionTarget::selector()),
                &NSString::from_str(""),
            );
            item.setTarget(Some(&target));
            item
        };
        item.setEnabled(enabled);
        self.menu.addItem(&item);
        self.targets.push(target);
        self
    }

    pub fn separator(self) -> Self {
        self.menu.addItem(&NSMenuItem::separatorItem(self.mtm));
        self
    }

    /// 在鼠标位置弹出菜单，并交还 targets——调用方要持有它们直到菜单动作执行完毕。
    pub fn popup(self, event: &NSEvent, view: &NSView) -> Vec<Retained<ActionTarget>> {
        NSMenu::popUpContextMenu_withEvent_forView(&self.menu, event, view);
        self.targets
    }
}
