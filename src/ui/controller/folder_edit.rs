//! 文件夹的编辑动作：批量添加应用、把应用拖出文件夹并接力放置。

use std::rc::Rc;

use objc2_app_kit::NSApplication;

use super::{Controller, RetiredOverlay};
use crate::catalog::Slot;
use crate::ui::add_apps_panel::{AddAppsPanel, AddAppsPanelParams, Candidate};
use crate::ui::{panel_motion, toast};

impl Controller {
    // MARK: - 批量添加

    /// 点了文件夹末尾的“＋”：列出所有没放进文件夹的应用供勾选。
    pub(super) fn open_add_apps(self: &Rc<Self>) {
        let Some(folder_id) = self.open_folder_id.get() else { return };
        if self.add_apps_panel.borrow().is_some() {
            return;
        }

        let (folder_name, candidates) = {
            let catalog = self.catalog.borrow();
            let name = catalog.folder(folder_id).map(|folder| folder.name.clone()).unwrap_or_default();
            let candidates: Vec<Candidate> = catalog
                .slots()
                .iter()
                .filter_map(|slot| match slot {
                    Slot::App { path } => Some(Candidate { path: path.clone(), name: catalog.name_of(path).to_owned() }),
                    Slot::Folder(_) => None,
                })
                .collect();
            (name, candidates)
        };
        if candidates.is_empty() {
            toast::show(self.mtm, &self.root, "所有应用都已经在文件夹里了");
            return;
        }

        self.retired_overlays.borrow_mut().clear();
        let weak = Rc::downgrade(self);
        let panel = AddAppsPanel::new(
            self.mtm,
            AddAppsPanelParams {
                container: self.root.bounds().size,
                folder_name,
                candidates,
                on_cancel: Rc::new(bind!(weak, |c| c.close_add_apps())),
                on_confirm: Rc::new(bind!(weak, |c, paths| c.confirm_add_apps(folder_id, &paths))),
            },
        );
        self.root.addSubview(&panel.scrim);
        if self.animations_enabled() {
            panel_motion::present(&panel.scrim);
        }
        *self.add_apps_panel.borrow_mut() = Some(panel);
        self.sync_hover_gates();
    }

    pub(super) fn close_add_apps(&self) {
        self.close_add_apps_with(self.animations_enabled());
    }

    pub(super) fn close_add_apps_with(&self, animated: bool) {
        let Some(panel) = self.add_apps_panel.borrow_mut().take() else { return };
        panel_motion::dismiss(&panel.scrim, animated);
        self.retired_overlays.borrow_mut().push(RetiredOverlay::AddApps(panel));
        self.sync_hover_gates();
    }

    fn confirm_add_apps(&self, folder_id: u64, paths: &[String]) {
        {
            let mut catalog = self.catalog.borrow_mut();
            catalog.layout.add_apps_to_folder(folder_id, paths);
            catalog.save();
        }
        self.close_add_apps();
        self.refresh_all_grids();
        toast::show(self.mtm, &self.root, &format!("已添加 {} 个应用", paths.len()));
    }

    // MARK: - 拖出文件夹

    /// 把应用拖出文件夹：放回主网格末尾，并把仍在进行的拖拽“接力”给主网格，
    /// 这样应用会跟着指针走，松手时落在指针所在的位置（而不是固定丢到最后一页）。
    pub(super) fn eject_from_folder(&self, index: usize) {
        let Some(id) = self.open_folder_id.get() else { return };
        {
            let mut catalog = self.catalog.borrow_mut();
            catalog.layout.eject_from_folder(id, index);
            catalog.save();
        }

        // 拖出瞬间直接收起文件夹，避免一边淡出玻璃一边拖拽造成掉帧；
        // 后续的拖动 / 松手事件由 `begin_adopted_drag` 装的监视器交给主网格。
        self.close_folder_with(false);

        // 被拖出的应用刚被追加到最后；`close_folder` 已经刷新了主网格。
        let Some(last) = self.displayed.borrow().len().checked_sub(1) else { return };
        if let Some(event) = NSApplication::sharedApplication(self.mtm).currentEvent() {
            self.grid.begin_adopted_drag(last, event.locationInWindow());
        }
    }
}
