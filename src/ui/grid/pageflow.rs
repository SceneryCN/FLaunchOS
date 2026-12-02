//! 翻页的“质感”动画：页面整体用弹簧滑过去，图标再各自带一点拖尾。
//!
//! ```text
//!   翻向下一页（内容向左移动）
//!   ┌──────────────┐        领先列（最左）几乎和页面同步，
//!   │ ① ② ③ ④ ⑤ ⑥ │   ──▶  落后列（最右）被“拖”在后面，再被弹簧拉回来，
//!   └──────────────┘        整页像一块有弹性的布被拨过去。
//! ```
//!
//! 实现要点：
//! 1. 页面本身（`pager` 图层）用 `CASpringAnimation` 从当前*视觉位置*出发，
//!    所以动画进行到一半被打断、或者手指松开时，都不会“跳”一下；
//! 2. 每个图标叠加一个 *additive* 的水平位移动画（从偏移 → 0），偏移量按列递增；
//! 3. 新进入的那一页图标额外做“由小变大 + 淡入”，增加景深感；
//! 4. 全部是显式动画，由 GPU 合成，不占主线程，也不依赖隐式动画开关。

use super::state::GridState;
use crate::ui::layer_kit::{SPRING_PAGE, SPRING_TRAIL, animate_spring};

/// 最落后的一列被拖在后面的距离，占单元格宽度的比例。
const TRAIL_RATIO: f64 = 0.55;
/// 新页图标起始缩放。
const ENTER_SCALE: f64 = 0.86;
/// 新页图标起始不透明度。
const ENTER_OPACITY: f64 = 0.25;
/// 落后列相对领先列再延迟多少秒开始淡入 / 放大。
const ENTER_STAGGER: f64 = 0.045;

impl GridState {
    /// `pager` 此刻在屏幕上的真实横坐标（动画进行中时与模型值不同）。
    pub(super) fn pager_visual_x(&self) -> f64 {
        // SAFETY: `presentationLayer` 只读取渲染树快照，主线程调用安全。
        let presentation = unsafe { self.pager.presentationLayer() };
        presentation.map_or_else(|| self.pager.position().x, |layer| layer.position().x)
    }

    /// 页面从 `from_page` 翻到 `to_page` 时，给两页上的图标添加拖尾动画。
    pub(super) fn play_page_cascade(&self, from_page: usize, to_page: usize) {
        let per_page = self.geometry.per_page();
        let cols = self.config.cols.max(2);
        let direction = if to_page > from_page { 1.0 } else { -1.0 };
        let distance = self.geometry.cell_width * TRAIL_RATIO;

        for (page, entering) in [(from_page, false), (to_page, true)] {
            let start = (page * per_page).min(self.tiles.len());
            let end = ((page + 1) * per_page).min(self.tiles.len());

            for index in start..end {
                let column = (index % per_page) % self.config.cols;
                // 0 = 领先列，1 = 最落后的列。向右翻页时内容左移，所以最右一列最落后。
                let lag = if direction > 0.0 {
                    column as f64 / (cols - 1) as f64
                } else {
                    (self.config.cols - 1 - column) as f64 / (cols - 1) as f64
                };

                let root = &self.tiles[index].root;
                animate_spring(root, "position.x", direction * distance * lag, 0.0, 0.0, true, SPRING_TRAIL);
                if entering {
                    let delay = lag * ENTER_STAGGER;
                    animate_spring(root, "transform.scale", ENTER_SCALE, 1.0, delay, false, SPRING_PAGE);
                    animate_spring(root, "opacity", ENTER_OPACITY, 1.0, delay, false, SPRING_PAGE);
                }
            }
        }
    }
}
