//! 设置面板：暗色遮罩 + 居中的玻璃面板，面板里是可滚动的表单。
//!
//! ```text
//! scrim (点空白处关闭)
//! └── glass
//!     └── content
//!         ├── 头部：Logo + 标题
//!         ├── 果冻 Tab 条：通用 / 布局 / 外观 / 手势 / 管理
//!         ├── 滚动区：当前 Tab 的 Form（切换 Tab 就是换文档视图）
//!         └── 底部：状态提示 + “完成”按钮
//! ```
//!
//! 面板只维护一份 `Settings` 副本，用户每改一项就把完整的新设置通过 `on_change` 交给控制器；
//! 控制器负责应用到界面并保存。

use std::cell::RefCell;
use std::rc::Rc;

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{NSAutoresizingMaskOptions, NSButton, NSColor, NSFont, NSImageView, NSScreen, NSScrollView, NSTextField, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use super::action_target::ActionTarget;
use super::assets::logo_image;
use super::click_view::ClickView;
use super::jelly_tabs::TabsView;
use super::layer_kit::{animate_once, gray};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGColor;
use objc2_quartz_core::CALayer;
use super::settings_tabs::{TAB_TITLES, TabDocuments, build_tabs};
use super::glass::{GlassStyle, make_glass};
use crate::settings::Settings;

const PANEL_WIDTH: f64 = 600.0;
const HEADER_HEIGHT: f64 = 84.0;
const FOOTER_HEIGHT: f64 = 64.0;
/// Tab 条本身的高度、左右边距，以及它在头部下方占用的总高度（含与内容之间的间隙）。
const TABS_HEIGHT: f64 = 36.0;
const TABS_SIDE_MARGIN: f64 = 28.0;
const TABS_ZONE: f64 = 48.0;

/// 设置面板里的“一次性操作”按钮。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsAction {
    SortByName,
    Rescan,
    RestoreHidden,
    Quit,
}

/// 系统级开关的当前状态（开机自启 / 固定到程序坞）。
pub struct ToggleState {
    pub available: bool,
    pub enabled: bool,
}

pub struct SettingsPanelParams {
    pub container: NSSize,
    pub settings: Settings,
    pub login: ToggleState,
    pub dock_pin: ToggleState,
    pub hidden_count: usize,
    pub on_change: Rc<dyn Fn(Settings)>,
    /// 修改开机自启；失败时返回原因，面板会还原开关并显示提示。
    pub on_login_change: Rc<dyn Fn(bool) -> Result<(), String>>,
    /// 修改固定到程序坞；失败时返回原因，面板会还原开关并显示提示。
    pub on_dock_pin_change: Rc<dyn Fn(bool) -> Result<(), String>>,
    pub on_action: Rc<dyn Fn(SettingsAction)>,
    pub on_dismiss: Rc<dyn Fn()>,
}

pub struct SettingsPanel {
    pub scrim: Retained<ClickView>,
    // 仅需“活着”：控件对 target 是弱引用。
    _targets: Vec<Retained<ActionTarget>>,
}

impl SettingsPanel {
    pub fn new(mtm: MainThreadMarker, params: SettingsPanelParams) -> Self {
        let container = params.container;
        let panel_size = NSSize::new(PANEL_WIDTH, (container.height * 0.82).min(760.0));
        let content = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), panel_size));

        // 滚动区夹在“Tab 条”和“底部栏”之间。
        let viewport = NSSize::new(panel_size.width, panel_size.height - HEADER_HEIGHT - TABS_ZONE - FOOTER_HEIGHT);

        // 层次（由深到浅）：内容“凹槽”（比玻璃略暗）→ 玻璃本身 → 底部栏 / 分组卡片（比玻璃亮一档）。
        // 凹槽把滚动区衬出一块更深的底，卡片浮在上面，层级一眼就能分清。
        content.addSubview(&make_tinted_band(
            mtm,
            NSRect::new(NSPoint::new(0.0, FOOTER_HEIGHT), viewport),
            gray(0.0, 0.16),
            true,
        ));
        content.addSubview(&make_tinted_band(
            mtm,
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(panel_size.width, FOOTER_HEIGHT)),
            gray(1.0, 0.045),
            false,
        ));

        content.addSubview(&make_header(mtm, panel_size));
        let status = make_status_label(mtm);
        content.addSubview(&status);

        let shared = Rc::new(RefCell::new(params.settings.clone()));
        let TabDocuments { documents, mut targets } =
            build_tabs(mtm, &params, &shared, &status, PANEL_WIDTH, viewport.height);
        let scroll = make_scroll_view(mtm, viewport);
        show_document(&scroll, &documents[0], false);
        content.addSubview(&scroll);

        let tabs = make_tabs(mtm, panel_size, &scroll, documents);
        content.addSubview(&tabs);

        let (done_button, done_target) = make_done_button(mtm, panel_size, params.on_dismiss.clone());
        content.addSubview(&done_button);
        targets.push(done_target);

        let glass = make_glass(
            mtm,
            NSRect::new(
                NSPoint::new((container.width - panel_size.width) / 2.0, (container.height - panel_size.height) / 2.0),
                panel_size,
            ),
            40.0,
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
        let scrim = ClickView::new(mtm, NSRect::new(NSPoint::new(0.0, 0.0), container), 0.3, move || dismiss());
        scrim.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        scrim.addSubview(&glass);

        Self { scrim, _targets: targets }
    }
}

