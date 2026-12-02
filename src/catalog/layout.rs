//! 启动台的“排布模型”：主网格里每个格子（Slot）放什么。
//!
//! 它是纯数据 + 纯函数，不碰任何 UI，所以可以直接写单元测试。
//! 所有会改变排布的用户操作（拖动排序、合并成文件夹、从文件夹拖出……）
//! 都在这里实现，UI 层只负责把操作翻译成这里的方法调用。

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::scanner::AppInfo;

/// 新建文件夹时的默认名称。
const DEFAULT_FOLDER_NAME: &str = "文件夹";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Slot {
    App { path: String },
    Folder(Folder),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub id: u64,
    pub name: String,
    /// 文件夹内应用的路径，顺序即显示顺序。
    pub apps: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub slots: Vec<Slot>,
    next_folder_id: u64,
}

impl Layout {
    /// 把“上次保存的排布”和“当前实际安装的应用”对齐：
    /// 1. 已卸载的应用从排布中移除；
    /// 2. 新安装的应用按名称顺序追加到末尾；
    /// 3. 空文件夹删除，只剩一个应用的文件夹还原成普通图标。
    pub fn reconcile(&mut self, installed: &[AppInfo]) {
        let installed_paths: HashSet<&str> = installed.iter().map(|app| app.path.as_str()).collect();

        self.slots.retain_mut(|slot| match slot {
            Slot::App { path } => installed_paths.contains(path.as_str()),
            Slot::Folder(folder) => {
                folder.apps.retain(|path| installed_paths.contains(path.as_str()));
                !folder.apps.is_empty()
            }
        });

        let placed: HashSet<String> = self.all_app_paths().into_iter().collect();
        for app in installed.iter().filter(|app| !placed.contains(&app.path)) {
            self.slots.push(Slot::App { path: app.path.clone() });
        }

        self.dissolve_single_app_folders();
    }

    /// 所有已排布的应用路径（含文件夹内部），用于预热图标、搜索等场景。
    pub fn all_app_paths(&self) -> Vec<String> {
        self.slots
            .iter()
            .flat_map(|slot| match slot {
                Slot::App { path } => vec![path.clone()],
                Slot::Folder(folder) => folder.apps.clone(),
            })
            .collect()
    }

    pub fn folder(&self, id: u64) -> Option<&Folder> {
        self.slots.iter().find_map(|slot| match slot {
            Slot::Folder(folder) if folder.id == id => Some(folder),
            _ => None,
        })
    }

    fn folder_mut(&mut self, id: u64) -> Option<&mut Folder> {
        self.slots.iter_mut().find_map(|slot| match slot {
            Slot::Folder(folder) if folder.id == id => Some(folder),
            _ => None,
        })
    }

    /// 把 `from` 位置的格子移动到 `to` 位置，其余格子顺势挪动。
    pub fn move_slot(&mut self, from: usize, to: usize) {
        if from >= self.slots.len() {
            return;
        }
        let slot = self.slots.remove(from);
        self.slots.insert(to.min(self.slots.len()), slot);
    }

    /// 把 `from` 格子里的应用拖到 `onto` 格子上：
    /// - 目标是应用 → 两者合并成新文件夹（文件夹出现在目标原来的位置）；
    /// - 目标是文件夹 → 应用加入该文件夹末尾。
    ///
    /// 返回被合并后的文件夹 id；操作非法（拖动的是文件夹、或拖到自己身上）时返回 `None`。
    pub fn merge_into(&mut self, from: usize, onto: usize) -> Option<u64> {
        if from == onto || from >= self.slots.len() || onto >= self.slots.len() {
            return None;
        }
        let Slot::App { path: dragged } = self.slots[from].clone() else {
            return None;
        };

        let folder_id = match self.slots[onto].clone() {
            Slot::App { path: target } => {
                let id = self.allocate_folder_id();
                self.slots[onto] = Slot::Folder(Folder {
                    id,
                    name: DEFAULT_FOLDER_NAME.to_owned(),
                    apps: vec![target, dragged],
                });
                id
            }
            Slot::Folder(mut folder) => {
                folder.apps.push(dragged);
                let id = folder.id;
                self.slots[onto] = Slot::Folder(folder);
                id
            }
        };

        self.slots.remove(from);
        Some(folder_id)
    }

