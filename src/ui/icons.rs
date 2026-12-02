//! 图标缓存：用（路径, 像素尺寸）换取可直接贴到 CALayer 上的 `CGImage`。
//!
//! # 为什么图标曾经发糊，现在如何做到“像素级清晰”
//!
//! 1. **按需求分辨率渲染**：缓存键包含像素边长。调用方告诉我们“这个图标在屏幕上占多少物理像素”
//!    （点数 × 屏幕缩放），我们就从系统图标最大的那一档（1024×1024）一次性缩到恰好这个尺寸。
//!    固定渲染 256 像素再让 GPU 放大 / 缩小，必然发虚。
//! 2. **高质量重采样**：把 `NSImage` 画进一个位图上下文，插值质量设为 `High`（Lanczos 级别），
//!    比 GPU 的双线性缩放锐利得多。
//! 3. **像素对齐**：图层的位置与尺寸在 `grid` 里会吸附到整数像素，1:1 显示时不再被二次插值。
//!
//! 为什么缓存 `CGImage` 而不是 `NSImage`：`layer.contents` 接受 `CGImage`，GPU 能直接上传纹理，
//! 省去每次绘制时挑选 representation 的开销。

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr;
use std::rc::Rc;

use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSBitmapImageRep, NSCalibratedRGBColorSpace, NSCompositingOperation, NSGraphicsContext, NSImage, NSImageInterpolation,
    NSWorkspace,
};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// 像素边长的上限：系统图标最大只有 1024，再大没有意义。
const MAX_PIXELS: usize = 1024;
/// 缓存条目上限：日常使用（主网格 + 缩略图 + 文件夹）约几百张，远低于此值。
const MAX_CACHED_IMAGES: usize = 1200;

#[derive(Default)]
pub struct IconCache {
    images: RefCell<HashMap<(String, usize), Retained<CGImage>>>,
}

impl IconCache {
    pub fn shared() -> Rc<Self> {
        Rc::new(Self::default())
    }

    /// 取得应用图标，`pixels` 是它在屏幕上占的物理像素边长。缓存未命中时同步渲染（单个约数毫秒）。
    pub fn image_for(&self, app_path: &str, pixels: usize) -> Option<Retained<CGImage>> {
        let pixels = pixels.clamp(16, MAX_PIXELS);
        let key = (app_path.to_owned(), pixels);
        if let Some(hit) = self.images.borrow().get(&key) {
            return Some(hit.clone());
        }
        let image = Self::render(app_path, pixels)?;
        let mut images = self.images.borrow_mut();
        // 反复调整图标大小会不断产生新尺寸的位图；超过上限就整体清空，需要时再按需重绘。
        // 已经贴在图层上的位图由图层自己持有，不受影响。
        if images.len() >= MAX_CACHED_IMAGES {
            images.clear();
        }
        images.insert(key, image.clone());
        Some(image)
    }

    /// 向系统要图标，再用高质量插值栅格化成 `pixels × pixels` 的位图。
    fn render(app_path: &str, pixels: usize) -> Option<Retained<CGImage>> {
        let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(app_path));
        let bitmap = new_bitmap(pixels)?;
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)?;

        let side = pixels as f64;
        let destination = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(side, side));
        let whole_image = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));

        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        context.setImageInterpolation(NSImageInterpolation::High);
        draw(&icon, destination, whole_image);
        context.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();

        bitmap.CGImage()
    }
}

/// 空白的 RGBA 位图，1 像素 = 1 点（所以后面可以直接用像素数当作绘制坐标）。
fn new_bitmap(pixels: usize) -> Option<Retained<NSBitmapImageRep>> {
    let side = pixels as isize;
    // SAFETY: `planes` 传空指针表示由 AppKit 自己分配像素内存；其余参数都是合法的 8 位 RGBA 配置。
    unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            ptr::null_mut(),
            side,
            side,
            8,
            4,
            true,
            false,
            NSCalibratedRGBColorSpace,
            0,
            0,
        )
    }
}

/// `from` 为全 0 的矩形表示“取整张图”。
fn draw(icon: &NSImage, destination: NSRect, from: NSRect) {
    icon.drawInRect_fromRect_operation_fraction(destination, from, NSCompositingOperation::SourceOver, 1.0);
}
