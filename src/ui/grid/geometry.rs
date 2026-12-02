//! 网格几何：纯数学，没有任何 AppKit 依赖，因此可以单元测试。
//!
//! 坐标约定（与 Core Animation 一致）：原点在左下角，y 向上。
//! “分页坐标系”指所有页水平排成一长条时的坐标：第 `p` 页的 x 范围是 `[p*width, (p+1)*width)`。
//! 滑动翻页时，只需整体平移承载所有图标的“pager 图层”即可，不必逐个移动图标。

/// 网格四周留白。`top` 给搜索框，`bottom` 给页码点。
#[derive(Debug, Clone, Copy)]
pub struct GridInsets {
    pub top: f64,
    pub bottom: f64,
    pub side: f64,
}

/// 文字标签的高度与图标和文字的间距（标签可以在设置里关闭，此时二者都为 0）。
const LABEL_HEIGHT: f64 = 20.0;
const ICON_LABEL_GAP: f64 = 8.0;

/// 创建几何时的可调参数，来自设置面板。
#[derive(Debug, Clone, Copy)]
pub struct GridLook {
    pub cols: usize,
    pub rows: usize,
    pub max_icon: f64,
    /// 图标在“自动算出的最大尺寸”基础上再缩放的比例。
    pub icon_scale: f64,
    pub show_labels: bool,
}

#[derive(Debug, Clone)]
pub struct GridGeometry {
    pub width: f64,
    pub height: f64,
    pub cols: usize,
    pub rows: usize,
    pub insets: GridInsets,
    pub cell_width: f64,
    pub cell_height: f64,
    pub icon_size: f64,
    pub label_height: f64,
    pub label_gap: f64,
}

impl GridGeometry {
    pub fn new(width: f64, height: f64, insets: GridInsets, look: GridLook) -> Self {
        let GridLook { cols, rows, max_icon, icon_scale, show_labels } = look;
        let (label_height, label_gap) = if show_labels { (LABEL_HEIGHT, ICON_LABEL_GAP) } else { (0.0, 0.0) };
        let cell_width = (width - 2.0 * insets.side) / cols as f64;
        let cell_height = (height - insets.top - insets.bottom) / rows as f64;

        // 图标不能超出单元格：宽度留 25% 空隙；高度要给文字和间距让出位置。
        let by_width = cell_width * 0.75;
        let by_height = cell_height - label_height - label_gap - 10.0;
        // 取偶数点：既让图标在格子里居中时落在整数像素上，也让 2x 屏上的像素尺寸是整数。
        let icon_size = ((by_width.min(by_height).min(max_icon) * icon_scale / 2.0).round() * 2.0).max(24.0);

        Self { width, height, cols, rows, insets, cell_width, cell_height, icon_size, label_height, label_gap }
    }

    pub fn per_page(&self) -> usize {
        self.cols * self.rows
    }

    /// 至少有一页，即使没有内容，也要保证翻页逻辑不出现“0 页”。
    pub fn page_count(&self, item_count: usize) -> usize {
        item_count.div_ceil(self.per_page()).max(1)
    }

    /// 某个格子（全局序号）的中心点，位于分页坐标系。
    pub fn slot_center(&self, slot: usize) -> (f64, f64) {
        let page = slot / self.per_page();
        let in_page = slot % self.per_page();
        let (row, col) = (in_page / self.cols, in_page % self.cols);

        let x = page as f64 * self.width + self.insets.side + (col as f64 + 0.5) * self.cell_width;
        let y = self.height - self.insets.top - (row as f64 + 0.5) * self.cell_height;
        (x, y)
    }

