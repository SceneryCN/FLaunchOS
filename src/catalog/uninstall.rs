//! 卸载规则：给定一个应用，找出它在系统各处留下的文件。
//!
//! # 规则来源
//! 规则的目录集合参考了开源社区的做法：Homebrew Cask 的 `zap` 清理清单、
//! [Pearcleaner](https://github.com/alienator88/Pearcleaner) 等开源卸载器所检查的
//! `~/Library`、`/Library` 子目录。我们不联网下载规则，而是内置同样的“目录 + 匹配方式”。
//!
//! # 安全原则（宁可漏掉，不可误删）
//! 1. 以 **Bundle ID 精确匹配** 为主：只认 `id`、`id.plist`、`id.savedState` 这类已知变体，
//!    绝不做“以 id 开头”的宽松匹配——否则卸载 Chrome 会误伤 Chrome Canary 的数据。
//! 2. **名称匹配** 只用于 Application Support / Caches / Logs，要求整个文件名与应用名完全一致，
//!    且名称至少 3 个字符。
//! 3. 系统应用（`/System`、`com.apple.*`）和 FLaunchOS 自身一律拒绝卸载。
//! 4. 所有结果都交给用户勾选确认，并且只移到废纸篓，随时可以恢复。

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// 应用的身份信息，用来生成匹配关键字。
#[derive(Debug, Clone)]
pub struct AppIdentity {
    pub path: PathBuf,
    pub bundle_id: Option<String>,
    /// 可能出现在目录名里的名称：显示名、`CFBundleName`、可执行文件名、文件名。
    pub names: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LeftoverKind {
    Application,
    Support,
    Preferences,
    Cache,
    Container,
    Logs,
    LaunchItem,
}

impl LeftoverKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Application => "应用本体",
            Self::Support => "应用支持文件",
            Self::Preferences => "偏好设置",
            Self::Cache => "缓存",
            Self::Container => "沙盒容器",
            Self::Logs => "日志",
            Self::LaunchItem => "启动项 / 辅助程序",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftover {
    pub path: PathBuf,
    pub kind: LeftoverKind,
}

/// 要搜索的两个 Library 根目录。做成参数是为了测试时指向临时目录。
pub struct LibraryRoots {
    pub user: PathBuf,
    pub system: PathBuf,
}

impl LibraryRoots {
    pub fn real() -> Self {
        let user = dirs::home_dir().map_or_else(|| PathBuf::from("/nonexistent"), |home| home.join("Library"));
        Self { user, system: PathBuf::from("/Library") }
    }
}

/// 一条搜索规则：在 `directory` 下，用 `matcher` 判断每个条目是否属于该应用。
struct Rule {
    directory: &'static str,
    kind: LeftoverKind,
    matcher: Matcher,
}

#[derive(Clone, Copy)]
enum Matcher {
    /// 只认 Bundle ID 的已知变体（`id`、`id.plist`、`id.savedState` ……）。
    BundleId,
    /// Bundle ID 变体，或与应用名完全一致的目录。
    BundleIdOrName,
    /// 以 `.id` 结尾，如 `ABCDE12345.com.foo.bar`、`group.com.foo.bar`（Group Containers）。
    GroupContainer,
    /// 以 Bundle ID 开头的辅助程序 / 启动项（`com.foo.bar.helper`、`com.foo.bar.agent.plist`）。
    /// 仅用于 LaunchAgents、LaunchDaemons、PrivilegedHelperTools，这些文件天生以 ID 命名。
    HelperOfBundleId,
}

const USER_RULES: &[Rule] = &[
    Rule { directory: "Application Support", kind: LeftoverKind::Support, matcher: Matcher::BundleIdOrName },
    Rule { directory: "Caches", kind: LeftoverKind::Cache, matcher: Matcher::BundleIdOrName },
    Rule { directory: "Preferences", kind: LeftoverKind::Preferences, matcher: Matcher::BundleId },
    Rule { directory: "Preferences/ByHost", kind: LeftoverKind::Preferences, matcher: Matcher::BundleId },
    Rule { directory: "Containers", kind: LeftoverKind::Container, matcher: Matcher::BundleId },
    Rule { directory: "Group Containers", kind: LeftoverKind::Container, matcher: Matcher::GroupContainer },
    Rule { directory: "Application Scripts", kind: LeftoverKind::Support, matcher: Matcher::BundleId },
    Rule { directory: "Saved Application State", kind: LeftoverKind::Support, matcher: Matcher::BundleId },
    Rule { directory: "HTTPStorages", kind: LeftoverKind::Support, matcher: Matcher::BundleId },
    Rule { directory: "WebKit", kind: LeftoverKind::Support, matcher: Matcher::BundleId },
    Rule { directory: "Cookies", kind: LeftoverKind::Support, matcher: Matcher::BundleId },
    Rule { directory: "Logs", kind: LeftoverKind::Logs, matcher: Matcher::BundleIdOrName },
    Rule { directory: "LaunchAgents", kind: LeftoverKind::LaunchItem, matcher: Matcher::HelperOfBundleId },
];

const SYSTEM_RULES: &[Rule] = &[
    Rule { directory: "Application Support", kind: LeftoverKind::Support, matcher: Matcher::BundleIdOrName },
    Rule { directory: "Caches", kind: LeftoverKind::Cache, matcher: Matcher::BundleId },
    Rule { directory: "Preferences", kind: LeftoverKind::Preferences, matcher: Matcher::BundleId },
    Rule { directory: "Logs", kind: LeftoverKind::Logs, matcher: Matcher::BundleIdOrName },
    Rule { directory: "LaunchAgents", kind: LeftoverKind::LaunchItem, matcher: Matcher::HelperOfBundleId },
    Rule { directory: "LaunchDaemons", kind: LeftoverKind::LaunchItem, matcher: Matcher::HelperOfBundleId },
    Rule { directory: "PrivilegedHelperTools", kind: LeftoverKind::LaunchItem, matcher: Matcher::HelperOfBundleId },
];

/// 名称匹配的最小长度，过短的名称（如 “X”）太容易撞车。
const MIN_NAME_LENGTH: usize = 3;

/// 紧跟在 Bundle ID 之后、被认为属于同一个应用的后缀。
const KNOWN_ID_SUFFIXES: &[&str] = &[
    ".plist",
    ".savedState",
    ".binarycookies",
    ".LSSharedFileList.plist",
    ".LSSharedFileList.plist.lockfile",
    ".ShipIt",
    ".helper",
    ".Helper",
];

/// 是否拒绝卸载：系统应用、苹果自带应用、FLaunchOS 自己。
pub fn is_protected(path: &Path, bundle_id: Option<&str>) -> bool {
    path.starts_with("/System")
        || bundle_id.is_some_and(|id| id.starts_with("com.apple.") || id == "dev.flaunchos.app")
}

/// 读取应用身份。`display_name` 是 Finder 显示的本地化名称。
pub fn read_identity(app_path: &Path, display_name: &str) -> AppIdentity {
    let info = plist::Value::from_file(app_path.join("Contents/Info.plist")).ok();
    let dictionary = info.as_ref().and_then(plist::Value::as_dictionary);
    let text = |key: &str| dictionary.and_then(|dict| dict.get(key)).and_then(plist::Value::as_string).map(str::to_owned);

    let mut names: Vec<String> = [
        Some(display_name.to_owned()),
        text("CFBundleName"),
        text("CFBundleDisplayName"),
        text("CFBundleExecutable"),
        app_path.file_stem().map(|stem| stem.to_string_lossy().into_owned()),
    ]
    .into_iter()
    .flatten()
    .filter(|name| name.chars().count() >= MIN_NAME_LENGTH)
    .collect();
    names.sort();
    names.dedup();

    AppIdentity { path: app_path.to_path_buf(), bundle_id: text("CFBundleIdentifier"), names }
}

/// 找出应用本体与全部残留文件，应用本体永远排在第一个。
pub fn find_leftovers(identity: &AppIdentity, roots: &LibraryRoots) -> Vec<Leftover> {
    let mut found: BTreeSet<(LeftoverKind, PathBuf)> = BTreeSet::new();

    for (root, rules) in [(&roots.user, USER_RULES), (&roots.system, SYSTEM_RULES)] {
        for rule in rules {
            collect_matches(identity, &root.join(rule.directory), rule, &mut found);
        }
    }

    let mut result = vec![Leftover { path: identity.path.clone(), kind: LeftoverKind::Application }];
    result.extend(found.into_iter().map(|(kind, path)| Leftover { path, kind }));
    result
}

fn collect_matches(identity: &AppIdentity, directory: &Path, rule: &Rule, out: &mut BTreeSet<(LeftoverKind, PathBuf)>) {
    let Ok(entries) = fs::read_dir(directory) else { return };
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if entry_belongs_to_app(&file_name, identity, rule.matcher) {
            out.insert((rule.kind, entry.path()));
        }
    }
}

