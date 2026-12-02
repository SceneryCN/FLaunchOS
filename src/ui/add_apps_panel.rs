//! “添加应用”面板：列出所有还没放进文件夹的应用，用户勾选后一次性加入当前文件夹。
//!
//! ```text
//!  ┌ 添加应用到“工具” ────────────────┐
//!  │ [图标] ☑ Safari                   │   ← 可滚动的应用列表（带图标）
//!  │ [图标] ☐ 备忘录                   │
//!  │ …                                 │
//!  │ 已选 2 个   全选  清除   取消 添加 │
//!  └───────────────────────────────────┘
//! ```

use std::rc::{Rc, Weak};

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSButton, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSFont, NSImageView,
    NSLineBreakMode, NSScrollView, NSTextField, NSView, NSWorkspace,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use super::action_target::ActionTarget;
use super::click_view::ClickView;
use super::glass::{GlassStyle, make_glass};

const PANEL_WIDTH: f64 = 520.0;
const HEADER_HEIGHT: f64 = 92.0;
const FOOTER_HEIGHT: f64 = 76.0;
const ROW_HEIGHT: f64 = 36.0;
const ICON_SIDE: f64 = 26.0;
const SIDE_PADDING: f64 = 28.0;

/// 一个可以被加入文件夹的应用。
pub struct Candidate {
    pub path: String,
    pub name: String,
}

pub struct AddAppsPanelParams {
    pub container: NSSize,
    pub folder_name: String,
    pub candidates: Vec<Candidate>,
    pub on_cancel: Rc<dyn Fn()>,
    /// 用户确认，参数是被勾选的应用路径（按列表顺序）。
    pub on_confirm: Rc<dyn Fn(Vec<String>)>,
}

struct Row {
    check: Retained<NSButton>,
    path: String,
}

/// 面板内部状态：勾选框、汇总文字、确认按钮。按钮回调只持有它的弱引用。
struct State {
    rows: Vec<Row>,
    summary: Retained<NSTextField>,
    confirm: Retained<NSButton>,
    // 勾选框的 target：控件对 target 是弱引用，需要有人持有。
    _row_targets: Vec<Retained<ActionTarget>>,
}

pub struct AddAppsPanel {
    pub scrim: Retained<ClickView>,
    _state: Rc<State>,
    _targets: Vec<Retained<ActionTarget>>,
}

impl AddAppsPanel {
    pub fn new(mtm: MainThreadMarker, params: AddAppsPanelParams) -> Self {
        let height = (params.container.height * 0.8).clamp(420.0, 680.0);
        let size = NSSize::new(PANEL_WIDTH, height);
        let content = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), size));

        content.addSubview(&label(mtm, &format!("添加应用到“{}”", params.folder_name), 22.0, true, size.height - 52.0));
        content.addSubview(&label(mtm, "勾选要放进文件夹的应用，它们会从主界面移入这里。", 13.0, false, size.height - 80.0));

        let summary = label(mtm, "", 13.0, false, 44.0);
        summary.setFrame(NSRect::new(NSPoint::new(SIDE_PADDING, 44.0), NSSize::new(200.0, 20.0)));
        content.addSubview(&summary);

        let confirm = button(mtm, "添加");
        let state = Rc::new_cyclic(|weak: &Weak<State>| {
            let (document, rows, targets) = build_rows(mtm, &params.candidates, weak);
            content.addSubview(&scroll_view(mtm, &document, size));
            State { rows, summary, confirm: confirm.clone(), _row_targets: targets }
        });

        // 底栏从右往左：添加 / 取消 / 清除 / 全选。
        let on_confirm = params.on_confirm.clone();
        let layout = Footer { mtm, content: &content, panel: size };
        let targets = vec![
            layout.place(&confirm, 0, state_action(&state, move |state| on_confirm(state.selected_paths()))),
            layout.place(&button(mtm, "取消"), 1, params.on_cancel.clone()),
            layout.place(&button(mtm, "清除"), 2, state_action(&state, |state| state.set_all(false))),
            layout.place(&button(mtm, "全选"), 3, state_action(&state, |state| state.set_all(true))),
        ];
        state.refresh();

        let origin = NSPoint::new((params.container.width - size.width) / 2.0, (params.container.height - size.height) / 2.0);
        let glass = make_glass(mtm, NSRect::new(origin, size), 36.0, GlassStyle::Regular, &content);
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

        Self { scrim, _state: state, _targets: targets }
    }
}

impl State {
    fn selected_paths(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|row| row.check.state() == NSControlStateValueOn)
            .map(|row| row.path.clone())
            .collect()
    }

    fn set_all(&self, on: bool) {
        let value = if on { NSControlStateValueOn } else { NSControlStateValueOff };
        for row in &self.rows {
            row.check.setState(value);
        }
        self.refresh();
    }

    /// 刷新底部的“已选 N 个”和确认按钮（一个都没选时禁用）。
    fn refresh(&self) {
        let count = self.selected_paths().len();
        self.summary.setStringValue(&NSString::from_str(&format!("已选 {count} 个")));
        self.confirm.setTitle(&NSString::from_str(&if count == 0 { "添加".to_owned() } else { format!("添加 {count} 个") }));
        self.confirm.setEnabled(count > 0);
    }
}

