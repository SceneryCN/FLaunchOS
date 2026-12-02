//! 业务动作：用户点击、拖拽、搜索、操作文件夹之后，数据与界面应该如何变化。

use std::rc::Rc;

use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSRunLoop, NSString, NSURL};

use super::{Controller, context, setup};
use crate::catalog::Slot;
use crate::ui::folder_panel::{FolderPanel, FolderPanelParams};
use crate::ui::grid::{EntryKind, GridCallbacks, GridEntry};
use crate::ui::panel_motion;

/// 每个定时器节拍预热多少个图标。太大会卡住主线程，太小预热太慢。
const WARM_UP_BATCH: usize = 4;

impl Controller {
    // MARK: - 条目生成

    fn main_entries(&self) -> Vec<GridEntry> {
        let catalog = self.catalog.borrow();
        catalog
            .slots()
            .iter()
            .map(|slot| match slot {
                Slot::App { path } => GridEntry::app(path, catalog.name_of(path)),
                Slot::Folder(folder) => GridEntry::folder(folder.id, &folder.name, &folder.apps),
            })
            .collect()
    }

    fn search_entries(&self, query: &str) -> Vec<GridEntry> {
        let catalog = self.catalog.borrow();
        catalog.search(query).iter().map(|path| GridEntry::app(path, catalog.name_of(path))).collect()
    }

    fn is_searching(&self) -> bool {
        !self.search.text().trim().is_empty()
    }

    /// 根据当前是否在搜索，重新生成主网格内容。
    pub(super) fn refresh_main_grid(&self) {
        let query = self.search.text();
        let entries = if query.trim().is_empty() { self.main_entries() } else { self.search_entries(&query) };
        *self.displayed.borrow_mut() = entries.clone();
        self.grid.set_entries(entries);
        self.grid.announce_page();
    }

    // MARK: - 主网格回调

    pub(super) fn activate(self: &Rc<Self>, index: usize) {
        let Some(entry) = self.displayed.borrow().get(index).cloned() else { return };
        match entry.kind {
            EntryKind::App => self.launch(&entry.key),
            EntryKind::Folder => {
                if let Some(id) = entry.key.strip_prefix("folder:").and_then(|id| id.parse().ok()) {
                    self.open_folder(id);
                }
            }
            EntryKind::Add => {}
        }
    }

    pub(super) fn move_entry(&self, from: usize, to: usize) {
        // 搜索结果是临时视图，不允许改变真实排布。
        if self.is_searching() {
            return;
        }
        let mut catalog = self.catalog.borrow_mut();
        catalog.layout.move_slot(from, to);
        catalog.save();
        drop(catalog);
        self.refresh_main_grid();
    }

    pub(super) fn merge_entry(&self, from: usize, onto: usize) {
        if self.is_searching() {
            return;
        }
        let mut catalog = self.catalog.borrow_mut();
        catalog.layout.merge_into(from, onto);
        catalog.save();
        drop(catalog);

        // 合并后不打开文件夹：用户可以接着拖下一个，想看内容时再点开。
        self.refresh_main_grid();
    }

    pub(super) fn sync_page_dots(&self, page: usize, count: usize) {
        self.dots.update(page, count, self.root.bounds().size.width);
    }

    // MARK: - 搜索

    pub(super) fn search_changed(&self, _text: &str) {
        self.refresh_main_grid();
        self.grid.show_page(0, false);
    }

    /// 回车：启动搜索结果的第一项。
    pub(super) fn submit_search(self: &Rc<Self>) {
        if self.is_searching() {
            self.activate(0);
        }
    }

    pub(super) fn clear_search(&self) {
        self.search.clear();
        self.refresh_main_grid();
    }

    // MARK: - 启动应用

    pub(super) fn launch(self: &Rc<Self>, path: &str) {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        NSWorkspace::sharedWorkspace().openURL(&url);
        if self.settings.borrow().close_after_launch {
            self.hide(true);
        }
    }

    // MARK: - 文件夹

    pub(super) fn open_folder(self: &Rc<Self>, id: u64) {
        self.close_folder();
        let Some(folder) = self.catalog.borrow().folder(id).cloned() else { return };

        let weak = Rc::downgrade(self);
        let grid_callbacks = GridCallbacks {
            on_activate: Rc::new(bind!(weak, |c, index| c.activate_in_folder(index))),
            on_move: Rc::new(bind!(weak, |c, from, to| c.move_in_folder(from, to))),
            on_eject: Rc::new(bind!(weak, |c, index| c.eject_from_folder(index))),
            on_context_menu: context::menu_callback(&weak, Controller::show_folder_context_menu),
            ..GridCallbacks::default()
        };
        let panel = FolderPanel::new(
            self.mtm,
            FolderPanelParams {
                container: self.root.bounds().size,
                title: folder.name.clone(),
                icons: self.icons.clone(),
                grid_callbacks,
                behavior: setup::grid_behavior(&self.settings.borrow()),
                on_dismiss: Rc::new(bind!(weak, |c| c.close_folder())),
                on_rename: Rc::new(bind!(weak, |c, name| c.rename_open_folder(name))),
            },
        );

        self.root.addSubview(&panel.scrim);
        if self.animations_enabled() {
            panel_motion::present(&panel.scrim);
        }
        self.open_folder_id.set(Some(id));
        *self.folder.borrow_mut() = Some(panel);
        self.sync_hover_gates();
        self.refresh_folder_panel();
    }