    /// 文件夹内部重新排序。
    pub fn move_within_folder(&mut self, folder_id: u64, from: usize, to: usize) {
        let Some(folder) = self.folder_mut(folder_id) else { return };
        if from >= folder.apps.len() {
            return;
        }
        let app = folder.apps.remove(from);
        folder.apps.insert(to.min(folder.apps.len()), app);
    }

    /// 把文件夹里的应用拖出来，放回主网格末尾。文件夹只剩一个应用时自动解散。
    pub fn eject_from_folder(&mut self, folder_id: u64, index: usize) {
        let Some(folder) = self.folder_mut(folder_id) else { return };
        if index >= folder.apps.len() {
            return;
        }
        let path = folder.apps.remove(index);
        self.slots.push(Slot::App { path });
        self.dissolve_single_app_folders();
    }

    /// 把主网格里的若干应用批量放进文件夹（追加到文件夹末尾，顺序与 `paths` 一致）。
    /// 只处理确实以普通应用形式摆在主网格上的路径；已经在文件夹里的会被忽略。
    pub fn add_apps_to_folder(&mut self, folder_id: u64, paths: &[String]) {
        if self.folder(folder_id).is_none() {
            return;
        }
        let movable: Vec<String> = paths
            .iter()
            .filter(|path| self.slots.iter().any(|slot| matches!(slot, Slot::App { path: app } if app == *path)))
            .cloned()
            .collect();

        self.slots.retain(|slot| !matches!(slot, Slot::App { path } if movable.contains(path)));
        if let Some(folder) = self.folder_mut(folder_id) {
            folder.apps.extend(movable);
        }
    }

    /// 把某个应用从排布中彻底移除（卸载、隐藏时使用）。
    pub fn remove_app(&mut self, path: &str) {
        for slot in &mut self.slots {
            if let Slot::Folder(folder) = slot {
                folder.apps.retain(|app| app != path);
            }
        }
        self.slots.retain(|slot| !matches!(slot, Slot::App { path: app } if app == path));
        self.dissolve_single_app_folders();
    }

    /// 解散文件夹：里面的应用按原顺序散落在文件夹原来的位置。
    pub fn dissolve_folder(&mut self, folder_id: u64) {
        let Some(position) = self.slots.iter().position(|slot| matches!(slot, Slot::Folder(f) if f.id == folder_id))
        else {
            return;
        };
        if let Slot::Folder(folder) = self.slots.remove(position) {
            for (offset, path) in folder.apps.into_iter().enumerate() {
                self.slots.insert(position + offset, Slot::App { path });
            }
        }
    }

    /// 清空自定义排布，所有应用（含文件夹里的）按给定顺序平铺。
    pub fn reset_sorted(&mut self, sorted_paths: Vec<String>) {
        self.slots = sorted_paths.into_iter().map(|path| Slot::App { path }).collect();
    }

    pub fn rename_folder(&mut self, folder_id: u64, name: String) {
        if let Some(folder) = self.folder_mut(folder_id) {
            folder.name = name;
        }
    }

    /// 文件夹里少于 2 个应用就没有存在价值：0 个直接删除，1 个原地还原成应用图标。
    pub fn dissolve_single_app_folders(&mut self) {
        let old_slots = std::mem::take(&mut self.slots);
        self.slots = old_slots
            .into_iter()
            .filter_map(|slot| match slot {
                Slot::Folder(folder) if folder.apps.is_empty() => None,
                Slot::Folder(mut folder) if folder.apps.len() == 1 => {
                    Some(Slot::App { path: folder.apps.remove(0) })
                }
                other => Some(other),
            })
            .collect();
    }

