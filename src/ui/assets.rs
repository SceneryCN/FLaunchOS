//! 编译进二进制的图片资源。
//!
//! `icon/logo.png` 是应用图标的原图（1254×1254，约 1.8 MB），不适合直接嵌入；
//! 这里嵌入由原图缩小的品牌图 `brand.png`（192×192，按显示点数 × 4 准备，在 2x 屏幕上整数倍降采样，边缘清晰）。
//!
//! 应用的 `.icns` 由 `scripts/bundle.sh` 从原图生成。

use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2_app_kit::NSImage;
use objc2_foundation::{NSData, NSSize};

const BRAND_PNG: &[u8] = include_bytes!("icon/brand.png");

/// 品牌图标，`points` 是显示尺寸（点）。
pub fn logo_image(points: f64) -> Option<Retained<NSImage>> {
    image_from(BRAND_PNG, points)
}

fn image_from(png: &[u8], points: f64) -> Option<Retained<NSImage>> {
    let data = NSData::with_bytes(png);
    let image = NSImage::initWithData(NSImage::alloc(), &data)?;
    image.setSize(NSSize::new(points, points));
    Some(image)
}
