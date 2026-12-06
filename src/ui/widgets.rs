//! 自绘控件（Dioxus 版）。
//!
//! 这里都是「返回 `Element` 的普通函数」而不是 `#[component]`：控件只做结构 +
//! 类名，状态与事件由调用方传入，避免为每个小控件维护一套 props 类型，也让
//! 表格里成百上千行不会因为 props 比较而反复重渲染。
//!
//! 所有视觉样式集中在 `theme::BASE_CSS`：类名即规范（`.btn.primary`、`.chip.on`、
//! `.pill.danger`、`.stat .note` …），页面里只组合类名。

use dioxus::prelude::*;

// ---------- 卡片 ----------

/// 卡片：标题行（左侧标题 + 可选计数 + 右侧操作）+ 内容。
///
/// 页面上所有分组都是这个结构：白底、1px 描边、8px 圆角，内容为表格时由 CSS
/// 抵消内边距让表格铺满卡片（`.card-body>.table`），为表单时保留 12/14 内边距。
pub fn section(title: &str, count: Option<usize>, actions: Element, body: Element) -> Element {
    let count_text = count.map(|n| n.to_string()).unwrap_or_default();
    rsx! {
        section { class: "card",
            div { class: "card-head",
                span { class: "card-title", "{title}" }
                if count.is_some() {
                    span { class: "card-count num", "{count_text}" }
                }
                div { class: "card-actions", {actions} }
            }
            div { class: "card-body", {body} }
        }
    }
}

pub fn hairline() -> Element {
    rsx! { div { class: "hairline" } }
}

// ---------- KPI ----------

/// 指标卡：标签 + 大号数值 + 必填副行。
///
/// `note` 为 `(色调, 文案)`：色调为空串时渲染中性小字（`.note`，与标签同色），
/// 为 `ok` / `danger` / `warn` / `accent` 时渲染成胶囊徽标。副行始终占一行，
/// 保证四张卡等高、基线对齐。
pub fn stat(label: &str, value: &str, note: (&str, &str)) -> Element {
    let (tone, text) = note;
    rsx! {
        div { class: "stat",
            div { class: "label", "{label}" }
            div { class: "value", "{value}" }
            if tone.is_empty() {
                div { class: "note", "{text}" }
            } else {
                span { class: "badge {tone}", "{text}" }
            }
        }
    }
}

/// 指标卡一行（自适应列数，窄窗自动换行成两列）
pub fn stats(items: Vec<Element>) -> Element {
    rsx! {
        div { class: "stats",
            for i in items { {i} }
        }
    }
}

// ---------- 导航 ----------

/// 侧边栏导航项：线性图标 + 文案，`active` 时铺浅底
pub fn nav_item(
    label: &str,
    icon: &str,
    active: bool,
    title: impl Into<String>,
    on_click: impl FnMut(MouseEvent) + 'static,
) -> Element {
    let title = title.into();
    let cls = if active {
        "nav-item active"
    } else {
        "nav-item"
    };
    rsx! {
        button {
            class: "{cls}",
            r#type: "button",
            title: "{title}",
            onclick: on_click,
            {nav_icon(icon)}
            span { class: "label", "{label}" }
        }
    }
}

/// 16×16 线性图标（stroke 用 currentColor，随导航项状态变色）
pub fn nav_icon(kind: &str) -> Element {
    match kind {
        // 盾牌 + 对勾：拦截规则
        "rules" => rsx! {
            svg {
                width: "16",
                height: "16",
                view_box: "0 0 16 16",
                fill: "none",
                stroke_width: "1.4",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                path { d: "M8 1.9 13 3.7V8c0 3.2-2.1 5.2-5 6.3C5.1 13.2 3 11.2 3 8V3.7z" }
                path { d: "M5.7 7.9 7.3 9.5 10.3 6.4" }
            }
        },
        // 列表 + 圆点：实时日志
        "logs" => rsx! {
            svg {
                width: "16",
                height: "16",
                view_box: "0 0 16 16",
                fill: "none",
                stroke_width: "1.4",
                stroke_linecap: "round",
                circle { cx: "3.3", cy: "4.5", r: "1.1" }
                circle { cx: "3.3", cy: "8", r: "1.1" }
                circle { cx: "3.3", cy: "11.5", r: "1.1" }
                path { d: "M6.6 4.5h6M6.6 8h6M6.6 11.5h6" }
            }
        },
        // 显示器：窗口扫描
        "scan" => rsx! {
            svg {
                width: "16",
                height: "16",
                view_box: "0 0 16 16",
                fill: "none",
                stroke_width: "1.4",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                rect { x: "1.8", y: "3", width: "12.4", height: "8.2", rx: "1.4" }
                path { d: "M6 13.6h4M8 11.2v2.4" }
            }
        },
        // 滑杆：设置
        _ => rsx! {
            svg {
                width: "16",
                height: "16",
                view_box: "0 0 16 16",
                fill: "none",
                stroke_width: "1.4",
                stroke_linecap: "round",
                path { d: "M2.6 4.6h6.2M2.6 11.4h6.2" }
                circle { cx: "11.4", cy: "5.4", r: "1.5" }
                circle { cx: "6.6", cy: "10.6", r: "1.5" }
                path { d: "M11.4 6.9v4.6M6.6 9.1V4.4" }
            }
        },
    }
}

