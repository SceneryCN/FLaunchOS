//! `GridView`：分页图标网格的 AppKit 外壳。
//!
//! 它是一个 *layer-hosting* 视图——我们自己创建根图层并完全掌控其子图层，
//! 因此不会被 AppKit 的自动布局 / 重绘机制打扰。真正的逻辑都在 `GridState`，
//! 这里只做三件事：
//! 1. 把 NSEvent 翻译成 `GridState` 的方法调用；
//! 2. 在释放内部借用之后，把 `GridAction` 转发给外部回调；
//! 3. 对外暴露简洁的 API（`set_entries`、`show_page` ……）。

use std::cell::RefCell;
use std::rc::Rc;

use objc2::rc::Retained;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Weak;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSEvent, NSEventMask, NSEventModifierFlags, NSEventPhase, NSEventType, NSScreen, NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSProcessInfo, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSTimer};
use objc2_quartz_core::CALayer;

use super::callbacks::GridCallbacks;
use super::entry::GridEntry;
use super::interaction::{GridAction, ScrollPhase};
use super::state::{GridConfig, GridState};
use crate::ui::icons::IconCache;

pub struct GridIvars {
    state: RefCell<Option<GridState>>,
    callbacks: RefCell<Rc<GridCallbacks>>,
    /// 拖拽期间的心跳定时器：鼠标停住时没有事件，靠它推进“停留多久才让位 / 合并”的计时。
    drag_timer: RefCell<Option<Retained<NSTimer>>>,
    /// 拖拽接力用的本地事件监视器（见 `begin_adopted_drag`），拖拽结束后移除。
    drag_relay: RefCell<Option<Retained<AnyObject>>>,
}

define_class!(
    // SAFETY: NSView 允许被子类化；`GridView` 没有实现 Drop。
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[name = "FLGridView"]
    #[ivars = GridIvars]
    pub struct GridView;

    impl GridView {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: 调用父类实现，签名与 NSView 一致。
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            // 父类 init 阶段可能已经触发尺寸变化，此时状态尚未创建，直接忽略即可。
            if let Some(state) = self.ivars().state.borrow_mut().as_mut() {
                state.resize(size);
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            // Control + 点击等价于右键，与 macOS 惯例一致。
            if event.modifierFlags().contains(NSEventModifierFlags::Control) {
                self.show_context_menu(event);
                return;
            }
            let point = self.local_point(event);
            self.update_state(|state| state.mouse_down(point));
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.show_context_menu(event);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            // 上层有弹层遮挡时状态机已禁止悬停，直接跳过，避免穿透触发底层图标放大。
            if !self.update_state(|state| state.hover_enabled) {
                return;
            }
            // 同层还有搜索框、页码胶囊等控件，再通过命中测试确认光标真正落在本网格上。
            if !self.is_topmost_at(event) {
                self.update_state(|state| state.set_hover(None));
                return;
            }
            let point = self.local_point(event);
            self.update_state(|state| {
                let hovered = state.entry_at(point);
                state.set_hover(hovered);
            });
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.update_state(|state| state.set_hover(None));
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, event: &NSEvent) {
            let ended = event.phase().intersects(NSEventPhase::Ended | NSEventPhase::Cancelled);
            let magnification = event.magnification();
            let action = self.update_state(|state| state.pinch(magnification, ended));
            self.dispatch(action);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let (point, time) = (self.local_point(event), event.timestamp());
            let action = self.update_state(|state| state.mouse_dragged(point, time));
            self.dispatch(action);
            self.ensure_drag_timer();
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let (before, time) = (self.current_page(), event.timestamp());
            self.stop_drag_timer();
            let action = self.update_state(|state| state.mouse_up(time));
            self.notify_page_change_if_needed(before);
            self.dispatch(action);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            self.handle_scroll(event);
        }
    }
);

