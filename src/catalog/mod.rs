//! 数据层：应用扫描、排布模型、持久化。不依赖任何 UI 框架。

mod app_catalog;
pub mod layout;
pub mod scanner;
pub mod store;
pub mod uninstall;

pub use app_catalog::Catalog;
pub use layout::Slot;
