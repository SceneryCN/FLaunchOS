//! 开机自启：使用系统的 `SMAppService`（macOS 13+），登录项会出现在
//! “系统设置 → 通用 → 登录项”里，用户也可以在那里关闭。
//!
//! `SMAppService` 只对打包好的 `.app` 有效；直接 `cargo run` 时没有 Bundle ID，
//! 此时 `is_available()` 返回 `false`，设置面板会把开关置灰。

use objc2_foundation::NSBundle;
use objc2_service_management::{SMAppService, SMAppServiceStatus};

pub fn is_available() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

pub fn is_enabled() -> bool {
    if !is_available() {
        return false;
    }
    // SAFETY: 只读取登录项状态。
    unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

/// 开启或关闭开机自启；失败时返回可展示给用户的原因。
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    if !is_available() {
        return Err("请使用打包后的 FLaunchOS.app（scripts/bundle.sh）".to_owned());
    }
    // SAFETY: 注册 / 注销当前主应用的登录项，不涉及其它对象。
    let result = unsafe {
        let service = SMAppService::mainAppService();
        if enabled { service.registerAndReturnError() } else { service.unregisterAndReturnError() }
    };
    result.map_err(|error| error.localizedDescription().to_string())
}
