//! 视图装配：创建窗口里的各个组件并接上回调。只在 `Controller::new` 时调用一次。

use std::ptr::NonNull;
use std::rc::{Rc, Weak};

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSApplicationDidResignActiveNotification, NSAutoresizingMaskOptions, NSButton, NSColor, NSImage, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
};
use objc2_foundation::{
    MainThreadMarker, NSNotification, NSNotificationCenter, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};

use super::{Controller, context};
use crate::settings::Settings;
use crate::ui::action_target::ActionTarget;
use crate::ui::click_view::ClickView;
use crate::ui::glass::make_gloss_pill;
use crate::ui::grid::{GridBehavior, GridCallbacks, GridConfig, GridView};
use crate::ui::icons::IconCache;
use crate::ui::panel_motion;
use crate::ui::page_dots::PageDots;
use crate::ui::search_bar::{SEARCH_HEIGHT, SEARCH_WIDTH, SearchBar};

/// 搜索栏顶边距离屏幕顶部的距离。
const TOP_BAR_MARGIN: f64 = 56.0;
/// 搜索框与设置按钮之间的间距。
const TOP_BAR_GAP: f64 = 14.0;
/// 点击设置按钮时，齿轮从这个倍数弹回 1。
const GEAR_PRESS_SCALE: f64 = 0.72;

/// 背景：系统毛玻璃（透出并模糊壁纸）+ 一层压暗。设置里可以调整。
pub struct Backdrop {
    blur: Retained<NSVisualEffectView>,
    dim: Retained<ClickView>,
}

impl Backdrop {
    /// `模糊背景` 时在壁纸上叠毛玻璃；`直接显示桌面` 时只留压暗层，壁纸原样透出。
    /// 压暗完全由用户滑块决定，不再强制下限。
    pub fn apply(&self, settings: &Settings) {
        self.blur.setHidden(!settings.backdrop_blur);
        self.dim.set_dim(settings.backdrop_dim);
    }
}

pub struct TopBar {
    pub container: Retained<NSView>,
    pub search: SearchBar,
    pub gear_target: Retained<ActionTarget>,
}

pub fn add_backdrop(mtm: MainThreadMarker, root: &NSView, settings: &Settings) -> Backdrop {
    let blur = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), root.bounds());
    blur.setMaterial(NSVisualEffectMaterial::HUDWindow);
    blur.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    blur.setState(NSVisualEffectState::Active);
    blur.setAutoresizingMask(fill_mask());
    root.addSubview(&blur);

    let dim = ClickView::new(mtm, root.bounds(), 0.0, || {});
    dim.setAutoresizingMask(fill_mask());
    root.addSubview(&dim);

    let backdrop = Backdrop { blur, dim };
    backdrop.apply(settings);
    backdrop
}

/// 把设置翻译成网格配置。
pub fn grid_config(settings: &Settings) -> GridConfig {
    GridConfig {
        cols: settings.columns,
        rows: settings.rows,
        top_inset: 130.0,
        bottom_inset: 120.0,
        side_ratio: 0.1,
        max_icon: 144.0,
        icon_scale: settings.icon_scale,
        show_labels: settings.show_labels,
        allow_eject: false,
        behavior: grid_behavior(settings),
    }
}

pub fn grid_behavior(settings: &Settings) -> GridBehavior {
    GridBehavior {
        swipe_enabled: settings.swipe_enabled,
        flip_ratio: settings.flip_distance_ratio(),
        invert_swipe: settings.invert_swipe,
        wheel_paging: settings.wheel_paging,
        pinch_to_close: settings.pinch_to_close,
        haptics: settings.haptics,
        animations: settings.animations,
        edge_flip_delay: settings.edge_flip_delay,
    }
}

pub fn add_main_grid(
    mtm: MainThreadMarker,
    root: &NSView,
    icons: &Rc<IconCache>,
    weak: &Weak<Controller>,
    settings: &Settings,
) -> Retained<GridView> {
    let callbacks = GridCallbacks {
        on_activate: Rc::new(bind!(weak, |c, index| c.activate(index))),
        on_move: Rc::new(bind!(weak, |c, from, to| c.move_entry(from, to))),
        on_merge: Rc::new(bind!(weak, |c, from, onto| c.merge_entry(from, onto))),
        on_blank_click: Rc::new(bind!(weak, |c| c.hide(true))),
        on_context_menu: context::menu_callback(weak, Controller::show_main_context_menu),
        on_page_changed: Rc::new(bind!(weak, |c, page, count| c.sync_page_dots(page, count))),
        ..GridCallbacks::default()
    };

    let grid = GridView::new(mtm, root.bounds(), grid_config(settings), icons.clone(), callbacks);
    grid.setAutoresizingMask(fill_mask());
    root.addSubview(&grid);
    grid
}

