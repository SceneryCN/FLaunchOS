//! 卸载流程：右键“卸载” → 列出残留让用户确认 → 全部移到废纸篓。
//!
//! 安全原则（细节见 `catalog::uninstall`）：
//! 1. 只移到废纸篓，用户可以从废纸篓恢复；
//! 2. 系统应用、苹果应用与 FLaunchOS 自身直接拒绝；
//! 3. 先尝试无弹窗的 `trashItemAtURL`；权限不足（root 所有的文件）才收起启动台、交给 Finder 弹出授权。

use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::{Controller, RetiredOverlay};
use crate::catalog::uninstall::{LibraryRoots, find_leftovers, is_protected, read_identity};
use crate::system::{process, trash};
use crate::ui::{panel_motion, timer, toast};
use crate::ui::uninstall_panel::{UninstallPanel, UninstallPanelParams};

/// 请求应用退出后，等多久再开始删除，给它保存和收尾的时间。
const QUIT_GRACE_SECONDS: f64 = 0.8;

impl Controller {
    pub(super) fn begin_uninstall(self: &Rc<Self>, app_path: String) {
        if self.uninstall_panel.borrow().is_some() {
            return;
        }
        let name = self.catalog.borrow().name_of(&app_path).to_owned();
        let identity = read_identity(Path::new(&app_path), &name);
        if is_protected(&identity.path, identity.bundle_id.as_deref()) {
            toast::show(self.mtm, &self.root, "系统应用无法卸载");
            return;
        }
        let leftovers = find_leftovers(&identity, &LibraryRoots::real());

        let weak = Rc::downgrade(self);
        let panel = UninstallPanel::new(
            self.mtm,
            UninstallPanelParams {
                container: self.root.bounds().size,
                app_name: name,
                leftovers,
                on_cancel: Rc::new(bind!(weak, |c| c.close_uninstall())),
                on_confirm: Rc::new(bind!(weak, |c, paths| c.confirm_uninstall(app_path.clone(), paths))),
            },
        );
        self.root.addSubview(&panel.scrim);
        if self.animations_enabled() {
            panel_motion::present(&panel.scrim);
        }
        *self.uninstall_panel.borrow_mut() = Some(panel);
        self.sync_hover_gates();
    }

    pub(super) fn close_uninstall(&self) {
        self.close_uninstall_with(self.animations_enabled());
    }

    pub(super) fn close_uninstall_with(&self, animated: bool) {
        let Some(panel) = self.uninstall_panel.borrow_mut().take() else { return };
        panel_motion::dismiss(&panel.scrim, animated);
        self.retired_overlays.borrow_mut().push(RetiredOverlay::Uninstall(panel));
        self.window.makeFirstResponder(Some(&self.grid));
        self.sync_hover_gates();
    }

    /// 用户确认：先让应用退出，稍等片刻再删除，避免它在退出时把配置文件写回来。
    fn confirm_uninstall(self: &Rc<Self>, app_path: String, selected: Vec<PathBuf>) {
        self.close_uninstall();
        let was_running = process::quit_running_instances(&app_path);

        let this = self.clone();
        let delay = if was_running { QUIT_GRACE_SECONDS } else { 0.0 };
        timer::after(delay, move || this.trash_items(&app_path, &selected));
    }

    fn trash_items(self: &Rc<Self>, app_path: &str, selected: &[PathBuf]) {
        let mut failed: Vec<&PathBuf> = selected.iter().filter(|path| trash_one_directly(path).is_err()).collect();

        // 权限不足的项目交给 Finder：授权对话框会被启动台盖住，所以先收起启动台。
        let mut used_finder = false;
        if !failed.is_empty() {
            used_finder = true;
            self.hide(false);
            failed.retain(|path| trash::trash_via_finder(&path.to_string_lossy()).is_err());
        }

        let removed = selected.len() - failed.len();
        if !Path::new(app_path).exists() {
            self.forget_uninstalled_app(app_path);
        }
        if used_finder {
            self.show();
        }

        let message = if failed.is_empty() {
            format!("已将 {removed} 项移到废纸篓")
        } else {
            format!("已移除 {removed} 项，{} 项失败（可能需要权限）", failed.len())
        };
        toast::show(self.mtm, &self.root, &message);
    }

    fn forget_uninstalled_app(&self, app_path: &str) {
        self.catalog.borrow_mut().forget_app(app_path);
        {
            let mut settings = self.settings.borrow_mut();
            let before = settings.hidden_apps.len();
            settings.hidden_apps.retain(|hidden| hidden != app_path);
            if settings.hidden_apps.len() != before {
                settings.save();
            }
        }
        self.refresh_all_grids();
    }
}

fn trash_one_directly(path: &Path) -> Result<(), String> {
    // 面板确认前已经过滤过，这里再兜底一次：不存在的路径视为已完成。
    if !path.exists() && path.symlink_metadata().is_err() {
        return Ok(());
    }
    trash::trash_directly(&path.to_string_lossy())
}
