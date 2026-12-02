//! 果冻 Tab 条：设置面板顶部的分段选择器。
//!
//! 选中的“药丸”从旧位置滑到新位置时同时做两件事：
//! 1. **位移**用略带回弹的弹簧（`SPRING_JELLY`），到位后还会晃两下；
//! 2. **形变**用关键帧让药丸先沿移动方向被拉长、再被压扁、最后弹回原样（横向与纵向反相），
//!    这就是“果冻感”的来源——像一块有弹性的软糖被推着走。
//!
//! 整个控件是 layer-hosting 的 `NSView`：轨道、药丸、文字全部是 CALayer，动画由 GPU 合成。
//! 视图只负责“点中了第几个 Tab”，选中后的动画和文字高亮都在 [`TabsView::select`] 里。

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSEvent, NSFont, NSView};
use objc2_core_foundation::CFType;
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};
use objc2_quartz_core::{CALayer, CATextLayer};

use super::layer_kit::{
    SPRING_JELLY, animate_keyframes, animate_spring, gray, ns_string, vertical_sheen, with_animation, without_animation,
};

/// 药丸四周与轨道之间的留白。
const INSET: f64 = 3.0;
const LABEL_SIZE: f64 = 13.0;
const SELECTED_ALPHA: f64 = 0.98;
const IDLE_ALPHA: f64 = 0.55;

pub struct TabsIvars {
    count: usize,
    selected: Cell<usize>,
    pill: Retained<CALayer>,
    labels: Vec<Retained<CATextLayer>>,
    on_select: Box<dyn Fn(usize)>,
}

define_class!(
    // SAFETY: NSView 可以被子类化；`TabsView` 没有实现 Drop。
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[name = "FLJellyTabsView"]
    #[ivars = TabsIvars]
    pub struct TabsView;

    impl TabsView {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let x = self.convertPoint_fromView(event.locationInWindow(), None).x;
            let segment = self.segment_width();
            let index = ((x - INSET) / segment).floor().clamp(0.0, (self.ivars().count - 1) as f64) as usize;
            if index != self.ivars().selected.get() {
                self.select(index, true);
                (self.ivars().on_select)(index);
            }
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }
    }
);

