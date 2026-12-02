//! 卸载确认面板：列出应用本体和找到的全部残留文件，让用户勾选后一并移到废纸篓。
//!
//! 文件大小要递归统计目录，可能很慢，所以放到后台线程里算：
//! 面板先立即显示列表，后台线程把结果写进共享数组，主线程的定时器每 0.2 秒刷新一次标题，
//! 全部算完（或面板关闭）后定时器自动停止。

use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::thread;

use block2::RcBlock;
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSButton, NSColor, NSControlStateValueOn, NSFont,
    NSLineBreakMode, NSScrollView, NSTextField, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSTimer};

use super::action_target::ActionTarget;
use super::click_view::ClickView;
use super::glass::{GlassStyle, make_glass};
use crate::catalog::uninstall::{Leftover, LeftoverKind, disk_usage};

const PANEL_SIZE: NSSize = NSSize { width: 680.0, height: 560.0 };
const ROW_HEIGHT: f64 = 30.0;
const SIDE_PADDING: f64 = 28.0;

pub struct UninstallPanelParams {
    pub container: NSSize,
    pub app_name: String,
    pub leftovers: Vec<Leftover>,
    pub on_cancel: Rc<dyn Fn()>,
    /// 用户确认，参数是被勾选的路径。
    pub on_confirm: Rc<dyn Fn(Vec<PathBuf>)>,
}

struct Row {
    check: Retained<NSButton>,
    leftover: Leftover,
}

/// 面板的内部状态，同时被定时器与按钮回调弱引用。
struct State {
    rows: Vec<Row>,
    /// 后台线程写入、主线程读取：每一项的字节数，`None` 表示还没算完。
    sizes: Arc<Mutex<Vec<Option<u64>>>>,
    summary: Retained<NSTextField>,
    // 勾选框的 target：控件对 target 是弱引用，需要有人持有。
    _targets: Vec<Retained<ActionTarget>>,
}

pub struct UninstallPanel {
    pub scrim: Retained<ClickView>,
    _state: Rc<State>,
    // 仅需“活着”：按钮对 target 是弱引用。
    _targets: Vec<Retained<ActionTarget>>,
}

impl UninstallPanel {
    pub fn new(mtm: MainThreadMarker, params: UninstallPanelParams) -> Self {
        let sizes = Arc::new(Mutex::new(vec![None; params.leftovers.len()]));
        spawn_size_scan(params.leftovers.iter().map(|item| item.path.clone()).collect(), sizes.clone());

        let content = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), PANEL_SIZE));
        content.addSubview(&label(mtm, &format!("卸载“{}”", params.app_name), 22.0, true, PANEL_SIZE.height - 62.0));
        content.addSubview(&label(
            mtm,
            "以下项目会被移到废纸篓，可以取消勾选想保留的内容。",
            13.0,
            false,
            PANEL_SIZE.height - 90.0,
        ));

        let summary = label(mtm, "", 13.0, false, 30.0);
        content.addSubview(&summary);

        let state = Rc::new_cyclic(|weak: &Weak<State>| {
            let (document, rows, targets) = build_rows(mtm, &params.leftovers, weak);
            content.addSubview(&make_scroll_view(mtm, &document));
            State { rows, sizes, summary, _targets: targets }
        });

        let (cancel_button, cancel_target) = action_button(mtm, "取消", false, 28.0 + 110.0 + 12.0, params.on_cancel.clone());
        let confirm_state = Rc::downgrade(&state);
        let on_confirm = params.on_confirm.clone();
        let (confirm_button, confirm_target) = action_button(mtm, "移到废纸篓", true, 28.0, Rc::new(move || {
            if let Some(state) = confirm_state.upgrade() {
                on_confirm(state.selected_paths());
            }
        }));
        content.addSubview(&cancel_button);
        content.addSubview(&confirm_button);
        state.refresh();
        start_refresh_timer(Rc::downgrade(&state));

        let origin = NSPoint::new(
            (params.container.width - PANEL_SIZE.width) / 2.0,
            (params.container.height - PANEL_SIZE.height) / 2.0,
        );
        let glass = make_glass(mtm, NSRect::new(origin, PANEL_SIZE), 36.0, GlassStyle::Regular, &content);
        glass.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin
                | NSAutoresizingMaskOptions::ViewMaxXMargin
                | NSAutoresizingMaskOptions::ViewMinYMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );

        let cancel = params.on_cancel;
        let scrim = ClickView::new(mtm, NSRect::new(NSPoint::new(0.0, 0.0), params.container), 0.35, move || cancel());
        scrim.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        scrim.addSubview(&glass);

        Self { scrim, _state: state, _targets: vec![cancel_target, confirm_target] }
    }
}

impl State {
    fn selected_paths(&self) -> Vec<PathBuf> {
        self.rows
            .iter()
            .filter(|row| row.check.state() == NSControlStateValueOn)
            .map(|row| row.leftover.path.clone())
            .collect()
    }

    /// 刷新每一行的标题（带大小）和底部汇总。
    fn refresh(&self) {
        let sizes = self.sizes.lock().map(|guard| guard.clone()).unwrap_or_default();
        let (mut selected_count, mut selected_bytes) = (0usize, 0u64);

        for (index, row) in self.rows.iter().enumerate() {
            let size = sizes.get(index).copied().flatten();
            let size_text = size.map_or_else(|| "计算中…".to_owned(), format_size);
            let title = format!("{}  ·  {}  ·  {}", row.leftover.kind.label(), display_path(&row.leftover.path), size_text);
            row.check.setTitle(&NSString::from_str(&title));

            if row.check.state() == NSControlStateValueOn {
                selected_count += 1;
                selected_bytes += size.unwrap_or(0);
            }
        }
        let pending = sizes.iter().any(Option::is_none);
        let total = format!("已选 {selected_count} 项，约 {}{}", format_size(selected_bytes), if pending { "（仍在计算）" } else { "" });
        self.summary.setStringValue(&NSString::from_str(&total));
    }

