//! 触控板触觉反馈：翻页、抓起图标、合并文件夹时给手指一个轻微的“咔哒”。

use objc2_app_kit::{
    NSHapticFeedbackManager, NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime, NSHapticFeedbackPerformer,
};

#[derive(Debug, Clone, Copy)]
pub enum Haptic {
    /// 对齐感：翻页落定。
    Alignment,
    /// 通用：抓起 / 放下图标。
    Generic,
    /// 层级变化：即将合并成文件夹。
    LevelChange,
}

pub fn tap(kind: Haptic) {
    let pattern = match kind {
        Haptic::Alignment => NSHapticFeedbackPattern::Alignment,
        Haptic::Generic => NSHapticFeedbackPattern::Generic,
        Haptic::LevelChange => NSHapticFeedbackPattern::LevelChange,
    };
    NSHapticFeedbackManager::defaultPerformer()
        .performFeedbackPattern_performanceTime(pattern, NSHapticFeedbackPerformanceTime::Now);
}