/// 顶部的果冻 Tab 条；点击后把对应 Tab 的文档换进滚动区。
fn make_tabs(mtm: MainThreadMarker, panel: NSSize, scroll: &Retained<NSScrollView>, documents: Vec<Retained<NSView>>) -> Retained<TabsView> {
    let frame = NSRect::new(
        NSPoint::new(TABS_SIDE_MARGIN, panel.height - HEADER_HEIGHT - TABS_HEIGHT),
        NSSize::new(panel.width - 2.0 * TABS_SIDE_MARGIN, TABS_HEIGHT),
    );
    let scale = NSScreen::mainScreen(mtm).map_or(2.0, |screen| screen.backingScaleFactor());
    let scroll = scroll.clone();
    TabsView::new(mtm, frame, &TAB_TITLES, 0, scale, move |index| {
        if let Some(document) = documents.get(index) {
            show_document(&scroll, document, true);
        }
    })
}

/// 把某个 Tab 的文档放进滚动区，滚到顶部；`animated` 时内容淡入并从下方轻轻浮起。
fn show_document(scroll: &NSScrollView, document: &NSView, animated: bool) {
    scroll.setDocumentView(Some(document));
    // 文档视图的原点在左下角，默认会停在底部；滚到顶部才符合阅读习惯。
    document.scrollPoint(NSPoint::new(0.0, document.frame().size.height));
    if !animated {
        return;
    }
    document.setWantsLayer(true);
    if let Some(layer) = document.layer() {
        animate_once(&layer, "opacity", 0.0, 1.0, 0.24);
        animate_once(&layer, "transform.translation.y", -12.0, 0.0, 0.34);
    }
}

/// 一条淡淡的色带：`hairlines` 为 true 时上下各画一道细线，用来界定区域边缘。
fn make_tinted_band(mtm: MainThreadMarker, frame: NSRect, color: CFRetained<CGColor>, hairlines: bool) -> Retained<NSView> {
    let band = NSView::initWithFrame(NSView::alloc(mtm), frame);
    band.setWantsLayer(true);
    let Some(layer) = band.layer() else { return band };
    layer.setBackgroundColor(Some(&color));
    let edges: &[f64] = if hairlines { &[0.0, frame.size.height - 0.5] } else { &[frame.size.height - 0.5] };
    for &y in edges {
        let line = CALayer::new();
        line.setFrame(NSRect::new(NSPoint::new(0.0, y), NSSize::new(frame.size.width, 0.5)));
        line.setBackgroundColor(Some(&gray(1.0, 0.10)));
        layer.addSublayer(&line);
    }
    band
}

fn make_header(mtm: MainThreadMarker, panel: NSSize) -> Retained<NSView> {
    let header = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, panel.height - HEADER_HEIGHT), NSSize::new(panel.width, HEADER_HEIGHT)),
    );
    if let Some(image) = logo_image(48.0) {
        let icon = NSImageView::imageViewWithImage(&image, mtm);
        icon.setFrame(NSRect::new(NSPoint::new(28.0, 18.0), NSSize::new(48.0, 48.0)));
        header.addSubview(&icon);
    }
    let title = NSTextField::labelWithString(&NSString::from_str("FLaunchOS 设置"), mtm);
    title.setFont(Some(&NSFont::boldSystemFontOfSize(22.0)));
    title.setTextColor(Some(&NSColor::whiteColor()));
    title.setFrame(NSRect::new(NSPoint::new(90.0, 28.0), NSSize::new(320.0, 28.0)));
    header.addSubview(&title);
    header
}

fn make_status_label(mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label.setFrame(NSRect::new(NSPoint::new(28.0, 22.0), NSSize::new(PANEL_WIDTH - 180.0, 32.0)));
    label.setMaximumNumberOfLines(2);
    label
}

fn make_scroll_view(mtm: MainThreadMarker, viewport: NSSize) -> Retained<NSScrollView> {
    let frame = NSRect::new(NSPoint::new(0.0, FOOTER_HEIGHT), viewport);
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
    scroll.setDrawsBackground(false);
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll
}

fn make_done_button(mtm: MainThreadMarker, panel: NSSize, on_click: Rc<dyn Fn()>) -> (Retained<NSButton>, Retained<ActionTarget>) {
    let target = ActionTarget::new(mtm, move || on_click());
    // SAFETY: `fire:` 由 `ActionTarget` 实现。
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str("完成"),
            Some(&target),
            Some(ActionTarget::selector()),
            mtm,
        )
    };
    button.setKeyEquivalent(&NSString::from_str("\r"));
    button.setFrame(NSRect::new(NSPoint::new(panel.width - 28.0 - 96.0, 18.0), NSSize::new(96.0, 32.0)));
    (button, target)
}