fn entry_belongs_to_app(entry: &str, identity: &AppIdentity, matcher: Matcher) -> bool {
    let id = identity.bundle_id.as_deref();
    let matches_id = || id.is_some_and(|id| is_bundle_id_variant(entry, id));
    let matches_name = || identity.names.iter().any(|name| entry.eq_ignore_ascii_case(name));

    match matcher {
        Matcher::BundleId => matches_id(),
        Matcher::BundleIdOrName => matches_id() || matches_name(),
        Matcher::GroupContainer => id.is_some_and(|id| entry == id || entry.ends_with(&format!(".{id}"))),
        Matcher::HelperOfBundleId => {
            id.is_some_and(|id| entry == id || entry.strip_prefix(id).is_some_and(|rest| rest.starts_with('.')))
        }
    }
}

/// `entry` 是否是该 Bundle ID 的“已知变体”。
/// 例：`com.foo.bar`、`com.foo.bar.plist`、`com.foo.bar.savedState`、`com.foo.bar.<UUID>.plist`。
fn is_bundle_id_variant(entry: &str, id: &str) -> bool {
    if entry == id {
        return true;
    }
    let Some(rest) = entry.strip_prefix(id) else { return false };
    KNOWN_ID_SUFFIXES.contains(&rest) || is_by_host_suffix(rest)
}

