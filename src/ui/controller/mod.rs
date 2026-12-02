//! 启动台控制器：把数据层（`Catalog`）、设置（`Settings`）和各个视图组件粘合起来。
//!
//! ```text
//!   用户操作 ──▶ GridView / SearchBar / 设置面板 / 卸载面板 （只负责“看和点”）
//!                     │ 回调
//!                     ▼
//!               Controller ──▶ Catalog（排布）· Settings（偏好）· system（废纸篓、登录项……）
//!                     │
//!                     └──▶ 重新生成 GridEntry / 重新应用配置，刷新视图
//! ```
//!
//! 文件分工：
//! - `mod.rs`：结构体与构造；`setup.rs`：视图装配；
//! - `actions.rs`：点击、拖拽、搜索、文件夹；
//! - `context.rs`：右键菜单；`folder_edit.rs`：文件夹批量添加 / 拖出；`uninstall.rs`：卸载流程；`settings.rs`：设置的应用；
//! - `keys.rs`：键盘；`presentation.rs`：显示 / 隐藏 / 动画。

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSScreen, NSView};
use objc2_foundation::{MainThreadMarker, NSObjectProtocol, NSPoint, NSRect, NSSize};

use super::action_target::ActionTarget;
use super::add_apps_panel::AddAppsPanel;
use super::folder_panel::FolderPanel;
use super::grid::{GridEntry, GridView};
use super::icons::IconCache;
use super::overlay_window::OverlayWindow;
use super::page_dots::PageDots;
use super::search_bar::SearchBar;
use super::settings_panel::SettingsPanel;
use super::uninstall_panel::UninstallPanel;
use crate::catalog::Catalog;
use crate::hotkey::HotkeyManager;
use crate::settings::Settings;

/// 把“弱引用 + 升级”的样板代码收拢：回调里拿到 `Controller` 就执行，已销毁则忽略。
/// 回调由视图持有、视图又被控制器持有，用强引用会形成循环，所以必须用弱引用。
macro_rules! bind {
    ($weak:expr, |$controller:ident $(, $arg:ident)*| $body:expr) => {{
        let weak = $weak.clone();
        move |$($arg),*| {
            if let Some($controller) = weak.upgrade() {
                $body
            }
        }
    }};
}

// 宏必须先于子模块声明，子模块才能看到它。
mod actions;
mod context;
mod folder_edit;
mod keys;
mod presentation;
mod settings;
mod setup;
mod uninstall;

pub struct Controller {
    mtm: MainThreadMarker,
    window: Retained<OverlayWindow>,
    root: Retained<NSView>,
    backdrop: setup::Backdrop,
    grid: Retained<GridView>,
    search: SearchBar,
    top_bar: Retained<NSView>,
    dots: PageDots,
    icons: Rc<IconCache>,
    catalog: RefCell<Catalog>,
    settings: RefCell<Settings>,
    hotkeys: RefCell<Option<HotkeyManager>>,
    /// 主网格当前显示的条目（搜索模式下是搜索结果），用于把“第 N 个”还原成业务对象。
    displayed: RefCell<Vec<GridEntry>>,
    folder: RefCell<Option<FolderPanel>>,
    open_folder_id: Cell<Option<u64>>,
    settings_panel: RefCell<Option<SettingsPanel>>,
    uninstall_panel: RefCell<Option<UninstallPanel>>,
    add_apps_panel: RefCell<Option<AddAppsPanel>>,
    /// 刚关闭的弹层先“停尸”在这里，下次再释放：
    /// 关闭可能发生在弹层自己的鼠标回调里（拖出文件夹），当场释放会让正在运行的方法失去 `self`。
    retired_folder: RefCell<Option<FolderPanel>>,
    retired_overlays: RefCell<Vec<RetiredOverlay>>,
    /// 右键菜单项的 target：菜单关闭后动作才会触发，所以要保留到下一次弹出菜单。
    menu_targets: RefCell<Vec<Retained<ActionTarget>>>,
    visible: Cell<bool>,
    _gear_target: Retained<ActionTarget>,
    _resign_observer: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

/// 同 `retired_folder`：设置 / 卸载面板在自己的按钮回调里被关闭时，需要延后释放。
#[allow(dead_code)]
enum RetiredOverlay {
    Settings(SettingsPanel),
    Uninstall(UninstallPanel),
    AddApps(AddAppsPanel),
}

impl Controller {
    pub fn new(mtm: MainThreadMarker) -> Rc<Self> {
        let settings = Settings::load();
        let catalog = Catalog::load(&settings.hidden_apps);
        let icons = IconCache::shared();
        let frame = NSScreen::mainScreen(mtm).map_or_else(
            || NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0)),
            |screen| screen.frame(),
        );

        Rc::new_cyclic(|weak: &Weak<Controller>| {
            let window = OverlayWindow::new(mtm, frame);
            let root = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), frame.size));
            window.setContentView(Some(&root));

            let backdrop = setup::add_backdrop(mtm, &root, &settings);
            let grid = setup::add_main_grid(mtm, &root, &icons, weak, &settings);
            let top_bar = setup::add_top_bar(mtm, &root, weak);
            setup::position_top_bar(&top_bar.container, frame.size);
            let dots = setup::add_page_dots(mtm, &root, &grid);

            window.set_key_handler(Rc::new(setup::bind_key_handler(weak)));

            Controller {
                mtm,
                window,
                root,
                backdrop,
                grid,
                search: top_bar.search,
                top_bar: top_bar.container,
                dots,
                icons,
                catalog: RefCell::new(catalog),
                settings: RefCell::new(settings),
                hotkeys: RefCell::new(None),
                displayed: RefCell::new(Vec::new()),
                folder: RefCell::new(None),
                open_folder_id: Cell::new(None),
                settings_panel: RefCell::new(None),
                uninstall_panel: RefCell::new(None),
                add_apps_panel: RefCell::new(None),
                retired_folder: RefCell::new(None),
                retired_overlays: RefCell::new(Vec::new()),
                menu_targets: RefCell::new(Vec::new()),
                visible: Cell::new(false),
                _gear_target: top_bar.gear_target,
                _resign_observer: setup::observe_resign_active(weak),
            }
        })
    }

    /// 启动后首次显示之前调用：生成条目并在后台逐步预热图标。
    pub fn prepare(self: &Rc<Self>) {
        self.refresh_main_grid();
        self.warm_up_icons();
    }

    /// 交出全局快捷键管理器，并按当前设置注册热键。
    pub fn attach_hotkeys(&self, manager: HotkeyManager) {
        *self.hotkeys.borrow_mut() = Some(manager);
        self.apply_hotkeys();
    }

    /// 窗口尺寸变化（换到另一块屏幕）后，顶部栏需要重新居中。
    fn layout_top_bar(&self) {
        setup::position_top_bar(&self.top_bar, self.root.bounds().size);
    }
}
