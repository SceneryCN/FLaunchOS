//! 结束正在运行的应用：卸载前先请它正常退出，避免它重新写回配置文件。

use std::path::Path;

use objc2_app_kit::{NSRunningApplication, NSWorkspace};

/// 请求正在运行的应用退出。返回是否真的有实例在运行。
pub fn quit_running_instances(app_path: &str) -> bool {
    let mut was_running = false;
    for running in NSWorkspace::sharedWorkspace().runningApplications() {
        if bundle_path(&running).is_some_and(|path| Path::new(&path) == Path::new(app_path)) {
            was_running = true;
            running.terminate();
        }
    }
    was_running
}

fn bundle_path(app: &NSRunningApplication) -> Option<String> {
    app.bundleURL()?.path().map(|path| path.to_string())
}