impl TabsView {
    /// `titles` 是各 Tab 的名字；`on_select` 在用户点击切换后被调用（带新的下标）。
    pub fn new(
        mtm: MainThreadMarker,
        frame: NSRect,
        titles: &[&str],
        selected: usize,
        scale: f64,
        on_select: impl Fn(usize) + 'static,
    ) -> Retained<Self> {
        let count = titles.len().max(1);
        let selected = selected.min(count - 1);

        let pill = CALayer::new();
        let labels: Vec<Retained<CATextLayer>> = titles.iter().map(|title| make_label(title, scale)).collect();
        let ivars = TabsIvars { count, selected: Cell::new(selected), pill, labels, on_select: Box::new(on_select) };

        // SAFETY: NSView 的指定初始化方法是 initWithFrame:。
        let view: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(ivars)), initWithFrame: frame] };
        // layer-hosting：先设置根图层再启用，之后所有子图层都由我们自己管理。
        let root = CALayer::new();
        view.setLayer(Some(&root));
        view.setWantsLayer(true);
        view.build_layers(&root, frame.size);
        view.select(selected, false);
        view
    }

    fn segment_width(&self) -> f64 {
        (self.frame().size.width - 2.0 * INSET) / self.ivars().count as f64
    }

    /// 轨道（底）→ 药丸 → 文字，自下而上叠放。
    fn build_layers(&self, root: &CALayer, size: NSSize) {
        let ivars = self.ivars();
        let height = size.height;

        root.setCornerRadius(height / 2.0);
        root.setBackgroundColor(Some(&gray(1.0, 0.07)));
        root.setBorderWidth(0.5);
        root.setBorderColor(Some(&gray(1.0, 0.10)));

        let pill_height = height - 2.0 * INSET;
        let segment = self.segment_width();
        ivars.pill.setBounds(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(segment, pill_height)));
        ivars.pill.setCornerRadius(pill_height / 2.0);
        ivars.pill.setBackgroundColor(Some(&gray(1.0, 0.20)));
        ivars.pill.setBorderWidth(0.5);
        ivars.pill.setBorderColor(Some(&gray(1.0, 0.30)));

        // 药丸上半部分的高光，让它像一块有体积的软糖而不是平面色块。
        let sheen = vertical_sheen(&[(1.0, 0.28), (1.0, 0.02)]);
        sheen.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(segment, pill_height)));
        sheen.setCornerRadius(pill_height / 2.0);
        ivars.pill.addSublayer(&sheen);
        root.addSublayer(&ivars.pill);

        let label_height = LABEL_SIZE + 4.0;
        for (index, label) in ivars.labels.iter().enumerate() {
            label.setFrame(NSRect::new(
                NSPoint::new(INSET + index as f64 * segment, (height - label_height) / 2.0 - 1.0),
                NSSize::new(segment, label_height),
            ));
            root.addSublayer(label);
        }
    }

    /// 选中某个 Tab：药丸滑过去，文字高亮切换。`animated` 为 false 时直接就位（初始化用）。
    fn select(&self, index: usize, animated: bool) {
        let ivars = self.ivars();
        let previous = ivars.selected.replace(index);
        let segment = self.segment_width();
        let target_x = INSET + (index as f64 + 0.5) * segment;
        let center_y = self.frame().size.height / 2.0;

        // 先读出药丸“眼下看到的位置”（可能正在上一次动画中途），再把模型值设到终点。
        // SAFETY: `presentationLayer` 只读取渲染树快照，主线程调用安全。
        let from_x = unsafe { ivars.pill.presentationLayer() }.map_or(target_x, |layer| layer.position().x);
        without_animation(|| ivars.pill.setPosition(NSPoint::new(target_x, center_y)));

        with_animation(if animated { 0.25 } else { 0.0 }, || {
            for (position, label) in ivars.labels.iter().enumerate() {
                let alpha = if position == index { SELECTED_ALPHA } else { IDLE_ALPHA };
                label.setForegroundColor(Some(&gray(1.0, alpha)));
            }
        });

        if !animated || previous == index {
            return;
        }
        animate_spring(&ivars.pill, "position.x", from_x, target_x, 0.0, false, SPRING_JELLY);

        // 跨得越远，被拉得越长；横向拉长的同时纵向被压扁，体积守恒才像果冻。
        let distance = (index as f64 - previous as f64).abs();
        let stretch = 1.0 + (0.10 + 0.05 * distance).min(0.30);
        let squash = 2.0 - stretch;
        animate_keyframes(&ivars.pill, "transform.scale.x", &[1.0, stretch, 0.94, 1.04, 0.99, 1.0], 0.7);
        animate_keyframes(&ivars.pill, "transform.scale.y", &[1.0, squash.max(0.78), 1.06, 0.98, 1.01, 1.0], 0.7);
    }
}

/// 单个 Tab 的文字层：居中，初始为“未选中”的暗色。
fn make_label(title: &str, scale: f64) -> Retained<CATextLayer> {
    let label = CATextLayer::new();
    label.setContentsScale(scale);
    label.setFontSize(LABEL_SIZE);
    label.setAlignmentMode(&ns_string("center"));
    label.setForegroundColor(Some(&gray(1.0, IDLE_ALPHA)));

    let font = NSFont::systemFontOfSize_weight(LABEL_SIZE, 0.3);
    // SAFETY: `CATextLayer.font` 官方支持传入 NSFont / CTFont；二者免费桥接，按 CFType 传递合法。
    unsafe {
        label.setFont(Some(&*(Retained::as_ptr(&font) as *const CFType)));
        label.setString(Some(&ns_string(title)));
    }
    label
}