    pub(super) fn close_folder(&self) {
        self.close_folder_with(self.animations_enabled());
    }

    pub(super) fn close_folder_with(&self, animated: bool) {
        let Some(panel) = self.folder.borrow_mut().take() else { return };
        panel_motion::dismiss(&panel.scrim, animated);
        self.open_folder_id.set(None);
        // 先“停尸”再释放，原因见 `retired_folder` 的注释。
        *self.retired_folder.borrow_mut() = Some(panel);
        self.window.makeFirstResponder(Some(&self.grid));
        self.sync_hover_gates();
        // 标题可能被改过，缩略图也可能变了。
        self.refresh_main_grid();
    }

    pub(super) fn is_folder_open(&self) -> bool {
        self.open_folder_id.get().is_some()
    }

    /// 是否有任何一层弹窗（文件夹 / 设置 / 卸载）盖在主网格上。弹窗打开时，键盘不应再驱动主网格。
    pub(super) fn any_overlay_open(&self) -> bool {
        self.is_folder_open()
            || self.settings_panel.borrow().is_some()
            || self.uninstall_panel.borrow().is_some()
            || self.add_apps_panel.borrow().is_some()
    }

    /// 按当前打开的弹层同步各网格的悬停开关：有上层弹层盖住时彻底禁止下层网格响应 hover。
    pub(super) fn sync_hover_gates(&self) {
        self.grid.set_hover_enabled(!self.any_overlay_open());
        if let Some(folder) = self.folder.borrow().as_ref() {
            let covered = self.settings_panel.borrow().is_some()
                || self.uninstall_panel.borrow().is_some()
                || self.add_apps_panel.borrow().is_some();
            folder.grid.set_hover_enabled(!covered);
        }
    }

    pub(super) fn animations_enabled(&self) -> bool {
        self.settings.borrow().animations
    }

    /// 主网格和文件夹弹层都按最新数据重绘。
    pub(super) fn refresh_all_grids(&self) {
        self.refresh_main_grid();
        self.refresh_folder_panel();
    }

    pub(super) fn refresh_folder_panel(&self) {
        let Some(id) = self.open_folder_id.get() else { return };
        let entries: Vec<GridEntry> = {
            let catalog = self.catalog.borrow();
            match catalog.folder(id) {
                Some(folder) => folder
                    .apps
                    .iter()
                    .map(|path| GridEntry::app(path, catalog.name_of(path)))
                    // 末尾固定一个“＋ 添加”按钮。
                    .chain(std::iter::once(GridEntry::add_button()))
                    .collect(),
                None => Vec::new(),
            }
        };
        if let Some(panel) = self.folder.borrow().as_ref() {
            panel.set_entries(entries);
        }
    }

    fn activate_in_folder(self: &Rc<Self>, index: usize) {
        let path = self
            .open_folder_id
            .get()
            .and_then(|id| self.catalog.borrow().folder(id).and_then(|folder| folder.apps.get(index).cloned()));
        match path {
            Some(path) => self.launch(&path),
            // 没有对应的应用：点的是末尾的“＋ 添加”。
            None => self.open_add_apps(),
        }
    }

    fn move_in_folder(&self, from: usize, to: usize) {
        let Some(id) = self.open_folder_id.get() else { return };
        let mut catalog = self.catalog.borrow_mut();
        catalog.layout.move_within_folder(id, from, to);
        catalog.save();
        drop(catalog);
        self.refresh_folder_panel();
    }

    fn rename_open_folder(&self, name: String) {
        let Some(id) = self.open_folder_id.get() else { return };
        let mut catalog = self.catalog.borrow_mut();
        catalog.layout.rename_folder(id, name);
        catalog.save();
    }

    // MARK: - 图标预热

    /// 在主线程上分批加载图标：每批很小，批与批之间让出 run loop，界面始终保持响应。
    /// 用户第一次打开时，图标基本已经在缓存里，所以显示是瞬时的。
    pub(super) fn warm_up_icons(self: &Rc<Self>) {
        let paths = Rc::new(self.catalog.borrow().layout.all_app_paths());
        // 预热的尺寸必须与网格真正使用的一致，否则缓存不会命中。
        let pixels = self.grid.icon_pixels();
        schedule_batches(paths, pixels, 0, Rc::downgrade(self));
    }
}

/// 递归调度：加载一批 → 通过主队列的 run loop 再调度下一批。
fn schedule_batches(paths: Rc<Vec<String>>, pixels: usize, start: usize, weak: std::rc::Weak<Controller>) {
    use objc2_foundation::NSTimer;
    use std::ptr::NonNull;

    if start >= paths.len() {
        return;
    }
    let block = block2::RcBlock::new(move |_timer: NonNull<NSTimer>| {
        let Some(controller) = weak.upgrade() else { return };
        let end = (start + WARM_UP_BATCH).min(paths.len());
        for path in &paths[start..end] {
            controller.icons.image_for(path, pixels);
        }
        schedule_batches(paths.clone(), pixels, end, weak.clone());
    });
    // SAFETY: block 只在主线程的 run loop 中执行；`CommonModes` 保证拖拽 / 滚动期间也能继续预热。
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(0.004, false, &block);
        NSRunLoop::currentRunLoop().addTimer_forMode(&timer, objc2_foundation::NSRunLoopCommonModes);
    }
}
