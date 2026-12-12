//! 页面：拦截规则。
//!
//! 上半区是「新建规则」行（关键词 + 拦截/放行 + 动作 + 匹配范围 + 添加），
//! 下半区是规则表：开关、可原地编辑的关键词、类型、范围、动作、顺序、删除。
//! 表格用 CSS Grid，列宽在 `theme::BASE_CSS` 的 `.grid-rules` 里统一定义。

use dioxus::prelude::*;

use crate::config::{Action, Rule, RuleKind, Scope};
use crate::ui::{action_options, row_class, widgets, SigExt, Store};

#[derive(Clone, Copy)]
enum ScopeField {
    Title,
    Class,
    Exe,
}

fn toggle_scope(s: Store, idx: usize, f: ScopeField) {
    s.cfg.edit(|c| {
        if let Some(r) = c.rules.get_mut(idx) {
            match f {
                ScopeField::Title => r.scope.title = !r.scope.title,
                ScopeField::Class => r.scope.class = !r.scope.class,
                ScopeField::Exe => r.scope.exe = !r.scope.exe,
            }
        }
    });
    s.touch();
}

fn toggle_kind(s: Store, idx: usize) {
    s.cfg.edit(|c| {
        if let Some(r) = c.rules.get_mut(idx) {
            r.kind = match r.kind {
                RuleKind::Black => RuleKind::White,
                RuleKind::White => RuleKind::Black,
            };
        }
    });
    s.touch();
}

#[component]
pub fn RulesPage() -> Element {
    let s = use_context::<Store>();

    let rules: Vec<Rule> = s.cfg().rules.clone();
    let total = rules.len();
    let filter = s.rule_filter().trim().to_lowercase();
    let n_pat = s.n_pattern();
    let n_scope: Scope = s.n_scope();
    let n_action = s.n_action();
    let n_kind = s.n_kind();
    let can_add = !n_pat.trim().is_empty() && n_scope.any();
    let opts = action_options();

    let visible: Vec<(usize, Rule)> = rules
        .iter()
        .cloned()
        .enumerate()
        .filter(|(_, r)| filter.is_empty() || r.pattern.to_lowercase().contains(&filter))
        .collect();
    let shown = visible.len();

    // ---- 概览指标 ----
    let enabled_n = rules.iter().filter(|r| r.enabled).count();
    let black_n = rules.iter().filter(|r| r.kind == RuleKind::Black).count();
    let white_n = total - black_n;
    let pct = if total > 0 {
        enabled_n * 100 / total
    } else {
        0
    };
    let pct_note = format!("{pct}% 生效");
    let mut cards: Vec<Element> = Vec::new();
    cards.push(widgets::stat(
        "规则总数",
        &total.to_string(),
        ("", "全部已安装规则"),
    ));
    cards.push(widgets::stat(
        "已启用",
        &enabled_n.to_string(),
        ("ok", &pct_note),
    ));
    cards.push(widgets::stat(
        "拦截规则",
        &black_n.to_string(),
        ("", "关闭或隐藏"),
    ));
    cards.push(widgets::stat(
        "放行规则",
        &white_n.to_string(),
        ("", "优先级最高"),
    ));
    let overview = widgets::stats(cards);

    // ---- 新建规则 ----
    let mut kind_chips: Vec<Element> = Vec::new();
    kind_chips.push(widgets::chip(
        "拦截",
        n_kind == RuleKind::Black,
        "命中后执行所选动作",
        move |_| s.n_kind.put(RuleKind::Black),
    ));
    kind_chips.push(widgets::chip(
        "放行",
        n_kind == RuleKind::White,
        "命中后永不处理，优先级高于拦截规则",
        move |_| s.n_kind.put(RuleKind::White),
    ));
    let mut scope_chips: Vec<Element> = Vec::new();
    scope_chips.push(widgets::chip(
        "标题",
        n_scope.title,
        "按窗口标题匹配",
        move |_| s.n_scope.edit(|v| v.title = !v.title),
    ));
    scope_chips.push(widgets::chip(
        "类名",
        n_scope.class,
        "按窗口类名匹配：最稳定",
        move |_| s.n_scope.edit(|v| v.class = !v.class),
    ));
    scope_chips.push(widgets::chip(
        "进程",
        n_scope.exe,
        "按进程名匹配：该程序的所有窗口都会命中",
        move |_| s.n_scope.edit(|v| v.exe = !v.exe),
    ));

    let new_rule = rsx! {
        div { class: "rowline",
            {widgets::input(
                &n_pat,
                "输入关键词，例如：广告弹窗",
                "grow",
                "auto",
                move |e| s.n_pattern.put(e.value()),
            )}
            div { class: "seg", for c in kind_chips { {c} } }
            {widgets::select(n_action.raw(), &opts, "120px", move |e| {
                if let Some(a) = Action::from_raw(&e.value()) {
                    s.n_action.put(a);
                }
            })}
            div { class: "seg", for c in scope_chips { {c} } }
            // 换行时按钮仍然贴右，不会被甩到下一行行首
            div { class: "spacer end",
                {widgets::ghost_btn(
                    "添加规则",
                    !can_add,
                    if can_add { "把这条规则加入列表" } else { "请输入关键词并至少选择一个匹配范围" },
                    move |_| {
                        let pattern = s.n_pattern();
                        let pattern = pattern.trim().to_string();
                        if pattern.is_empty() {
                            return;
                        }
                        let scope = s.n_scope();
                        let action = s.n_action();
                        let kind = s.n_kind();
                        s.cfg
                            .edit(|c| {
                                c.rules.push(Rule::new(kind, pattern, scope, action));
                            });
                        s.n_pattern.put(String::new());
                        s.touch();
                        s.notify("规则已添加");
                    },
                )}
            }
        }
        div { class: "hint",
            "匹配标题 / 类名 / 进程名；支持 * ? 通配符，无通配符时按子串匹配（不区分大小写）"
        }
    };

    // ---- 规则表 ----
    let mut rows: Vec<Element> = Vec::new();
    for (idx, rule) in visible.iter().cloned() {
        rows.push(rule_row(s, idx, rule));
    }
    let body: Element = if total == 0 {
        widgets::empty_state(
            "还没有规则",
            "在上方输入关键词添加一条，或点「截屏选窗」直接选中弹窗",
            None,
        )
    } else if shown == 0 {
        widgets::empty_state("没有匹配的规则", "换一个关键词搜索", None)
    } else {
        rsx! {
            for row in rows { {row} }
        }
    };
    let table = rsx! {
        div { class: "table",
            {widgets::thead(
                "grid-rules",
                &[
                    ("", false, ""),
                    ("匹配内容", false, ""),
                    ("类型", false, ""),
                    ("范围", false, "col-scope"),
                    ("动作", false, ""),
                    ("顺序", true, ""),
                    ("", true, ""),
                ],
            )}
            {body}
        }
    };

    let search = widgets::search_input(&s.rule_filter(), "搜索规则", "180px", move |e| {
        s.rule_filter.put(e.value())
    });

    rsx! {
        {overview}
        {widgets::section("新建规则", None, rsx! {}, new_rule)}
        {widgets::section("规则列表", Some(total), search, table)}
    }
}

