//! Core Animation 的小工具集合：把重复出现的“不安全 / 啰嗦”写法收拢到一处，
//! 让上层代码读起来像在描述界面，而不是在调用 FFI。

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_graphics::{CGColor, CGImage};
use objc2_core_foundation::CFRetained;
use objc2_foundation::{NSArray, NSNumber, NSPoint, NSString};
use objc2_quartz_core::{
    CABasicAnimation, CACurrentMediaTime, CAGradientLayer, CAKeyframeAnimation, CALayer, CAMediaTiming,
    CAMediaTimingFunction, CASpringAnimation, CATransaction, CATransform3D, kCAFillModeBackwards,
};

/// 灰度颜色，`alpha` 控制透明度。覆盖层、边框、阴影几乎都是白/黑加透明度。
pub fn gray(level: f64, alpha: f64) -> CFRetained<CGColor> {
    CGColor::new_generic_gray(level, alpha)
}

/// 把 `CGImage` 设为图层内容。
pub fn set_image(layer: &CALayer, image: &CGImage) {
    // SAFETY: `CGImage` 与 Objective-C 对象免费桥接（toll-free bridged），
    // `CALayer.contents` 官方就接受 `CGImageRef`，所以这个指针转换是安全的。
    unsafe {
        let object = &*(image as *const CGImage as *const AnyObject);
        layer.setContents(Some(object));
    }
}

/// 执行 `body`，期间对图层属性的修改立即生效、没有隐式动画。
/// 拖动跟手、窗口尺寸变化这类场景必须关闭隐式动画，否则图层会“拖泥带水”。
pub fn without_animation(body: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    body();
    CATransaction::commit();
}

/// 执行 `body`，期间对图层属性的修改以 `duration` 秒的缓出动画过渡。
pub fn with_animation(duration: f64, body: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setAnimationDuration(duration);
    // 贝塞尔控制点 (0.2, 0.8, 0.2, 1.0)：起步快、收尾柔和，接近 iOS 的翻页手感。
    let easing = CAMediaTimingFunction::functionWithControlPoints(0.2, 0.8, 0.2, 1.0);
    CATransaction::setAnimationTimingFunction(Some(&easing));
    body();
    CATransaction::commit();
}

/// 以图层中心为锚点的等比缩放（图层默认锚点就是中心）。
pub fn scale_transform(factor: f64) -> CATransform3D {
    CATransform3D {
        m11: factor, m12: 0.0, m13: 0.0, m14: 0.0,
        m21: 0.0, m22: factor, m23: 0.0, m24: 0.0,
        m31: 0.0, m32: 0.0, m33: 1.0, m34: 0.0,
        m41: 0.0, m42: 0.0, m43: 0.0, m44: 1.0,
    }
}

/// 给图层的某个可动画属性添加一次性的显式动画（如 `"transform.scale"`、`"opacity"`）。
/// 动画结束后属性会自动回到模型值，所以适合“进场”“点击反馈”这类瞬时效果。
pub fn animate_once(layer: &CALayer, key_path: &str, from: f64, to: f64, duration: f64) {
    let animation = CABasicAnimation::animationWithKeyPath(Some(&ns_string(key_path)));
    let (from, to) = (NSNumber::numberWithDouble(from), NSNumber::numberWithDouble(to));
    let (from_object, to_object): (&AnyObject, &AnyObject) = (&from, &to);
    // SAFETY: `NSNumber` 是 CABasicAnimation 官方支持的标量取值类型。
    unsafe {
        animation.setFromValue(Some(from_object));
        animation.setToValue(Some(to_object));
    }
    animation.setDuration(duration);
    animation.setTimingFunction(Some(&CAMediaTimingFunction::functionWithControlPoints(0.2, 0.8, 0.2, 1.0)));
    layer.addAnimation_forKey(&animation, Some(&ns_string(key_path)));
}

/// 弹簧参数。质量固定为 1，刚度越大越“硬”，阻尼越小越“弹”。
/// 阻尼比 ζ = damping / (2·√stiffness)：<1 会有轻微回弹，=1 刚好不回弹。
#[derive(Clone, Copy)]
pub struct Spring {
    pub stiffness: f64,
    pub damping: f64,
}

/// 翻页：ζ≈0.85，到位时有一点点回弹，像真实的纸张被拨过去。
pub const SPRING_PAGE: Spring = Spring { stiffness: 190.0, damping: 23.5 };
/// 翻页时每个图标额外的“拖尾”：更软，所以会比页面慢半拍到位。
pub const SPRING_TRAIL: Spring = Spring { stiffness: 150.0, damping: 17.0 };
/// 弹窗出现：略快、回弹更明显一点。
pub const SPRING_PANEL: Spring = Spring { stiffness: 320.0, damping: 25.0 };

