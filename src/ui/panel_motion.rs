//! 弹层（设置、卸载确认、文件夹）的出场 / 退场动效。
//!
//! 约定：`scrim` 是铺满窗口的遮罩视图，它的**第一个子视图**就是弹层本体。
//!
//! 出场：遮罩淡入；弹层从 0.9 倍弹簧放大到 1，同时从下方 14 点处上浮并淡入。
//! 退场：遮罩连同弹层淡出，弹层轻轻缩小；淡出结束后才真正移出视图树。
//!
//! 为什么缩放要配一个位移：Core Animation 的缩放围绕 `anchorPoint` 进行，
//! 而 AppKit 管理的图层锚点不一定在中心。围绕中心缩放等价于
//! “围绕锚点缩放，再平移 (1 - s)·(中心 - 锚点)”，所以这里按实际锚点算出位移并一起做动画，
//! 无论锚点在哪都能看到“从中心长出来”的效果。

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::Message;
use objc2::rc::Retained;
use objc2_app_kit::{NSAnimatablePropertyContainer, NSAnimationContext, NSView};
use objc2_foundation::NSPoint;
use objc2_quartz_core::CALayer;

use super::layer_kit::{SPRING_PANEL, animate_once, animate_spring};
use super::timer;

const START_SCALE: f64 = 0.90;
const RISE_DISTANCE: f64 = 14.0;
const SCRIM_FADE_IN: f64 = 0.22;
const FADE_OUT: f64 = 0.16;
const END_SCALE: f64 = 0.96;

/// 弹层出场。`scrim` 必须已经加入视图树。
pub fn present(scrim: &NSView) {
    scrim.setAlphaValue(0.0);
    fade(scrim, 1.0, SCRIM_FADE_IN, || {});

    let Some(layer) = panel_layer(scrim) else { return };
    let shift = center_shift(&layer, START_SCALE);
    animate_spring(&layer, "transform.scale", START_SCALE, 1.0, 0.0, false, SPRING_PANEL);
    animate_spring(&layer, "position.x", shift.x, 0.0, 0.0, true, SPRING_PANEL);
    animate_spring(&layer, "position.y", shift.y - RISE_DISTANCE, 0.0, 0.0, true, SPRING_PANEL);
    animate_spring(&layer, "opacity", 0.0, 1.0, 0.0, false, SPRING_PANEL);
}

/// 弹层退场；动画结束后把 `scrim` 从父视图移除。
///
/// `animated == false` 时立刻隐藏，但把真正的移除推迟到下一个 run loop 周期：
/// 调用者往往正处在这个弹层自己的鼠标事件回调里（比如把应用拖出文件夹），
/// 在回调中同步拆掉正在分发事件的视图，会让窗口在事件结束前停止重绘。
pub fn dismiss(scrim: &NSView, animated: bool) {
    if !animated {
        scrim.setHidden(true);
        let target = scrim.retain();
        timer::after(0.0, move || target.removeFromSuperview());
        return;
    }
    if let Some(layer) = panel_layer(scrim) {
        animate_once(&layer, "transform.scale", 1.0, END_SCALE, FADE_OUT);
    }
    let target = scrim.retain();
    fade(scrim, 0.0, FADE_OUT, move || target.removeFromSuperview());
}

/// 按下反馈：视图从 `from` 倍弹簧放大回原样（围绕中心）。用于按钮点击。
pub fn pop(view: &NSView, from: f64) {
    view.setWantsLayer(true);
    let Some(layer) = view.layer() else { return };
    let shift = center_shift(&layer, from);
    animate_spring(&layer, "transform.scale", from, 1.0, 0.0, false, SPRING_PANEL);
    animate_spring(&layer, "position.x", shift.x, 0.0, 0.0, true, SPRING_PANEL);
    animate_spring(&layer, "position.y", shift.y, 0.0, 0.0, true, SPRING_PANEL);
}

/// 视图 `alpha` 的渐变动画，结束后执行 `done`。
pub fn fade(view: &NSView, alpha: f64, duration: f64, done: impl Fn() + 'static) {
    let target = view.retain();
    let changes = RcBlock::new(move |context: NonNull<NSAnimationContext>| {
        // SAFETY: AppKit 保证回调期间 context 有效。
        unsafe { context.as_ref().setDuration(duration) };
        target.animator().setAlphaValue(alpha);
    });
    let completion = RcBlock::new(done);
    NSAnimationContext::runAnimationGroup_completionHandler(&changes, Some(&completion));
}

/// 弹层本体的图层（遮罩的第一个子视图）。
fn panel_layer(scrim: &NSView) -> Option<Retained<CALayer>> {
    let panel = scrim.subviews().iter().next()?;
    panel.setWantsLayer(true);
    panel.layer()
}

/// 围绕锚点缩放 `scale` 倍时，为了让视觉中心不动需要的平移量。
fn center_shift(layer: &CALayer, scale: f64) -> NSPoint {
    let (anchor, size) = (layer.anchorPoint(), layer.bounds().size);
    let (center_x, center_y) = (size.width / 2.0, size.height / 2.0);
    NSPoint::new(
        (1.0 - scale) * (center_x - anchor.x * size.width),
        (1.0 - scale) * (center_y - anchor.y * size.height),
    )
}