    fn allocate_folder_id(&mut self) -> u64 {
        self.next_folder_id += 1;
        self.next_folder_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> AppInfo {
        AppInfo { path: format!("/Applications/{name}.app"), name: name.to_owned() }
    }

    fn layout_of(names: &[&str]) -> Layout {
        let mut layout = Layout::default();
        layout.reconcile(&names.iter().map(|n| app(n)).collect::<Vec<_>>());
        layout
    }

    #[test]
    fn reconcile_adds_new_and_removes_missing_apps() {
        let mut layout = layout_of(&["A", "B", "C"]);
        layout.reconcile(&[app("B"), app("D")]);
        assert_eq!(layout.all_app_paths(), ["/Applications/B.app", "/Applications/D.app"]);
    }

    #[test]
    fn move_slot_shifts_neighbours() {
        let mut layout = layout_of(&["A", "B", "C"]);
        layout.move_slot(0, 2);
        assert_eq!(layout.all_app_paths(), ["/Applications/B.app", "/Applications/C.app", "/Applications/A.app"]);
    }

    #[test]
    fn merging_two_apps_creates_folder_at_target_position() {
        let mut layout = layout_of(&["A", "B", "C"]);
        let id = layout.merge_into(0, 2).unwrap();
        assert_eq!(layout.slots.len(), 2);
        assert_eq!(layout.folder(id).unwrap().apps, ["/Applications/C.app", "/Applications/A.app"]);
    }

    #[test]
    fn adding_apps_to_a_folder_moves_them_off_the_main_grid() {
        let mut layout = layout_of(&["A", "B", "C", "D"]);
        let id = layout.merge_into(0, 1).unwrap(); // 文件夹 [B, A]，主网格还有 C、D
        let picked = vec!["/Applications/D.app".to_owned(), "/Applications/C.app".to_owned()];
        layout.add_apps_to_folder(id, &picked);

        assert_eq!(layout.slots.len(), 1);
        assert_eq!(layout.folder(id).unwrap().apps.len(), 4);
        assert_eq!(layout.folder(id).unwrap().apps[2], "/Applications/D.app");
    }

    #[test]
    fn merging_into_existing_folder_appends() {
        let mut layout = layout_of(&["A", "B", "C"]);
        let id = layout.merge_into(0, 1).unwrap();
        // 合并后 slots = [Folder(B, A), C]，把 C(下标 1) 拖进文件夹(下标 0)。
        layout.merge_into(1, 0).unwrap();
        assert_eq!(layout.slots.len(), 1);
        assert_eq!(layout.folder(id).unwrap().apps.len(), 3);
    }

    #[test]
    fn folders_cannot_be_merged_into_other_slots() {
        let mut layout = layout_of(&["A", "B", "C"]);
        layout.merge_into(0, 1).unwrap();
        assert!(layout.merge_into(0, 1).is_none());
    }

    #[test]
    fn removing_an_app_dissolves_folders_that_become_trivial() {
        let mut layout = layout_of(&["A", "B", "C"]);
        let id = layout.merge_into(0, 1).unwrap();
        layout.remove_app("/Applications/A.app");
        assert!(layout.folder(id).is_none());
        assert_eq!(layout.all_app_paths(), ["/Applications/B.app", "/Applications/C.app"]);
    }

    #[test]
    fn dissolving_a_folder_keeps_apps_in_place() {
        let mut layout = layout_of(&["A", "B", "C", "D"]);
        let id = layout.merge_into(0, 1).unwrap(); // [Folder(B, A), C, D]
        layout.dissolve_folder(id);
        assert_eq!(
            layout.all_app_paths(),
            ["/Applications/B.app", "/Applications/A.app", "/Applications/C.app", "/Applications/D.app"]
        );
    }

    #[test]
    fn ejecting_down_to_one_app_dissolves_folder() {
        let mut layout = layout_of(&["A", "B"]);
        let id = layout.merge_into(0, 1).unwrap();
        layout.eject_from_folder(id, 0);
        assert!(layout.folder(id).is_none());
        assert_eq!(layout.slots.len(), 2);
    }
}
