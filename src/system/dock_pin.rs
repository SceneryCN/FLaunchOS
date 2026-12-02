//! 固定到程序坞（Dock）：读写 `com.apple.dock` 的 `persistent-apps`，修改后重启 Dock 生效。
//!
//! 为什么用 `defaults export / import` 而不是直接读写 `~/Library/Preferences/com.apple.dock.plist`：
//! macOS 的偏好设置由 `cfprefsd` 进程在内存里缓存，直接改磁盘文件会被缓存覆盖；
//! 走 `defaults` 命令会通过 `cfprefsd` 同步，随后 `killall Dock` 让程序坞重新加载图标。

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use objc2_foundation::NSBundle;
use plist::{Dictionary, Value};

const DOCK_DOMAIN: &str = "com.apple.dock";
const PERSISTENT_APPS_KEY: &str = "persistent-apps";
const BUNDLE_ID: &str = "dev.flaunchos.app";

/// 只有打包后的 `.app` 才能固定到程序坞；直接 `cargo run` 时不可用。
pub fn is_available() -> bool {
    current_app_bundle().is_some()
}

/// 当前 FLaunchOS 是否已经固定在程序坞里。
pub fn is_pinned() -> bool {
    let Some(bundle) = current_app_bundle() else { return false };
    let Ok(dock) = export_dock_plist() else { return false };
    has_app_entry(&dock, &bundle)
}

/// 开启或关闭“固定到程序坞”；失败时返回可展示给用户的原因。
pub fn set_pinned(pinned: bool) -> Result<(), String> {
    let Some(bundle) = current_app_bundle() else {
        return Err("请使用打包后的 FLaunchOS.app（scripts/bundle.sh）".to_owned());
    };
    let mut dock = export_dock_plist()?;
    let changed = if pinned { add_app_entry(&mut dock, &bundle) } else { remove_app_entries(&mut dock, &bundle) };
    if !changed {
        return Ok(());
    }
    import_dock_plist(&dock)?;
    restart_dock()
}

/// 当前进程所在的 `.app` 包路径；直接运行二进制时返回 `None`。
fn current_app_bundle() -> Option<PathBuf> {
    let path = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string());
    (path.extension().and_then(|ext| ext.to_str()) == Some("app")).then_some(path)
}

fn export_dock_plist() -> Result<Dictionary, String> {
    let output = Command::new("/usr/bin/defaults")
        .args(["export", DOCK_DOMAIN, "-"])
        .output()
        .map_err(|error| format!("读取程序坞配置失败：{error}"))?;
    if !output.status.success() {
        return Err("无法读取程序坞配置".to_owned());
    }
    match Value::from_reader(Cursor::new(output.stdout)).map_err(|error| format!("解析程序坞配置失败：{error}"))? {
        Value::Dictionary(dict) => Ok(dict),
        _ => Err("程序坞配置格式异常".to_owned()),
    }
}

fn import_dock_plist(dock: &Dictionary) -> Result<(), String> {
    let mut bytes = Vec::new();
    Value::Dictionary(dock.clone())
        .to_writer_binary(&mut bytes)
        .map_err(|error| format!("序列化程序坞配置失败：{error}"))?;

    let mut child = Command::new("/usr/bin/defaults")
        .args(["import", DOCK_DOMAIN, "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("写入程序坞配置失败：{error}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(&bytes).map_err(|error| format!("写入程序坞配置失败：{error}"))?;
    }
    let output = child.wait_with_output().map_err(|error| format!("等待配置写入失败：{error}"))?;
    if !output.status.success() {
        return Err("程序坞配置写入被系统拒绝".to_owned());
    }
    Ok(())
}

fn restart_dock() -> Result<(), String> {
    let status = Command::new("/usr/bin/killall")
        .arg("Dock")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("刷新程序坞失败：{error}"))?;
    if !status.success() {
        return Err("刷新程序坞失败".to_owned());
    }
    Ok(())
}

// MARK: - persistent-apps 读写（纯数据逻辑，便于单元测试）

fn has_app_entry(dock: &Dictionary, bundle: &Path) -> bool {
    dock.get(PERSISTENT_APPS_KEY)
        .and_then(Value::as_array)
        .is_some_and(|apps| apps.iter().any(|entry| matches_app_entry(entry, bundle)))
}

