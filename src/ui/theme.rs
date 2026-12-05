//! 主题与全局样式：浅色 / 深色两套调色板。
//! 设计原则：实色、无阴影、细边框、小圆角；所有颜色只从 `Palette` 取。

use eframe::egui::{self, Color32, FontId, Rounding, Shadow, Stroke, TextStyle, Visuals};

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// 统一的尺寸规格
pub mod size {
    /// 页签栏高度
    pub const TAB_H: f32 = 46.0;
    /// 状态栏高度
    pub const STATUS_H: f32 = 28.0;
    /// 内容区左右 / 上下留白
    pub const PAD_X: f32 = 20.0;
    pub const PAD_Y: f32 = 14.0;
    /// 列表行高
    pub const ROW_H: f32 = 36.0;
    /// 正文 / 辅助文字字号
    pub const TEXT: f32 = 13.0;
    pub const TEXT_S: f32 = 12.0;
    pub const TEXT_XS: f32 = 11.5;
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    /// 弹出层（确认卡片、菜单）底色
    pub bg: Color32,
    /// 页面表面
    pub surface: Color32,
    /// 次级表面：表头、芯片、悬停
    pub surface2: Color32,
    /// 悬停 / 按下
    pub surface3: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub text_faint: Color32,
    /// 品牌色
    pub accent: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub ok: Color32,
    pub ok_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub warn: Color32,
    /// 仅用于弹出层
    pub shadow: Shadow,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            dark: true,
            bg: rgb(30, 31, 34),
            surface: rgb(36, 38, 41),
            surface2: rgb(46, 49, 53),
            surface3: rgb(56, 60, 65),
            border: rgb(52, 55, 60),
            border_strong: rgb(78, 83, 90),
            text: rgb(228, 230, 233),
            text_muted: rgb(162, 168, 176),
            text_faint: rgb(112, 118, 127),
            accent: rgb(92, 151, 238),
            accent_soft: rgb(31, 49, 73),
            on_accent: rgb(255, 255, 255),
            ok: rgb(69, 192, 122),
            ok_soft: rgb(22, 54, 38),
            danger: rgb(240, 106, 99),
            danger_soft: rgb(67, 35, 32),
            warn: rgb(227, 160, 60),
            shadow: Shadow::NONE,
        }
    } else {
        Palette {
            dark: false,
            bg: rgb(244, 245, 247),
            surface: rgb(255, 255, 255),
            surface2: rgb(243, 244, 246),
            surface3: rgb(233, 236, 240),
            border: rgb(223, 227, 232),
            border_strong: rgb(201, 207, 214),
            text: rgb(34, 36, 40),
            text_muted: rgb(95, 102, 112),
            text_faint: rgb(154, 161, 170),
            accent: rgb(45, 108, 200),
            accent_soft: rgb(233, 241, 252),
            on_accent: rgb(255, 255, 255),
            ok: rgb(46, 158, 91),
            ok_soft: rgb(230, 245, 236),
            danger: rgb(213, 69, 63),
            danger_soft: rgb(251, 234, 234),
            warn: rgb(201, 124, 18),
            shadow: Shadow {
                offset: [0.0, 2.0].into(),
                blur: 12.0,
                spread: 0.0,
                color: Color32::from_black_alpha(28),
            },
        }
    }
}

/// 把调色板写进 egui 的 Style / Visuals。主题切换时重新调用。
///
/// 注意：egui 0.29 起 Style 分 dark / light 两套，并把「当前生效样式」交给
/// `Options::theme_preference` 选择。只调用 `set_style` 的话，一旦系统主题变化
/// （或首帧探测到系统主题），egui 会切回内置的 light/dark 默认样式，自绘的控件
/// 底色（输入框、下拉框、滚动条）就会变成白底 —— 所以这里先把偏好钉死成显式
/// 主题，再写入样式。
pub fn apply(ctx: &egui::Context, p: &Palette) {
    ctx.set_theme(if p.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });

    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(TextStyle::Small, FontId::proportional(11.5));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(13.0));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(13.0));
    style.text_styles.insert(TextStyle::Heading, FontId::proportional(16.0));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.0));
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 5.0);
    style.spacing.interact_size = egui::vec2(36.0, 26.0);
    style.spacing.text_edit_width = 260.0;
    style.spacing.combo_width = 120.0;
    style.spacing.slider_width = 180.0;
    style.spacing.indent = 16.0;
    style.spacing.scroll.bar_width = 8.0;
    style.spacing.scroll.handle_min_length = 24.0;
    style.spacing.scroll.floating = true;
    style.spacing.scroll.bar_inner_margin = 2.0;
    style.spacing.scroll.bar_outer_margin = 0.0;
    style.animation_time = 0.08;
    style.visuals = visuals(p);
    ctx.set_style(style);
}

fn visuals(p: &Palette) -> Visuals {
    let mut v = if p.dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.override_text_color = Some(p.text);
    v.panel_fill = p.surface;
    v.window_fill = p.surface;
    v.window_stroke = Stroke::new(1.0_f32, p.border_strong);
    v.window_rounding = Rounding::same(8.0);
    v.window_shadow = p.shadow;
    v.popup_shadow = p.shadow;
    v.menu_rounding = Rounding::same(6.0);
    v.faint_bg_color = p.surface2;
    v.extreme_bg_color = p.surface2;
    v.code_bg_color = p.surface2;
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.danger;
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0_f32, p.accent);
    v.text_cursor.stroke = Stroke::new(2.0_f32, p.accent);
    v.window_highlight_topmost = false;
    v.striped = false;
    v.collapsing_header_frame = false;
    v.indent_has_left_vline = false;

    let r = Rounding::same(4.0);
    let mut w = v.widgets;

    // 非交互（分隔线、进度条底、滚动条滑块）
    w.noninteractive.bg_fill = p.surface;
    w.noninteractive.weak_bg_fill = p.surface2;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.border_strong);
    w.noninteractive.rounding = r;

    // 输入框等
    w.inactive.bg_fill = p.surface;
    w.inactive.weak_bg_fill = p.surface2;
    w.inactive.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    w.inactive.fg_stroke = Stroke::new(1.0_f32, p.text);
    w.inactive.rounding = r;

    w.hovered.bg_fill = p.surface;
    w.hovered.weak_bg_fill = p.surface3;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    w.hovered.fg_stroke = Stroke::new(1.5_f32, p.text);
    w.hovered.rounding = r;

    w.active.bg_fill = p.surface3;
    w.active.weak_bg_fill = p.surface3;
    w.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    w.active.fg_stroke = Stroke::new(1.5_f32, p.accent);
    w.active.rounding = r;

    v.widgets = w;
    v
}
