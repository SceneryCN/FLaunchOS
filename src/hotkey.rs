//! 全局快捷键。
//!
//! AppKit 没有公开的“全局热键”API；`RegisterEventHotKey`（Carbon）是系统唯一支持的方式，
//! 且不需要辅助功能权限，Alfred、Raycast 等应用用的都是它。
//! 这里只声明用到的几个 C 函数，不引入整个 Carbon 绑定。
//!
//! 用法：`HotkeyManager::install(回调)` 一次，之后随设置变化反复调用 `apply(...)` 即可换绑。

use std::cell::RefCell;
use std::ffi::c_void;

use crate::settings::HotkeyPreset;

type OsStatus = i32;
type EventHandlerProc = extern "C" fn(call_ref: *mut c_void, event: *mut c_void, user_data: *mut c_void) -> OsStatus;

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

#[repr(C)]
struct EventHotKeyId {
    signature: u32,
    id: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: EventHandlerProc,
        type_count: u32,
        types: *const EventTypeSpec,
        user_data: *mut c_void,
        out_handler: *mut *mut c_void,
    ) -> OsStatus;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        hotkey_id: EventHotKeyId,
        target: *mut c_void,
        options: u32,
        out_hotkey: *mut *mut c_void,
    ) -> OsStatus;
    fn UnregisterEventHotKey(hotkey: *mut c_void) -> OsStatus;
}

/// 'keyb'
const EVENT_CLASS_KEYBOARD: u32 = 0x6B65_7962;
const EVENT_HOTKEY_PRESSED: u32 = 5;
/// 'FLOS'，仅用于标识热键归属。
const SIGNATURE: u32 = 0x464C_4F53;

thread_local! {
    /// Carbon 回调是 C 函数指针，无法捕获环境，所以把真正的处理逻辑存在线程局部变量里。
    /// 回调始终在主线程触发，与注册线程一致。
    static ON_TRIGGER: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

extern "C" fn handle_hotkey(_call_ref: *mut c_void, _event: *mut c_void, _user_data: *mut c_void) -> OsStatus {
    ON_TRIGGER.with(|slot| {
        if let Some(callback) = slot.borrow().as_ref() {
            callback();
        }
    });
    0
}

/// 管理已注册的热键引用，换绑时先注销旧的。
pub struct HotkeyManager {
    registered: Vec<*mut c_void>,
}

impl HotkeyManager {
    pub fn install(on_trigger: impl Fn() + 'static) -> Self {
        ON_TRIGGER.with(|slot| *slot.borrow_mut() = Some(Box::new(on_trigger)));

        let spec = EventTypeSpec { event_class: EVENT_CLASS_KEYBOARD, event_kind: EVENT_HOTKEY_PRESSED };
        // SAFETY: 参数均为有效指针；处理函数是 `extern "C"` 且不会 unwind。
        unsafe {
            let mut handler_ref = std::ptr::null_mut();
            InstallEventHandler(
                GetApplicationEventTarget(),
                handle_hotkey,
                1,
                &spec,
                std::ptr::null_mut(),
                &mut handler_ref,
            );
        }
        Self { registered: Vec::new() }
    }

    /// 用新的预设替换全部已注册的热键。某个组合被其它程序占用时只会注册失败，不影响其余。
    pub fn apply(&mut self, presets: &[HotkeyPreset]) {
        for hotkey in self.registered.drain(..) {
            // SAFETY: 引用来自之前成功的 RegisterEventHotKey，且只注销一次。
            unsafe { UnregisterEventHotKey(hotkey) };
        }

        for (index, preset) in presets.iter().enumerate() {
            let Some((key_code, modifiers)) = preset.key_combo() else { continue };
            let mut hotkey_ref = std::ptr::null_mut();
            // SAFETY: 参数均为有效值 / 指针。
            let status = unsafe {
                RegisterEventHotKey(
                    key_code,
                    modifiers,
                    EventHotKeyId { signature: SIGNATURE, id: index as u32 + 1 },
                    GetApplicationEventTarget(),
                    0,
                    &mut hotkey_ref,
                )
            };
            if status == 0 && !hotkey_ref.is_null() {
                self.registered.push(hotkey_ref);
            }
        }
    }
}
