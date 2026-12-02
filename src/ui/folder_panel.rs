//! 文件夹弹层：暗色遮罩 + 居中的玻璃面板，面板里是标题输入框和一个小型 `GridView`。
//!
//! 层级（从下到上）：
//! ```text
//! scrim (ClickView, 点空白处关闭)
//! └── glass panel (Liquid Glass)
//!     └── content
//!         ├── GridView   文件夹内的应用，支持拖动排序 / 拖出
//!         └── title      可编辑的文件夹名称
//! ```

use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSControlTextDidChangeNotification, NSFocusRingType, NSFont, NSTextAlignment,
    NSTextField, NSView,
};
use objc2_foundation::{
    MainThreadMarker, NSNotification, NSNotificationCenter, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};

use super::click_view::ClickView;
use super::glass::{GlassStyle, make_glass};
use super::grid::{GridBehavior, GridCallbacks, GridConfig, GridEntry, GridView};
use super::icons::IconCache;

const PANEL_CORNER_RADIUS: f64 = 40.0;
const TITLE_HEIGHT: f64 = 28.0;

pub struct FolderPanel {
    /// 加到主视图最上层的遮罩，内含整个弹层。
    pub scrim: Retained<ClickView>,
    pub grid: Retained<GridView>,
    _title: Retained<NSTextField>,
    _title_observer: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

pub struct FolderPanelParams {
    pub container: NSSize,
    pub title: String,
    pub icons: Rc<IconCache>,
    pub grid_callbacks: GridCallbacks,
    pub behavior: GridBehavior,
    pub on_dismiss: Rc<dyn Fn()>,
    pub on_rename: Rc<dyn Fn(String)>,
}

impl FolderPanel {
    pub fn new(mtm: MainThreadMarker, params: FolderPanelParams) -> Self {
        let container = params.container;
        let panel_size = NSSize::new((container.width * 0.62).min(880.0), (container.height * 0.66).min(600.0));

        let content = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), panel_size));

        let grid = GridView::new(
            mtm,
            content.bounds(),
            folder_grid_config(params.behavior),
            params.icons,
            params.grid_callbacks,
        );
        content.addSubview(&grid);

        let title = make_title_field(mtm, &params.title, panel_size);
        content.addSubview(&title);
        let observer = observe_title(&title, params.on_rename);

        let panel_origin = NSPoint::new(
            (container.width - panel_size.width) / 2.0,
            (container.height - panel_size.height) / 2.0,
        );
        let glass = make_glass(
            mtm,
            NSRect::new(panel_origin, panel_size),
            PANEL_CORNER_RADIUS,
            GlassStyle::Regular,
            &content,
        );
        glass.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin
                | NSAutoresizingMaskOptions::ViewMaxXMargin
                | NSAutoresizingMaskOptions::ViewMinYMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );

        let dismiss = params.on_dismiss;
        let scrim = ClickView::new(
            mtm,
            NSRect::new(NSPoint::new(0.0, 0.0), container),
            0.25,
            move || dismiss(),
        );
        scrim.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        scrim.addSubview(&glass);

        Self { scrim, grid, _title: title, _title_observer: observer }
    }

    pub fn set_entries(&self, entries: Vec<GridEntry>) {
        self.grid.set_entries(entries);
    }
}

impl Drop for FolderPanel {
    /// 通知中心会一直持有观察者的 block，不移除就会泄漏。
    fn drop(&mut self) {
        // SAFETY: 观察者是 `observe_title` 注册时返回的令牌，且只移除这一次。
        unsafe {
            let token: &objc2::runtime::AnyObject = self._title_observer.as_ref();
            NSNotificationCenter::defaultCenter().removeObserver(token);
        }
    }
}

/// 文件夹内的网格：5 列 3 行，标题栏紧凑不浪费高度，底部留白也更小。
fn folder_grid_config(behavior: GridBehavior) -> GridConfig {
    GridConfig {
        cols: 5,
        rows: 3,
        top_inset: 58.0,
        bottom_inset: 24.0,
        side_ratio: 0.05,
        max_icon: 96.0,
        icon_scale: 1.0,
        show_labels: true,
        allow_eject: true,
        behavior,
    }
}

fn make_title_field(mtm: MainThreadMarker, title: &str, panel: NSSize) -> Retained<NSTextField> {
    let field = NSTextField::new(mtm);
    field.setStringValue(&NSString::from_str(title));
    field.setBordered(false);
    field.setDrawsBackground(false);
    field.setFocusRingType(NSFocusRingType::None);
    field.setAlignment(NSTextAlignment::Center);
    field.setFont(Some(&NSFont::boldSystemFontOfSize(20.0)));
    field.setTextColor(Some(&NSColor::whiteColor()));
    if let Some(cell) = field.cell() {
        cell.setUsesSingleLineMode(true);
        cell.setWraps(false);
        cell.setScrollable(true);
    }
    let height = field.intrinsicContentSize().height.ceil().max(TITLE_HEIGHT);
    field.setFrame(NSRect::new(
        NSPoint::new(60.0, panel.height - height - 18.0),
        NSSize::new(panel.width - 120.0, height),
    ));
    field
}

fn observe_title(
    field: &Retained<NSTextField>,
    on_rename: Rc<dyn Fn(String)>,
) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let observed = field.clone();
    let block = RcBlock::new(move |_notification: NonNull<NSNotification>| {
        on_rename(observed.stringValue().to_string());
    });
    // SAFETY: 通知名是系统常量；block 只在主线程调用，闭包只访问主线程对象。
    unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSControlTextDidChangeNotification),
            Some(field),
            None,
            &block,
        )
    }
}
