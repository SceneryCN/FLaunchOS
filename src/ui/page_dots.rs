//! 底部居中的页码圆点胶囊（玻璃材质）。点击圆点跳转到对应页。

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSEvent, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};
use objc2_quartz_core::CALayer;

use super::glass::{GlassStyle, make_glass, resize_glass};
use super::layer_kit::{gray, without_animation};

const DOT_SIZE: f64 = 8.0;
/// 相邻圆点的中心间距，也是每个圆点的可点击宽度。
const DOT_PITCH: f64 = 20.0;
const PADDING_X: f64 = 16.0;
const CAPSULE_HEIGHT: f64 = 30.0;
/// 胶囊底边距离屏幕底部的距离。
const BOTTOM_MARGIN: f64 = 40.0;

pub struct DotsIvars {
    layers: RefCell<Vec<Retained<CALayer>>>,
    on_select: Box<dyn Fn(usize)>,
}

define_class!(
    // SAFETY: NSView 可以被子类化；`DotsView` 没有实现 Drop。
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[name = "FLDotsView"]
    #[ivars = DotsIvars]
    struct DotsView;

    impl DotsView {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let x = self.convertPoint_fromView(event.locationInWindow(), None).x;
            let count = self.ivars().layers.borrow().len();
            if count == 0 {
                return;
            }
            let index = ((x - PADDING_X) / DOT_PITCH).floor().clamp(0.0, (count - 1) as f64) as usize;
            (self.ivars().on_select)(index);
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }
    }
);

pub struct PageDots {
    glass: Retained<NSView>,
    dots: Retained<DotsView>,
}

impl PageDots {
    pub fn new(mtm: MainThreadMarker, on_select: impl Fn(usize) + 'static) -> Self {
        let ivars = DotsIvars { layers: RefCell::new(Vec::new()), on_select: Box::new(on_select) };
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(CAPSULE_HEIGHT, CAPSULE_HEIGHT));
        // SAFETY: NSView 的指定初始化方法是 initWithFrame:。
        let dots: Retained<DotsView> = unsafe { msg_send![super(DotsView::alloc(mtm).set_ivars(ivars)), initWithFrame: frame] };
        // layer-hosting：先设置图层再启用，由我们管理圆点图层。
        dots.setLayer(Some(&CALayer::new()));
        dots.setWantsLayer(true);

        let glass = make_glass(mtm, frame, CAPSULE_HEIGHT / 2.0, GlassStyle::Clear, &dots);
        glass.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin
                | NSAutoresizingMaskOptions::ViewMaxXMargin
                | NSAutoresizingMaskOptions::ViewMaxYMargin,
        );
        Self { glass, dots }
    }

    pub fn view(&self) -> &NSView {
        &self.glass
    }

    /// 同步页码：只有 1 页时隐藏胶囊；否则按页数调整宽度并水平居中。
    pub fn update(&self, page: usize, count: usize, container_width: f64) {
        self.glass.setHidden(count <= 1);
        if count <= 1 {
            return;
        }

        let width = 2.0 * PADDING_X + count as f64 * DOT_PITCH;
        let origin = NSPoint::new((container_width - width) / 2.0, BOTTOM_MARGIN);
        resize_glass(&self.glass, NSRect::new(origin, NSSize::new(width, CAPSULE_HEIGHT)));
        self.dots.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, CAPSULE_HEIGHT)));
        self.rebuild_dots(page, count);
    }

    fn rebuild_dots(&self, page: usize, count: usize) {
        let Some(root) = self.dots.layer() else { return };
        let mut layers = self.dots.ivars().layers.borrow_mut();

        without_animation(|| {
            for layer in layers.drain(..) {
                layer.removeFromSuperlayer();
            }
            for index in 0..count {
                let dot = CALayer::new();
                let x = PADDING_X + (index as f64 + 0.5) * DOT_PITCH - DOT_SIZE / 2.0;
                let y = (CAPSULE_HEIGHT - DOT_SIZE) / 2.0;
                dot.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(DOT_SIZE, DOT_SIZE)));
                dot.setCornerRadius(DOT_SIZE / 2.0);
                dot.setBackgroundColor(Some(&gray(1.0, if index == page { 0.95 } else { 0.38 })));
                root.addSublayer(&dot);
                layers.push(dot);
            }
        });
    }
}
