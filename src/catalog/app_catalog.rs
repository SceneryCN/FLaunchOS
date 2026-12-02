//! `Catalog`：把“已安装的应用”和“用户的排布”合在一起，是数据层对外的唯一入口。
//!
//! UI 层只和它打交道：问它名称、让它搜索、通知它排布变化（它负责持久化）。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::SystemTime;

use super::layout::{Folder, Layout, Slot};
use super::scanner;
use super::store;

pub struct Catalog {
    pub layout: Layout,
    names: HashMap<String, String>,
    /// 用户选择隐藏的应用路径：扫描结果里会被过滤掉。
    hidden: HashSet<String>,
    /// 用于判断“是否有应用被安装 / 卸载”的指纹，见 `installation_stamp`。
    stamp: Option<SystemTime>,
}

impl Catalog {
    /// 启动时调用：扫描应用，读取旧排布并对齐，然后立即保存一次。
    pub fn load(hidden: &[String]) -> Self {
        let mut catalog = Self {
            layout: store::load_layout(),
            names: HashMap::new(),
            hidden: hidden.iter().cloned().collect(),
            stamp: None,
        };
        catalog.rescan();
        catalog
    }

    /// 更新隐藏列表并立即重新扫描：新隐藏的应用消失，被恢复的应用追加到末尾。
    pub fn set_hidden(&mut self, hidden: &[String]) {
        self.hidden = hidden.iter().cloned().collect();
        self.rescan();
    }

    /// 应用已被卸载 / 隐藏：直接从排布和名称表里去掉，避免重新扫描整个磁盘。
    pub fn forget_app(&mut self, path: &str) {
        self.layout.remove_app(path);
        self.names.remove(path);
        self.save();
    }

    /// 全部应用按名称重新平铺（丢弃文件夹与自定义顺序）。
    pub fn sort_by_name(&mut self) {
        let mut apps: Vec<(&String, &String)> = self.names.iter().collect();
        apps.sort_by_key(|(_, name)| name.to_lowercase());
        let sorted = apps.into_iter().map(|(path, _)| path.clone()).collect();
        self.layout.reset_sorted(sorted);
        self.save();
    }

    /// 重新扫描并与排布对齐。
    pub fn rescan(&mut self) {
        let mut apps = scanner::scan_installed_apps();
        apps.retain(|app| !self.hidden.contains(&app.path));
        self.layout.reconcile(&apps);
        self.names = apps.into_iter().map(|app| (app.path, app.name)).collect();
        self.stamp = installation_stamp();
        self.save();
    }

    /// 每次显示启动台前调用；只有安装目录发生变化时才真正重新扫描，平时几乎零开销。
    pub fn rescan_if_changed(&mut self) {
        if installation_stamp() != self.stamp {
            self.rescan();
        }
    }

    pub fn save(&self) {
        store::save_layout(&self.layout);
    }

    pub fn name_of(&self, path: &str) -> &str {
        self.names.get(path).map_or("", String::as_str)
    }

    pub fn folder(&self, id: u64) -> Option<&Folder> {
        self.layout.folder(id)
    }

    /// 搜索全部应用（包括文件夹里的），返回路径列表。
    pub fn search(&self, query: &str) -> Vec<String> {
        let apps: Vec<(&String, &String)> = self.names.iter().collect();
        rank_matches(query, apps.iter().map(|(path, name)| (path.as_str(), name.as_str())))
    }

    pub fn slots(&self) -> &[Slot] {
        &self.layout.slots
    }
}

/// 匹配排序：名称以查询开头 > 某个单词以查询开头 > 名称包含查询；同级按名称排序。
pub fn rank_matches<'a>(query: &str, apps: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }

    let mut matches: Vec<(u8, String, &str)> = apps
        .filter_map(|(path, name)| {
            let lowered = name.to_lowercase();
            let rank = if lowered.starts_with(&needle) {
                0
            } else if lowered.split_whitespace().any(|word| word.starts_with(&needle)) {
                1
            } else if lowered.contains(&needle) {
                2
            } else {
                return None;
            };
            Some((rank, lowered, path))
        })
        .collect();

    matches.sort();
    matches.into_iter().map(|(_, _, path)| path.to_owned()).collect()
}

/// 应用目录的“指纹”：各目录修改时间的最大值。安装 / 卸载会改变目录的修改时间。
fn installation_stamp() -> Option<SystemTime> {
    let mut roots = vec!["/Applications".to_owned(), "/Applications/Utilities".to_owned()];
    if let Some(home) = dirs::home_dir() {
        roots.push(format!("{}/Applications", home.display()));
    }
    roots
        .iter()
        .filter_map(|root| Path::new(root).metadata().and_then(|meta| meta.modified()).ok())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(query: &str) -> Vec<String> {
        let apps = [("/a", "Safari"), ("/b", "Final Cut Pro"), ("/c", "Photo Booth"), ("/d", "Notes")];
        rank_matches(query, apps.into_iter())
    }

    #[test]
    fn empty_query_matches_nothing() {
        assert!(search("  ").is_empty());
    }

    #[test]
    fn prefix_ranks_before_word_prefix_before_substring() {
        // 三个查询分别命中：词首（Pro）、词首（Booth）、整体前缀（Notes）。
        assert_eq!(search("pro"), ["/b"]);
        assert_eq!(search("boo"), ["/c"]);
        assert_eq!(search("not"), ["/d"]);
    }

    #[test]
    fn matching_ignores_case() {
        assert_eq!(search("SAF"), ["/a"]);
    }
}
