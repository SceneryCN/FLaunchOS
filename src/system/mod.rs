//! 与操作系统打交道的小功能：触觉反馈、开机自启、移到废纸篓、结束进程。
//! 每个文件只做一件事，对外暴露普通 Rust 函数，不泄漏 Objective-C 类型。

pub mod async_save;
pub mod dock_pin;
pub mod haptics;
pub mod login_item;
pub mod process;
pub mod trash;
