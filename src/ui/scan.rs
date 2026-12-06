//! 页面：窗口扫描。
//!
//! 枚举当前桌面上可见的顶层窗口，按启发式得分高亮可疑项；每行可以按进程名
//! 建立拦截规则，或直接关闭这一次。切换到本页时自动刷新一次。

use dioxus::prelude::*;

use crate::config::{Action, Rule, RuleKind, Scope};
use crate::ui::{row_class, widgets, SigExt, Store};
use crate::win;

#[component]
pub fn ScanPage() -> Element {
    let s = use_context::<Store>();

    let scan = s.scan();
    let total = scan.len();
    let filter = s.scan_filter().trim().to_lowercase();
    let suspect_only = s.scan_suspect();
    let thr = s.cfg().heuristic_threshold;

    let mut rows: Vec<Element> = Vec::new();
    for info in scan.iter() {
        if suspect_only && info.score < thr {
            continue;
        }
        if !filter.is_empty() {
            let hay = format!("{} {} {}", info.title, info.class, info.exe).to_lowercase();
            if !hay.contains(&filter) {
                continue;
            }
        }
        rows.push(scan_row(s, info.clone(), thr));
    }
    let shown = rows.len();

    // ---- 概览指标 ----
    let suspect_n = scan.iter().filter(|w| w.score >= thr).count();
    let rule_n = s.cfg().rules.iter().filter(|r| r.enabled).count();
    let hits_total = s.hits();
    let thr_note = format!("≥ {thr} 分");
    let mut cards: Vec<Element> = Vec::new();
    cards.push(widgets::stat(
        "可见窗口",
        &total.to_string(),
        ("", "顶层窗口"),
    ));
    cards.push(widgets::stat(
        "可疑窗口",
        &suspect_n.to_string(),
        ("danger", &thr_note),
    ));
    cards.push(widgets::stat(
        "生效规则",
        &rule_n.to_string(),
        ("", "已启用"),
    ));
    cards.push(widgets::stat(
        "累计拦截",
        &hits_total.to_string(),
        ("", "本次会话"),
    ));
    let overview = widgets::stats(cards);

    let body: Element = if total == 0 {
        widgets::empty_state(
            "还没有扫描",
            "点击「刷新」枚举当前桌面上可见的顶层窗口",
            None,
        )
    } else if shown == 0 {
        widgets::empty_state("没有匹配的窗口", "调整过滤词或关闭「仅可疑」", None)
    } else {
        rsx! { for row in rows { {row} } }
    };

    let table = rsx! {
        div { class: "table",
            {widgets::thead(
                "grid-scan",
                &[
                    ("标题", false, ""),
                    ("类名", false, "col-class"),
                    ("进程", false, ""),
                    ("尺寸", false, "col-size"),
                    ("得分", true, ""),
                    ("操作", false, ""),
                ],
            )}
            {body}
        }
    };

    let mut actions: Vec<Element> = Vec::new();
    actions.push(widgets::text_btn(
        "刷新",
        "",
        "重新枚举当前桌面上所有可见的顶层窗口",
        move |_| {
            let list = win::top_windows();
            let n = list.len();
            s.scan.put(list);
            s.notify(format!("已扫描到 {n} 个可见窗口"));
        },
    ));
    actions.push(widgets::search_input(
        &s.scan_filter(),
        "过滤：标题 / 类名 / 进程",
        "220px",
        move |e| s.scan_filter.put(e.value()),
    ));
    actions.push(widgets::chip(
        "仅可疑",
        suspect_only,
        format!("只显示启发式得分 ≥ {thr} 的窗口"),
        move |_| s.scan_suspect.put(!suspect_only),
    ));
    let header_actions = rsx! { for a in actions { {a} } };

    rsx! {
        {overview}
        {widgets::section("当前桌面窗口", Some(total), header_actions, table)}
    }
}

fn scan_row(s: Store, info: win::WinInfo, thr: i32) -> Element {
    let suspect = info.score >= thr;
    let accent = if suspect { Some("danger") } else { None };
    let cls = row_class("row grid-scan", accent);
    let title = if info.title.is_empty() {
        "(无标题)".to_string()
    } else {
        info.title.clone()
    };
    let exe = format!("{} ({})", info.exe, info.pid);
    let size = info.size_label();
    let class = info.class.clone();
    let score_tone = if suspect { "danger" } else { "" };
    let score = info.score;
    let hover = format!("得分 {score} · {}×{} · {class}", info.width, info.height);
    let rule_exe = info.exe.clone();
    let close_info = info.clone();

    rsx! {
        div { class: "{cls}", title: "{hover}",
            div { class: "cell",
                span { class: "truncate", "{title}" }
            }
            div { class: "cell col-class",
                span { class: "truncate muted mono", "{class}" }
            }
            div { class: "cell",
                span { class: "truncate muted mono", "{exe}" }
            }
            div { class: "cell col-size",
                span { class: "faint num", "{size}" }
            }
            div { class: "cell center",
                {widgets::pill(&score.to_string(), score_tone)}
            }
            div { class: "cell",
                {widgets::text_btn("加入拦截", "accent", format!("按进程名 {rule_exe} 建立关闭规则"), move |_| {
                    let exe = rule_exe.clone();
                    s.cfg.edit(|c| {
                        c.rules.push(Rule::new(
                            RuleKind::Black,
                            exe,
                            Scope { exe: true, ..Default::default() },
                            Action::Close,
                        ));
                    });
                    s.touch();
                    s.notify("已按进程名添加拦截规则");
                })}
                {widgets::text_btn("关闭一次", "plain", "立即关闭这个窗口（不建立规则）", move |_| {
                    win::perform_async(&close_info, Action::Close);
                    s.notify(format!("已向「{}」发送关闭指令", close_info.exe));
                })}
            }
        }
    }
}
