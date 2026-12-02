//! 网格的交互：点击、拖拽排序、滚动翻页。
//!
//! 设计原则：这里只修改图层和内部状态，**不直接调用外部回调**。
//! 每个事件处理函数返回一个 `GridAction`，由 `GridView` 在释放内部借用之后再通知外部，
//! 这样外部在回调里重新调用 `set_entries` 也不会触发“重复借用”的 panic。

use super::drag::{self, DropIntent};
use super::entry::EntryKind;
use super::paging;
use super::state::GridState;
use crate::system::haptics::Haptic;
use crate::ui::layer_kit::{scale_transform, with_animation, without_animation};

/// 鼠标移动超过这个距离（点）才算开始拖拽，否则仍然是一次点击。
const DRAG_THRESHOLD: f64 = 6.0;
/// 叠在另一个图标上超过这个时间（秒）松手，才会合并成文件夹。
const MERGE_DWELL: f64 = 0.30;
/// 指针停在图标之间的空隙超过这个时间（秒），图标才会让位（排序）。
/// 这个延迟是“能叠成文件夹”的关键：拖向目标途中不会因为路过别的格子就提前让位。
const REORDER_DWELL: f64 = 0.16;
/// 双指捏合累计缩小超过这个量，松手即收起启动台。
const PINCH_CLOSE_THRESHOLD: f64 = -0.25;
/// 距左右边缘多少点内算“边缘区域”。
const EDGE_ZONE: f64 = 48.0;
/// 拖出视图边界多少点算“拖出文件夹”。
const EJECT_MARGIN: f64 = 24.0;
/// 滚轮（非触控板）两次翻页之间的冷却时间（秒），避免一次滚动翻很多页。
const WHEEL_COOLDOWN: f64 = 0.35;
const DRAGGED_SCALE: f64 = 1.12;
const MERGE_TARGET_SCALE: f64 = 1.16;

/// 事件处理后需要通知外部的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridAction {
    Activate(usize),
    Move { from: usize, to: usize },
    Merge { from: usize, onto: usize },
    Eject(usize),
    BlankClick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollPhase {
    Began,
    Changed,
    Ended,
}

#[derive(Default)]
pub struct ScrollState {
    /// 手指当前偏移（>0 表示正在露出上一页）。
    pub offset: f64,
    pub last_velocity: f64,
    pub tracking: bool,
    last_wheel_flip: f64,
    /// 本次捏合手势累计的缩放量（负数表示捏紧）。
    pinch_total: f64,
}

/// 鼠标按下后的记录：按在哪个图标、起点在哪。
pub struct Press {
    pub entry: Option<usize>,
    pub origin: (f64, f64),
    /// 最近一次指针位置，用来区分“点了一下”和“拖了一段”。
    last: (f64, f64),
    /// 这次按在空白处，并且已经横拖超过阈值：松手时翻页，而不是当成点击。
    paging: bool,
}

pub struct DragSession {
    from: usize,
    to: usize,
    merge_candidate: Option<usize>,
    merge_since: f64,
    /// 想让位到的格子，以及指针开始停在那里的时刻。
    pending_reorder: Option<(usize, f64)>,
    edge_since: Option<f64>,
    /// 最近一次指针位置：没有鼠标事件时（手停着不动），定时器靠它继续判定停留时间。
    pointer: (f64, f64),
    /// 抓起图标时，图标中心相对指针的偏移，保证图标不会“跳”到指针位置。
    grab_offset: (f64, f64),
}

impl GridState {
    /// 视图坐标下的点命中了第几个图标（点在图标之间的空隙或空白处返回 `None`）。
    pub fn entry_at(&self, point: (f64, f64)) -> Option<usize> {
        self.geometry.hit_slot_at(point.0, point.1, self.page).filter(|slot| *slot < self.entries.len())
    }

    pub fn mouse_down(&mut self, point: (f64, f64)) {
        let entry = self.entry_at(point);
        self.press = Some(Press { entry, origin: point, last: point, paging: false });
        if let Some(entry) = entry {
            self.refresh_tile_scale(entry);
        }
    }

    pub fn mouse_dragged(&mut self, point: (f64, f64), time: f64) -> Option<GridAction> {
        // 没按在图标上：横拖是翻页，和“拖动图标排序”是两回事。
        let (from, origin) = {
            let press = self.press.as_ref()?;
            (press.entry, press.origin)
        };
        let Some(from) = from else {
            self.drag_to_page(point);
            return None;
        };
        // “＋ 添加”按钮只能点击，不能拖。
        if self.entries[from].kind == EntryKind::Add {
            return None;
        }

        if self.drag.is_none() {
            let moved = (point.0 - origin.0).hypot(point.1 - origin.1);
            if moved < DRAG_THRESHOLD {
                return None;
            }
            self.begin_drag(from, point);
        }
        self.update_drag(point, time)
    }

