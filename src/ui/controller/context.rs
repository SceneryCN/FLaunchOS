//! 右键菜单：应用、文件夹、文件夹里的应用各有一套菜单项。
//!
//! 菜单由 `MenuBuilder` 构造并弹出；弹出是同步的（菜单关闭后才返回），
//! 选中的动作在返回之前就已经执行，所以动作里不能持有对 `menu_targets` 的借用。

use std::rc::{Rc, Weak};

use objc2_app_kit::{NSEvent, NSView, NSWorkspace};
use objc2_foundation::{NSArray, NSString, NSURL};

use super::Controller;
use crate::catalog::uninstall::{is_protected, read_identity};
use crate::ui::grid::{ContextMenuCallback, EntryKind};
use crate::ui::menu_kit::MenuBuilder;
use crate::ui::toast;

/// 菜单回调的类型。写成函数是为了把闭包参数里的引用生命周期固定为“每次调用都任意”，
/// 直接在 `Rc::new(|…|)` 里写闭包，编译器推断不出这一点。
pub(super) type ShowMenu = fn(&Rc<Controller>, usize, &NSEvent, &NSView);

pub(super) fn menu_callback(weak: &Weak<Controller>, show: ShowMenu) -> ContextMenuCallback {
    let weak = weak.clone();
    Rc::new(move |index: usize, event: &NSEvent, view: &NSView| {
        if let Some(controller) = weak.upgrade() {
            show(&controller, index, event, view);
        }
    })
}

impl Controller {
    /// 主网格里的右键菜单。
    pub(super) fn show_main_context_menu(self: &Rc<Self>, index: usize, event: &NSEvent, view: &NSView) {
        let Some(entry) = self.displayed.borrow().get(index).cloned() else { return };
        let weak = Rc::downgrade(self);

        let menu = match entry.kind {
            EntryKind::App => self.app_menu(MenuBuilder::new(self.mtm), &entry.key, None),
            EntryKind::Add => return,
            EntryKind::Folder => {
                let id: Option<u64> = entry.key.strip_prefix("folder:").and_then(|id| id.parse().ok());
                let (open_weak, dissolve_weak) = (weak.clone(), weak);
                MenuBuilder::new(self.mtm)
                    .item("打开文件夹", id.is_some(), move || {
                        if let (Some(c), Some(id)) = (open_weak.upgrade(), id) {
                            c.open_folder(id);
                        }
                    })
                    .separator()
                    .item("解散文件夹", id.is_some(), move || {
                        if let (Some(c), Some(id)) = (dissolve_weak.upgrade(), id) {
                            c.dissolve_folder(id);
                        }
                    })
            }
        };
        *self.menu_targets.borrow_mut() = menu.popup(event, view);
    }

    /// 文件夹弹层里的右键菜单。
    pub(super) fn show_folder_context_menu(self: &Rc<Self>, index: usize, event: &NSEvent, view: &NSView) {
        let Some(id) = self.open_folder_id.get() else { return };
        let path = self.catalog.borrow().folder(id).and_then(|folder| folder.apps.get(index).cloned());
        let Some(path) = path else { return };

        let menu = self.app_menu(MenuBuilder::new(self.mtm), &path, Some(index));
        *self.menu_targets.borrow_mut() = menu.popup(event, view);
    }

    /// 应用的通用菜单项。`folder_index` 是它在当前打开的文件夹里的位置（不在文件夹里则为 `None`）。
    fn app_menu(self: &Rc<Self>, builder: MenuBuilder, path: &str, folder_index: Option<usize>) -> MenuBuilder {
        let weak = Rc::downgrade(self);
        let name = self.catalog.borrow().name_of(path).to_owned();
        let identity = read_identity(std::path::Path::new(path), &name);
        let can_uninstall = !is_protected(&identity.path, identity.bundle_id.as_deref());
        let owned = |path: &str| path.to_owned();

        let (open_weak, reveal_weak, hide_weak, uninstall_weak) = (weak.clone(), weak.clone(), weak.clone(), weak.clone());
        let (open_path, reveal_path, hide_path, uninstall_path) = (owned(path), owned(path), owned(path), owned(path));

        let mut builder = builder
            .item("打开", true, move || {
                if let Some(c) = open_weak.upgrade() {
                    c.launch(&open_path);
                }
            })
            .item("在 Finder 中显示", true, move || {
                if let Some(c) = reveal_weak.upgrade() {
                    c.reveal_in_finder(&reveal_path);
                }
            })
            .separator();

        if let Some(index) = folder_index {
            let eject_weak = weak;
            builder = builder.item("移出文件夹", true, move || {
                if let Some(c) = eject_weak.upgrade() {
                    c.eject_from_folder(index);
                }
            });
        }

        builder
            .item("从启动台隐藏", true, move || {
                if let Some(c) = hide_weak.upgrade() {
                    c.hide_app(&hide_path);
                }
            })
            .separator()
            .item(
                &if can_uninstall { format!("卸载“{name}”…") } else { "系统应用，无法卸载".to_owned() },
                can_uninstall,
                move || {
                    if let Some(c) = uninstall_weak.upgrade() {
                        c.begin_uninstall(uninstall_path.clone());
                    }
                },
            )
    }

    fn reveal_in_finder(self: &Rc<Self>, path: &str) {
        // 启动台窗口层级很高，不收起的话 Finder 窗口会被盖在后面。
        self.hide(true);
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_slice(&[&*url]));
    }

    /// 隐藏应用：只是不在启动台显示，应用本身不动；可在设置里恢复。
    fn hide_app(&self, path: &str) {
        let name = self.catalog.borrow().name_of(path).to_owned();
        {
            let mut settings = self.settings.borrow_mut();
            if !settings.hidden_apps.iter().any(|hidden| hidden == path) {
                settings.hidden_apps.push(path.to_owned());
            }
            settings.save();
            self.catalog.borrow_mut().set_hidden(&settings.hidden_apps);
        }
        self.refresh_all_grids();
        toast::show(self.mtm, &self.root, &format!("已隐藏“{name}”，可在设置中恢复"));
    }

    fn dissolve_folder(&self, id: u64) {
        let mut catalog = self.catalog.borrow_mut();
        catalog.layout.dissolve_folder(id);
        catalog.save();
        drop(catalog);
        self.refresh_main_grid();
    }
}
