//! 键盘处理：由窗口的 `sendEvent:` 在事件分发之前调用。
//!
//! | 按键            | 行为                                         |
//! |-----------------|----------------------------------------------|
//! | Esc             | 依次：添加面板 → 卸载面板 → 设置 → 文件夹 → 搜索 → 收起 |
//! | ← / →           | 翻页（搜索框有内容时留给输入框移动光标）     |
//! | 其它可打印字符  | 自动聚焦搜索框并开始输入                     |
//! | ⌘Q              | 退出程序                                     |

use std::rc::Rc;

use objc2::ClassType;
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSTextView};
use objc2_foundation::NSObjectProtocol;

use super::Controller;

const KEY_RETURN: u16 = 36;
const KEY_ESCAPE: u16 = 53;
const KEY_LEFT: u16 = 123;
const KEY_RIGHT: u16 = 124;

impl Controller {
    /// 返回 `true` 表示事件已被消费。
    pub(super) fn handle_key(self: &Rc<Self>, event: &NSEvent) -> bool {
        let modifiers = event.modifierFlags();
        if modifiers.contains(NSEventModifierFlags::Command) {
            return self.handle_command_shortcut(event);
        }

        match event.keyCode() {
            KEY_ESCAPE => {
                self.dismiss_one_level();
                true
            }
            KEY_RETURN if self.is_searching_for_keys() => {
                self.submit_search();
                true
            }
            KEY_LEFT | KEY_RIGHT if !self.any_overlay_open() && !self.is_searching_for_keys() => {
                self.grid.step_page(if event.keyCode() == KEY_LEFT { -1 } else { 1 });
                true
            }
            _ => {
                self.focus_search_if_typing(event, modifiers);
                false
            }
        }
    }

    /// Esc 的“逐级退出”：先关最上层的东西，什么都没有了才收起启动台。
    fn dismiss_one_level(self: &Rc<Self>) {
        if self.add_apps_panel.borrow().is_some() {
            self.close_add_apps();
        } else if self.uninstall_panel.borrow().is_some() {
            self.close_uninstall();
        } else if self.settings_panel.borrow().is_some() {
            self.close_settings();
        } else if self.is_folder_open() {
            self.close_folder();
        } else if self.is_searching_for_keys() {
            self.clear_search();
        } else {
            self.hide(true);
        }
    }

    fn handle_command_shortcut(&self, event: &NSEvent) -> bool {
        let key = event.charactersIgnoringModifiers().map(|text| text.to_string());
        if key.as_deref() == Some("q") {
            NSApplication::sharedApplication(self.mtm).terminate(None);
            return true;
        }
        // 其它 ⌘ 组合（如 ⌘V 粘贴到搜索框）交给系统处理。
        false
    }

    /// 用户直接敲字母时，把焦点交给搜索框，事件随后会被正常投递给输入框。
    fn focus_search_if_typing(&self, event: &NSEvent, modifiers: NSEventModifierFlags) {
        if self.any_overlay_open() || modifiers.contains(NSEventModifierFlags::Control) {
            return;
        }
        let is_printable = event
            .characters()
            .and_then(|text| text.to_string().chars().next())
            .is_some_and(is_typed_character);
        if !is_printable {
            return;
        }

        let already_editing = self.window.firstResponder().is_some_and(|responder| {
            // 输入框编辑时，第一响应者是它的 field editor（一个 NSTextView）。
            responder.isKindOfClass(NSTextView::class())
        });
        if !already_editing {
            self.window.makeFirstResponder(Some(&self.search.field));
        }
    }

    fn is_searching_for_keys(&self) -> bool {
        !self.search.text().is_empty()
    }
}

/// 方向键、F 键等功能键在 `characters` 里是 U+F700–U+F8FF 的私有区字符，不是用户“打”出来的字。
fn is_typed_character(character: char) -> bool {
    !character.is_control() && !('\u{F700}'..='\u{F8FF}').contains(&character)
}

#[cfg(test)]
mod tests {
    use super::is_typed_character;

    #[test]
    fn letters_and_cjk_count_as_typing() {
        assert!(is_typed_character('a'));
        assert!(is_typed_character('微'));
    }

    #[test]
    fn arrows_and_control_characters_do_not() {
        assert!(!is_typed_character('\u{F700}')); // ↑
        assert!(!is_typed_character('\r'));
    }
}
