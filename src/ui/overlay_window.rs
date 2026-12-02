//! 全屏覆盖窗口。
//!
//! 无边框窗口默认不能成为 key window（也就无法接收键盘输入），所以需要子类化。
//! 同时我们在 `sendEvent:` 里拦截按键：Esc、回车、方向键、“直接打字开始搜索”
//! 这些行为不依赖当前焦点在哪个控件上，放在窗口层统一处理最可靠。

use std::cell::RefCell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSBackingStoreType, NSEvent, NSEventType, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask};
use objc2_foundation::{MainThreadMarker, NSRect};

/// 返回 `true` 表示事件已被处理，不再继续分发。
pub type KeyHandler = Rc<dyn Fn(&NSEvent) -> bool>;

/// 窗口层级：高于菜单栏（24），才能完整盖住屏幕。
const OVERLAY_LEVEL: isize = 25;

pub struct OverlayIvars {
    key_handler: RefCell<Option<KeyHandler>>,
}

define_class!(
    // SAFETY: NSWindow 可以被子类化；`OverlayWindow` 没有实现 Drop。
    #[unsafe(super = NSWindow)]
    #[thread_kind = MainThreadOnly]
    #[name = "FLOverlayWindow"]
    #[ivars = OverlayIvars]
    pub struct OverlayWindow;

    impl OverlayWindow {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            true
        }

        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            if event.r#type() == NSEventType::KeyDown {
                // 先克隆再调用，避免处理器内部再次设置处理器时发生重复借用。
                let handler = self.ivars().key_handler.borrow().clone();
                if handler.is_some_and(|handle| handle(event)) {
                    return;
                }
            }
            // SAFETY: 转交父类实现，签名与 NSWindow 一致。
            let _: () = unsafe { msg_send![super(self), sendEvent: event] };
        }
    }
);

impl OverlayWindow {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let ivars = OverlayIvars { key_handler: RefCell::new(None) };
        // SAFETY: 指定初始化方法 initWithContentRect:styleMask:backing:defer: 的参数类型正确。
        let window: Retained<Self> = unsafe {
            msg_send![
                super(Self::alloc(mtm).set_ivars(ivars)),
                initWithContentRect: frame,
                styleMask: NSWindowStyleMask::Borderless,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };

        // SAFETY: 窗口由我们的 Rust 对象持有，关闭时不能让 AppKit 再额外释放一次。
        unsafe { window.setReleasedWhenClosed(false) };
        window.setOpaque(false);
        window.setHasShadow(false);
        // 图标悬停效果需要鼠标移动事件。
        window.setAcceptsMouseMovedEvents(true);
        window.setBackgroundColor(Some(&objc2_app_kit::NSColor::clearColor()));
        window.setLevel(OVERLAY_LEVEL);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        window
    }

    pub fn set_key_handler(&self, handler: KeyHandler) {
        *self.ivars().key_handler.borrow_mut() = Some(handler);
    }
}