    pub fn mouse_up(&mut self, time: f64) -> Option<GridAction> {
        let press = self.press.take()?;

        if self.drag.is_some() {
            return self.finish_drag(time);
        }
        if press.paging {
            return self.finish_page_drag();
        }
        // 按在空白处但鼠标移动过：这是一次没形成的拖动，不要当成点击把启动台关掉。
        let moved = (press.last.0 - press.origin.0).hypot(press.last.1 - press.origin.1);
        let Some(entry) = press.entry else {
            return (moved < 4.0).then_some(GridAction::BlankClick);
        };

        if self.entries[entry].kind == EntryKind::App {
            self.play_launch_effect(entry);
        }
        self.refresh_tile_scale(entry);
        Some(GridAction::Activate(entry))
    }

    /// 空白处横拖：页面跟着手走，松手时按距离和速度决定停在哪一页。
    /// 纵向拖动不翻页（那通常是手抖，或者用户想点旁边的东西）。
    fn drag_to_page(&mut self, point: (f64, f64)) {
        let (dx, delta, started) = {
            let Some(press) = self.press.as_mut() else { return };
            let (dx, dy) = (point.0 - press.origin.0, point.1 - press.origin.1);
            let delta = point.0 - press.last.0;
            press.last = point;
            if !press.paging && (dx.abs() < 4.0 || dx.abs() < dy.abs() * 0.65) {
                return;
            }
            let started = !press.paging;
            press.paging = true;
            (dx, delta, started)
        };
        if started {
            self.scroll.tracking = true;
            self.hover = None;
        }
        self.scroll.offset = dx;
        self.scroll.last_velocity = delta;
        self.apply_pager_position(dx, false);
    }

    fn finish_page_drag(&mut self) -> Option<GridAction> {
        self.scroll.tracking = false;
        let behavior = self.config.behavior;
        let target = paging::settle_page(
            self.page,
            self.scroll.offset,
            self.scroll.last_velocity,
            self.geometry.width,
            self.page_count(),
            behavior.flip_ratio,
        );
        if self.show_page(target, behavior.animations) {
            self.haptic(Haptic::Alignment);
        }
        None
    }

    // MARK: - 拖拽

    fn begin_drag(&mut self, from: usize, point: (f64, f64)) {
        let (center_x, center_y) = self.geometry.slot_center(from);
        let page_x = self.page as f64 * self.geometry.width;
        let grab_offset = (center_x - page_x - point.0, center_y - point.1);

        self.hover = None;
        self.haptic(Haptic::Generic);
        self.drag = Some(DragSession {
            from,
            to: from,
            merge_candidate: None,
            merge_since: 0.0,
            pending_reorder: None,
            edge_since: None,
            pointer: point,
            grab_offset,
        });

        let dragged = &self.tiles[from].root;
        without_animation(|| dragged.setZPosition(100.0));
        with_animation(0.15, || dragged.setTransform(scale_transform(DRAGGED_SCALE)));
    }

    fn update_drag(&mut self, point: (f64, f64), time: f64) -> Option<GridAction> {
        let drag = self.drag.as_ref()?;
        let from = drag.from;

        if self.config.allow_eject && self.is_outside_bounds(point) {
            self.cancel_drag();
            return Some(GridAction::Eject(from));
        }

        self.move_dragged_tile(point);
        self.update_drop_plan(point, time);
        self.flip_page_at_edge(point, time);
        None
    }

    /// 被拖图标跟随指针，不带动画（动画会让图标落后于手指）。
    fn move_dragged_tile(&self, point: (f64, f64)) {
        let Some(drag) = self.drag.as_ref() else { return };
        let page_x = self.page as f64 * self.geometry.width;
        let target = objc2_foundation::NSPoint::new(point.0 + page_x + drag.grab_offset.0, point.1 + drag.grab_offset.1);
        without_animation(|| self.tiles[drag.from].root.setPosition(target));
    }

    /// 是否正在拖动图标（视图据此决定要不要开启拖拽期间的定时器）。
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// 拖拽期间的定时心跳：手停着不动时没有鼠标事件，停留计时和“拖到边缘翻页”都靠它推进。
    pub fn drag_tick(&mut self, time: f64) {
        let Some(pointer) = self.drag.as_ref().map(|drag| drag.pointer) else { return };
        self.update_drop_plan(pointer, time);
        self.flip_page_at_edge(pointer, time);
    }