/// 果冻 Tab：ζ≈0.45，明显回弹，晃两下才停。
pub const SPRING_JELLY: Spring = Spring { stiffness: 280.0, damping: 15.0 };

/// 给图层添加一次弹簧动画（显式动画，不依赖隐式动画是否启用）。
///
/// - `additive`：为 true 时 `from → to` 是叠加在模型值上的偏移，适合“图标相对页面再晃一下”；
///   为 false 时是绝对值，动画结束后图层停在模型值（调用方应先把模型值设为 `to`）。
/// - `delay`：延迟开始的秒数；延迟期间图层停留在 `from`（fillMode = backwards）。
pub fn animate_spring(layer: &CALayer, key_path: &str, from: f64, to: f64, delay: f64, additive: bool, spring: Spring) {
    let animation = CASpringAnimation::animationWithKeyPath(Some(&ns_string(key_path)));
    let (from, to) = (NSNumber::numberWithDouble(from), NSNumber::numberWithDouble(to));
    let (from_object, to_object): (&AnyObject, &AnyObject) = (&from, &to);
    // SAFETY: `NSNumber` 是 CABasicAnimation 官方支持的标量取值类型；`kCAFillModeBackwards` 是系统常量。
    unsafe {
        animation.setFromValue(Some(from_object));
        animation.setToValue(Some(to_object));
        animation.setFillMode(kCAFillModeBackwards);
    }
    animation.setMass(1.0);
    animation.setStiffness(spring.stiffness);
    animation.setDamping(spring.damping);
    animation.setAdditive(additive);
    animation.setDuration(animation.settlingDuration());
    if delay > 0.0 {
        animation.setBeginTime(CACurrentMediaTime() + delay);
    }
    // key 带上 key_path：同一属性的新动画替换旧动画，不同属性互不影响。
    layer.addAnimation_forKey(&animation, Some(&ns_string(&format!("spring.{key_path}"))));
}

/// 构造一块自上而下的光泽渐变层（`stops` 是从上到下的灰度与透明度）。
pub fn vertical_sheen(stops: &[(f64, f64)]) -> Retained<CAGradientLayer> {
    let gradient = CAGradientLayer::new();
    let colors: Vec<CFRetained<CGColor>> = stops.iter().map(|&(level, alpha)| gray(level, alpha)).collect();
    let refs: Vec<&AnyObject> = colors
        .iter()
        .map(|c| {
            // SAFETY: `CGColor` 与 Objective-C 对象免费桥接，`CAGradientLayer.colors` 官方接受 `CGColorRef` 数组。
            unsafe { &*(CFRetained::as_ptr(c).as_ptr() as *const AnyObject) }
        })
        .collect();
    let array = NSArray::from_slice(&refs);
    // SAFETY: 数组元素全部是有效的 CGColorRef。
    unsafe { gradient.setColors(Some(&array)) };
    // Core Animation 在 macOS 上坐标系 y 向上，(0.5, 1) 是顶部，(0.5, 0) 是底部。
    gradient.setStartPoint(NSPoint::new(0.5, 1.0));
    gradient.setEndPoint(NSPoint::new(0.5, 0.0));
    gradient
}

/// 关键帧动画（用于果冻 Tab 切换时的拉伸-压缩回弹）。
pub fn animate_keyframes(layer: &CALayer, key_path: &str, values: &[f64], duration: f64) {
    let animation = CAKeyframeAnimation::animationWithKeyPath(Some(&ns_string(key_path)));
    let numbers: Vec<Retained<NSNumber>> = values.iter().map(|&v| NSNumber::numberWithDouble(v)).collect();
    let refs: Vec<&AnyObject> = numbers.iter().map(|n| -> &AnyObject { n }).collect();
    let array = NSArray::from_slice(&refs);
    // SAFETY: `NSNumber` 是 CAKeyframeAnimation 官方支持的标量数组元素类型。
    unsafe { animation.setValues(Some(&array)) };
    animation.setDuration(duration);
    animation.setTimingFunction(Some(&CAMediaTimingFunction::functionWithControlPoints(0.25, 0.9, 0.3, 1.0)));
    layer.addAnimation_forKey(&animation, Some(&ns_string(&format!("kf.{key_path}"))));
}

pub fn ns_string(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}
