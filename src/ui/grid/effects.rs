//! 让交互“有质感”的小效果：悬停放大、按下收缩、启动时放大淡出、触觉反馈。
//!
//! 全部只改图层的 transform / opacity，由 GPU 合成，不触发重新布局。
//! 同一个图标的缩放可能同时被多种状态影响（悬停、按下、拖拽、合并目标），
//! 因此统一由 `tile_scale` 决定“此刻应该是多大”，各处只负责说“状态变了”。

use super::state::GridState;
use crate::system::haptics::{self, Haptic};
use crate::ui::layer_kit::{animate_once, scale_transform, with_animation};

const HOVER_SCALE: f64 = 1.07;
const PRESSED_SCALE: f64 = 0.90;
const LAUNCH_SCALE: f64 = 1.45;
const LAUNCH_DURATION: f64 = 0.28;

impl GridState {
    /// 图标在非拖拽状态下的目标缩放。
    fn tile_scale(&self, index: usize) -> f64 {
        let pressed = self.press.as_ref().is_some_and(|press| press.entry == Some(index));
        if pressed {
            PRESSED_SCALE
        } else if self.hover == Some(index) && self.config.behavior.animations {
            HOVER_SCALE
        } else {
            1.0
        }
    }

    /// 按当前状态刷新单个图标的缩放（带短动画）。
    pub(super) fn refresh_tile_scale(&self, index: usize) {
        let Some(tile) = self.tiles.get(index) else { return };
        let factor = self.tile_scale(index);
        with_animation(0.14, || tile.root.setTransform(scale_transform(factor)));
    }

    /// 打开或关闭悬停响应；关闭时立刻把已有悬停的图标还原为原尺寸。
    pub fn set_hover_enabled(&mut self, enabled: bool) {
        self.hover_enabled = enabled;
        if !enabled {
            self.set_hover(None);
        }
    }

    /// 鼠标移动到另一个图标上（或移出）。被弹层遮挡或拖拽 / 滑动过程中不显示悬停效果。
    pub fn set_hover(&mut self, index: Option<usize>) {
        let busy = !self.hover_enabled || self.drag.is_some() || self.scroll.tracking;
        let index = if busy { None } else { index.filter(|i| *i < self.tiles.len()) };
        if index == self.hover {
            return;
        }
        let previous = std::mem::replace(&mut self.hover, index);
        if let Some(previous) = previous {
            self.refresh_tile_scale(previous);
        }
        if let Some(current) = index {
            self.refresh_tile_scale(current);
        }
    }

    /// 点击启动：图标放大并淡出，仿佛“扑向”用户。窗口随后会淡出，所以这里只做一次性动画。
    pub(super) fn play_launch_effect(&self, index: usize) {
        let Some(tile) = self.tiles.get(index) else { return };
        if !self.config.behavior.animations {
            return;
        }
        animate_once(&tile.root, "transform.scale", PRESSED_SCALE, LAUNCH_SCALE, LAUNCH_DURATION);
        animate_once(&tile.root, "opacity", 1.0, 0.0, LAUNCH_DURATION);
    }

    pub(super) fn haptic(&self, kind: Haptic) {
        if self.config.behavior.haptics {
            haptics::tap(kind);
        }
    }
}