fn add_app_entry(dock: &mut Dictionary, bundle: &Path) -> bool {
    if has_app_entry(dock, bundle) {
        return false;
    }
    if !dock.contains_key(PERSISTENT_APPS_KEY) {
        dock.insert(PERSISTENT_APPS_KEY.to_owned(), Value::Array(Vec::new()));
    }
    let Some(list) = dock.get_mut(PERSISTENT_APPS_KEY).and_then(Value::as_array_mut) else { return false };
    list.push(make_app_entry(bundle));
    true
}

fn remove_app_entries(dock: &mut Dictionary, bundle: &Path) -> bool {
    let Some(list) = dock.get_mut(PERSISTENT_APPS_KEY).and_then(Value::as_array_mut) else {
        return false;
    };
    let before = list.len();
    list.retain(|entry| !matches_app_entry(entry, bundle));
    list.len() != before
}

/// 构造 Dock 认可的最小 `file-tile` 项；重启 Dock 后系统会自动补齐图标、书签和 GUID。
fn make_app_entry(bundle: &Path) -> Value {
    let mut file_data = Dictionary::new();
    file_data.insert("_CFURLString".to_owned(), Value::String(bundle.to_string_lossy().into_owned()));
    // 0 表示普通文件系统路径（15 是 file:// URL）。
    file_data.insert("_CFURLStringType".to_owned(), Value::Integer(0.into()));

    let mut tile_data = Dictionary::new();
    tile_data.insert("file-data".to_owned(), Value::Dictionary(file_data));

    let mut entry = Dictionary::new();
    entry.insert("tile-data".to_owned(), Value::Dictionary(tile_data));
    Value::Dictionary(entry)
}

fn matches_app_entry(entry: &Value, bundle: &Path) -> bool {
    let Some(tile_data) = entry.as_dictionary().and_then(|d| d.get("tile-data")).and_then(Value::as_dictionary) else {
        return false;
    };
    if tile_data.get("bundle-identifier").and_then(Value::as_string) == Some(BUNDLE_ID) {
        return true;
    }
    let Some(raw_url) = tile_data
        .get("file-data")
        .and_then(Value::as_dictionary)
        .and_then(|fd| fd.get("_CFURLString"))
        .and_then(Value::as_string)
    else {
        return false;
    };
    normalize_path(raw_url) == normalize_path(&bundle.to_string_lossy())
}

/// 统一去掉 `file://` 前缀、末尾斜杠以及常见的 `%20`，便于比对路径。
fn normalize_path(raw: &str) -> String {
    let stripped = raw.strip_prefix("file://").unwrap_or(raw);
    stripped.trim_end_matches('/').replace("%20", " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_both_bundle_id_and_file_url_entries() {
        let bundle = Path::new("/Applications/FLaunchOS.app");

        let mut tile_by_id = Dictionary::new();
        tile_by_id.insert("bundle-identifier".to_owned(), Value::String(BUNDLE_ID.to_owned()));
        let mut entry_by_id = Dictionary::new();
        entry_by_id.insert("tile-data".to_owned(), Value::Dictionary(tile_by_id));
        assert!(matches_app_entry(&Value::Dictionary(entry_by_id), bundle));

        let mut file_data = Dictionary::new();
        file_data.insert("_CFURLString".to_owned(), Value::String("file:///Applications/FLaunchOS.app/".to_owned()));
        let mut tile_by_url = Dictionary::new();
        tile_by_url.insert("file-data".to_owned(), Value::Dictionary(file_data));
        let mut entry_by_url = Dictionary::new();
        entry_by_url.insert("tile-data".to_owned(), Value::Dictionary(tile_by_url));
        assert!(matches_app_entry(&Value::Dictionary(entry_by_url), bundle));
    }

    #[test]
    fn add_and_remove_preserves_other_dock_apps() {
        let other = make_app_entry(Path::new("/Applications/Safari.app"));
        let mut dock = Dictionary::new();
        dock.insert(PERSISTENT_APPS_KEY.to_owned(), Value::Array(vec![other]));

        let bundle = Path::new("/Applications/FLaunchOS.app");
        assert!(add_app_entry(&mut dock, bundle));
        assert!(!add_app_entry(&mut dock, bundle)); // 幂等
        assert!(has_app_entry(&dock, bundle));
        assert_eq!(dock.get(PERSISTENT_APPS_KEY).and_then(Value::as_array).unwrap().len(), 2);

        assert!(remove_app_entries(&mut dock, bundle));
        assert!(!has_app_entry(&dock, bundle));
        assert_eq!(dock.get(PERSISTENT_APPS_KEY).and_then(Value::as_array).unwrap().len(), 1);
    }
}
