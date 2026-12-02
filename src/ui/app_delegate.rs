//! 应用代理：处理“再次启动”。
//!
//! 用户在 Spotlight / Finder 里再次打开 FLaunchOS（它已经在后台运行）时，
//! 系统会通知代理；我们把它解释成“请显示启动台”。

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationDelegate};
use objc2_foundation::{MainThreadMarker, NSObject, NSObjectProtocol};

pub struct DelegateIvars {
    on_reopen: Box<dyn Fn()>,
}

define_class!(
    // SAFETY: NSObject 无子类化限制；`AppDelegate` 没有实现 Drop。
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "FLAppDelegate"]
    #[ivars = DelegateIvars]
    pub struct AppDelegate;

    // SAFETY: `NSObjectProtocol` 没有额外要求。
    unsafe impl NSObjectProtocol for AppDelegate {}

    // SAFETY: `NSApplicationDelegate` 没有额外要求。
    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, _has_visible_windows: bool) -> bool {
            (self.ivars().on_reopen)();
            true
        }
    }
);

impl AppDelegate {
    pub fn install(mtm: MainThreadMarker, app: &NSApplication, on_reopen: impl Fn() + 'static) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars { on_reopen: Box::new(on_reopen) });
        // SAFETY: NSObject 的 init 签名正确。
        let delegate: Retained<Self> = unsafe { msg_send![super(this), init] };
        // `setDelegate:` 对代理是弱引用，调用方必须持有返回值。
        app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        delegate
    }
}
