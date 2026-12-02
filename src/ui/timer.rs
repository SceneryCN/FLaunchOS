//! 一次性延时任务：在主线程 run loop 上过一会儿再执行一段闭包。

use std::ptr::NonNull;

use block2::RcBlock;
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSTimer};

/// `seconds` 秒后在主线程执行 `task`。用 CommonModes，所以菜单 / 拖拽期间也能准时触发。
pub fn after(seconds: f64, task: impl Fn() + 'static) {
    let block = RcBlock::new(move |_timer: NonNull<NSTimer>| task());
    // SAFETY: block 只在主线程的 run loop 中执行。
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(seconds, false, &block);
        NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
    }
}
