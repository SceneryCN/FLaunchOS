//! 一个图标“瓦片”的图层结构：
//!
//! ```text
//! root (单元格大小，position 就是格子中心)
//! ├── icon   应用图标；文件夹则是半透明的圆角底板
//! │   └── previews  （仅文件夹）最多 9 个缩略图标
//! └── label  文字标签
//! ```
//!
//! 全部使用 CALayer 而非 NSView：几百个图标时图层更轻，动画也由 GPU 合成，不占主线程。

use objc2::rc::Retained;
use objc2_core_foundation::CFType;
use objc2_app_kit::NSFont;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::{CALayer, CATextLayer, kCAFilterTrilinear};

use super::entry::{EntryKind, GridEntry};
use super::geometry::GridGeometry;
use crate::ui::icons::IconCache;
use crate::ui::layer_kit::{self, gray, ns_string, scale_transform, vertical_sheen, with_animation, without_animation};

/// 文件夹底板平时的底色亮度；成为合并目标时整体提亮，代替“再套一圈边框”。
const FOLDER_FILL_ALPHA: f64 = 0.20;
const FOLDER_FILL_ALPHA_ACTIVE: f64 = 0.36;

pub struct Tile {
    pub root: Retained<CALayer>,
    /// 这个瓦片对应的内容；数据没变时 `GridState` 直接复用整块图层，不必重建。
    entry: GridEntry,
    icon: Retained<CALayer>,
    /// 作为合并目标时在图标身后亮起的圆角底板（只用于应用；文件夹改为自身提亮），平时完全透明。
    merge_plate: Retained<CALayer>,
    /// 文件夹预览：`(图层, 对应应用路径)`，图标加载后才填充内容。
    previews: Vec<(Retained<CALayer>, String)>,
    icon_path: Option<String>,
    icon_loaded: bool,
    /// 图标 / 文件夹里缩略图在屏幕上占的物理像素边长，用来按需渲染最清晰的位图。
    icon_pixels: usize,
    preview_pixels: usize,
    /// 屏幕缩放（2 = Retina），位置吸附到整数像素时用。
    scale: f64,
}

impl Tile {
    pub fn build(entry: &GridEntry, geometry: &GridGeometry, scale: f64) -> Self {
        // 尺寸取偶数点：图标在格子里水平居中时，左边距恰好是整数点，不会落在半个像素上。
        let (cell_width, cell_height) = (even(geometry.cell_width), even(geometry.cell_height));
        let root = CALayer::new();
        root.setBounds(rect(0.0, 0.0, cell_width, cell_height));

        // 图标 + 间距 + 文字 作为整体，在单元格里垂直居中。
        let icon_size = geometry.icon_size;
        let block_height = icon_size + geometry.label_gap + geometry.label_height;
        let block_bottom = snap((cell_height - block_height) / 2.0, scale);

        let icon = CALayer::new();
        icon.setFrame(rect(
            (cell_width - icon_size) / 2.0,
            block_bottom + geometry.label_height + geometry.label_gap,
            icon_size,
            icon_size,
        ));
        icon.setContentsScale(scale);
        sharpen(&icon);

        let mut previews = Vec::new();
        let mut icon_path = None;
        match entry.kind {
            EntryKind::App => icon_path = entry.icon_paths.first().cloned(),
            EntryKind::Folder => previews = style_as_folder(&icon, &entry.icon_paths, icon_size, scale),
            EntryKind::Add => style_as_add_button(&icon, icon_size),
        }
        let icon_pixels = (icon_size * scale).round() as usize;
        let preview_pixels = (preview_size(icon_size) * scale).round() as usize;

        let merge_plate = make_merge_plate(&icon.frame(), icon_size);
        root.addSublayer(&merge_plate);
        root.addSublayer(&icon);
        if geometry.label_height > 0.0 {
            root.addSublayer(&make_label(&entry.title, geometry, block_bottom, scale));
        }
        Self { root, entry: entry.clone(), icon, merge_plate, previews, icon_path, icon_loaded: false, icon_pixels, preview_pixels, scale }
    }

