//! 拖拽排序的纯逻辑。
//!
//! 拖动图标时，其它图标会实时让位（和原版启动台一样）。我们不真的改数据，
//! 只是计算“如果现在松手，每个图标应该显示在第几个格子”：
//! 被拖的图标 `from` 视觉上落在 `to`，处在两者之间的图标整体平移一格。

use super::geometry::GridGeometry;

/// 指针离格子中心多近（占图标尺寸的比例）算作“停在图标上”，此时意图是合并成文件夹。
/// 取 0.42：指针大致落在图标本体上就算，不要求精确对准中心。
const MERGE_ZONE_RATIO: f64 = 0.42;

/// 指针当前位置表达的意图。
///
/// 为什么要区分 `Reorder` 与 `Merge`：二者的手势非常像（都是把图标拖到另一个图标附近），
/// 区别在于**指针落在图标的哪里**——停在图标本体上是“叠在一起”，落在图标之间的空隙才是“插到这里”。
/// 另外，排序让位要等指针停一会儿才生效（见 `interaction.rs`），
/// 否则拖向目标的途中图标就先让开了，永远叠不上去。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropIntent {
    /// 什么都不做（指针在自己的格子里、在网格之外，或者落在空白格子上）。
    Stay,
    /// 想把被拖图标插到第 N 个格子。
    Reorder(usize),
    /// 想把被拖图标叠到第 N 个**图标**（原始下标，不是格子）上。
    Merge(usize),
}

/// 第 `entry` 个图标在拖动 `from → to` 时的视觉格子。
pub fn visual_slot(entry: usize, from: usize, to: usize) -> usize {
    if entry == from {
        to
    } else if from < to && entry > from && entry <= to {
        entry - 1
    } else if from > to && entry >= to && entry < from {
        entry + 1
    } else {
        entry
    }
}

/// `visual_slot` 的反函数：当前视觉上占据 `slot` 格子的是哪个图标。
pub fn entry_at_visual_slot(slot: usize, from: usize, to: usize) -> usize {
    if slot == to {
        from
    } else if from < to && slot >= from && slot < to {
        slot + 1
    } else if from > to && slot > to && slot <= from {
        slot - 1
    } else {
        slot
    }
}

/// 根据指针位置判断意图。
///
/// `pointer` 是视图坐标；`page` 是当前显示的页；`current_to` 是被拖图标此刻占据的格子；
/// `can_merge` 表示被拖的是应用（文件夹不能嵌套）。
pub fn classify(
    geometry: &GridGeometry,
    pointer: (f64, f64),
    page: usize,
    from: usize,
    current_to: usize,
    entry_count: usize,
    can_merge: bool,
) -> DropIntent {
    let hovered = geometry.slot_at(pointer.0, pointer.1, page).filter(|slot| *slot < entry_count);
    let Some(slot) = hovered else { return DropIntent::Stay };

    // 指针下方此刻显示的是哪个图标？如果是被拖的图标自己，说明还没离开原地。
    let occupant = entry_at_visual_slot(slot, from, current_to);
    if occupant == from {
        return DropIntent::Stay;
    }

    let (center_x, center_y) = geometry.slot_center(slot);
    let pager_x = pointer.0 + page as f64 * geometry.width;
    let distance = (pager_x - center_x).hypot(pointer.1 - center_y);
    if can_merge && distance < geometry.icon_size * MERGE_ZONE_RATIO {
        DropIntent::Merge(occupant)
    } else {
        DropIntent::Reorder(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_forward_shifts_the_passed_entries_back() {
        // 把 1 拖到 3：0 不动，2、3 前移，1 落在 3。
        let slots: Vec<usize> = (0..5).map(|i| visual_slot(i, 1, 3)).collect();
        assert_eq!(slots, [0, 3, 1, 2, 4]);
    }

    #[test]
    fn dragging_backward_shifts_the_passed_entries_forward() {
        let slots: Vec<usize> = (0..5).map(|i| visual_slot(i, 3, 1)).collect();
        assert_eq!(slots, [0, 2, 3, 1, 4]);
    }

    #[test]
    fn entry_at_visual_slot_inverts_visual_slot() {
        for (from, to) in [(1, 3), (3, 1), (2, 2), (0, 4)] {
            for entry in 0..6 {
                let slot = visual_slot(entry, from, to);
                assert_eq!(entry_at_visual_slot(slot, from, to), entry, "from={from} to={to}");
            }
        }
    }

    use super::super::geometry::{GridInsets, GridLook};

    fn geometry() -> GridGeometry {
        let insets = GridInsets { top: 100.0, bottom: 100.0, side: 100.0 };
        let look = GridLook { cols: 5, rows: 3, max_icon: 100.0, icon_scale: 1.0, show_labels: true };
        GridGeometry::new(1000.0, 800.0, insets, look)
    }

    fn pointer_at(geometry: &GridGeometry, slot: usize, dx: f64, dy: f64) -> (f64, f64) {
        let (x, y) = geometry.slot_center(slot);
        (x + dx, y + dy)
    }

    #[test]
    fn pointer_on_another_icon_means_merge() {
        let g = geometry();
        let intent = classify(&g, pointer_at(&g, 3, 0.0, 0.0), 0, 0, 0, 10, true);
        assert_eq!(intent, DropIntent::Merge(3));
    }

    #[test]
    fn pointer_in_the_gap_means_reorder() {
        let g = geometry();
        // 偏离中心超过合并区，但仍在这个格子内。
        let far = g.icon_size * 0.48;
        let intent = classify(&g, pointer_at(&g, 3, far, 0.0), 0, 0, 0, 10, true);
        assert_eq!(intent, DropIntent::Reorder(3));
    }

    #[test]
    fn folders_can_only_reorder() {
        let g = geometry();
        let intent = classify(&g, pointer_at(&g, 3, 0.0, 0.0), 0, 0, 0, 10, false);
        assert_eq!(intent, DropIntent::Reorder(3));
    }

    #[test]
    fn own_slot_and_empty_slots_do_nothing() {
        let g = geometry();
        assert_eq!(classify(&g, pointer_at(&g, 0, 0.0, 0.0), 0, 0, 0, 10, true), DropIntent::Stay);
        assert_eq!(classify(&g, pointer_at(&g, 12, 0.0, 0.0), 0, 0, 0, 10, true), DropIntent::Stay);
    }

    #[test]
    fn merge_target_is_the_icon_displayed_there_after_reflow() {
        let g = geometry();
        // 图标 0 已经让位地“插到”格子 2：此时格子 1 里显示的是原来的图标 2。
        let intent = classify(&g, pointer_at(&g, 1, 0.0, 0.0), 0, 0, 2, 10, true);
        assert_eq!(intent, DropIntent::Merge(2));
    }
}
