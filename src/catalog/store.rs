//! 排布的持久化：把 `Layout` 以 JSON 保存在
//! `~/Library/Application Support/FLaunchOS/layout.json`。
//!
//! 读取失败（文件不存在、格式损坏）一律当作“第一次启动”，绝不让崩溃的存档挡住启动台。

use std::fs;
use std::path::PathBuf;

use super::layout::Layout;

fn layout_file() -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join("FLaunchOS").join("layout.json"))
}

pub fn load_layout() -> Layout {
    layout_file()
        .and_then(|file| fs::read_to_string(file).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save_layout(layout: &Layout) {
    let Some(file) = layout_file() else { return };
    if let Ok(text) = serde_json::to_string(layout) {
        crate::system::async_save::write_text(file, text);
    }
}
