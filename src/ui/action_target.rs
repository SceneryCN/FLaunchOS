//! `ActionTarget`：把 Rust 闭包包装成 Objective-C 的 target/action。
//!
//! AppKit 控件（菜单项、文本框回车……）只认 `target + selector`。
//! 与其为每个场景写一个类，不如用这个通用的小对象：控件触发 `fire:` 时执行我们存的闭包。
//! 注意控件对 target 是弱引用，调用方必须自己持有 `ActionTarget`。

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{MainThreadMarker, NSObject};

pub struct ActionIvars {
    callback: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: NSObject 无子类化限制；`ActionTarget` 没有实现 Drop。
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "FLActionTarget"]
    #[ivars = ActionIvars]
    pub struct ActionTarget;

    impl ActionTarget {
        #[unsafe(method(fire:))]
        fn fire(&self, _sender: Option<&AnyObject>) {
            (self.ivars().callback)();
        }
    }
);

impl ActionTarget {
    pub fn new(mtm: MainThreadMarker, callback: impl Fn() + 'static) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ActionIvars { callback: Box::new(callback) });
        // SAFETY: NSObject 的 init 签名正确。
        unsafe { msg_send![super(this), init] }
    }

    pub fn selector() -> objc2::runtime::Sel {
        sel!(fire:)
    }
}
