//! 可选的全局快捷键预设。
//!
//! 不做“录制任意按键”：预设已经覆盖常见需求，并且都避开了系统占用的组合键，
//! 同时省去录制控件与冲突检测的复杂度。

use serde::{Deserialize, Serialize};

/// Carbon 修饰键位掩码。
const COMMAND: u32 = 1 << 8;
const SHIFT: u32 = 1 << 9;
const OPTION: u32 = 1 << 11;
const CONTROL: u32 = 1 << 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HotkeyPreset {
    None,
    OptionCommandL,
    F4,
    ControlOptionSpace,
    OptionSpace,
    ControlShiftL,
}

impl HotkeyPreset {
    /// 设置面板下拉菜单的顺序。
    pub const ALL: [HotkeyPreset; 6] = [
        HotkeyPreset::None,
        HotkeyPreset::OptionCommandL,
        HotkeyPreset::F4,
        HotkeyPreset::ControlOptionSpace,
        HotkeyPreset::OptionSpace,
        HotkeyPreset::ControlShiftL,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "无",
            Self::OptionCommandL => "⌥⌘L",
            Self::F4 => "F4",
            Self::ControlOptionSpace => "⌃⌥空格",
            Self::OptionSpace => "⌥空格",
            Self::ControlShiftL => "⌃⇧L",
        }
    }

    /// `(虚拟键码, 修饰键)`；`None` 表示不注册。
    pub fn key_combo(self) -> Option<(u32, u32)> {
        match self {
            Self::None => None,
            Self::OptionCommandL => Some((37, COMMAND | OPTION)),
            Self::F4 => Some((118, 0)),
            Self::ControlOptionSpace => Some((49, CONTROL | OPTION)),
            Self::OptionSpace => Some((49, OPTION)),
            Self::ControlShiftL => Some((37, CONTROL | SHIFT)),
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|preset| *preset == self).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_round_trips_through_its_index() {
        for preset in HotkeyPreset::ALL {
            assert_eq!(HotkeyPreset::ALL[preset.index()], preset);
        }
    }

    #[test]
    fn only_none_has_no_key_combo() {
        assert!(HotkeyPreset::None.key_combo().is_none());
        assert!(HotkeyPreset::ALL[1..].iter().all(|preset| preset.key_combo().is_some()));
    }
}
