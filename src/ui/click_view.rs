//! `ClickView`：一块半透明遮罩，在弹层之外点击并松手时执行闭包。
//!
//! 为什么在 `mouseUp:` 而不是 `mouseDown:` 里关闭：
//! - 按在弹层内或边框附近再拖出去时，不会误关；
//! - 按在遮罩上但其实是想拖动手势时，不会一按下就立刻消失。

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSEvent, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect};

use super::layer_kit::gray;

const CLICK_SLOP: f64 = 6.0;

pub struct ClickIvars {
    on_click: Box<dyn Fn()>,
    /// 本次按下是否落在弹层之外；如果是，记录按下坐标用于松手时判定有没有拖动。
    press_outside: Cell<Option<(f64, f64)>>,
}

define_class!(
    // SAFETY: NSView 可以被子类化；`ClickView` 没有实现 Drop。
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[name = "FLClickView"]
    #[ivars = ClickIvars]
    pub struct ClickView;

    impl ClickView {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            let outside = !self.subviews().iter().any(|view| contains(view.frame(), point));
            self.ivars().press_outside.set(outside.then_some((point.x, point.y)));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let Some(origin) = self.ivars().press_outside.take() else { return };
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            let outside = !self.subviews().iter().any(|view| contains(view.frame(), point));
            let moved = (point.x - origin.0).hypot(point.y - origin.1);
            if outside && moved < CLICK_SLOP {
                (self.ivars().on_click)();
            }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _event: &NSEvent) {}

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, _event: &NSEvent) {}

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, _event: &NSEvent) {}

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, _event: &NSEvent) {}

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }
    }
);

impl ClickView {
    /// 修改遮罩的黑色不透明度（设置面板里的“背景暗度”）。
    pub fn set_dim(&self, dim: f64) {
        if let Some(layer) = self.layer() {
            layer.setBackgroundColor(Some(&gray(0.0, dim)));
        }
    }

    /// `dim` 是遮罩的黑色不透明度（0 完全透明）。
    pub fn new(mtm: MainThreadMarker, frame: NSRect, dim: f64, on_click: impl Fn() + 'static) -> Retained<Self> {
        let ivars = ClickIvars { on_click: Box::new(on_click), press_outside: Cell::new(None) };
        // SAFETY: NSView 的指定初始化方法是 initWithFrame:。
        let view: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(ivars)), initWithFrame: frame] };

        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            layer.setBackgroundColor(Some(&gray(0.0, dim)));
        }
        view
    }
}

fn contains(frame: NSRect, point: NSPoint) -> bool {
    point.x >= frame.origin.x
        && point.x < frame.origin.x + frame.size.width
        && point.y >= frame.origin.y
        && point.y < frame.origin.y + frame.size.height
}
