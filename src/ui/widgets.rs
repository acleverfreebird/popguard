//! 自绘控件：分组、列表行、芯片、开关、胶囊、按钮、空状态。
//! 全部为扁平样式：实色填充、细边框、无阴影。

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Label, Layout, Pos2, Response, RichText, Rounding, Sense,
    Stroke, TextEdit, TextStyle, Ui, Vec2,
};

use super::theme::{size, Palette};

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 线性混合两个颜色
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgb(
        lerp(a.r() as f32, b.r() as f32, t) as u8,
        lerp(a.g() as f32, b.g() as f32, t) as u8,
        lerp(a.b() as f32, b.b() as f32, t) as u8,
    )
}

// ---------- 分组 ----------

/// 横贯可用宽度的 1px 细线
pub fn hairline(ui: &mut Ui, p: &Palette) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, Rounding::ZERO, p.border);
}

/// 分组：标题行（左侧标题 + 右侧可放操作）+ 细线 + 内容。页面由若干分组组成，不套卡片。
pub fn section(
    ui: &mut Ui,
    p: &Palette,
    title: &str,
    right: impl FnOnce(&mut Ui),
    add: impl FnOnce(&mut Ui),
) {
    ui.horizontal(|ui| {
        ui.set_height(28.0);
        ui.add(Label::new(
            RichText::new(title).size(size::TEXT).strong().color(p.text),
        ));
        ui.with_layout(Layout::right_to_left(Align::Center), right);
    });
    hairline(ui, p);
    ui.add_space(10.0);
    add(ui);
}

// ---------- 列表行 ----------

thread_local! {
    /// 最近一次 `row()` 里每个 `cell()` 实际拿到的矩形，供表头精确复用。
    static LAST_CELLS: std::cell::RefCell<Vec<egui::Rect>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 列表行：固定高度、悬停浅灰、底部细线、可选左侧色条。
pub fn row(
    ui: &mut Ui,
    p: &Palette,
    height: f32,
    accent: Option<Color32>,
    add: impl FnOnce(&mut Ui),
) -> Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    LAST_CELLS.with(|c| c.borrow_mut().clear());
    let painter = ui.painter();
    if resp.hovered() {
        painter.rect_filled(rect, Rounding::ZERO, p.surface2);
    }
    painter.rect_filled(
        egui::Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 1.0), rect.max),
        Rounding::ZERO,
        p.border,
    );
    if let Some(c) = accent {
        let bar = egui::Rect::from_min_max(
            Pos2::new(rect.left(), rect.top() + 10.0),
            Pos2::new(rect.left() + 3.0, rect.bottom() - 10.0),
        );
        painter.rect_filled(bar, Rounding::same(1.5), c);
    }
    let builder = egui::UiBuilder::new()
        .max_rect(rect)
        .layout(Layout::left_to_right(Align::Center));
    ui.scope_builder(builder, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_space(10.0);
        add(ui);
    });
    resp
}

/// 固定宽度单元格
pub fn cell(ui: &mut Ui, w: f32, add: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
    LAST_CELLS.with(|c| {
        let mut v = c.borrow_mut();
        if v.len() < 16 {
            v.push(rect);
        }
    });
    let builder = egui::UiBuilder::new()
        .max_rect(rect)
        .layout(Layout::left_to_right(Align::Center));
    ui.scope_builder(builder, add);
}

/// 预留表头条带：返回占位矩形，稍后用 `header_over` 补上文字。
///
/// 表头必须在数据行之后画：egui 在滚动容器里的首次分配拿不到真实可用宽度，
/// 先画的表头会被压成一坨。先占位、后补字，就能直接复用数据行的真实列坐标。
pub fn header_slot(ui: &mut Ui) -> egui::Rect {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w.max(1.0), 26.0), Sense::hover());
    rect
}

/// 按最近一行数据单元格的真实 x 坐标绘制表头文字
pub fn header_over(ui: &mut Ui, p: &Palette, slot: egui::Rect, cols: &[(f32, &str, bool)]) {
    let font = FontId::proportional(size::TEXT_S);
    let cells: Vec<egui::Rect> = LAST_CELLS.with(|c| c.borrow().clone());
    if cells.is_empty() {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(
        egui::Rect::from_min_max(slot.min, Pos2::new(slot.right(), slot.bottom() - 1.0)),
        Rounding::ZERO,
        p.surface2,
    );
    painter.rect_filled(
        egui::Rect::from_min_max(Pos2::new(slot.left(), slot.bottom() - 1.0), slot.max),
        Rounding::ZERO,
        p.border,
    );
    for (i, (_, text, centered)) in cols.iter().enumerate() {
        if text.is_empty() {
            continue;
        }
        let Some(cell) = cells.get(i) else { continue };
        let (pos, align) = if *centered {
            (Pos2::new(cell.center().x, slot.center().y), Align2::CENTER_CENTER)
        } else {
            (Pos2::new(cell.left() + 2.0, slot.center().y), Align2::LEFT_CENTER)
        };
        painter.text(pos, align, *text, font.clone(), p.text_muted);
    }
}

// ---------- 小控件 ----------

/// 胶囊标签（纯展示）
pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(size::TEXT_XS), fg);
    let pad = Vec2::new(6.0, 2.0);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + 2.0 * pad, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::same(3.0), bg);
    painter.galley(rect.min + pad, galley, fg);
    resp
}