    /// 这块瓦片是否已经完整呈现了 `entry`（标题、图标、种类都相同）。
    pub fn shows(&self, entry: &GridEntry) -> bool {
        &self.entry == entry
    }

    pub fn key(&self) -> &str {
        &self.entry.key
    }

    /// 复用旧瓦片前清掉上一次交互留下的缩放、高亮和残留动画。
    pub fn reset_appearance(&self) {
        without_animation(|| {
            self.root.removeAllAnimations();
            self.root.setTransform(scale_transform(1.0));
            self.root.setOpacity(1.0);
            self.root.setZPosition(0.0);
            self.apply_merge_highlight(false);
        });
    }

    /// 把图标图片贴上去。可重复调用，已经加载过就什么也不做。
    pub fn ensure_icons(&mut self, cache: &IconCache) {
        if self.icon_loaded {
            return;
        }
        self.icon_loaded = true;

        if let Some(image) = self.icon_path.as_deref().and_then(|path| cache.image_for(path, self.icon_pixels)) {
            layer_kit::set_image(&self.icon, &image);
        }
        for (layer, path) in &self.previews {
            if let Some(image) = cache.image_for(path, self.preview_pixels) {
                layer_kit::set_image(layer, &image);
            }
        }
    }

    /// 合并目标的高亮淡入 / 淡出。
    pub fn set_merge_plate_visible(&self, visible: bool) {
        with_animation(0.2, || self.apply_merge_highlight(visible));
    }

    /// 应用文件夹：整体提亮底板，不叠加第二圈边框；应用：身后亮起一块无边框的圆角底板。
    fn apply_merge_highlight(&self, on: bool) {
        if self.entry.kind == EntryKind::Folder {
            let alpha = if on { FOLDER_FILL_ALPHA_ACTIVE } else { FOLDER_FILL_ALPHA };
            self.icon.setBackgroundColor(Some(&gray(1.0, alpha)));
            return;
        }
        let (opacity, scale) = if on { (1.0, 1.0) } else { (0.0, 0.88) };
        self.merge_plate.setOpacity(opacity as f32);
        self.merge_plate.setTransform(scale_transform(scale));
    }

    /// 把格子中心设为 `(x, y)`，并吸附到整数像素：静止时图标与屏幕像素 1:1 对齐，边缘不会被插值抹糊。
    pub fn set_center(&self, (x, y): (f64, f64)) {
        self.root.setPosition(NSPoint::new(snap(x, self.scale), snap(y, self.scale)));
    }
}

/// 合并底板：比图标略大一圈的半透明圆角方块（无描边，避免和文件夹自带边框叠成两层），透明度 0 时不可见。
fn make_merge_plate(icon_frame: &NSRect, icon_size: f64) -> Retained<CALayer> {
    let grow = icon_size * 0.14;
    let plate = CALayer::new();
    plate.setFrame(rect(
        icon_frame.origin.x - grow,
        icon_frame.origin.y - grow,
        icon_size + 2.0 * grow,
        icon_size + 2.0 * grow,
    ));
    plate.setCornerRadius((icon_size + 2.0 * grow) * 0.24);
    plate.setBackgroundColor(Some(&gray(1.0, 0.22)));
    plate.setOpacity(0.0);
    plate.setTransform(scale_transform(0.88));
    plate
}

/// 文件夹里单个缩略图标的边长（点）。
fn preview_size(icon_size: f64) -> f64 {
    let padding = icon_size * 0.12;
    (icon_size - 2.0 * padding) / 3.0 * 0.86
}

/// 吸附到最近的物理像素（`scale` 为每点的像素数）。
fn snap(value: f64, scale: f64) -> f64 {
    (value * scale).round() / scale
}

/// 向下取最近的偶数（至少 2）。
fn even(value: f64) -> f64 {
    ((value / 2.0).floor() * 2.0).max(2.0)
}