fn rule_row(s: Store, idx: usize, rule: Rule) -> Element {
    let accent = if !rule.enabled {
        None
    } else if rule.kind == RuleKind::Black {
        Some("danger")
    } else {
        Some("ok")
    };
    let cls = row_class("row grid-rules", accent);
    let black = rule.kind == RuleKind::Black;
    let kind_tone = if black { "danger" } else { "ok" };
    let scope = rule.scope;
    let opts = action_options();

    rsx! {
        div { key: "{idx}", class: "{cls}",
            div { class: "cell",
                {widgets::switch(rule.enabled, "启用 / 停用这条规则", move |_| {
                    s.cfg
                        .edit(|c| {
                            if let Some(r) = c.rules.get_mut(idx) {
                                r.enabled = !r.enabled;
                            }
                        });
                    s.touch();
                })}
            }
            div { class: "cell",
                {widgets::input(&rule.pattern, "关键词", "flat", "100%", move |e| {
                    let v = e.value();
                    s.cfg
                        .edit(|c| {
                            if let Some(r) = c.rules.get_mut(idx) {
                                r.pattern = v;
                            }
                        });
                    s.touch();
                })}
            }
            div { class: "cell",
                button {
                    class: "pill {kind_tone}",
                    r#type: "button",
                    title: "点击切换「拦截 / 放行」",
                    onclick: move |_| toggle_kind(s, idx),
                    "{rule.kind.label()}"
                }
            }
            div { class: "cell col-scope",
                {widgets::chip("标题", scope.title, "标题匹配", move |_| {
                    toggle_scope(s, idx, ScopeField::Title)
                })}
                {widgets::chip("类名", scope.class, "类名匹配", move |_| {
                    toggle_scope(s, idx, ScopeField::Class)
                })}
                {widgets::chip("进程", scope.exe, "进程名匹配", move |_| {
                    toggle_scope(s, idx, ScopeField::Exe)
                })}
            }
            div { class: "cell",
                {widgets::select(rule.action.raw(), &opts, "100%", move |e| {
                    if let Some(a) = Action::from_raw(&e.value()) {
                        s.cfg
                            .edit(|c| {
                                if let Some(r) = c.rules.get_mut(idx) {
                                    r.action = a;
                                }
                            });
                        s.touch();
                    }
                })}
            }
            div { class: "cell center",
                div { class: "order",
                    {widgets::icon_btn("▲", "", "上移：更早匹配", move |_| {
                        // 用当前列表长度判界：渲染快照与点击之间列表可能已被删改，
                        // 直接 swap(idx, idx-1) 会在越界时 panic
                        s.cfg.edit(|c| {
                            if idx > 0 && idx < c.rules.len() {
                                c.rules.swap(idx, idx - 1);
                            }
                        });
                        s.touch();
                    })}
                    {widgets::icon_btn("▼", "", "下移：更晚匹配", move |_| {
                        s.cfg.edit(|c| {
                            if idx + 1 < c.rules.len() {
                                c.rules.swap(idx, idx + 1);
                            }
                        });
                        s.touch();
                    })}
                }
            }
            div { class: "cell center",
                {widgets::icon_btn("×", "del tone-danger", "删除这条规则", move |_| {
                    s.cfg
                        .edit(|c| {
                            if idx < c.rules.len() {
                                c.rules.remove(idx);
                            }
                        });
                    s.touch();
                    s.notify("规则已删除");
                })}
            }
        }
    }
}
