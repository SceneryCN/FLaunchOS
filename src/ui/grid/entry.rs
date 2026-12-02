//! 网格里“一个格子要显示什么”的描述。它是模型层（`Layout`）到视图层（`GridView`）之间的
//! 中间表示：视图不需要知道文件夹 id、应用名称从哪来，只关心标题、图标和种类。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    App,
    Folder,
    /// 文件夹弹层末尾的“＋ 添加”按钮：不是真实内容，不可拖动、不参与排序。
    Add,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridEntry {
    /// 稳定的业务标识：应用是路径，文件夹是 `folder:<id>`。回调时用它定位模型。
    pub key: String,
    pub title: String,
    pub kind: EntryKind,
    /// 应用只有一个图标路径；文件夹最多带 9 个，用来绘制九宫格预览。
    pub icon_paths: Vec<String>,
}

impl GridEntry {
    pub fn app(path: &str, title: &str) -> Self {
        Self {
            key: path.to_owned(),
            title: title.to_owned(),
            kind: EntryKind::App,
            icon_paths: vec![path.to_owned()],
        }
    }

    pub fn add_button() -> Self {
        Self { key: "add".to_owned(), title: "添加".to_owned(), kind: EntryKind::Add, icon_paths: Vec::new() }
    }

    pub fn folder(id: u64, title: &str, app_paths: &[String]) -> Self {
        Self {
            key: format!("folder:{id}"),
            title: title.to_owned(),
            kind: EntryKind::Folder,
            icon_paths: app_paths.iter().take(9).cloned().collect(),
        }
    }
}
