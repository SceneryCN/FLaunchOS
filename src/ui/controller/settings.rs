//! 设置的“应用”：设置面板只负责编辑 `Settings`，这里把变化落实到各个视图与系统服务。
//!
//! 变化的传播路径：
//! ```text
//!   设置面板控件 ──▶ on_change(新 Settings) ──▶ settings_changed
//!        ├─ 持久化到 settings.json
//!        ├─ 背景（模糊 / 暗度）      ──▶ Backdrop::apply
//!        ├─ 行列数 / 图标 / 手势…   ──▶ GridView::set_config
//!        └─ 快捷键                    ──▶ HotkeyManager::apply
//! ```

use std::rc::Rc;

use objc2_app_kit::NSApplication;

use super::{Controller, RetiredOverlay, setup};
use crate::settings::Settings;
use crate::system::{dock_pin, login_item};
use crate::ui::settings_panel::{SettingsAction, SettingsPanel, SettingsPanelParams, ToggleState};
use crate::ui::{panel_motion, toast};

impl Controller {
    pub(super) fn open_settings(self: &Rc<Self>) {
        if self.settings_panel.borrow().is_some() {
            return;
        }
        self.retired_overlays.borrow_mut().clear();
        // 搜索框里的焦点不应继续抢键盘。
        self.window.makeFirstResponder(Some(&self.grid));

        let weak = Rc::downgrade(self);
        let panel = SettingsPanel::new(
            self.mtm,
            SettingsPanelParams {
                container: self.root.bounds().size,
                settings: self.settings.borrow().clone(),
                login: ToggleState { available: login_item::is_available(), enabled: login_item::is_enabled() },
                dock_pin: ToggleState { available: dock_pin::is_available(), enabled: dock_pin::is_pinned() },
                hidden_count: self.settings.borrow().hidden_apps.len(),
                on_change: Rc::new(bind!(weak, |c, settings| c.settings_changed(settings))),
                on_login_change: Rc::new(login_item::set_enabled),
                on_dock_pin_change: Rc::new(dock_pin::set_pinned),
                on_action: Rc::new(bind!(weak, |c, action| c.run_settings_action(action))),
                on_dismiss: Rc::new(bind!(weak, |c| c.close_settings())),
            },
        );
        self.root.addSubview(&panel.scrim);
        if self.animations_enabled() {
            panel_motion::present(&panel.scrim);
        }
        *self.settings_panel.borrow_mut() = Some(panel);
        self.sync_hover_gates();
    }

    pub(super) fn close_settings(&self) {
        self.close_settings_with(self.animations_enabled());
    }

    pub(super) fn close_settings_with(&self, animated: bool) {
        let Some(panel) = self.settings_panel.borrow_mut().take() else { return };
        panel_motion::dismiss(&panel.scrim, animated);
        // 关闭常发生在面板自己的按钮回调里，先“停尸”再释放。
        self.retired_overlays.borrow_mut().push(RetiredOverlay::Settings(panel));
        self.window.makeFirstResponder(Some(&self.grid));
        self.sync_hover_gates();
    }

    /// 面板里任何一个控件改动都会走到这里（滑块拖动时会连续触发）。
    fn settings_changed(&self, new: Settings) {
        let new = new.sanitized();
        let old = self.settings.replace(new.clone());
        if old == new {
            return;
        }
        new.save();

        self.backdrop.apply(&new);
        self.grid.set_config(setup::grid_config(&new));
        if old.primary_hotkey != new.primary_hotkey || old.secondary_hotkey != new.secondary_hotkey {
            self.apply_hotkeys();
        }
    }

    pub(super) fn apply_hotkeys(&self) {
        let settings = self.settings.borrow();
        if let Some(manager) = self.hotkeys.borrow_mut().as_mut() {
            manager.apply(&[settings.primary_hotkey, settings.secondary_hotkey]);
        }
    }

    fn run_settings_action(&self, action: SettingsAction) {
        let message = match action {
            SettingsAction::SortByName => {
                self.catalog.borrow_mut().sort_by_name();
                "已按名称重新排列，文件夹已打散"
            }
            SettingsAction::Rescan => {
                self.catalog.borrow_mut().rescan();
                "已重新扫描应用"
            }
            SettingsAction::RestoreHidden => {
                {
                    let mut settings = self.settings.borrow_mut();
                    settings.hidden_apps.clear();
                    settings.save();
                }
                self.catalog.borrow_mut().set_hidden(&[]);
                "已恢复所有隐藏的应用"
            }
            SettingsAction::Quit => {
                NSApplication::sharedApplication(self.mtm).terminate(None);
                return;
            }
        };
        self.refresh_all_grids();
        toast::show(self.mtm, &self.root, message);
    }
}