    /// 视图内的一个点是否真的落在图标或文字上（不含单元格四周的空白间隙）。
    ///
    /// 为什么和 `slot_at` 分开：
    /// - 点击 / 悬停 / 准备拖空白翻页：用本方法，这样按在两个图标之间的空隙里也能直接横拖翻页；
    /// - 拖动图标找落点：用 `slot_at`，整个格子都算有效落点，手感更宽容。
    pub fn hit_slot_at(&self, x: f64, y: f64, page: usize) -> Option<usize> {
        let slot = self.slot_at(x, y, page)?;
        let (center_x, center_y) = self.slot_center(slot);
        let pager_x = x + page as f64 * self.width;
        let block_height = self.icon_size + self.label_gap + self.label_height;
        let half_w = self.icon_size / 2.0 + 6.0;
        let half_h = block_height / 2.0 + 6.0;
        let hit = (pager_x - center_x).abs() <= half_w && (y - center_y).abs() <= half_h;
        hit.then_some(slot)
    }

    /// 视图内的一个点落在第 `page` 页的哪个格子里；点在网格区域外返回 `None`。
    pub fn slot_at(&self, x: f64, y: f64, page: usize) -> Option<usize> {
        let grid_x = x - self.insets.side;
        let grid_y = self.height - self.insets.top - y;
        let grid_width = self.cell_width * self.cols as f64;
        let grid_height = self.cell_height * self.rows as f64;

        if !(0.0..grid_width).contains(&grid_x) || !(0.0..grid_height).contains(&grid_y) {
            return None;
        }
        let col = (grid_x / self.cell_width) as usize;
        let row = (grid_y / self.cell_height) as usize;
        Some(page * self.per_page() + row * self.cols + col)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry() -> GridGeometry {
        let insets = GridInsets { top: 100.0, bottom: 100.0, side: 100.0 };
        let look = GridLook { cols: 7, rows: 5, max_icon: 128.0, icon_scale: 1.0, show_labels: true };
        GridGeometry::new(1100.0, 800.0, insets, look)
    }

    #[test]
    fn page_count_never_drops_below_one() {
        let geometry = geometry();
        assert_eq!(geometry.page_count(0), 1);
        assert_eq!(geometry.page_count(35), 1);
        assert_eq!(geometry.page_count(36), 2);
    }

    #[test]
    fn slot_at_is_inverse_of_slot_center() {
        let geometry = geometry();
        for slot in [0, 6, 7, 34] {
            let (x, y) = geometry.slot_center(slot);
            assert_eq!(geometry.slot_at(x, y, 0), Some(slot));
        }
    }

    #[test]
    fn second_page_slots_are_offset_by_one_width() {
        let geometry = geometry();
        let (x0, y0) = geometry.slot_center(0);
        let (x1, y1) = geometry.slot_center(35);
        assert_eq!(x1 - x0, geometry.width);
        assert_eq!(y1, y0);
    }

    #[test]
    fn hiding_labels_and_scaling_shrinks_the_icon_block() {
        let insets = GridInsets { top: 100.0, bottom: 100.0, side: 100.0 };
        let look = GridLook { cols: 7, rows: 5, max_icon: 400.0, icon_scale: 1.0, show_labels: true };
        let with_labels = GridGeometry::new(1100.0, 800.0, insets, look);
        let without_labels = GridGeometry::new(1100.0, 800.0, insets, GridLook { show_labels: false, ..look });
        let scaled = GridGeometry::new(1100.0, 800.0, insets, GridLook { icon_scale: 0.6, ..look });

        assert_eq!(without_labels.label_height, 0.0);
        assert!(scaled.icon_size < with_labels.icon_size);
    }

    #[test]
    fn points_in_margins_hit_nothing() {
        assert_eq!(geometry().slot_at(10.0, 400.0, 0), None);
    }

    #[test]
    fn gap_between_icons_counts_as_blank_for_clicking_and_dragging() {
        let g = geometry();
        let (x0, y0) = g.slot_center(0);
        let (x1, _) = g.slot_center(1);
        let midpoint = (x0 + x1) / 2.0;
        // 格子中心命中图标，但两图标正中间的空白不命中图标，这样在中间横拖可以翻页。
        assert_eq!(g.hit_slot_at(x0, y0, 0), Some(0));
        assert_eq!(g.hit_slot_at(midpoint, y0, 0), None);
    }
}