// ---------- 按钮 ----------

pub fn btn(
    variant: &str,
    label: &str,
    disabled: bool,
    title: impl Into<String>,
    on_click: impl FnMut(MouseEvent) + 'static,
) -> Element {
    let title = title.into();
    rsx! {
        button {
            class: "btn {variant}",
            r#type: "button",
            disabled: disabled,
            title: "{title}",
            onclick: on_click,
            "{label}"
        }
    }
}

pub fn primary_btn(
    label: &str,
    disabled: bool,
    title: &str,
    on_click: impl FnMut(MouseEvent) + 'static,
) -> Element {
    btn("primary", label, disabled, title, on_click)
}

pub fn ghost_btn(
    label: &str,
    disabled: bool,
    title: &str,
    on_click: impl FnMut(MouseEvent) + 'static,
) -> Element {
    btn("ghost", label, disabled, title, on_click)
}

pub fn danger_btn(
    label: &str,
    disabled: bool,
    title: &str,
    on_click: impl FnMut(MouseEvent) + 'static,
) -> Element {
    btn("danger", label, disabled, title, on_click)
}

/// 无边框文字按钮（表格行内操作用）。tone："" / "accent" / "dangerish"
pub fn text_btn(
    label: &str,
    tone: &str,
    title: impl Into<String>,
    on_click: impl FnMut(MouseEvent) + 'static,
) -> Element {
    let title = title.into();
    rsx! {
        button {
            class: "btn text {tone}",
            r#type: "button",
            title: "{title}",
            onclick: on_click,
            "{label}"
        }
    }
}

/// 小方形图标按钮（"×" "▲" "▼"）。`tone` 可叠多个类，如 "del tone-danger"。
pub fn icon_btn(
    glyph: &str,
    tone: &str,
    title: impl Into<String>,
    on_click: impl FnMut(MouseEvent) + 'static,
) -> Element {
    let title = title.into();
    rsx! {
        button {
            class: "btn icon {tone}",
            r#type: "button",
            title: "{title}",
            onclick: on_click,
            "{glyph}"
        }
    }
}

/// 14×14 线性图标（按钮内用，stroke 跟随按钮文字色）。
/// `"snip"` 裁切十字；`"tray"` 收进托盘。
pub fn btn_icon(kind: &str) -> Element {
    match kind {
        "snip" => rsx! {
            svg {
                width: "14",
                height: "14",
                view_box: "0 0 14 14",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "1.5",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                path { d: "M4.6 1.8v7.6h7.6" }
                path { d: "M1.8 4.6h7.6v7.6" }
            }
        },
        "tray" => rsx! {
            svg {
                width: "14",
                height: "14",
                view_box: "0 0 14 14",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "1.5",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                path { d: "M7 1.8v5.4" }
                path { d: "M4.8 5.2 7 7.4 9.2 5.2" }
                path { d: "M2.2 8.4v2.3a1.2 1.2 0 0 0 1.2 1.2h7.2a1.2 1.2 0 0 0 1.2-1.2V8.4" }
            }
        },
        _ => rsx! {},
    }
}

/// 带图标的主按钮（页头主操作）：图标 + 文字，间距由 `.btn` 的 gap 控制。
pub fn primary_icon_btn(
    label: &str,
    icon: &str,
    disabled: bool,
    title: impl Into<String>,
    on_click: impl FnMut(MouseEvent) + 'static,
) -> Element {
    let title = title.into();
    rsx! {
        button {
            class: "btn primary",
            r#type: "button",
            disabled: disabled,
            title: "{title}",
            onclick: on_click,
            {btn_icon(icon)}
            span { "{label}" }
        }
    }
}

/// 纯图标按钮（页头「收进托盘」）：22×22，图标居中，提示走 title。
pub fn tray_btn(title: impl Into<String>, on_click: impl FnMut(MouseEvent) + 'static) -> Element {
    let title = title.into();
    rsx! {
        button {
            class: "btn icon tray",
            r#type: "button",
            title: "{title}",
            onclick: on_click,
            {btn_icon("tray")}
        }
    }
}

// ---------- 标签 ----------

/// 胶囊标签（纯展示）。tone："" / "danger" / "ok" / "accent" / "warn"
pub fn pill(text: &str, tone: &str) -> Element {
    rsx! { span { class: "pill {tone}", "{text}" } }
}

/// 可切换的小按钮。tone 固定为选中态样式
pub fn chip(
    label: &str,
    on: bool,
    title: impl Into<String>,
    on_click: impl FnMut(MouseEvent) + 'static,
) -> Element {
    let title = title.into();
    let cls = if on { "chip on" } else { "chip" };
    rsx! {
        button {
            class: "{cls}",
            r#type: "button",
            title: "{title}",
            onclick: on_click,
            "{label}"
        }
    }
}

