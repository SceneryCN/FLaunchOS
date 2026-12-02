//! 设置面板各个 Tab 的表单内容。
//!
//! 每个 Tab 是一个独立的 `Form`，生成各自的文档视图，面板切换 Tab 时只是换掉滚动区的文档。
//! 这样分组一目了然，也避免一个超长列表把所有设置混在一起。

use std::cell::RefCell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2_app_kit::{NSControlStateValueOff, NSControlStateValueOn, NSSwitch, NSTextField, NSView};
use objc2_foundation::{MainThreadMarker, NSString};

use super::action_target::ActionTarget;
use super::form::Form;
use super::settings_panel::{SettingsAction, SettingsPanelParams, ToggleState};
use crate::settings::{
    COLUMNS_RANGE, DIM_RANGE, EDGE_DELAY_RANGE, HotkeyPreset, ICON_SCALE_RANGE, ROWS_RANGE, Settings,
};

/// Tab 标题，顺序与 [`build_tabs`] 返回的文档一一对应。
pub const TAB_TITLES: [&str; 5] = ["通用", "布局", "外观", "手势", "管理"];

/// 一次构建的产物：每个 Tab 的文档视图 + 需要保持存活的 target。
pub struct TabDocuments {
    pub documents: Vec<Retained<NSView>>,
    pub targets: Vec<Retained<ActionTarget>>,
}

/// 构建所有 Tab。`viewport_height` 是滚动区可见高度，内容较短的 Tab 会被撑到这个高度，
/// 保证内容贴着顶部排列而不是沉在底部。
pub fn build_tabs(
    mtm: MainThreadMarker,
    params: &SettingsPanelParams,
    shared: &Rc<RefCell<Settings>>,
    status: &Retained<NSTextField>,
    width: f64,
    viewport_height: f64,
) -> TabDocuments {
    let ctx = TabContext { params, shared, status };
    let forms = [
        general_tab(mtm, &ctx),
        layout_tab(mtm, &ctx),
        appearance_tab(mtm, &ctx),
        gesture_tab(mtm, &ctx),
        management_tab(mtm, &ctx),
    ];

    let mut documents = Vec::new();
    let mut targets = Vec::new();
    for form in forms {
        let (document, form_targets) = form.build(width, viewport_height);
        documents.push(document);
        targets.extend(form_targets);
    }
    TabDocuments { documents, targets }
}

/// 各个 Tab 共用的上下文，以及“改字段 → 通知控制器”的小工具。
struct TabContext<'a> {
    params: &'a SettingsPanelParams,
    shared: &'a Rc<RefCell<Settings>>,
    status: &'a Retained<NSTextField>,
}

impl TabContext<'_> {
    fn settings(&self) -> Settings {
        self.params.settings.clone()
    }

    /// 生成“把数值写进某字段并通知”的闭包。
    fn update(&self, apply: fn(&mut Settings, f64)) -> impl Fn(f64) + 'static {
        let (shared, notify) = (self.shared.clone(), self.params.on_change.clone());
        move |value| {
            apply(&mut shared.borrow_mut(), value);
            notify(shared.borrow().clone().sanitized());
        }
    }

    /// 生成“把开关写进某字段并通知”的闭包。
    fn toggle(&self, apply: fn(&mut Settings, bool)) -> impl Fn(bool) + 'static {
        let (shared, notify) = (self.shared.clone(), self.params.on_change.clone());
        move |value| {
            apply(&mut shared.borrow_mut(), value);
            notify(shared.borrow().clone().sanitized());
        }
    }
}

fn general_tab(mtm: MainThreadMarker, ctx: &TabContext) -> Form {
    let mut form = Form::new(mtm);
    let settings = ctx.settings();
    let params = ctx.params;

    form.header("启动");
    add_system_switch(&mut form, "开机自动启动", "开机自启设置失败", &params.login, &params.on_login_change, ctx.status);
    add_system_switch(&mut form, "固定到程序坞", "程序坞设置失败", &params.dock_pin, &params.on_dock_pin_change, ctx.status);
    if !params.login.available || !params.dock_pin.available {
        ctx.status.setStringValue(&NSString::from_str("开机自启与固定到程序坞仅在打包后的 FLaunchOS.app 中可用（scripts/bundle.sh）"));
    }
    form.switch_row("打开应用后收起启动台", settings.close_after_launch, true, ctx.toggle(|s, v| s.close_after_launch = v));
    form.switch_row("切换到其它应用时收起", settings.close_on_focus_loss, true, ctx.toggle(|s, v| s.close_on_focus_loss = v));

    form.header("快捷键");
    let hotkey_titles: Vec<&str> = HotkeyPreset::ALL.iter().map(|preset| preset.label()).collect();
    for (label, current, is_primary) in [
        ("呼出快捷键", settings.primary_hotkey, true),
        ("备用快捷键", settings.secondary_hotkey, false),
    ] {
        let (shared, notify) = (ctx.shared.clone(), params.on_change.clone());
        form.popup_row(label, &hotkey_titles, current.index(), move |index| {
            let preset = HotkeyPreset::ALL[index.min(HotkeyPreset::ALL.len() - 1)];
            {
                let mut settings = shared.borrow_mut();
                if is_primary { settings.primary_hotkey = preset } else { settings.secondary_hotkey = preset }
            }
            notify(shared.borrow().clone());
        });
    }
    form
}

