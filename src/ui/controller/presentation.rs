//! 显示与隐藏：选择屏幕、调整窗口、淡入淡出、Dock / 菜单栏的遮盖。

use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2_app_kit::{
    NSAnimationContext, NSAnimatablePropertyContainer, NSApplication, NSApplicationPresentationOptions, NSEvent,
    NSScreen,
};
use objc2_foundation::{NSPoint, NSRect};

use super::Controller;

const FADE_IN: f64 = 0.24;
const FADE_OUT: f64 = 0.16;

impl Controller {
    pub fn toggle(self: &Rc<Self>) {
        if self.visible.get() {
            self.hide(true);
        } else {
            self.show();
        }
    }

    pub fn show(self: &Rc<Self>) {
        if self.visible.get() {
            return;
        }
        self.visible.set(true);

        self.catalog.borrow_mut().rescan_if_changed();
        self.close_all_overlays();
        self.sync_hover_gates();
        *self.retired_folder.borrow_mut() = None;
        self.retired_overlays.borrow_mut().clear();
        self.search.clear();
        self.place_window_on_cursor_screen();
        self.refresh_main_grid();
        self.grid.show_page(0, false);

        let app = NSApplication::sharedApplication(self.mtm);
        // 像原版启动台一样遮住 Dock 和菜单栏。
        app.setPresentationOptions(
            NSApplicationPresentationOptions::HideDock | NSApplicationPresentationOptions::HideMenuBar,
        );

        self.window.setAlphaValue(0.0);
        self.window.makeKeyAndOrderFront(None);
        app.unhide(None);
        app.activate();
        self.window.makeFirstResponder(Some(&self.grid));
        if self.settings.borrow().animations {
            self.grid.play_entrance();
        }
        if self.settings.borrow().animations {
            self.fade(1.0, FADE_IN, || {});
        } else {
            self.window.setAlphaValue(1.0);
        }
    }

    /// 收起所有弹层，让下一次显示总是从干净的网格开始。
    fn close_all_overlays(&self) {
        // 下一次显示前的清理不需要动画，否则淡出中的遮罩会和新一轮显示叠在一起。
        self.close_add_apps_with(false);
        self.close_uninstall_with(false);
        self.close_settings_with(false);
        self.close_folder_with(false);
    }

    /// 切到别的应用时：按设置决定是否自动收起。
    pub(super) fn on_resign_active(self: &Rc<Self>) {
        if self.settings.borrow().close_on_focus_loss {
            self.hide(true);
        }
    }

    pub fn hide(self: &Rc<Self>, animated: bool) {
        if !self.visible.get() {
            return;
        }
        self.visible.set(false);

        let app = NSApplication::sharedApplication(self.mtm);
        app.setPresentationOptions(NSApplicationPresentationOptions::empty());

        let this = self.clone();
        let finish = move || {
            // 淡出期间用户可能又打开了启动台，这时不能把窗口收走。
            if !this.visible.get() {
                this.window.orderOut(None);
                // 把焦点还给之前使用的应用。
                NSApplication::sharedApplication(this.mtm).hide(None);
            }
        };
        if animated && self.settings.borrow().animations {
            self.fade(0.0, FADE_OUT, finish);
        } else {
            finish();
        }
    }

    /// 窗口淡入 / 淡出。`done` 在动画结束后执行。
    fn fade(&self, target_alpha: f64, duration: f64, done: impl Fn() + 'static) {
        let window = self.window.clone();
        let changes = RcBlock::new(move |context: NonNull<NSAnimationContext>| {
            // SAFETY: AppKit 保证回调期间 context 有效。
            unsafe { context.as_ref().setDuration(duration) };
            window.animator().setAlphaValue(target_alpha);
        });
        let completion = RcBlock::new(done);
        NSAnimationContext::runAnimationGroup_completionHandler(&changes, Some(&completion));
    }

    /// 把窗口铺满鼠标所在的屏幕（多显示器时，在哪个屏幕按快捷键就出现在哪个屏幕）。
    fn place_window_on_cursor_screen(&self) {
        let cursor = NSEvent::mouseLocation();
        let screens = NSScreen::screens(self.mtm);
        let screen_frame = screens
            .iter()
            .map(|screen| screen.frame())
            .find(|frame| contains(frame, cursor))
            .or_else(|| NSScreen::mainScreen(self.mtm).map(|screen| screen.frame()));

        if let Some(frame) = screen_frame {
            self.window.setFrame_display(frame, true);
            self.layout_top_bar();
        }
    }
}

fn contains(frame: &NSRect, point: NSPoint) -> bool {
    point.x >= frame.origin.x
        && point.x < frame.origin.x + frame.size.width
        && point.y >= frame.origin.y
        && point.y < frame.origin.y + frame.size.height
}