/// 图标缩放时（悬停放大、翻页缩小）用三线性过滤，缩小不产生锯齿，放大依然平滑。
fn sharpen(layer: &CALayer) {
    // SAFETY: `kCAFilterTrilinear` 是系统提供的过滤器名称常量。
    unsafe {
        layer.setMinificationFilter(kCAFilterTrilinear);
        layer.setMagnificationFilter(kCAFilterTrilinear);
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

/// 文字标签：白色、居中、过长在末尾省略，带轻微阴影保证在任何壁纸上都清晰。
fn make_label(title: &str, geometry: &GridGeometry, bottom: f64, scale: f64) -> Retained<CATextLayer> {
    let label = CATextLayer::new();
    label.setFrame(rect(4.0, bottom, geometry.cell_width - 8.0, geometry.label_height));
    label.setContentsScale(scale);
    label.setFontSize(13.0);
    label.setAlignmentMode(&ns_string("center"));
    label.setTruncationMode(&ns_string("end"));
    label.setForegroundColor(Some(&gray(1.0, 0.96)));
    label.setShadowColor(Some(&gray(0.0, 1.0)));
    label.setShadowOpacity(0.45);
    label.setShadowRadius(2.0);
    label.setShadowOffset(NSSize::new(0.0, -1.0));

    let font = NSFont::systemFontOfSize(13.0);
    // SAFETY: `CATextLayer.font` 官方支持直接传入 NSFont / CTFont；
    // NSFont 与 CTFontRef 免费桥接，所以按 CFType 传递是合法的。
    unsafe {
        label.setFont(Some(&*(Retained::as_ptr(&font) as *const CFType)));
        label.setString(Some(&ns_string(title)));
    }
    label
}

/// “＋ 添加”按钮外观：和文件夹同款的半透明圆角底板，中间一个白色加号。
fn style_as_add_button(base: &CALayer, icon_size: f64) {
    base.setCornerRadius(icon_size * 0.225);
    base.setBackgroundColor(Some(&gray(1.0, 0.14)));
    base.setBorderWidth(1.5);
    base.setBorderColor(Some(&gray(1.0, 0.42)));

    let (length, thickness) = (icon_size * 0.36, icon_size * 0.06);
    let center = icon_size / 2.0;
    for (width, height) in [(length, thickness), (thickness, length)] {
        let bar = CALayer::new();
        bar.setFrame(rect(center - width / 2.0, center - height / 2.0, width, height));
        bar.setCornerRadius(thickness / 2.0);
        bar.setBackgroundColor(Some(&gray(1.0, 0.85)));
        base.addSublayer(&bar);
    }
}

/// 把图标层做成“文件夹”外观：磨砂底板 + 顶部高光 + 细描边 + 3x3 缩略图标。
///
/// 光泽感来自一层自上而下的渐变：顶部偏亮（模拟玻璃反光）、底部略暗（模拟厚度），
/// 描边只保留极细的一圈，让质感由渐变而不是“加了个框”提供。
fn style_as_folder(base: &CALayer, app_paths: &[String], icon_size: f64, scale: f64) -> Vec<(Retained<CALayer>, String)> {
    let radius = icon_size * 0.225;
    base.setCornerRadius(radius);
    base.setBackgroundColor(Some(&gray(1.0, FOLDER_FILL_ALPHA)));
    base.setBorderWidth(0.5);
    base.setBorderColor(Some(&gray(1.0, 0.22)));

    let sheen = vertical_sheen(&[(1.0, 0.34), (1.0, 0.08), (1.0, 0.0), (0.0, 0.10)]);
    sheen.setFrame(rect(0.0, 0.0, icon_size, icon_size));
    sheen.setCornerRadius(radius);
    base.addSublayer(&sheen);

    let padding = icon_size * 0.12;
    let cell = (icon_size - 2.0 * padding) / 3.0;
    let mini = preview_size(icon_size);

    app_paths
        .iter()
        .take(9)
        .enumerate()
        .map(|(index, path)| {
            let (row, col) = (index / 3, index % 3);
            let layer = CALayer::new();
            layer.setContentsScale(scale);
            sharpen(&layer);
            // 行从上往下数，而图层 y 轴向上，所以要用 2 - row 翻转。
            let x = padding + col as f64 * cell + (cell - mini) / 2.0;
            let y = padding + (2 - row) as f64 * cell + (cell - mini) / 2.0;
            layer.setFrame(rect(x, y, mini, mini));
            base.addSublayer(&layer);
            (layer, path.clone())
        })
        .collect()
}
