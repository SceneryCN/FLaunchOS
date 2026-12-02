//! 用户设置：数据结构、取值范围、持久化。
//!
//! 设计要点：
//! - 所有字段都有默认值（`#[serde(default)]`），旧版本保存的 JSON 缺字段也能读取；
//! - `sanitized()` 把每个数值夹到合法范围，手改 JSON 写出非法值不会让界面崩溃；
//! - 设置面板只修改这个结构体，控制器负责把变化“应用”到各个视图。

mod hotkey_preset;

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use hotkey_preset::HotkeyPreset;

pub const COLUMNS_RANGE: (usize, usize) = (4, 10);
pub const ROWS_RANGE: (usize, usize) = (3, 8);
pub const ICON_SCALE_RANGE: (f64, f64) = (0.6, 1.0);
pub const DIM_RANGE: (f64, f64) = (0.0, 0.7);
pub const EDGE_DELAY_RANGE: (f64, f64) = (0.3, 1.2);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // 布局
    pub columns: usize,
    pub rows: usize,
    pub icon_scale: f64,
    pub show_labels: bool,
    // 外观
    pub backdrop_dim: f64,
    pub backdrop_blur: bool,
    pub animations: bool,
    // 手势与输入
    pub swipe_enabled: bool,
    /// 0 = 需要拖很远才翻页，1 = 轻轻一划就翻页。
    pub swipe_sensitivity: f64,
    pub invert_swipe: bool,
    pub wheel_paging: bool,
    pub pinch_to_close: bool,
    pub haptics: bool,
    /// 拖动图标到屏幕边缘后，等待多久自动翻页（秒）。
    pub edge_flip_delay: f64,
    // 行为
    pub close_after_launch: bool,
    pub close_on_focus_loss: bool,
    // 快捷键
    pub primary_hotkey: HotkeyPreset,
    pub secondary_hotkey: HotkeyPreset,
    /// 用户选择“从启动台隐藏”的应用路径。
    pub hidden_apps: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            columns: 7,
            rows: 5,
            icon_scale: 1.0,
            show_labels: true,
            backdrop_dim: 0.18,
            backdrop_blur: true,
            animations: true,
            swipe_enabled: true,
            swipe_sensitivity: 0.5,
            invert_swipe: false,
            wheel_paging: true,
            pinch_to_close: true,
            haptics: true,
            edge_flip_delay: 0.6,
            close_after_launch: true,
            close_on_focus_loss: true,
            primary_hotkey: HotkeyPreset::OptionCommandL,
            secondary_hotkey: HotkeyPreset::F4,
            hidden_apps: Vec::new(),
        }
    }
}

impl Settings {
    /// 把所有数值夹到合法范围。
    pub fn sanitized(mut self) -> Self {
        self.columns = self.columns.clamp(COLUMNS_RANGE.0, COLUMNS_RANGE.1);
        self.rows = self.rows.clamp(ROWS_RANGE.0, ROWS_RANGE.1);
        self.icon_scale = clamp_f64(self.icon_scale, ICON_SCALE_RANGE);
        self.backdrop_dim = clamp_f64(self.backdrop_dim, DIM_RANGE);
        self.edge_flip_delay = clamp_f64(self.edge_flip_delay, EDGE_DELAY_RANGE);
        self.swipe_sensitivity = clamp_f64(self.swipe_sensitivity, (0.0, 1.0));
        self
    }

    /// 灵敏度换算成“拖过页宽的多少比例就翻页”：灵敏度越高，所需距离越短（30% → 5%）。
    pub fn flip_distance_ratio(&self) -> f64 {
        0.30 - 0.25 * self.swipe_sensitivity
    }

    pub fn load() -> Self {
        settings_file()
            .and_then(|file| fs::read_to_string(file).ok())
            .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
            .unwrap_or_default()
            .sanitized()
    }

    pub fn save(&self) {
        let Some(file) = settings_file() else { return };
        if let Ok(text) = serde_json::to_string_pretty(self) {
            crate::system::async_save::write_text(file, text);
        }
    }
}

fn clamp_f64(value: f64, (low, high): (f64, f64)) -> f64 {
    if value.is_nan() { low } else { value.clamp(low, high) }
}

fn settings_file() -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join("FLaunchOS").join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let parsed: Settings = serde_json::from_str(r#"{"columns": 9}"#).unwrap();
        assert_eq!(parsed.columns, 9);
        assert_eq!(parsed.rows, Settings::default().rows);
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let wild = Settings { columns: 99, rows: 0, icon_scale: f64::NAN, backdrop_dim: 5.0, ..Settings::default() };
        let clean = wild.sanitized();
        assert_eq!((clean.columns, clean.rows), (COLUMNS_RANGE.1, ROWS_RANGE.0));
        assert_eq!(clean.icon_scale, ICON_SCALE_RANGE.0);
        assert_eq!(clean.backdrop_dim, DIM_RANGE.1);
    }

    #[test]
    fn higher_sensitivity_needs_shorter_drag() {
        let low = Settings { swipe_sensitivity: 0.0, ..Settings::default() };
        let high = Settings { swipe_sensitivity: 1.0, ..Settings::default() };
        assert!(high.flip_distance_ratio() < low.flip_distance_ratio());
    }

    #[test]
    fn settings_survive_a_json_round_trip() {
        let original = Settings { columns: 8, hidden_apps: vec!["/Applications/A.app".into()], ..Settings::default() };
        let text = serde_json::to_string(&original).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), original);
    }
}
