//! 极简“表单”构建器：设置面板用它排版。
//!
//! 每一行是 `左侧文字 + 右侧控件`，分组标题单独成行。控件的变化通过闭包回报，
//! 闭包由 `ActionTarget` 包装成 target/action；`Form` 负责持有这些 target
//! （AppKit 控件对 target 只是弱引用）。
//!
//! 为什么不用 NSStackView / Auto Layout：行高固定、纵向排列，手工计算坐标最直观，
//! 也不会因为约束冲突在运行时报出难以排查的警告。

use objc2::rc::Retained;
use objc2::{MainThreadOnly, Message};
use objc2_app_kit::{
    NSButton, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSFont, NSPopUpButton, NSSlider, NSStepper,
    NSSwitch, NSTextField, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use objc2_quartz_core::CALayer;

use super::action_target::ActionTarget;
use super::layer_kit::{gray, vertical_sheen};

const ROW_HEIGHT: f64 = 40.0;
/// 分组标题占的高度（文字贴着下方的卡片）。
const HEADER_HEIGHT: f64 = 32.0;
/// 行内文字 / 控件距离文档左右边缘的距离。
const SIDE_PADDING: f64 = 40.0;
/// 卡片距离文档左右边缘的距离，以及卡片内上下留白、卡片之间的间隔、文档上下留白。
const CARD_MARGIN: f64 = 24.0;
const CARD_PADDING: f64 = 2.0;
const GROUP_GAP: f64 = 14.0;
const DOCUMENT_MARGIN: f64 = 8.0;

enum RowSpec {
    Header(String),
    Control { label: String, control: Retained<NSView>, width: f64, height: f64 },
}

pub struct Form {
    mtm: MainThreadMarker,
    rows: Vec<RowSpec>,
    targets: Vec<Retained<ActionTarget>>,
}

impl Form {
    pub fn new(mtm: MainThreadMarker) -> Self {
        Self { mtm, rows: Vec::new(), targets: Vec::new() }
    }

    pub fn header(&mut self, title: &str) {
        self.rows.push(RowSpec::Header(title.to_owned()));
    }

    pub fn switch_row(
        &mut self,
        label: &str,
        value: bool,
        enabled: bool,
        on_change: impl Fn(bool) + 'static,
    ) -> Retained<NSSwitch> {
        let switch = NSSwitch::new(self.mtm);
        switch.setState(if value { NSControlStateValueOn } else { NSControlStateValueOff });
        switch.setEnabled(enabled);
        let handle = switch.clone();
        self.attach(&switch, move || on_change(handle.state() == NSControlStateValueOn));
        self.push_control(label, &switch, 40.0, 22.0);
        switch
    }

    /// `live` 为 true 时拖动过程中持续回调（适合开销很小的实时预览）；
    /// 为 false 时只在松开鼠标后回调一次（适合会触发重建界面的重操作）。
    pub fn slider_row(
        &mut self,
        label: &str,
        (min, max): (f64, f64),
        value: f64,
        live: bool,
        on_change: impl Fn(f64) + 'static,
    ) {
        // SAFETY: 不设置 target / action（稍后由 `attach` 设置），参数均为有效数值。
        let slider = unsafe {
            NSSlider::sliderWithValue_minValue_maxValue_target_action(value, min, max, None, None, self.mtm)
        };
        slider.setContinuous(live);
        let handle = slider.clone();
        self.attach(&slider, move || on_change(handle.doubleValue()));
        self.push_control(label, &slider, 190.0, 22.0);
    }

    /// 步进器：左边显示当前数值，右边是 +/- 按钮。
    pub fn stepper_row(&mut self, label: &str, (min, max): (i64, i64), value: i64, on_change: impl Fn(i64) + 'static) {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(96.0, 24.0));
        let container = NSView::initWithFrame(NSView::alloc(self.mtm), frame);

        let number = NSTextField::labelWithString(&NSString::from_str(&value.to_string()), self.mtm);
        number.setFrame(NSRect::new(NSPoint::new(0.0, 2.0), NSSize::new(48.0, 20.0)));
        number.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(15.0, 0.0)));
        number.setTextColor(Some(&NSColor::whiteColor()));
        number.setAlignment(objc2_app_kit::NSTextAlignment::Right);
        container.addSubview(&number);

        let stepper = NSStepper::new(self.mtm);
        stepper.setMinValue(min as f64);
        stepper.setMaxValue(max as f64);
        stepper.setIntegerValue(value as isize);
        stepper.setFrame(NSRect::new(NSPoint::new(58.0, 0.0), NSSize::new(19.0, 24.0)));
        container.addSubview(&stepper);

        let handle = stepper.clone();
        self.attach(&stepper, move || {
            let current = handle.integerValue() as i64;
            number.setStringValue(&NSString::from_str(&current.to_string()));
            on_change(current);
        });
        self.push_control(label, &container, 96.0, 24.0);
    }

    pub fn popup_row(&mut self, label: &str, titles: &[&str], selected: usize, on_change: impl Fn(usize) + 'static) {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(140.0, 26.0));
        let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(self.mtm), frame, false);
        for title in titles {
            popup.addItemWithTitle(&NSString::from_str(title));
        }
        popup.selectItemAtIndex(selected as isize);
        let handle = popup.clone();
        self.attach(&popup, move || on_change(handle.indexOfSelectedItem().max(0) as usize));
        self.push_control(label, &popup, 140.0, 26.0);
    }

    pub fn button_row(&mut self, label: &str, button_title: &str, on_click: impl Fn() + 'static) {
        let target = ActionTarget::new(self.mtm, on_click);
        // SAFETY: `fire:` 由 `ActionTarget` 实现。
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(button_title),
                Some(&target),
                Some(ActionTarget::selector()),
                self.mtm,
            )
        };
        self.targets.push(target);
        self.push_control(label, &button, 120.0, 28.0);
    }

    /// 排版并返回文档视图以及需要持有的 target。
    /// 文档高度由内容决定，但不会低于 `min_height`（内容少时仍从顶部开始排，而不是沉在滚动区底部）。
    ///
    /// 层次从下到上：玻璃面板 → 分组“卡片”（比面板亮一档的圆角底板，行与行之间有细分隔线）→ 文字与控件。
    pub fn build(self, width: f64, min_height: f64) -> (Retained<NSView>, Vec<Retained<ActionTarget>>) {
        let groups = split_into_groups(&self.rows);
        let content_height: f64 = groups
            .iter()
            .map(|group| {
                let title = if group.title.is_some() { HEADER_HEIGHT } else { 0.0 };
                title + group.controls.len() as f64 * ROW_HEIGHT + 2.0 * CARD_PADDING + GROUP_GAP
            })
            .sum::<f64>()
            + 2.0 * DOCUMENT_MARGIN;
        let total_height = content_height.max(min_height);

        let document = NSView::initWithFrame(
            NSView::alloc(self.mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, total_height)),
        );

        // 从上往下排：AppKit 的 y 轴向上，所以用“剩余高度”递减。
        let mut top = total_height - DOCUMENT_MARGIN;
        for group in &groups {
            if let Some(title) = group.title {
                top -= HEADER_HEIGHT;
                document.addSubview(&section_header(self.mtm, title, width, top));
            }
            let card_height = group.controls.len() as f64 * ROW_HEIGHT + 2.0 * CARD_PADDING;
            top -= card_height;
            let card_frame = NSRect::new(NSPoint::new(CARD_MARGIN, top), NSSize::new(width - 2.0 * CARD_MARGIN, card_height));
            document.addSubview(&make_card(self.mtm, card_frame, group.controls.len()));

            let mut row_top = top + card_height - CARD_PADDING;
            for control in &group.controls {
                row_top -= ROW_HEIGHT;
                document.addSubview(&row_label(self.mtm, control.label, row_top));
                control.view.setFrame(NSRect::new(
                    NSPoint::new(width - SIDE_PADDING - control.width, row_top + (ROW_HEIGHT - control.height) / 2.0),
                    NSSize::new(control.width, control.height),
                ));
                document.addSubview(control.view);
            }
            top -= GROUP_GAP;
        }
        (document, self.targets)
    }

    // MARK: - 内部

    fn attach(&mut self, control: &objc2_app_kit::NSControl, action: impl Fn() + 'static) {
        let target = ActionTarget::new(self.mtm, action);
        // SAFETY: `fire:` 由 `ActionTarget` 实现。
        unsafe {
            control.setTarget(Some(&target));
            control.setAction(Some(ActionTarget::selector()));
        }
        self.targets.push(target);
    }

    fn push_control(&mut self, label: &str, control: &NSView, width: f64, height: f64) {
        self.rows.push(RowSpec::Control {
            label: label.to_owned(),
            control: control.retain(),
            width,
            height,
        });
    }
}

