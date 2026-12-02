//! 翻页手势的纯逻辑：手指滑动了多少、松手后该停在哪一页。
//!
//! 约定：`offset > 0` 表示内容被手指向右拖（即正在露出上一页），`offset < 0` 反之。

/// 即使拖得不远，只要松手瞬间速度（像素/事件）超过它，也算一次“甩动”翻页。
const FLICK_VELOCITY: f64 = 8.0;
/// 第一页向右拖、最后一页向左拖时的阻尼系数，营造“橡皮筋”手感。
const RUBBER_BAND: f64 = 0.35;

/// 松手时决定最终停在哪一页。
///
/// `flip_ratio`：拖过页宽的这个比例，松手就翻页（来自设置里的“滑动灵敏度”）。
pub fn settle_page(page: usize, offset: f64, last_velocity: f64, width: f64, page_count: usize, flip_ratio: f64) -> usize {
    let wants_previous = offset > width * flip_ratio || last_velocity > FLICK_VELOCITY;
    let wants_next = offset < -width * flip_ratio || last_velocity < -FLICK_VELOCITY;

    if wants_previous && page > 0 {
        page - 1
    } else if wants_next && page + 1 < page_count {
        page + 1
    } else {
        page
    }
}

/// 拖动过程中，到达边界后的额外位移要打折，否则会一路拖出空白。
pub fn apply_rubber_band(page: usize, offset: f64, page_count: usize) -> f64 {
    let past_first = page == 0 && offset > 0.0;
    let past_last = page + 1 >= page_count && offset < 0.0;
    if past_first || past_last { offset * RUBBER_BAND } else { offset }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_slow_drag_snaps_back() {
        assert_eq!(settle_page(1, -50.0, -1.0, 1000.0, 3, 0.15), 1);
    }

    #[test]
    fn long_drag_flips_in_drag_direction() {
        assert_eq!(settle_page(1, -300.0, 0.0, 1000.0, 3, 0.15), 2);
        assert_eq!(settle_page(1, 300.0, 0.0, 1000.0, 3, 0.15), 0);
    }

    #[test]
    fn flick_flips_even_when_short() {
        assert_eq!(settle_page(1, -20.0, -12.0, 1000.0, 3, 0.15), 2);
    }

    #[test]
    fn never_flips_past_the_ends() {
        assert_eq!(settle_page(0, 400.0, 20.0, 1000.0, 3, 0.15), 0);
        assert_eq!(settle_page(2, -400.0, -20.0, 1000.0, 3, 0.15), 2);
    }

    #[test]
    fn rubber_band_only_applies_beyond_edges() {
        assert_eq!(apply_rubber_band(1, 100.0, 3), 100.0);
        assert!(apply_rubber_band(0, 100.0, 3) < 100.0);
    }
}
