//! 轻量提示：屏幕底部淡入一条玻璃胶囊，几秒后自动淡出。
//!
//! 为什么不用 NSAlert：启动台窗口层级高于普通弹窗，系统对话框会被盖在后面看不到。
//! 提示直接画在启动台里，也更符合“沉浸”的整体感觉。

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{NSAutoresizingMaskOptions, NSColor, NSFont, NSTextAlignment, NSTextField, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSTimer};

use super::glass::{GlassStyle, make_glass};
use super::panel_motion;

const HEIGHT: f64 = 40.0;
const BOTTOM_MARGIN: f64 = 96.0;
const VISIBLE_SECONDS: f64 = 2.6;

/// 在 `root` 底部居中显示一条提示。
pub fn show(mtm: MainThreadMarker, root: &NSView, text: &str) {
    let width = (text.chars().count() as f64 * 15.0 + 48.0).clamp(160.0, root.bounds().size.width * 0.8);
    let frame = NSRect::new(
        NSPoint::new((root.bounds().size.width - width) / 2.0, BOTTOM_MARGIN),
        NSSize::new(width, HEIGHT),
    );

    let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    label.setAlignment(NSTextAlignment::Center);
    label.setFont(Some(&NSFont::systemFontOfSize(14.0)));
    label.setTextColor(Some(&NSColor::whiteColor()));
    label.setFrame(NSRect::new(NSPoint::new(12.0, (HEIGHT - 18.0) / 2.0), NSSize::new(width - 24.0, 18.0)));

    let content = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), frame.size));
    content.addSubview(&label);

    let toast = make_glass(mtm, frame, HEIGHT / 2.0, GlassStyle::Regular, &content);
    toast.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewMinXMargin
            | NSAutoresizingMaskOptions::ViewMaxXMargin
            | NSAutoresizingMaskOptions::ViewMaxYMargin,
    );
    toast.setAlphaValue(0.0);
    root.addSubview(&toast);
    panel_motion::fade(&toast, 1.0, 0.2, || {});
    schedule_dismiss(toast);
}

fn schedule_dismiss(toast: Retained<NSView>) {
    let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
        let view = toast.clone();
        panel_motion::fade(&toast, 0.0, 0.3, move || view.removeFromSuperview());
    });
    // SAFETY: block 只在主线程 run loop 中执行；CommonModes 保证拖拽期间也能按时消失。
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(VISIBLE_SECONDS, false, &block);
        NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
    }
}