/// `Preferences/ByHost` 里的文件形如 `<id>.<主机 UUID>.plist`。
fn is_by_host_suffix(rest: &str) -> bool {
    let uuid = rest.strip_prefix('.').and_then(|tail| tail.strip_suffix(".plist"));
    uuid.is_some_and(|uuid| uuid.len() == 36 && uuid.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
}

/// 递归统计大小（字节），不跟随符号链接，避免绕进循环或统计到别处。
pub fn disk_usage(path: &Path) -> u64 {
    let Ok(metadata) = fs::symlink_metadata(path) else { return 0 };
    if !metadata.is_dir() {
        return metadata.len();
    }
    fs::read_dir(path)
        .map(|entries| entries.flatten().map(|entry| disk_usage(&entry.path())).sum())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "com.foo.bar";

    fn identity() -> AppIdentity {
        AppIdentity {
            path: PathBuf::from("/Applications/Bar.app"),
            bundle_id: Some(ID.to_owned()),
            names: vec!["Bar App".to_owned()],
        }
    }

    #[test]
    fn bundle_id_variants_are_recognised() {
        for entry in ["com.foo.bar", "com.foo.bar.plist", "com.foo.bar.savedState", "com.foo.bar.ShipIt"] {
            assert!(is_bundle_id_variant(entry, ID), "{entry}");
        }
        assert!(is_bundle_id_variant("com.foo.bar.12345678-1234-1234-1234-123456789ABC.plist", ID));
    }

    #[test]
    fn sibling_apps_with_a_longer_id_are_not_matched() {
        // 卸载 Chrome 不能误伤 Chrome Canary。
        assert!(!is_bundle_id_variant("com.foo.bar.canary", ID));
        assert!(!is_bundle_id_variant("com.foo.bar.canary.plist", ID));
        assert!(!is_bundle_id_variant("com.foo.barista", ID));
    }

    #[test]
    fn name_matching_is_exact_and_case_insensitive() {
        let identity = identity();
        assert!(entry_belongs_to_app("bar app", &identity, Matcher::BundleIdOrName));
        assert!(!entry_belongs_to_app("Bar App Helper", &identity, Matcher::BundleIdOrName));
        // 偏好设置目录只认 Bundle ID，不认名称。
        assert!(!entry_belongs_to_app("Bar App", &identity, Matcher::BundleId));
    }

    #[test]
    fn group_containers_match_team_prefixed_names() {
        let identity = identity();
        assert!(entry_belongs_to_app("ABCDE12345.com.foo.bar", &identity, Matcher::GroupContainer));
        assert!(entry_belongs_to_app("group.com.foo.bar", &identity, Matcher::GroupContainer));
        assert!(!entry_belongs_to_app("group.com.foo.barista", &identity, Matcher::GroupContainer));
    }

    #[test]
    fn helpers_match_by_id_prefix_only_where_allowed() {
        let identity = identity();
        assert!(entry_belongs_to_app("com.foo.bar.helper", &identity, Matcher::HelperOfBundleId));
        assert!(!entry_belongs_to_app("com.foo.barista.helper", &identity, Matcher::HelperOfBundleId));
    }

    #[test]
    fn system_and_own_apps_are_protected() {
        assert!(is_protected(Path::new("/System/Applications/Mail.app"), Some("com.apple.mail")));
        assert!(is_protected(Path::new("/Applications/Pages.app"), Some("com.apple.iWork.Pages")));
        assert!(is_protected(Path::new("/Applications/FLaunchOS.app"), Some("dev.flaunchos.app")));
        assert!(!is_protected(Path::new("/Applications/Bar.app"), Some(ID)));
    }

    #[test]
    fn find_leftovers_scans_the_expected_directories() {
        let sandbox = std::env::temp_dir().join(format!("flaunchos-test-{}", std::process::id()));
        let user = sandbox.join("user");
        for relative in [
            "Application Support/Bar App",
            "Application Support/Unrelated",
            "Preferences/com.foo.bar.plist",
            "Preferences/com.foo.bar.canary.plist",
            "Caches/com.foo.bar",
            "Containers/com.foo.bar",
        ] {
            fs::create_dir_all(user.join(relative).parent().unwrap()).unwrap();
            fs::write(user.join(relative), b"x").ok();
        }
        let roots = LibraryRoots { user: user.clone(), system: sandbox.join("system") };

        let found = find_leftovers(&identity(), &roots);
        let paths: Vec<&Path> = found.iter().map(|item| item.path.as_path()).collect();

        assert_eq!(found[0].kind, LeftoverKind::Application);
        assert!(paths.contains(&user.join("Application Support/Bar App").as_path()));
        assert!(paths.contains(&user.join("Preferences/com.foo.bar.plist").as_path()));
        assert!(paths.contains(&user.join("Caches/com.foo.bar").as_path()));
        assert!(paths.contains(&user.join("Containers/com.foo.bar").as_path()));
        assert!(!paths.contains(&user.join("Application Support/Unrelated").as_path()));
        assert!(!paths.contains(&user.join("Preferences/com.foo.bar.canary.plist").as_path()));

        let _ = fs::remove_dir_all(sandbox);
    }
}