    /// 根据指针位置更新“落点”：停在空隙 → 其它图标让位；停在图标上 → 高亮合并目标。
    fn update_drop_plan(&mut self, point: (f64, f64), time: f64) {
        let Some(drag) = self.drag.as_mut() else { return };
        drag.pointer = point;
        let (from, to) = (drag.from, drag.to);
        // 文件夹弹层（允许拖出的网格）里不支持再叠成文件夹：文件夹不能嵌套。
        let can_merge = self.entries[from].kind == EntryKind::App && !self.config.allow_eject;

        let intent = drag::classify(&self.geometry, point, self.page, from, to, self.entries.len(), can_merge);
        match self.ignoring_add_button(intent) {
            DropIntent::Merge(target) => {
                self.clear_pending_reorder();
                if self.merge_candidate() != Some(target) {
                    self.set_merge_candidate(Some(target), time);
                }
            }
            DropIntent::Reorder(slot) => {
                self.set_merge_candidate(None, time);
                self.advance_reorder(slot, time);
            }
            DropIntent::Stay => {
                self.set_merge_candidate(None, time);
                self.clear_pending_reorder();
            }
        }
    }

    /// “＋ 添加”按钮永远钉在最后一格：不能成为合并目标，也不能被排序挤走。
    fn ignoring_add_button(&self, intent: DropIntent) -> DropIntent {
        let is_add = |index: usize| self.entries.get(index).is_some_and(|entry| entry.kind == EntryKind::Add);
        match intent {
            DropIntent::Merge(target) if is_add(target) => DropIntent::Stay,
            DropIntent::Reorder(slot) if is_add(slot) => DropIntent::Stay,
            other => other,
        }
    }

    /// 接管一次“已经在进行中的拖拽”：从文件夹里把应用拖出来时，鼠标还按着，
    /// 这个应用已经被放进主网格末尾，现在让它立刻跟着指针走，松手时放到指针所在的位置。
    pub fn adopt_drag(&mut self, index: usize, point: (f64, f64)) {
        if index >= self.tiles.len() {
            return;
        }
        // 图标可能在很远的页上，还没贴过图。
        self.tiles[index].ensure_icons(&self.icons);
        self.press = Some(Press { entry: Some(index), origin: point, last: point, paging: false });
        self.begin_drag(index, point);
        if let Some(drag) = self.drag.as_mut() {
            drag.grab_offset = (0.0, 0.0);
        }
        self.move_dragged_tile(point);
    }

    fn merge_candidate(&self) -> Option<usize> {
        self.drag.as_ref().and_then(|drag| drag.merge_candidate)
    }

    fn clear_pending_reorder(&mut self) {
        if let Some(drag) = self.drag.as_mut() {
            drag.pending_reorder = None;
        }
    }

    /// 指针停在同一个空隙里满 `REORDER_DWELL` 才让位；换了格子则重新计时。
    fn advance_reorder(&mut self, slot: usize, time: f64) {
        let Some(drag) = self.drag.as_mut() else { return };
        let since = match drag.pending_reorder {
            Some((pending, since)) if pending == slot => since,
            _ => {
                drag.pending_reorder = Some((slot, time));
                return;
            }
        };
        if time - since < REORDER_DWELL {
            return;
        }

        let previous_to = drag.to;
        drag.to = slot;
        drag.pending_reorder = None;
        let from = drag.from;
        self.reflow_tiles(from, previous_to, slot);
        self.haptic(Haptic::Alignment);
    }

    fn set_merge_candidate(&mut self, candidate: Option<usize>, time: f64) {
        let Some(drag) = self.drag.as_mut() else { return };
        let previous = drag.merge_candidate;
        if previous == candidate {
            return;
        }
        drag.merge_candidate = candidate;
        drag.merge_since = time;

        self.set_merge_highlight(previous, false);
        self.set_merge_highlight(candidate, true);
        if candidate.is_some() {
            self.haptic(Haptic::LevelChange);
        }
    }

    /// 合并目标：图标放大一点，并在身后亮起一块圆角底板，暗示“松手就会变成文件夹”。
    fn set_merge_highlight(&self, entry: Option<usize>, on: bool) {
        let Some(tile) = entry.and_then(|index| self.tiles.get(index)) else { return };
        let factor = if on { MERGE_TARGET_SCALE } else { 1.0 };
        with_animation(0.2, || tile.root.setTransform(scale_transform(factor)));
        tile.set_merge_plate_visible(on);
    }

    /// 把图标拖到屏幕左右边缘并停留，自动翻到相邻页。
    fn flip_page_at_edge(&mut self, point: (f64, f64), time: f64) {
        let direction: isize = if point.0 < EDGE_ZONE {
            -1
        } else if point.0 > self.geometry.width - EDGE_ZONE {
            1
        } else {
            0
        };

        let Some(drag) = self.drag.as_mut() else { return };
        if direction == 0 {
            drag.edge_since = None;
            return;
        }
        let since = *drag.edge_since.get_or_insert(time);
        if time - since < self.config.behavior.edge_flip_delay {
            return;
        }
        drag.edge_since = Some(time);

        let target = self.page.saturating_add_signed(direction);
        if self.show_page(target, true) {
            self.haptic(Haptic::Alignment);
            self.move_dragged_tile(point);
        }
    }

