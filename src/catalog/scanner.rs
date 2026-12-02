//! 应用扫描器：负责回答“这台 Mac 上装了哪些应用”。
//!
//! 数据流：
//! `search_roots()` 给出要找的目录 → `collect_bundles()` 递归（有限深度）收集 `.app`
//! → `read_app_info()` 读取 Info.plist 过滤掉后台应用并取得本地化显示名 → 去重排序后返回。
//!
//! # 为什么不能只靠 `NSFileManager::displayNameAtPath`
//!
//! `displayNameAtPath` 返回哪个语言的名字，取决于**当前进程**支持的语言列表：
//! 通过 `cargo run` 启动时没有 `.app` 包和 `.lproj`，系统会按英文运行进程，导致所有应用名变成英文。
//! 因此我们直接按系统首选语言（`NSLocale::preferredLanguages`）读取应用包里的
//! `InfoPlist.loctable`（macOS 13+ 系统应用）和 `<lang>.lproj/InfoPlist.strings`（第三方应用），
//! 拿不到时再退回 `displayNameAtPath` 与 `Info.plist`。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use objc2_foundation::{NSFileManager, NSLocale, NSString};

/// 一个可以被启动的应用。`path` 是 `.app` 包的绝对路径，同时也是它的唯一标识。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInfo {
    pub path: String,
    pub name: String,
}

/// 子目录最多向下找几层。`/Applications/Adobe/Photoshop.app` 这种两层结构需要被覆盖，
/// 再深的基本是应用内部资源，扫描它们只会浪费时间。
const MAX_DEPTH: usize = 2;

/// 需要扫描的目录。系统应用、用户应用、以及 Safari 所在的 Cryptex 卷都要包含。
fn search_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = [
        "/Applications",
        "/System/Applications",
        "/System/Cryptexes/App/System/Applications",
        "/System/Volumes/Preboot/Cryptexes/App/System/Applications",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();

    if let Some(home) = dirs::home_dir() {
        roots.push(home.join("Applications"));
    }
    roots
}

/// 扫描全部应用，结果按名称（不区分大小写）排序。
pub fn scan_installed_apps() -> Vec<AppInfo> {
    let mut bundles = Vec::new();
    for root in search_roots() {
        collect_bundles(&root, 0, &mut bundles);
    }

    // 整个扫描过程只查一次系统首选语言，避免每个应用都跨 FFI 问一遍。
    let languages = preferred_language_keys();
    let manager = NSFileManager::defaultManager();

    // 同一个应用可能经由符号链接出现在多个目录，用真实路径去重。
    let mut seen = HashSet::new();
    let mut apps: Vec<AppInfo> = bundles
        .into_iter()
        .filter(|path| seen.insert(fs::canonicalize(path).unwrap_or_else(|_| path.clone())))
        .filter_map(|path| read_app_info(&path, &languages, &manager))
        .collect();

    apps.sort_by_key(|app| app.name.to_lowercase());
    apps
}

/// 递归收集 `.app` 包。遇到 `.app` 就记录并停止深入（不扫描应用内部）。
fn collect_bundles(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "app") {
            out.push(path);
        } else if depth < MAX_DEPTH && path.is_dir() {
            collect_bundles(&path, depth + 1, out);
        }
    }
}

/// 读取应用信息；后台代理类应用（如菜单栏辅助进程）返回 `None`。
fn read_app_info(bundle: &Path, languages: &[String], manager: &NSFileManager) -> Option<AppInfo> {
    let plist_value = plist::Value::from_file(bundle.join("Contents/Info.plist")).ok()?;
    let info = plist_value.as_dictionary()?;

    let is_flag_set = |key: &str| info.get(key).and_then(plist::Value::as_boolean).unwrap_or(false);
    if is_flag_set("LSUIElement") || is_flag_set("LSBackgroundOnly") {
        return None;
    }

    let path = bundle.to_str()?.to_owned();
    let name = bundle_localized_name(bundle, languages)
        .or_else(|| system_display_name(manager, &path))
        .unwrap_or_else(|| fallback_name(bundle, info));
    Some(AppInfo { path, name })
}