/// 按钮动作：对状态做点什么。状态用弱引用，面板销毁后按钮自然失效。
fn state_action(state: &Rc<State>, action: impl Fn(&State) + 'static) -> Rc<dyn Fn()> {
    let weak = Rc::downgrade(state);
    Rc::new(move || {
        if let Some(state) = weak.upgrade() {
            action(&state);
        }
    })
}

/// 底栏按钮的摆放：`slot` 从右往左数，0 = 最右（确认按钮，稍宽）。
struct Footer<'a> {
    mtm: MainThreadMarker,
    content: &'a NSView,
    panel: NSSize,
}

impl Footer<'_> {
    fn place(&self, button: &Retained<NSButton>, slot: usize, action: Rc<dyn Fn()>) -> Retained<ActionTarget> {
        let target = ActionTarget::new(self.mtm, move || action());
        // SAFETY: `fire:` 由 `ActionTarget` 实现。
        unsafe {
            button.setTarget(Some(&target));
            button.setAction(Some(ActionTarget::selector()));
        }
        let width_of = |slot: usize| if slot == 0 { 104.0 } else { 70.0 };
        let taken: f64 = (0..slot).map(|index| width_of(index) + 8.0).sum();
        let x = self.panel.width - SIDE_PADDING - taken - width_of(slot);
        button.setFrame(NSRect::new(NSPoint::new(x, 20.0), NSSize::new(width_of(slot), 32.0)));
        self.content.addSubview(button);
        target
    }
}

fn button(mtm: MainThreadMarker, title: &str) -> Retained<NSButton> {
    // SAFETY: 稍后由 `place` 设置 target / action。
    unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(title), None, None, mtm) }
}

fn build_rows(
    mtm: MainThreadMarker,
    candidates: &[Candidate],
    state: &Weak<State>,
) -> (Retained<NSView>, Vec<Row>, Vec<Retained<ActionTarget>>) {
    let width = PANEL_WIDTH - 2.0 * SIDE_PADDING;
    let height = (candidates.len() as f64 * ROW_HEIGHT).max(ROW_HEIGHT);
    let document = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)));

    let (mut rows, mut targets) = (Vec::new(), Vec::new());
    for (index, candidate) in candidates.iter().enumerate() {
        let y = height - (index as f64 + 1.0) * ROW_HEIGHT;

        let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&candidate.path));
        let icon_view = NSImageView::imageViewWithImage(&icon, mtm);
        icon_view.setFrame(NSRect::new(NSPoint::new(0.0, y + (ROW_HEIGHT - ICON_SIDE) / 2.0), NSSize::new(ICON_SIDE, ICON_SIDE)));
        document.addSubview(&icon_view);

        let weak = state.clone();
        let target = ActionTarget::new(mtm, move || {
            if let Some(state) = weak.upgrade() {
                state.refresh();
            }
        });
        // SAFETY: `fire:` 由 `ActionTarget` 实现。
        let check = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &NSString::from_str(&candidate.name),
                Some(&target),
                Some(ActionTarget::selector()),
                mtm,
            )
        };
        check.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        check.setFrame(NSRect::new(NSPoint::new(ICON_SIDE + 12.0, y), NSSize::new(width - ICON_SIDE - 12.0, ROW_HEIGHT)));
        document.addSubview(&check);

        rows.push(Row { check, path: candidate.path.clone() });
        targets.push(target);
    }
    (document, rows, targets)
}

fn scroll_view(mtm: MainThreadMarker, document: &NSView, panel: NSSize) -> Retained<NSScrollView> {
    let frame = NSRect::new(
        NSPoint::new(SIDE_PADDING, FOOTER_HEIGHT),
        NSSize::new(panel.width - 2.0 * SIDE_PADDING, panel.height - HEADER_HEIGHT - FOOTER_HEIGHT),
    );
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
    scroll.setDrawsBackground(false);
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setDocumentView(Some(document));
    // 列表从最上面一项开始显示。
    document.scrollPoint(NSPoint::new(0.0, document.frame().size.height));
    scroll
}

fn label(mtm: MainThreadMarker, text: &str, size: f64, bold: bool, y: f64) -> Retained<NSTextField> {
    let field = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    let font = if bold { NSFont::boldSystemFontOfSize(size) } else { NSFont::systemFontOfSize(size) };
    field.setFont(Some(&font));
    let color = if bold { NSColor::whiteColor() } else { NSColor::secondaryLabelColor() };
    field.setTextColor(Some(&color));
    field.setFrame(NSRect::new(NSPoint::new(SIDE_PADDING, y), NSSize::new(PANEL_WIDTH - 2.0 * SIDE_PADDING, 28.0)));
    field
}
