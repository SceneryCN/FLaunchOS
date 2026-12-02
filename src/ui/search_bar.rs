//! 顶部居中的玻璃搜索框：放大镜图标 + 无边框文本框。
//!
//! 文本变化通过 `NSControlTextDidChangeNotification` 监听（每次按键都会触发），
//! 回车通过 target/action 触发。两者都包装成 Rust 闭包，调用方无需接触 Objective-C 细节。

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSColor, NSControlTextDidChangeNotification, NSFocusRingType, NSFont, NSImage, NSImageView, NSTextField, NSView,
};
use objc2_foundation::{
    MainThreadMarker, NSNotification, NSNotificationCenter, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};

use super::action_target::ActionTarget;
use super::glass::make_gloss_pill;

pub const SEARCH_WIDTH: f64 = 320.0;
pub const SEARCH_HEIGHT: f64 = 42.0;

pub struct SearchBar {
    /// 玻璃容器，加到父视图即可显示。
    pub view: Retained<NSView>,
    pub field: Retained<NSTextField>,
    // 以下两个对象只需要“活着”：控件对 target 是弱引用，通知中心持有 block 直到移除观察者。
    _submit_target: Retained<ActionTarget>,
    _observer: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

impl SearchBar {
    pub fn new(mtm: MainThreadMarker, on_change: impl Fn(String) + 'static, on_submit: impl Fn() + 'static) -> Self {
        let size = NSSize::new(SEARCH_WIDTH, SEARCH_HEIGHT);
        let content = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), size));

        let icon = make_magnifier(mtm, SEARCH_HEIGHT);
        content.addSubview(&icon);

        let field = make_text_field(mtm, size);
        content.addSubview(&field);

        let submit_target = ActionTarget::new(mtm, on_submit);
        // SAFETY: `fire:` 是 `ActionTarget` 上定义的单参数动作方法。
        unsafe {
            field.setTarget(Some(&submit_target));
            field.setAction(Some(ActionTarget::selector()));
        }

        let observer = observe_text_changes(&field, on_change);
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), size);
        let view = make_gloss_pill(mtm, frame, &content);

        Self { view, field, _submit_target: submit_target, _observer: observer }
    }

    pub fn text(&self) -> String {
        self.field.stringValue().to_string()
    }

    /// 清空输入框。程序化修改文本不会触发通知，调用方需要自行刷新界面。
    pub fn clear(&self) {
        self.field.setStringValue(&NSString::from_str(""));
    }
}

fn make_magnifier(mtm: MainThreadMarker, bar_height: f64) -> Retained<NSImageView> {
    let symbol = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str("magnifyingglass"), None);
    let icon = match symbol {
        Some(image) => NSImageView::imageViewWithImage(&image, mtm),
        None => NSImageView::new(mtm),
    };
    icon.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    let side = 20.0;
    icon.setFrame(NSRect::new(NSPoint::new(15.0, (bar_height - side) / 2.0), NSSize::new(side, side)));
    icon
}

fn make_text_field(mtm: MainThreadMarker, bar: NSSize) -> Retained<NSTextField> {
    let field = NSTextField::new(mtm);
    field.setBordered(false);
    field.setDrawsBackground(false);
    field.setFocusRingType(NSFocusRingType::None);
    field.setFont(Some(&NSFont::systemFontOfSize(16.0)));
    field.setPlaceholderString(Some(&NSString::from_str("搜索")));

    // 单行模式 + 高度恰好等于一行文字的自然高度：文字在输入框里上下留白相等，
    // 输入框再在玻璃条中垂直居中，输入文字和占位符就会真正居中。
    // 高度写死（比如 22）会比一行字高，文字就会偏向一侧。
    if let Some(cell) = field.cell() {
        cell.setUsesSingleLineMode(true);
        cell.setWraps(false);
        cell.setScrollable(true);
    }
    let height = field.intrinsicContentSize().height.ceil();
    let x = 42.0;
    field.setFrame(NSRect::new(
        NSPoint::new(x, ((bar.height - height) / 2.0).round()),
        NSSize::new(bar.width - x - 16.0, height),
    ));
    field
}

fn observe_text_changes(
    field: &Retained<NSTextField>,
    on_change: impl Fn(String) + 'static,
) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let observed = field.clone();
    let block = RcBlock::new(move |_notification: NonNull<NSNotification>| {
        on_change(observed.stringValue().to_string());
    });
    // SAFETY: 通知名是系统常量；block 在主线程队列同步调用，闭包内只访问主线程对象。
    unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSControlTextDidChangeNotification),
            Some(field),
            None,
            &block,
        )
    }
}
