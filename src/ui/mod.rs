//! 界面层。自底向上：
//! - `layer_kit` / `icons` / `glass`：Core Animation 与图标、Liquid Glass 的基础工具；
//! - `grid`：分页图标网格（核心组件）；
//! - `search_bar` / `page_dots` / `folder_panel`：围绕网格的玻璃控件；
//! - `controller`：把以上组件与数据层粘合；
//! - `overlay_window` / `app_delegate`：窗口与系统集成。

mod action_target;
mod add_apps_panel;
mod assets;
pub mod app_delegate;
mod click_view;
mod controller;
mod folder_panel;
mod form;
mod glass;
mod grid;
mod icons;
mod jelly_tabs;
mod layer_kit;
mod menu_kit;
mod overlay_window;
mod panel_motion;
mod page_dots;
mod search_bar;
mod settings_panel;
mod settings_tabs;
mod timer;
mod toast;
mod uninstall_panel;

pub use controller::Controller;