impl GridView {
    pub fn new(
        mtm: MainThreadMarker,
        frame: NSRect,
        config: GridConfig,
        icons: Rc<IconCache>,
        callbacks: GridCallbacks,
    ) -> Retained<Self> {
        let ivars = GridIvars {
            state: RefCell::new(None),
            callbacks: RefCell::new(Rc::new(callbacks)),
            drag_timer: RefCell::new(None),
            drag_relay: RefCell::new(None),
        };
        // SAFETY: NSView 的指定初始化方法就是 initWithFrame:。
        let view: Retained<Self> =
            unsafe { msg_send![super(Self::alloc(mtm).set_ivars(ivars)), initWithFrame: frame] };

        // 先 setLayer 再 setWantsLayer，视图才会成为 layer-hosting（由我们管理图层树）。
        let root = CALayer::new();
        view.setLayer(Some(&root));
        view.setWantsLayer(true);

        // 鼠标悬停需要跟踪区域：InVisibleRect 让系统在视图尺寸变化时自动维护区域大小。
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                frame,
                NSTrackingAreaOptions::MouseMoved
                    | NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::ActiveInKeyWindow
                    | NSTrackingAreaOptions::InVisibleRect,
                Some(&view),
                None,
            )
        };
        view.addTrackingArea(&area);

        let scale = NSScreen::mainScreen(mtm).map_or(2.0, |screen| screen.backingScaleFactor());
        let state = GridState::new(&root, frame.size, config, scale, icons);
        *view.ivars().state.borrow_mut() = Some(state);
        view
    }

    pub fn set_entries(&self, entries: Vec<GridEntry>) {
        let before = self.current_page();
        self.update_state(|state| state.set_entries(entries));
        self.notify_page_change_if_needed(before);
    }

    /// 应用新的配置（行列数、图标大小、手势参数……）。
    pub fn set_config(&self, config: GridConfig) {
        let before = self.current_page();
        self.update_state(|state| state.set_config(config));
        self.notify_page_change_if_needed(before);
        self.announce_page();
    }

    /// 启动台出现时的“由近及远”缩放动画（1.08 → 1.0）。
    pub fn play_entrance(&self) {
        if let Some(layer) = self.layer() {
            crate::ui::layer_kit::animate_once(&layer, "transform.scale", 1.08, 1.0, 0.32);
        }
    }

    /// 控制是否允许悬停效果（上层有弹层盖住本网格时关闭，弹层关闭后恢复）。
    pub fn set_hover_enabled(&self, enabled: bool) {
        self.update_state(|state| state.set_hover_enabled(enabled));
    }

    /// 主图标在屏幕上占的物理像素边长（预热缓存用）。
    pub fn icon_pixels(&self) -> usize {
        self.update_state(|state| state.icon_pixels())
    }

    pub fn current_page(&self) -> usize {
        self.update_state(|state| state.page())
    }

    pub fn page_count(&self) -> usize {
        self.update_state(|state| state.page_count())
    }

    pub fn show_page(&self, page: usize, animated: bool) {
        let before = self.current_page();
        self.update_state(|state| state.show_page(page, animated));
        self.notify_page_change_if_needed(before);
    }

    pub fn step_page(&self, delta: isize) {
        let before = self.current_page();
        self.update_state(|state| state.step_page(delta));
        self.notify_page_change_if_needed(before);
    }

    /// 通知外部当前页码，用于同步页码圆点。
    pub fn announce_page(&self) {
        let (page, count) = (self.current_page(), self.page_count());
        let callback = self.ivars().callbacks.borrow().on_page_changed.clone();
        callback(page, count);
    }

    // MARK: - 拖拽接力

    /// 在窗口坐标 `window_point` 处接管第 `index` 个图标的拖拽：图标立刻跟着指针走，松手即放下。
    ///
    /// 这时鼠标还按在“即将关闭的文件夹网格”上，系统本来会把后续事件发给那个视图，而它马上就要离开窗口。
    /// 所以这里装一个本地事件监视器：在事件被分发前截下拖动 / 松手事件，直接交给本视图，
    /// 不再依赖旧视图是否还活着。
    pub fn begin_adopted_drag(&self, index: usize, window_point: NSPoint) {
        let local = self.convertPoint_fromView(window_point, None);
        self.update_state(|state| state.adopt_drag(index, (local.x, local.y)));
        self.ensure_drag_timer();
        self.install_drag_relay();
    }

    fn install_drag_relay(&self) {
        self.remove_drag_relay();
        let weak = Weak::new(&*self.retain());
        let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            let Some(view) = weak.load() else { return event.as_ptr() };
            // SAFETY: AppKit 保证回调期间事件有效。
            let event_ref = unsafe { event.as_ref() };
            let dragging = view.update_state(|state| state.is_dragging());
            match event_ref.r#type() {
                NSEventType::LeftMouseDragged if dragging => {
                    // SAFETY: 本视图的 `mouseDragged:` 签名一致。
                    let _: () = unsafe { msg_send![&*view, mouseDragged: event_ref] };
                    std::ptr::null_mut()
                }
                NSEventType::LeftMouseUp => {
                    view.remove_drag_relay();
                    if dragging {
                        // SAFETY: 同上。
                        let _: () = unsafe { msg_send![&*view, mouseUp: event_ref] };
                        return std::ptr::null_mut();
                    }
                    event.as_ptr()
                }
                _ => {
                    if !dragging {
                        view.remove_drag_relay();
                    }
                    event.as_ptr()
                }
            }
        });
        let mask = NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp;
        // SAFETY: block 只返回传入的有效事件指针或 null（吞掉事件）。
        let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
        *self.ivars().drag_relay.borrow_mut() = monitor;
    }

    fn remove_drag_relay(&self) {
        if let Some(monitor) = self.ivars().drag_relay.borrow_mut().take() {
            // SAFETY: `monitor` 正是 `addLocalMonitor...` 返回的对象。
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
    }

    // MARK: - 拖拽心跳

    /// 开始拖动后启动 30Hz 的心跳；拖拽结束（或视图销毁）后自动停止。
    fn ensure_drag_timer(&self) {
        if self.ivars().drag_timer.borrow().is_some() || !self.update_state(|state| state.is_dragging()) {
            return;
        }
        // 用弱引用：定时器 → block → 视图 若是强引用，视图销毁时会被定时器拖住。
        let weak = Weak::new(&*self.retain());
        let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            if let Some(view) = weak.load() {
                view.drag_tick();
            }
        });
        // SAFETY: block 只在主线程 run loop 中执行；CommonModes 保证拖拽跟踪期间也会触发。
        let timer = unsafe {
            let timer = NSTimer::timerWithTimeInterval_repeats_block(1.0 / 30.0, true, &block);
            NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            timer
        };
        *self.ivars().drag_timer.borrow_mut() = Some(timer);
    }

    fn stop_drag_timer(&self) {
        if let Some(timer) = self.ivars().drag_timer.borrow_mut().take() {
            timer.invalidate();
        }
    }

    fn drag_tick(&self) {
        let (before, now) = (self.current_page(), NSProcessInfo::processInfo().systemUptime());
        let still_dragging = self.update_state(|state| {
            state.drag_tick(now);
            state.is_dragging()
        });
        self.notify_page_change_if_needed(before);
        if !still_dragging {
            self.stop_drag_timer();
        }
    }

    // MARK: - 内部

    fn update_state<R>(&self, body: impl FnOnce(&mut GridState) -> R) -> R {
        let mut guard = self.ivars().state.borrow_mut();
        body(guard.as_mut().expect("GridState 在 new() 中已初始化"))
    }

    /// 视图坐标（原点左下角）下的鼠标位置。
    fn local_point(&self, event: &NSEvent) -> (f64, f64) {
        let point = self.convertPoint_fromView(event.locationInWindow(), None);
        (point.x, point.y)
    }

    /// 光标所在位置最顶层的可见视图是否属于本网格（没有被文件夹、设置面板、搜索框等挡住）。
    fn is_topmost_at(&self, event: &NSEvent) -> bool {
        let Some(window) = self.window() else { return false };
        let Some(content) = window.contentView() else { return false };
        // SAFETY: `content` 是当前存活窗口的 contentView，在主线程上读取其父视图安全。
        let superview = unsafe { content.superview() };
        let point = match superview {
            Some(superview) => superview.convertPoint_fromView(event.locationInWindow(), None),
            None => event.locationInWindow(),
        };
        content.hitTest(point).is_some_and(|hit| hit.isDescendantOf(self))
    }

    fn handle_scroll(&self, event: &NSEvent) {
        let before = self.current_page();
        let (dx, dy) = (event.scrollingDeltaX(), event.scrollingDeltaY());

        if event.hasPreciseScrollingDeltas() {
            // 惯性滚动阶段由我们自己的“松手结算”接管，忽略系统给的惯性事件。
            if !event.momentumPhase().is_empty() {
                return;
            }
            let phase = event.phase();
            self.update_state(|state| {
                if phase.contains(NSEventPhase::Began) {
                    state.scroll_precise(0.0, ScrollPhase::Began);
                }
                if phase.intersects(NSEventPhase::Began | NSEventPhase::Changed) {
                    state.scroll_precise(dx, ScrollPhase::Changed);
                }
                if phase.intersects(NSEventPhase::Ended | NSEventPhase::Cancelled) {
                    state.scroll_precise(0.0, ScrollPhase::Ended);
                }
            });
        } else {
            let delta = if dy.abs() >= dx.abs() { dy } else { dx };
            let time = event.timestamp();
            self.update_state(|state| state.scroll_wheel(delta, time));
        }
        self.notify_page_change_if_needed(before);
    }

    fn show_context_menu(&self, event: &NSEvent) {
        let point = self.local_point(event);
        let Some(index) = self.update_state(|state| state.entry_at(point)) else { return };
        let callback = self.ivars().callbacks.borrow().on_context_menu.clone();
        callback(index, event, self);
    }

    fn dispatch(&self, action: Option<GridAction>) {
        let Some(action) = action else { return };
        let callbacks = self.ivars().callbacks.borrow().clone();
        match action {
            GridAction::Activate(index) => (callbacks.on_activate)(index),
            GridAction::Move { from, to } => (callbacks.on_move)(from, to),
            GridAction::Merge { from, onto } => (callbacks.on_merge)(from, onto),
            GridAction::Eject(index) => (callbacks.on_eject)(index),
            GridAction::BlankClick => (callbacks.on_blank_click)(),
        }
    }

    fn notify_page_change_if_needed(&self, before: usize) {
        if self.current_page() != before {
            self.announce_page();
        }
    }
}
