//! Liquid Glass 表面。
//!
//! macOS 26 引入了 `NSGlassEffectView`——系统级的“液态玻璃”：会折射背后内容、
//! 随光线与交互产生高光。我们用它来承载搜索框、页码胶囊和文件夹弹层。
//!
//! 为了在旧系统（macOS 15 及以下）上依然可用，运行时检测该类是否存在，
//! 不存在时回退到传统的毛玻璃 `NSVisualEffectView`。

use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2::runtime::AnyClass;
use objc2_app_kit::{
    NSGlassEffectView, NSGlassEffectViewStyle, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
    NSVisualEffectState, NSVisualEffectView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};

use super::layer_kit::vertical_sheen;

/// 玻璃的通透程度：`Clear` 几乎无色，`Regular` 更接近系统默认的磨砂玻璃。
#[derive(Clone, Copy)]
pub enum GlassStyle {
    Regular,
    Clear,
}

/// 系统是否支持真正的 Liquid Glass。
pub fn is_liquid_glass_available() -> bool {
    AnyClass::get(c"NSGlassEffectView").is_some()
}

/// 创建一块玻璃，并把 `content` 放进去。返回的视图直接加到父视图即可。
pub fn make_glass(
    mtm: MainThreadMarker,
    frame: NSRect,
    corner_radius: f64,
    style: GlassStyle,
    content: &NSView,
) -> Retained<NSView> {
    if is_liquid_glass_available() {
        let glass = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), frame);
        glass.setCornerRadius(corner_radius);
        glass.setStyle(match style {
            GlassStyle::Regular => NSGlassEffectViewStyle::Regular,
            GlassStyle::Clear => NSGlassEffectViewStyle::Clear,
        });
        glass.setContentView(Some(content));
        glass.into_super()
    } else {
        fallback_blur(mtm, frame, corner_radius, content)
    }
}

/// 旧系统的回退方案：圆角毛玻璃。
fn fallback_blur(mtm: MainThreadMarker, frame: NSRect, corner_radius: f64, content: &NSView) -> Retained<NSView> {
    let blur = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
    blur.setMaterial(NSVisualEffectMaterial::HUDWindow);
    blur.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
    blur.setState(NSVisualEffectState::Active);
    blur.setWantsLayer(true);
    if let Some(layer) = blur.layer() {
        layer.setCornerRadius(corner_radius);
        layer.setMasksToBounds(true);
    }
    content.setFrame(blur.bounds());
    blur.addSubview(content);
    blur.into_super()
}

/// 修改玻璃的尺寸时，内容视图需要同步（Liquid Glass 会自行布局 contentView）。
pub fn resize_glass(glass: &NSView, frame: NSRect) {
    glass.setFrame(frame);
}

// MARK: - 光泽胶囊（搜索框 / 设置按钮）

/// 和文件夹底板同款质感的小胶囊：半透底色 + 自上而下的高光渐变 + 极细描边 + 柔和投影。
/// 顶部栏已经有全局模糊与压暗垫底，所以这里只用薄薄一层透白即可透出背景，又比纯色更通透。
pub fn make_gloss_pill(mtm: MainThreadMarker, frame: NSRect, content: &NSView) -> Retained<NSView> {
    let pill = NSView::initWithFrame(NSView::alloc(mtm), frame);
    // layer-hosting：坐标与圆角都由自己的图层决定。
    pill.setWantsLayer(true);
    let radius = frame.size.height / 2.0;
    if let Some(layer) = pill.layer() {
        layer.setCornerRadius(radius);
        layer.setBackgroundColor(Some(&crate::ui::layer_kit::gray(1.0, 0.10)));
        layer.setBorderWidth(0.5);
        layer.setBorderColor(Some(&crate::ui::layer_kit::gray(1.0, 0.22)));
        // 投影只来自底色：不裁剪子层，阴影才不会被自身遮挡。
        layer.setShadowColor(Some(&crate::ui::layer_kit::gray(0.0, 1.0)));
        layer.setShadowOpacity(0.25);
        layer.setShadowRadius(10.0);
        layer.setShadowOffset(NSSize::new(0.0, -2.0));

        let sheen = vertical_sheen(&[(1.0, 0.32), (1.0, 0.07), (1.0, 0.0), (0.0, 0.07)]);
        sheen.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), frame.size));
        sheen.setCornerRadius(radius);
        layer.addSublayer(&sheen);
    }
    content.setFrame(pill.bounds());
    pill.addSubview(content);
    pill
}
