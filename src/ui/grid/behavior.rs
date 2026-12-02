//! 网格的“手感”参数：手势开关、灵敏度、触觉反馈、动画。
//! 与外观参数（行列数、图标大小）分开，修改它们不需要重建任何图层。

#[derive(Debug, Clone, Copy)]
pub struct GridBehavior {
    pub swipe_enabled: bool,
    /// 拖过页宽的多少比例就翻页。
    pub flip_ratio: f64,
    pub invert_swipe: bool,
    pub wheel_paging: bool,
    pub pinch_to_close: bool,
    pub haptics: bool,
    pub animations: bool,
    /// 拖动图标停在屏幕边缘多久后翻页（秒）。
    pub edge_flip_delay: f64,
}

impl Default for GridBehavior {
    fn default() -> Self {
        Self {
            swipe_enabled: true,
            flip_ratio: 0.175,
            invert_swipe: false,
            wheel_paging: true,
            pinch_to_close: false,
            haptics: false,
            animations: true,
            edge_flip_delay: 0.6,
        }
    }
}