    fn is_outside_bounds(&self, point: (f64, f64)) -> bool {
        point.0 < -EJECT_MARGIN
            || point.1 < -EJECT_MARGIN
            || point.0 > self.geometry.width + EJECT_MARGIN
            || point.1 > self.geometry.height + EJECT_MARGIN
    }

    fn finish_drag(&mut self, time: f64) -> Option<GridAction> {
        let drag = self.drag.take()?;
        let dwelled = time - drag.merge_since >= MERGE_DWELL;
        // 快速“丢”到空隙里松手时，让位计时还没走完，也应当按用户的意图排进去。
        let to = drag.pending_reorder.map_or(drag.to, |(slot, _)| slot);

        let action = match drag.merge_candidate {
            Some(onto) if dwelled => Some(GridAction::Merge { from: drag.from, onto }),
            _ if to != drag.from => Some(GridAction::Move { from: drag.from, to }),
            _ => None,
        };

        self.reset_tile_appearance(drag.from, drag.merge_candidate);
        self.haptic(Haptic::Generic);
        if action.is_none() {
            // 没有产生任何排布变化：被拖图标平滑落回原位。
            self.layout_tiles(None, true);
            self.tiles[drag.from].set_center(self.geometry.slot_center(drag.from));
        }
        action
    }

    fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.reset_tile_appearance(drag.from, drag.merge_candidate);
            self.layout_tiles(None, false);
        }
    }

    fn reset_tile_appearance(&self, dragged: usize, merge_target: Option<usize>) {
        with_animation(0.2, || {
            self.tiles[dragged].root.setTransform(scale_transform(1.0));
            if let Some(tile) = merge_target.and_then(|index| self.tiles.get(index)) {
                tile.root.setTransform(scale_transform(1.0));
                tile.set_merge_plate_visible(false);
            }
        });
        without_animation(|| self.tiles[dragged].root.setZPosition(0.0));
    }

    // MARK: - 滚动翻页

    /// 触控板双指滑动：跟手拖动，松手后根据距离与速度决定翻页。
    pub fn scroll_precise(&mut self, delta_x: f64, phase: ScrollPhase) {
        let behavior = self.config.behavior;
        if self.drag.is_some() || !behavior.swipe_enabled {
            return;
        }
        let delta_x = if behavior.invert_swipe { -delta_x } else { delta_x };
        match phase {
            ScrollPhase::Began => {
                self.scroll.tracking = true;
                self.scroll.offset = 0.0;
            }
            ScrollPhase::Changed => {
                self.scroll.tracking = true;
                self.scroll.offset += delta_x;
                self.scroll.last_velocity = delta_x;
                self.apply_pager_position(self.scroll.offset, false);
            }
            ScrollPhase::Ended => {
                if !self.scroll.tracking {
                    return;
                }
                self.scroll.tracking = false;
                let target = paging::settle_page(
                    self.page,
                    self.scroll.offset,
                    self.scroll.last_velocity,
                    self.geometry.width,
                    self.page_count(),
                    behavior.flip_ratio,
                );
                if self.show_page(target, true) {
                    self.haptic(Haptic::Alignment);
                }
            }
        }
    }

    /// 普通鼠标滚轮：每次滚动翻一页，带冷却避免连翻。
    pub fn scroll_wheel(&mut self, delta: f64, time: f64) {
        if !self.config.behavior.wheel_paging
            || self.drag.is_some()
            || delta == 0.0
            || time - self.scroll.last_wheel_flip < WHEEL_COOLDOWN {
            return;
        }
        self.scroll.last_wheel_flip = time;
        // 与触控板一致：正值表示“回到上一页”。
        self.step_page(if delta > 0.0 { -1 } else { 1 });
    }

    /// 双指捏合：累计缩放量；手势结束时若捏得足够紧，返回“收起”动作。
    pub fn pinch(&mut self, magnification: f64, ended: bool) -> Option<GridAction> {
        if !self.config.behavior.pinch_to_close {
            return None;
        }
        self.scroll.pinch_total += magnification;
        if !ended {
            return None;
        }
        let closes = self.scroll.pinch_total < PINCH_CLOSE_THRESHOLD;
        self.scroll.pinch_total = 0.0;
        closes.then_some(GridAction::BlankClick)
    }

    pub fn step_page(&mut self, delta: isize) {
        let target = self.page.saturating_add_signed(delta);
        self.show_page(target, true);
    }
}