/// 从应用包自身的本地化资源里读取显示名称（先查 `.loctable`，再查 `.lproj/InfoPlist.strings`）。
fn bundle_localized_name(bundle: &Path, languages: &[String]) -> Option<String> {
    let resources = bundle.join("Contents/Resources");
    if let Some(name) = read_loctable_name(&resources.join("InfoPlist.loctable"), languages) {
        return Some(name);
    }
    for lang in languages {
        let strings = resources.join(format!("{lang}.lproj/InfoPlist.strings"));
        if let Some(name) = read_strings_name(&strings) {
            return Some(name);
        }
    }
    None
}

/// macOS 13+ 系统应用把所有语言的 `InfoPlist.strings` 合并在 `InfoPlist.loctable`（二进制 plist）里。
fn read_loctable_name(path: &Path, languages: &[String]) -> Option<String> {
    if !path.exists() {
        return None;
    }
    let root = plist::Value::from_file(path).ok()?;
    let table = root.as_dictionary()?;
    for lang in languages {
        if let Some(dict) = table.get(lang).and_then(plist::Value::as_dictionary)
            && let Some(name) = pick_display_name(dict)
        {
            return Some(name);
        }
    }
    None
}

/// 读取 `<lang>.lproj/InfoPlist.strings`：可能是二进制/XML plist，也可能是经典的 `"Key" = "Value";` 文本。
fn read_strings_name(path: &Path) -> Option<String> {
    if !path.exists() {
        return None;
    }
    if let Ok(value) = plist::Value::from_file(path)
        && let Some(dict) = value.as_dictionary()
        && let Some(name) = pick_display_name(dict)
    {
        return Some(name);
    }
    let text = read_strings_text(path)?;
    parse_strings_name(&text)
}

fn pick_display_name(dict: &plist::Dictionary) -> Option<String> {
    ["CFBundleDisplayName", "CFBundleName"]
        .iter()
        .find_map(|key| dict.get(key).and_then(plist::Value::as_string))
        .map(clean_name)
        .filter(|name| !name.is_empty())
}

/// `.strings` 文本文件可能是 UTF-8，也可能是旧式 UTF-16（带 BOM）。
fn read_strings_text(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        String::from_utf16(&units).ok()
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
        String::from_utf16(&units).ok()
    } else {
        String::from_utf8(bytes).ok()
    }
}

/// 从经典 `.strings` 文本里提取 `CFBundleDisplayName` 或 `CFBundleName`。
fn parse_strings_name(text: &str) -> Option<String> {
    let mut fallback = None;
    for line in text.lines() {
        let trimmed = line.trim();
        let Some((key, value)) = parse_strings_pair(trimmed) else { continue };
        let cleaned = clean_name(&value);
        if cleaned.is_empty() {
            continue;
        }
        if key == "CFBundleDisplayName" {
            return Some(cleaned);
        }
        if key == "CFBundleName" && fallback.is_none() {
            fallback = Some(cleaned);
        }
    }
    fallback
}

fn parse_strings_pair(line: &str) -> Option<(String, String)> {
    let (lhs, rhs) = line.split_once('=')?;
    let key = unquote(lhs.trim())?;
    let value = unquote(rhs.trim().trim_end_matches(';').trim())?;
    Some((key, value))
}

/// 去掉 `.strings` 里的引号。键允许不加引号（`CFBundleName = "飞书";` 这种写法很常见）。
fn unquote(text: &str) -> Option<String> {
    match text.strip_prefix('"') {
        Some(rest) => {
            let inner = rest.strip_suffix('"')?;
            Some(inner.replace("\\\"", "\"").replace("\\\\", "\\"))
        }
        None => (!text.is_empty() && !text.contains(char::is_whitespace)).then(|| text.to_owned()),
    }
}

fn clean_name(raw: &str) -> String {
    raw.strip_suffix(".app").unwrap_or(raw).trim().to_owned()
}

/// 把系统首选语言列表展开成苹果资源目录里常见的一系列键名。
///
/// 先取系统“语言与地区”里的全局设置，再追加进程自己的首选语言：
/// 某些启动方式（例如从终端直接运行未打包的二进制）会让进程看到的语言被过滤成 `en-001`，
/// 直接读全局偏好可以避免这种情况下全部退回英文名。
fn preferred_language_keys() -> Vec<String> {
    let mut raw = global_apple_languages();
    raw.extend(NSLocale::preferredLanguages().iter().map(|s| s.to_string()));
    expand_language_keys(&raw)
}