/// iOS 风格开关（`role=switch`，带动画）
pub fn switch(
    on: bool,
    title: impl Into<String>,
    on_click: impl FnMut(MouseEvent) + 'static,
) -> Element {
    let title = title.into();
    let cls = if on { "switch on" } else { "switch" };
    rsx! {
        button {
            class: "{cls}",
            r#type: "button",
            role: "switch",
            aria_checked: if on { "true" } else { "false" },
            title: "{title}",
            onclick: on_click,
            span { class: "knob" }
        }
    }
}

/// 设置项行：标题 + 说明 + 右侧开关
pub fn switch_row(
    title: &str,
    desc: &str,
    on: bool,
    on_click: impl FnMut(MouseEvent) + 'static,
) -> Element {
    rsx! {
        div { class: "switch-row",
            div { class: "text",
                div { class: "title", "{title}" }
                if !desc.is_empty() {
                    div { class: "desc", "{desc}" }
                }
            }
            {switch(on, "", on_click)}
        }
    }
}

// ---------- 输入 ----------

/// 普通输入框。`class` 追加在 `input` 之后（如 "flat"），`width` 形如 "180px"/"100%"
pub fn input(
    value: &str,
    placeholder: &str,
    class: &str,
    width: &str,
    on_input: impl FnMut(FormEvent) + 'static,
) -> Element {
    rsx! {
        input {
            class: "input {class}",
            r#type: "text",
            style: "width:{width}",
            value: "{value}",
            placeholder: placeholder,
            spellcheck: "false",
            autocomplete: "off",
            oninput: on_input,
        }
    }
}

/// 带放大镜图标的搜索框
pub fn search_input(
    value: &str,
    placeholder: &str,
    width: &str,
    on_input: impl FnMut(FormEvent) + 'static,
) -> Element {
    rsx! {
        input {
            class: "input search",
            r#type: "text",
            style: "width:{width}",
            value: "{value}",
            placeholder: placeholder,
            spellcheck: "false",
            autocomplete: "off",
            oninput: on_input,
        }
    }
}

/// 下拉选择。options 为 (值, 显示文字)
pub fn select(
    value: &str,
    options: &[(&str, &str)],
    width: &str,
    on_change: impl FnMut(FormEvent) + 'static,
) -> Element {
    rsx! {
        select {
            class: "input",
            style: "width:{width}",
            value: "{value}",
            onchange: on_change,
            for (val , label) in options.iter().copied() {
                option { value: "{val}", selected: val == value, "{label}" }
            }
        }
    }
}

/// 滑块（设置页阈值）
pub fn slider(
    value: i32,
    min: i32,
    max: i32,
    disabled: bool,
    on_input: impl FnMut(FormEvent) + 'static,
) -> Element {
    rsx! {
        input {
            r#type: "range",
            min: "{min}",
            max: "{max}",
            value: "{value}",
            disabled: disabled,
            oninput: on_input,
        }
    }
}

// ---------- 表格 ----------

/// 表头。cols 为 (标题, 是否居中, 响应式隐藏类)；空标题表示该列不写字。
pub fn thead(grid: &str, cols: &[(&str, bool, &str)]) -> Element {
    rsx! {
        div { class: "thead {grid}",
            for (i , (text , center , hide)) in cols.iter().enumerate() {
                div {
                    key: "{i}",
                    class: "{cell_class(*center, hide)}",
                    if !text.is_empty() {
                        span { class: "truncate", "{text}" }
                    }
                }
            }
        }
    }
}

fn cell_class(center: bool, hide: &str) -> String {
    let mut s = String::from("cell");
    if center {
        s.push_str(" center");
    }
    if !hide.is_empty() {
        s.push(' ');
        s.push_str(hide);
    }
    s
}

// ---------- 空状态 ----------

/// 空状态：图标 + 标题 + 一句说明 + 可选操作按钮。
///
/// 图标是 32×32 内联 SVG「窗口 + 斜线」，描边取 `--text-faint`；间距按
/// 图标→标题 12、标题→说明 6、说明→按钮 12 固定，纵向居中，最小高 220px。
pub fn empty_state(title: &str, hint: &str, action: Option<Element>) -> Element {
    rsx! {
        div { class: "empty",
            svg {
                width: "32",
                height: "32",
                view_box: "0 0 32 32",
                fill: "none",
                stroke_width: "1.5",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                rect { x: "4.5", y: "7", width: "23", height: "18", rx: "2.5" }
                path { d: "M4.5 12.2h23" }
                path { d: "M6.6 25.4 25.4 7.6" }
            }
            div { class: "t", "{title}" }
            div { class: "h", "{hint}" }
            if let Some(a) = action {
                {a}
            }
        }
    }
}

// ---------- 品牌标识 ----------

/// 22×22 品牌块：实色圆角底 + 白色圆环斜杠
pub fn brand_mark() -> Element {
    rsx! {
        div { class: "brand-mark",
            svg {
                width: "14",
                height: "14",
                view_box: "0 0 14 14",
                fill: "none",
                stroke: "#ffffff",
                stroke_width: "1.5",
                stroke_linecap: "round",
                circle { cx: "7", cy: "7", r: "5.5" }
                line { x1: "3.3", y1: "10.7", x2: "10.7", y2: "3.3" }
            }
        }
    }
}