/// 顶部栏：玻璃搜索框 + 右侧的设置按钮。位置由 `Controller::layout_top_bar` 在窗口尺寸变化时重新计算。
pub fn add_top_bar(mtm: MainThreadMarker, root: &NSView, weak: &Weak<Controller>) -> TopBar {
    let width = SEARCH_WIDTH + TOP_BAR_GAP + SEARCH_HEIGHT;
    let container = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, SEARCH_HEIGHT)));

    let search = SearchBar::new(
        mtm,
        bind!(weak, |c, text| c.search_changed(&text)),
        bind!(weak, |c| c.submit_search()),
    );
    search.view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(SEARCH_WIDTH, SEARCH_HEIGHT)));
    container.addSubview(&search.view);

    let (gear, gear_target) = make_gear_button(mtm, bind!(weak, |c| c.open_settings()));
    gear.setFrame(NSRect::new(
        NSPoint::new(SEARCH_WIDTH + TOP_BAR_GAP, 0.0),
        NSSize::new(SEARCH_HEIGHT, SEARCH_HEIGHT),
    ));
    container.addSubview(&gear);

    root.addSubview(&container);
    TopBar { container, search, gear_target }
}

/// 把顶部栏摆到屏幕顶部：搜索框保持水平居中，设置按钮在它右侧。
pub fn position_top_bar(container: &NSView, root_size: NSSize) {
    let origin = NSPoint::new((root_size.width - SEARCH_WIDTH) / 2.0, root_size.height - TOP_BAR_MARGIN - SEARCH_HEIGHT);
    container.setFrameOrigin(origin);
}

/// 设置按钮：玻璃圆底 + 齿轮图标。点击时齿轮“按下再弹起”，再执行 `on_click`。
/// 齿轮在按钮里的显示尺寸（点）：足够大才看得清形状，又不贴边。
const GEAR_ICON_SIZE: f64 = 24.0;

fn make_gear_button(mtm: MainThreadMarker, on_click: impl Fn() + 'static) -> (Retained<NSView>, Retained<ActionTarget>) {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str("gearshape.fill"), None);
    // 把符号图放大到固定点数：SF Symbol 默认渲染尺寸太小，容易在圆形底里显得空。
    if let Some(image) = &image {
        image.setSize(NSSize::new(GEAR_ICON_SIZE, GEAR_ICON_SIZE));
    }
    let size = NSSize::new(SEARCH_HEIGHT, SEARCH_HEIGHT);

    // 先创建没有 target 的按钮，因为点击闭包需要持有按钮本身（用来播放按下动画）。
    // SAFETY: 不设置 target / action，稍后统一设置；`mtm` 保证在主线程。
    let button = unsafe {
        match image {
            Some(image) => NSButton::buttonWithImage_target_action(&image, None, None, mtm),
            None => NSButton::buttonWithTitle_target_action(&NSString::from_str("设置"), None, None, mtm),
        }
    };
    button.setBordered(false);
    button.setContentTintColor(Some(&NSColor::whiteColor()));
    button.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), size));

    let pressed = button.clone();
    let target = ActionTarget::new(mtm, move || {
        panel_motion::pop(&pressed, GEAR_PRESS_SCALE);
        on_click();
    });
    // SAFETY: `fire:` 由 `ActionTarget` 实现。
    unsafe {
        button.setTarget(Some(&target));
        button.setAction(Some(ActionTarget::selector()));
    }

    let glass = make_gloss_pill(mtm, NSRect::new(NSPoint::new(0.0, 0.0), size), &button);
    (glass, target)
}

pub fn add_page_dots(mtm: MainThreadMarker, root: &NSView, grid: &Retained<GridView>) -> PageDots {
    let grid = grid.clone();
    let dots = PageDots::new(mtm, move |page| grid.show_page(page, true));
    root.addSubview(dots.view());
    dots
}

pub fn fill_mask() -> NSAutoresizingMaskOptions {
    NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable
}

/// 切换到其它应用时（Cmd-Tab、点击别处）自动收起启动台——除非用户在设置里关闭了这个行为。
pub fn observe_resign_active(weak: &Weak<Controller>) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let weak = weak.clone();
    let block = block2::RcBlock::new(move |_note: NonNull<NSNotification>| {
        if let Some(controller) = weak.upgrade() {
            controller.on_resign_active();
        }
    });
    // SAFETY: 通知名是系统常量；block 在主线程调用。
    unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidResignActiveNotification),
            None,
            None,
            &block,
        )
    }
}

pub fn bind_key_handler(weak: &Weak<Controller>) -> impl Fn(&objc2_app_kit::NSEvent) -> bool + 'static {
    let weak = weak.clone();
    move |event| weak.upgrade().is_some_and(|controller| controller.handle_key(event))
}
