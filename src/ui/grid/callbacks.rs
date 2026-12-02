//! `GridView` 向外部报告用户操作的回调集合。
//!
//! 用 `Rc<dyn Fn>` 而非 `Box`：分发事件时可以先克隆出回调、再释放内部借用，
//! 允许回调里反过来修改网格（例如拖拽结束后重新 `set_entries`）。

use std::rc::Rc;

use objc2_app_kit::{NSEvent, NSView};

/// 右键菜单回调：图标序号 + 触发菜单所需的事件与视图。
pub type ContextMenuCallback = Rc<dyn Fn(usize, &NSEvent, &NSView)>;

pub struct GridCallbacks {
    /// 点击了第 N 个图标。
    pub on_activate: Rc<dyn Fn(usize)>,
    /// 把第 `from` 个拖到了第 `to` 个位置。
    pub on_move: Rc<dyn Fn(usize, usize)>,
    /// 把第 `from` 个拖放到第 `onto` 个上（合并为文件夹）。
    pub on_merge: Rc<dyn Fn(usize, usize)>,
    /// 把第 N 个拖出了网格边界（仅文件夹弹层使用）。
    pub on_eject: Rc<dyn Fn(usize)>,
    /// 点击了空白处。
    pub on_blank_click: Rc<dyn Fn()>,
    /// 在第 N 个图标上点了右键（或 Control+点击）。参数里的事件和视图用来弹出上下文菜单。
    pub on_context_menu: ContextMenuCallback,
    /// 当前页变化：`(页码, 总页数)`。
    pub on_page_changed: Rc<dyn Fn(usize, usize)>,
}

impl Default for GridCallbacks {
    fn default() -> Self {
        Self {
            on_activate: Rc::new(|_| {}),
            on_move: Rc::new(|_, _| {}),
            on_merge: Rc::new(|_, _| {}),
            on_eject: Rc::new(|_| {}),
            on_blank_click: Rc::new(|| {}),
            on_context_menu: Rc::new(|_, _, _| {}),
            on_page_changed: Rc::new(|_, _| {}),
        }
    }
}
