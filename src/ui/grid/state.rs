//! `GridView` 的内部状态：持有全部图层，负责“摆放”和“翻页”。
//!
//! 鼠标、滚动、拖拽等交互逻辑放在 `interaction.rs`（同一个结构体的另一个 `impl` 块），
//! 这样本文件只回答一件事：图标应该在哪儿、当前显示哪一页。

use std::collections::HashMap;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::CALayer;

use super::behavior::GridBehavior;
use super::drag::visual_slot;
use super::entry::GridEntry;
use super::geometry::{GridGeometry, GridInsets, GridLook};
use super::interaction::{DragSession, Press, ScrollState};
use super::paging;
use super::tile::Tile;
use crate::ui::icons::IconCache;
use crate::ui::layer_kit::{SPRING_PAGE, animate_spring, ns_string, with_animation, without_animation};

/// 创建网格时的外观参数。主网格和文件夹弹层共用同一套视图，只是参数不同。
#[derive(Debug, Clone, Copy)]
pub struct GridConfig {
    pub cols: usize,
    pub rows: usize,
    /// 顶部 / 底部留白（点）：顶部给搜索框，底部给页码圆点。
    pub top_inset: f64,
    pub bottom_inset: f64,
    /// 左右留白占视图宽度的比例，这样不同分辨率的屏幕上网格都按比例居中。
    pub side_ratio: f64,
    pub max_icon: f64,
    pub icon_scale: f64,
    pub show_labels: bool,
    /// 拖出视图边界是否表示“从文件夹中拖出”。
    pub allow_eject: bool,
    pub behavior: GridBehavior,
}

/// 拖拽时其它图标让位的动画时长（秒）。
const REFLOW_ANIMATION: f64 = 0.22;

pub struct GridState {
    pub(super) config: GridConfig,
    pub(super) geometry: GridGeometry,
    pub(super) scale: f64,
    pub(super) icons: Rc<IconCache>,
    /// 承载所有图标的长条图层；翻页就是平移它。
    pub(super) pager: Retained<CALayer>,
    pub(super) entries: Vec<GridEntry>,
    pub(super) tiles: Vec<Tile>,
    pub(super) page: usize,
    pub(super) scroll: ScrollState,
    pub(super) press: Option<Press>,
    pub(super) drag: Option<DragSession>,
    /// 鼠标当前悬停的图标。
    pub(super) hover: Option<usize>,
    /// 是否允许响应悬停。有上层弹层（目录 / 设置 / 卸载等）遮盖时置为 false，彻底阻断穿透。
    pub(super) hover_enabled: bool,
}

impl GridState {
    pub fn new(root: &CALayer, size: NSSize, config: GridConfig, scale: f64, icons: Rc<IconCache>) -> Self {
        let pager = CALayer::new();
        pager.setAnchorPoint(NSPoint::new(0.0, 0.0));
        root.addSublayer(&pager);

        let geometry = build_geometry(size, &config);
        Self {
            config,
            geometry,
            scale,
            icons,
            pager,
            entries: Vec::new(),
            tiles: Vec::new(),
            page: 0,
            scroll: ScrollState::default(),
            press: None,
            drag: None,
            hover: None,
            hover_enabled: true,
        }
    }

    pub fn icon_pixels(&self) -> usize {
        (self.geometry.icon_size * self.scale).round() as usize
    }

    pub fn page(&self) -> usize {
        self.page
    }

    pub fn page_count(&self) -> usize {
        self.geometry.page_count(self.entries.len())
    }

    /// 视图尺寸变化：重新计算几何并重建图标。
    pub fn resize(&mut self, size: NSSize) {
        if size.width == self.geometry.width && size.height == self.geometry.height {
            return;
        }
        self.geometry = build_geometry(size, &self.config);
        self.rebuild_tiles();
    }

    /// 应用新的外观 / 行为配置（设置面板修改后调用）。
    /// 外观变了才需要重建图层；只改手感参数时直接替换即可。
    pub fn set_config(&mut self, config: GridConfig) {
        let needs_rebuild = (config.cols, config.rows, config.icon_scale, config.show_labels)
            != (self.config.cols, self.config.rows, self.config.icon_scale, self.config.show_labels);
        self.config = config;
        if needs_rebuild {
            self.geometry = build_geometry(self.geometry_size(), &self.config);
            self.page = self.page.min(self.page_count() - 1);
            self.rebuild_tiles();
        }
    }

    fn geometry_size(&self) -> NSSize {
        NSSize::new(self.geometry.width, self.geometry.height)
    }

    pub fn set_entries(&mut self, entries: Vec<GridEntry>) {
        self.entries = entries;
        self.press = None;
        self.drag = None;
        self.hover = None;
        self.page = self.page.min(self.page_count() - 1);
        self.sync_tiles();
    }

    /// 几何变了（尺寸 / 列数 / 图标大小）：所有图层都要按新尺寸重建。
    fn rebuild_tiles(&mut self) {
        without_animation(|| {
            for tile in self.tiles.drain(..) {
                tile.root.removeFromSuperlayer();
            }
        });
        self.sync_tiles();
    }