    fn is_scanning(&self) -> bool {
        self.sizes.lock().map(|sizes| sizes.iter().any(Option::is_none)).unwrap_or(false)
    }
}

/// 后台逐项计算大小。
fn spawn_size_scan(paths: Vec<PathBuf>, sizes: Arc<Mutex<Vec<Option<u64>>>>) {
    thread::spawn(move || {
        for (index, path) in paths.iter().enumerate() {
            let bytes = disk_usage(path);
            if let Ok(mut guard) = sizes.lock() {
                guard[index] = Some(bytes);
            }
        }
    });
}

/// 每 0.2 秒刷新一次；全部算完或面板销毁后自动停止。
fn start_refresh_timer(state: Weak<State>) {
    let block = RcBlock::new(move |timer: NonNull<NSTimer>| {
        let keep_running = state.upgrade().is_some_and(|state| {
            state.refresh();
            state.is_scanning()
        });
        if !keep_running {
            // SAFETY: AppKit 保证回调期间 timer 有效。
            unsafe { timer.as_ref().invalidate() };
        }
    });
    // SAFETY: block 只在主线程 run loop 中执行。
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(0.2, true, &block);
        NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
    }
}

fn build_rows(
    mtm: MainThreadMarker,
    leftovers: &[Leftover],
    state: &Weak<State>,
) -> (Retained<NSView>, Vec<Row>, Vec<Retained<ActionTarget>>) {
    let width = PANEL_SIZE.width - 2.0 * SIDE_PADDING;
    let height = (leftovers.len() as f64 * ROW_HEIGHT).max(ROW_HEIGHT);
    let document = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)));

    let (mut rows, mut targets) = (Vec::new(), Vec::new());
    for (index, leftover) in leftovers.iter().enumerate() {
        let weak = state.clone();
        let target = ActionTarget::new(mtm, move || {
            if let Some(state) = weak.upgrade() {
                state.refresh();
            }
        });
        // SAFETY: `fire:` 由 `ActionTarget` 实现。
        let check = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &NSString::from_str(""),
                Some(&target),
                Some(ActionTarget::selector()),
                mtm,
            )
        };
        check.setState(NSControlStateValueOn);
        check.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        check.setFrame(NSRect::new(
            NSPoint::new(0.0, height - (index as f64 + 1.0) * ROW_HEIGHT),
            NSSize::new(width, ROW_HEIGHT),
        ));
        // 应用本体永远在卸载范围内：不允许取消勾选。
        if leftover.kind == LeftoverKind::Application {
            check.setEnabled(false);
        }
        document.addSubview(&check);
        rows.push(Row { check, leftover: leftover.clone() });
        targets.push(target);
    }
    (document, rows, targets)
}

fn make_scroll_view(mtm: MainThreadMarker, document: &NSView) -> Retained<NSScrollView> {
    let frame = NSRect::new(
        NSPoint::new(SIDE_PADDING, 140.0),
        NSSize::new(PANEL_SIZE.width - 2.0 * SIDE_PADDING, PANEL_SIZE.height - 140.0 - 110.0),
    );
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
    scroll.setDrawsBackground(false);
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setDocumentView(Some(document));
    document.scrollPoint(NSPoint::new(0.0, document.frame().size.height));
    scroll
}

fn label(mtm: MainThreadMarker, text: &str, size: f64, bold: bool, y: f64) -> Retained<NSTextField> {
    let field = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    let font = if bold { NSFont::boldSystemFontOfSize(size) } else { NSFont::systemFontOfSize(size) };
    field.setFont(Some(&font));
    let color = if bold { NSColor::whiteColor() } else { NSColor::secondaryLabelColor() };
    field.setTextColor(Some(&color));
    field.setFrame(NSRect::new(NSPoint::new(SIDE_PADDING, y), NSSize::new(PANEL_SIZE.width - 2.0 * SIDE_PADDING, 28.0)));
    field
}

/// 右下角按钮。`from_right` 是按钮右边缘距面板右边的距离。
fn action_button(
    mtm: MainThreadMarker,
    title: &str,
    destructive: bool,
    from_right: f64,
    on_click: Rc<dyn Fn()>,
) -> (Retained<NSButton>, Retained<ActionTarget>) {
    let target = ActionTarget::new(mtm, move || on_click());
    // SAFETY: `fire:` 由 `ActionTarget` 实现。
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(&target),
            Some(ActionTarget::selector()),
            mtm,
        )
    };
    let width = 110.0;
    button.setFrame(NSRect::new(NSPoint::new(PANEL_SIZE.width - from_right - width, 22.0), NSSize::new(width, 32.0)));
    if destructive {
        button.setHasDestructiveAction(true);
        button.setBezelColor(Some(&NSColor::systemRedColor()));
    }
    (button, target)
}

/// 用 `~` 替换家目录，让路径更短更易读。
fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    match dirs::home_dir().and_then(|home| home.to_str().map(str::to_owned)) {
        Some(home) if text.starts_with(&home) => format!("~{}", &text[home.len()..]),
        _ => text,
    }
}

/// 字节数 → “12.3 MB”。
fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["字节", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} 字节") } else { format!("{value:.1} {}", UNITS[unit]) }
}

#[cfg(test)]
mod tests {
    use super::format_size;

    #[test]
    fn sizes_use_the_largest_fitting_unit() {
        assert_eq!(format_size(512), "512 字节");
        assert_eq!(format_size(2048), "2.0 KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3.0 GB");
    }
}