/// 一组设置：可选的标题 + 若干行控件。
struct Group<'a> {
    title: Option<&'a str>,
    controls: Vec<ControlRow<'a>>,
}

struct ControlRow<'a> {
    label: &'a str,
    view: &'a NSView,
    width: f64,
    height: f64,
}

/// 把扁平的行序列按标题切成分组：每遇到一个标题就开启新的一组。
fn split_into_groups(rows: &[RowSpec]) -> Vec<Group<'_>> {
    let mut groups: Vec<Group> = Vec::new();
    for row in rows {
        match row {
            RowSpec::Header(title) => groups.push(Group { title: Some(title), controls: Vec::new() }),
            RowSpec::Control { label, control, width, height } => {
                if groups.is_empty() {
                    groups.push(Group { title: None, controls: Vec::new() });
                }
                if let Some(group) = groups.last_mut() {
                    group.controls.push(ControlRow { label, view: control, width: *width, height: *height });
                }
            }
        }
    }
    groups.retain(|group| !group.controls.is_empty());
    groups
}

/// 分组卡片：比玻璃面板亮一档的圆角底板，顶部带一抹高光，行与行之间是细分隔线。
fn make_card(mtm: MainThreadMarker, frame: NSRect, rows: usize) -> Retained<NSView> {
    let card = NSView::initWithFrame(NSView::alloc(mtm), frame);
    card.setWantsLayer(true);
    let Some(layer) = card.layer() else { return card };
    layer.setCornerRadius(14.0);
    layer.setBackgroundColor(Some(&gray(1.0, 0.075)));
    layer.setBorderWidth(0.5);
    layer.setBorderColor(Some(&gray(1.0, 0.12)));

    let sheen = vertical_sheen(&[(1.0, 0.07), (1.0, 0.0)]);
    sheen.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), frame.size));
    sheen.setCornerRadius(14.0);
    layer.addSublayer(&sheen);

    // 分隔线画在相邻两行之间（不含最上和最下）。
    for index in 1..rows {
        let y = frame.size.height - CARD_PADDING - index as f64 * ROW_HEIGHT;
        let line = CALayer::new();
        line.setFrame(NSRect::new(NSPoint::new(SIDE_PADDING - CARD_MARGIN, y), NSSize::new(frame.size.width - 2.0 * (SIDE_PADDING - CARD_MARGIN), 0.5)));
        line.setBackgroundColor(Some(&gray(1.0, 0.09)));
        layer.addSublayer(&line);
    }
    card
}

fn section_header(mtm: MainThreadMarker, title: &str, width: f64, y: f64) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(title), mtm);
    label.setFont(Some(&NSFont::boldSystemFontOfSize(12.0)));
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    label.setFrame(NSRect::new(NSPoint::new(SIDE_PADDING, y + 4.0), NSSize::new(width - 2.0 * SIDE_PADDING, 16.0)));
    label
}

fn row_label(mtm: MainThreadMarker, text: &str, y: f64) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(14.0)));
    label.setTextColor(Some(&NSColor::whiteColor()));
    label.setFrame(NSRect::new(NSPoint::new(SIDE_PADDING, y + (ROW_HEIGHT - 18.0) / 2.0), NSSize::new(220.0, 18.0)));
    label
}