    /// 让图层和 `entries` 对齐，并尽量复用：内容没变的瓦片原样保留（连同已经贴好的图标位图），
    /// 只创建新增 / 变化的瓦片、移除多余的。
    ///
    /// 这是性能的关键路径：搜索每敲一个字、文件夹关闭、拖出应用、回到前台都会走到这里，
    /// 如果每次都重建几百个图层和文字，就会明显卡顿。
    fn sync_tiles(&mut self) {
        without_animation(|| {
            let mut reusable: HashMap<String, Tile> =
                self.tiles.drain(..).map(|tile| (tile.key().to_owned(), tile)).collect();

            let pager_width = self.geometry.width * self.page_count() as f64;
            self.pager.setBounds(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(pager_width, self.geometry.height)));

            for (index, entry) in self.entries.iter().enumerate() {
                let tile = match reusable.remove(&entry.key) {
                    Some(old) if old.shows(entry) => {
                        old.reset_appearance();
                        old
                    }
                    stale => {
                        if let Some(stale) = stale {
                            stale.root.removeFromSuperlayer();
                        }
                        let fresh = Tile::build(entry, &self.geometry, self.scale);
                        self.pager.addSublayer(&fresh.root);
                        fresh
                    }
                };
                tile.set_center(self.geometry.slot_center(index));
                self.tiles.push(tile);
            }
            for unused in reusable.into_values() {
                unused.root.removeFromSuperlayer();
            }
            self.pager.setPosition(NSPoint::new(-(self.page as f64) * self.geometry.width, 0.0));
        });
        self.ensure_icons_near_page();
    }

    /// 只为当前页及相邻两页贴图标：翻页前图标一定已就绪，又不会一次性加载几百个。
    pub(super) fn ensure_icons_near_page(&mut self) {
        let per_page = self.geometry.per_page();
        let first = self.page.saturating_sub(1) * per_page;
        let last = ((self.page + 2) * per_page).min(self.tiles.len());

        for tile in self.tiles.iter_mut().take(last).skip(first) {
            tile.ensure_icons(&self.icons);
        }
    }

    /// 切换到某一页。返回页码是否真的变了。
    pub fn show_page(&mut self, page: usize, animated: bool) -> bool {
        let page = page.min(self.page_count() - 1);
        let previous = self.page;
        let changed = page != previous;
        self.page = page;
        self.scroll.offset = 0.0;
        self.ensure_icons_near_page();
        self.apply_pager_position(0.0, animated);
        if animated && changed && self.config.behavior.animations {
            self.play_page_cascade(previous, page);
        }
        changed
    }

    /// 把 pager 摆到“当前页 + 手指偏移”的位置。
    pub(super) fn apply_pager_position(&self, offset: f64, animated: bool) {
        let shifted = paging::apply_rubber_band(self.page, offset, self.page_count());
        let target = NSPoint::new(-(self.page as f64) * self.geometry.width + shifted, 0.0);

        if animated && self.config.behavior.animations {
            // 弹簧动画从“当前看到的位置”出发；先读取视觉位置，再把模型值设到终点。
            let from = self.pager_visual_x();
            without_animation(|| self.pager.setPosition(target));
            animate_spring(&self.pager, "position.x", from, target.x, 0.0, false, SPRING_PAGE);
        } else {
            // 手指正在拖动：必须取消还在播放的弹簧动画，否则它会盖住跟手的位置。
            self.pager.removeAnimationForKey(&ns_string("spring.position.x"));
            without_animation(|| self.pager.setPosition(target));
        }
    }

    /// 让所有图标回到它们的“视觉格子”。
    pub(super) fn layout_tiles(&self, dragging: Option<(usize, usize)>, animated: bool) {
        self.place_tiles(0..self.tiles.len(), dragging, animated);
    }

    /// 拖拽让位从 `(from, previous_to)` 变成 `(from, to)` 时，只有夹在这几个下标之间的图标
    /// 视觉格子会变化，其余几百个图标完全不用碰，避免每次让位都给所有图层开动画。
    pub(super) fn reflow_tiles(&self, from: usize, previous_to: usize, to: usize) {
        let low = from.min(previous_to).min(to);
        let high = from.max(previous_to).max(to).min(self.tiles.len().saturating_sub(1));
        self.place_tiles(low..high + 1, Some((from, to)), true);
    }

    fn place_tiles(&self, range: std::ops::Range<usize>, dragging: Option<(usize, usize)>, animated: bool) {
        let place = || {
            for index in range {
                let Some(tile) = self.tiles.get(index) else { break };
                // 被拖着走的图标由手指控制位置，不参与让位排布。
                if dragging.is_some_and(|(from, _)| from == index) {
                    continue;
                }
                let slot = dragging.map_or(index, |(from, to)| visual_slot(index, from, to));
                tile.set_center(self.geometry.slot_center(slot));
            }
        };
        if animated {
            with_animation(REFLOW_ANIMATION, place);
        } else {
            without_animation(place);
        }
    }
}

fn build_geometry(size: NSSize, config: &GridConfig) -> GridGeometry {
    let insets = GridInsets { top: config.top_inset, bottom: config.bottom_inset, side: size.width * config.side_ratio };
    let look = GridLook {
        cols: config.cols,
        rows: config.rows,
        max_icon: config.max_icon,
        icon_scale: config.icon_scale,
        show_labels: config.show_labels,
    };
    GridGeometry::new(size.width, size.height, insets, look)
}
