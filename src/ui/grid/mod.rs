//! 分页图标网格：启动台主界面与文件夹弹层共用的核心组件。
//!
//! 文件分工（由内到外）：
//! - `geometry` / `paging` / `drag`：纯数学，可单元测试；
//! - `entry`：格子内容的描述；`tile`：单个图标的图层结构；
//! - `state` / `interaction`：图层状态与交互逻辑；
//! - `view`：AppKit 外壳，对外只暴露 `GridView`。

mod behavior;
mod callbacks;
mod effects;
mod drag;
mod entry;
mod geometry;
mod interaction;
mod pageflow;
mod paging;
mod state;
mod tile;
mod view;

pub use behavior::GridBehavior;
pub use callbacks::{ContextMenuCallback, GridCallbacks};
pub use entry::{EntryKind, GridEntry};
pub use state::GridConfig;
pub use view::GridView;