/// 读取 `~/Library/Preferences/.GlobalPreferences.plist` 里的 `AppleLanguages`，失败则返回空。
fn global_apple_languages() -> Vec<String> {
    let Some(path) = dirs::home_dir().map(|home| home.join("Library/Preferences/.GlobalPreferences.plist")) else {
        return Vec::new();
    };
    let Ok(plist::Value::Dictionary(root)) = plist::Value::from_file(path) else { return Vec::new() };
    let Some(plist::Value::Array(languages)) = root.get("AppleLanguages") else { return Vec::new() };
    languages.iter().filter_map(|value| value.as_string().map(str::to_owned)).collect()
}

/// 例如 `zh-Hans-CN` 会展开为 `zh-Hans-CN`、`zh-Hans`、`zh_CN`、`zh`，
/// 覆盖 `.loctable`（常用 `zh_CN`）与 `.lproj`（常用 `zh-Hans` / `zh_CN`）两种命名习惯。
fn expand_language_keys(raw: &[String]) -> Vec<String> {
    let mut keys = Vec::new();
    let mut push = |key: &str| {
        if !key.is_empty() && !keys.iter().any(|existing| existing == key) {
            keys.push(key.to_owned());
        }
    };
    for lang in raw {
        push(lang);
        let parts: Vec<&str> = lang.split(['-', '_']).collect();
        if parts.len() >= 2 {
            let prefix = format!("{}-{}", parts[0], parts[1]);
            push(&prefix);
            if parts[0] == "zh" {
                match parts[1] {
                    "Hans" => {
                        push("zh_CN");
                        push("zh-CN");
                    }
                    "Hant" => {
                        if parts.get(2) == Some(&"HK") {
                            push("zh_HK");
                        }
                        push("zh_TW");
                        push("zh-TW");
                    }
                    _ => push(&format!("{}_{}", parts[0], parts[1])),
                }
            } else {
                push(&format!("{}_{}", parts[0], parts[1]));
            }
        }
        push(parts[0]);
    }
    keys
}

/// 退回系统的 `displayNameAtPath`。
fn system_display_name(manager: &NSFileManager, path: &str) -> Option<String> {
    let name = manager.displayNameAtPath(&NSString::from_str(path)).to_string();
    let cleaned = clean_name(&name);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// 系统接口拿不到名字时，退回到 Info.plist，再退回到文件名。
fn fallback_name(bundle: &Path, info: &plist::Dictionary) -> String {
    pick_display_name(info)
        .or_else(|| bundle.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 手动运行：`cargo test scan_real_machine -- --ignored --nocapture`，查看真实机器上的名称与耗时。
    #[test]
    #[ignore]
    fn scan_real_machine() {
        let started = std::time::Instant::now();
        let apps = scan_installed_apps();
        println!("扫描 {} 个应用，耗时 {:?}", apps.len(), started.elapsed());
        for app in apps.iter().take(200) {
            println!("{}  <-  {}", app.name, app.path);
        }
    }

    #[test]
    fn strings_parser_accepts_unquoted_keys() {
        let text = "/* c */\nCFBundleDisplayName = \"飞书\";\nCFBundleName = \"飞书\";\n";
        assert_eq!(parse_strings_name(text).as_deref(), Some("飞书"));
    }

    #[test]
    fn simplified_chinese_expands_to_both_lproj_and_loctable_keys() {
        let keys = expand_language_keys(&["zh-Hans-CN".into(), "en-US".into()]);
        assert!(keys.iter().position(|k| k == "zh-Hans").unwrap() < keys.iter().position(|k| k == "en").unwrap());
        assert!(keys.contains(&"zh_CN".to_owned()));
        assert!(keys.contains(&"zh-Hans".to_owned()));
    }

    #[test]
    fn strings_parser_prefers_display_name_over_bundle_name() {
        let sample = r#"
            "CFBundleName" = "WeChat";
            "CFBundleDisplayName" = "微信";
        "#;
        assert_eq!(parse_strings_name(sample).as_deref(), Some("微信"));
    }
}