fn layout_tab(mtm: MainThreadMarker, ctx: &TabContext) -> Form {
    let mut form = Form::new(mtm);
    let settings = ctx.settings();

    form.header("网格");
    form.stepper_row("每行图标数", (COLUMNS_RANGE.0 as i64, COLUMNS_RANGE.1 as i64), settings.columns as i64, {
        let apply = ctx.update(|s, v| s.columns = v as usize);
        move |value| apply(value as f64)
    });
    form.stepper_row("每页行数", (ROWS_RANGE.0 as i64, ROWS_RANGE.1 as i64), settings.rows as i64, {
        let apply = ctx.update(|s, v| s.rows = v as usize);
        move |value| apply(value as f64)
    });

    form.header("图标");
    // 图标大小会触发整个网格重建：放开鼠标后再应用，拖动过程中不重复渲染。
    form.slider_row("图标大小", ICON_SCALE_RANGE, settings.icon_scale, false, ctx.update(|s, v| s.icon_scale = v));
    form.switch_row("显示图标名称", settings.show_labels, true, ctx.toggle(|s, v| s.show_labels = v));
    form
}

fn appearance_tab(mtm: MainThreadMarker, ctx: &TabContext) -> Form {
    let mut form = Form::new(mtm);
    let settings = ctx.settings();

    form.header("背景");
    // 无需读取壁纸文件：窗口本身透明，系统已把实时桌面透进来；这里只是决定要不要在壁纸上再叠一层模糊。
    let (shared, notify) = (ctx.shared.clone(), ctx.params.on_change.clone());
    form.popup_row(
        "背景模式",
        &["模糊背景", "直接显示桌面"],
        if settings.backdrop_blur { 0 } else { 1 },
        move |index| {
            shared.borrow_mut().backdrop_blur = index == 0;
            notify(shared.borrow().clone());
        },
    );
    // 只改遮罩透明度，开销很小，拖动时实时预览。
    form.slider_row("背景暗度", DIM_RANGE, settings.backdrop_dim, true, ctx.update(|s, v| s.backdrop_dim = v));

    form.header("动效");
    form.switch_row("动画效果", settings.animations, true, ctx.toggle(|s, v| s.animations = v));
    form
}

fn gesture_tab(mtm: MainThreadMarker, ctx: &TabContext) -> Form {
    let mut form = Form::new(mtm);
    let settings = ctx.settings();

    form.header("触控板");
    form.switch_row("双指滑动翻页", settings.swipe_enabled, true, ctx.toggle(|s, v| s.swipe_enabled = v));
    form.slider_row("滑动灵敏度", (0.0, 1.0), settings.swipe_sensitivity, false, ctx.update(|s, v| s.swipe_sensitivity = v));
    form.switch_row("反转滑动方向", settings.invert_swipe, true, ctx.toggle(|s, v| s.invert_swipe = v));
    form.switch_row("双指捏合收起启动台", settings.pinch_to_close, true, ctx.toggle(|s, v| s.pinch_to_close = v));

    form.header("鼠标与反馈");
    form.switch_row("鼠标滚轮翻页", settings.wheel_paging, true, ctx.toggle(|s, v| s.wheel_paging = v));
    form.switch_row("触觉反馈", settings.haptics, true, ctx.toggle(|s, v| s.haptics = v));
    form.slider_row("拖到边缘翻页等待", EDGE_DELAY_RANGE, settings.edge_flip_delay, false, ctx.update(|s, v| s.edge_flip_delay = v));
    form
}

fn management_tab(mtm: MainThreadMarker, ctx: &TabContext) -> Form {
    let mut form = Form::new(mtm);

    form.header("应用管理");
    for (label, button, action) in [
        ("按名称重新排列全部应用", "重新排列", SettingsAction::SortByName),
        ("重新扫描已安装的应用", "扫描", SettingsAction::Rescan),
        (
            &*format!("已隐藏 {} 个应用", ctx.params.hidden_count),
            "全部恢复",
            SettingsAction::RestoreHidden,
        ),
    ] {
        let on_action = ctx.params.on_action.clone();
        form.button_row(label, button, move || on_action(action));
    }

    form.header("应用");
    let on_quit = ctx.params.on_action.clone();
    form.button_row("退出 FLaunchOS（也可按 ⌘Q）", "退出", move || on_quit(SettingsAction::Quit));
    form
}

/// 添加一个系统级开关（开机自启 / 固定到程序坞）：操作失败时把开关拨回原位并显示原因。
fn add_system_switch(
    form: &mut Form,
    label: &str,
    error_prefix: &'static str,
    state: &ToggleState,
    on_change: &Rc<dyn Fn(bool) -> Result<(), String>>,
    status: &Retained<NSTextField>,
) {
    // 开关要到创建之后才存在，而失败回滚的闭包需要它，所以先放一个空槽位，创建后再回填。
    let slot: Rc<RefCell<Option<Retained<NSSwitch>>>> = Rc::new(RefCell::new(None));
    let switch = form.switch_row(label, state.enabled, state.available, {
        let (status, on_change, slot) = (status.clone(), on_change.clone(), slot.clone());
        move |wanted| match on_change(wanted) {
            Ok(()) => status.setStringValue(&NSString::from_str("")),
            Err(reason) => {
                status.setStringValue(&NSString::from_str(&format!("{error_prefix}：{reason}")));
                if let Some(switch) = slot.borrow().as_ref() {
                    switch.setState(if wanted { NSControlStateValueOff } else { NSControlStateValueOn });
                }
            }
        }
    });
    *slot.borrow_mut() = Some(switch);
}
