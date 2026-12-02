//! 把文件移到废纸篓（可恢复，不会直接删除）。
//!
//! 先用 `NSFileManager.trashItemAtURL`（无弹窗）；遇到权限不足（比如 root 所有的
//! `/Library` 文件）时可以改让 Finder 去删除，Finder 会弹出系统的授权对话框。
//! 因为授权对话框可能被启动台窗口盖住，调用方应当先收起启动台再走 Finder 路径。

use std::process::Command;

use objc2_foundation::{NSFileManager, NSString, NSURL};

/// 直接移到废纸篓，不弹任何窗口。权限不足时返回错误，由调用方决定是否改用 `trash_via_finder`。
pub fn trash_directly(path: &str) -> Result<(), String> {
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|error| error.localizedDescription().to_string())
}

/// 用 `osascript` 调用 Finder。路径作为参数（argv）传入，而不是拼进脚本，避免任何注入风险。
pub fn trash_via_finder(path: &str) -> Result<(), String> {
    let script = "on run argv\n\
                  tell application \"Finder\" to delete (POSIX file (item 1 of argv) as alias)\n\
                  end run";
    let output = Command::new("osascript")
        .args(["-e", script, path])
        .output()
        .map_err(|error| error.to_string())?;

    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}