/// 可切换的小按钮（互斥时一组）
pub fn chip(ui: &mut Ui, p: &Palette, selected: bool, text: &str) -> Response {
    let fg = if selected { p.accent } else { p.text_muted };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(size::TEXT_S), fg);
    let pad = Vec2::new(9.0, 3.0);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + 2.0 * pad, Sense::click());
    let hover = resp.hovered();
    let bg = if selected {
        p.accent_soft
    } else if hover {
        p.surface2
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if selected {
        Stroke::new(1.0_f32, p.accent)
    } else {
        Stroke::new(1.0_f32, p.border_strong)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, Rounding::same(3.0), bg);
    painter.rect_stroke(rect, Rounding::same(3.0), stroke);
    painter.galley(rect.min + pad, galley, fg);
    resp
}

/// iOS 风格开关，带动画
pub fn switch(ui: &mut Ui, p: &Palette, on: &mut bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0, 20.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let r = rect.shrink(1.0);
    let bg = mix(p.border_strong, p.accent, t);
    let painter = ui.painter();
    painter.rect_filled(r, Rounding::same(r.height() / 2.0), bg);
    let rad = r.height() / 2.0 - 2.5;
    let x = lerp(r.left() + 2.5 + rad, r.right() - 2.5 - rad, t);
    let c = Pos2::new(x, r.center().y);
    painter.circle_filled(c + Vec2::new(0.0, 0.5), rad, Color32::from_black_alpha(30));
    painter.circle_filled(c, rad, Color32::WHITE);
    resp
}

/// 小方形图标按钮（"×" "▲" "▼"）
pub fn icon_btn(ui: &mut Ui, p: &Palette, glyph: &str, hover_color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::click());
    let hover = resp.hovered();
    if hover {
        ui.painter().rect_filled(rect, Rounding::same(3.0), p.surface3);
    }
    let color = if hover { hover_color } else { p.text_faint };
    let g = ui
        .painter()
        .layout_no_wrap(glyph.to_owned(), FontId::proportional(12.0), color);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, color);
    resp
}

/// 无边框文字按钮（表格操作用）
pub fn text_btn(ui: &mut Ui, p: &Palette, text: &str, color: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(size::TEXT_S), color);
    let pad = Vec2::new(8.0, 4.0);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + 2.0 * pad, Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, Rounding::same(3.0), p.surface3);
    }
    let c = if resp.hovered() { p.text } else { color };
    ui.painter().galley(rect.min + pad, galley, c);
    resp
}

/// 带边框的搜索框
pub fn search_box(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    ui.add(
        TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(width)
            .font(TextStyle::Small)
            .frame(true),
    )
}

// ---------- 按钮样式 ----------

pub fn primary(text: impl Into<String>, p: &Palette) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).color(p.on_accent).strong())
        .fill(p.accent)
        .stroke(Stroke::NONE)
        .rounding(4.0)
        .min_size(Vec2::new(0.0, 30.0))
}

pub fn ghost(text: impl Into<String>, p: &Palette, color: Color32) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).color(color))
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.border_strong))
        .rounding(4.0)
        .min_size(Vec2::new(0.0, 30.0))
}

pub fn danger(text: impl Into<String>, p: &Palette) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).color(p.on_accent).strong())
        .fill(p.danger)
        .stroke(Stroke::NONE)
        .rounding(4.0)
        .min_size(Vec2::new(0.0, 30.0))
}

// ---------- 空状态 ----------

pub fn empty_state(ui: &mut Ui, p: &Palette, title: &str, hint: &str) {
    ui.add_space(28.0);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(40.0, 40.0), Sense::hover());
        let painter = ui.painter();
        let c = rect.center();
        painter.circle_stroke(c, 18.0, Stroke::new(1.0_f32, p.border_strong));
        painter.circle_stroke(c, 8.0, Stroke::new(1.0_f32, p.text_faint));
        painter.circle_filled(c, 2.0, p.text_faint);
        ui.add_space(10.0);
        ui.label(RichText::new(title).size(size::TEXT).strong().color(p.text_muted));
        ui.add_space(2.0);
        ui.add(Label::new(
            RichText::new(hint).size(size::TEXT_S).color(p.text_faint),
        ));
    });
    ui.add_space(28.0);
}

/// 设置项行：标题 + 说明 + 右侧开关
pub fn switch_row(ui: &mut Ui, p: &Palette, title: &str, desc: &str, on: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.set_min_height(40.0);
        ui.vertical(|ui| {
            ui.set_max_width(640.0);
            ui.label(RichText::new(title).size(size::TEXT).strong().color(p.text));
            if !desc.is_empty() {
                ui.add_space(1.0);
                ui.add(Label::new(
                    RichText::new(desc).size(size::TEXT_S).color(p.text_muted),
                ));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if switch(ui, p, on).clicked() {
                changed = true;
            }
        });
    });
    changed
}
