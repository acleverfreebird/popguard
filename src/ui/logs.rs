//! 页面：实时日志。
//!
//! 列出命中规则的拦截记录与「学习模式」下的新窗口记录。行悬停显示判定原因
//! （原生 tooltip），每行可以一键按进程名加入拦截。

use dioxus::prelude::*;

use crate::config::{Action, Rule, RuleKind, Scope};
use crate::ui::{row_class, widgets, SigExt, Store, Tab};
use crate::win::LogItem;

#[component]
pub fn LogsPage() -> Element {
    let s = use_context::<Store>();

    let logs: Vec<LogItem> = s.logs();
    let total = logs.len();
    let hits_n = logs.iter().filter(|l| l.hit).count();
    let hits_only = s.hits_only();
    let filter = s.log_filter().trim().to_lowercase();
    let thr = s.cfg().heuristic_threshold;

    let mut rows: Vec<Element> = Vec::new();
    for item in logs.iter() {
        if hits_only && !item.hit {
            continue;
        }
        if !filter.is_empty() {
            let hay =
                format!("{} {} {}", item.info.title, item.info.class, item.info.exe).to_lowercase();
            if !hay.contains(&filter) {
                continue;
            }
        }
        rows.push(log_row(s, item.clone(), thr));
    }
    let shown = rows.len();

    // ---- 概览指标 ----
    let hits_total = s.hits();
    let ratio = if total > 0 { hits_n * 100 / total } else { 0 };
    let mut cards: Vec<Element> = Vec::new();
    cards.push(widgets::stat(
        "本次记录",
        &total.to_string(),
        ("", "上限 600 条"),
    ));
    cards.push(widgets::stat(
        "命中拦截",
        &hits_n.to_string(),
        ("", "命中规则"),
    ));
    cards.push(widgets::stat(
        "命中占比",
        &format!("{ratio}%"),
        ("danger", "按记录数"),
    ));
    cards.push(widgets::stat(
        "累计拦截",
        &hits_total.to_string(),
        ("", "自启动以来"),
    ));
    let overview = widgets::stats(cards);

    let body: Element = if total == 0 {
        widgets::empty_state(
            "暂无记录",
            "开启学习模式后，新出现的顶层窗口会记录在这里，可一键加入拦截",
            Some(widgets::primary_btn(
                "开启学习模式",
                false,
                "记录所有新出现的顶层窗口，不自动拦截",
                move |_| {
                    s.cfg.edit(|c| c.learn_mode = true);
                    s.touch();
                    s.notify("学习模式已开启，新窗口会记录在这里");
                },
            )),
        )
    } else if shown == 0 {
        widgets::empty_state("没有匹配的记录", "调整筛选或搜索关键词", None)
    } else {
        rsx! { for row in rows { {row} } }
    };

    let table = rsx! {
        div { class: "table",
            {widgets::thead(
                "grid-logs",
                &[
                    ("时间", false, ""),
                    ("类型", false, ""),
                    ("动作", false, ""),
                    ("标题", false, ""),
                    ("类名", false, "col-class"),
                    ("进程", false, ""),
                    ("得分", true, ""),
                    ("操作", false, ""),
                ],
            )}
            {body}
        }
    };

    let mut actions: Vec<Element> = Vec::new();
    actions.push(widgets::text_btn(
        "清空",
        "",
        "清空内存中的日志（不影响规则）",
        move |_| {
            s.logs.put(Vec::new());
            s.notify("日志已清空");
        },
    ));
    actions.push(widgets::search_input(
        &s.log_filter(),
        "搜索标题 / 类名 / 进程",
        "220px",
        move |e| s.log_filter.put(e.value()),
    ));
    // 两枚筛选芯片合并成分段控件，和「拦截范围」的样式保持一致
    actions.push(rsx! {
        div { class: "seg",
            {widgets::chip(&format!("仅拦截 {hits_n}"), hits_only, "只显示命中规则的记录", move |_| {
                s.hits_only.put(!hits_only)
            })}
            {widgets::chip("全部", !hits_only, "显示拦截记录与学习模式记录", move |_| {
                s.hits_only.put(false)
            })}
        }
    });

    let header_actions = rsx! { for a in actions { {a} } };

    rsx! {
        {overview}
        // 计数统一走 `section` 的计数徽标（与规则页、扫描页一致），标题只写名称
        {widgets::section("拦截与记录", Some(total), header_actions, table)}
    }
}

fn log_row(s: Store, item: LogItem, thr: i32) -> Element {
    let accent = if item.hit { Some("danger") } else { None };
    let cls = row_class("row grid-logs", accent);
    let title = if item.info.title.is_empty() {
        "(无标题)".to_string()
    } else {
        item.info.title.clone()
    };
    let exe = format!("{} ({})", item.info.exe, item.info.pid);
    let suspect = item.info.score >= thr;
    let score_tone = if suspect { "danger" } else { "" };
    let action = item.action.clone();
    let class = item.info.class.clone();
    let ts = item.ts.clone();
    let reason = item.reason.clone();
    let rule_exe = item.info.exe.clone();

    rsx! {
        div { class: "{cls}", title: "{reason}",
            div { class: "cell",
                span { class: "mono faint num", "{ts}" }
            }
            div { class: "cell",
                if item.hit {
                    {widgets::pill("拦截", "danger")}
                } else {
                    {widgets::pill("记录", "")}
                }
            }
            div { class: "cell",
                span { class: "truncate", "{action}" }
            }
            div { class: "cell",
                span { class: "truncate", "{title}" }
            }
            div { class: "cell col-class",
                span { class: "truncate muted", "{class}" }
            }
            div { class: "cell",
                span { class: "truncate muted mono", "{exe}" }
            }
            div { class: "cell center",
                {widgets::pill(&item.info.score.to_string(), score_tone)}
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
                    s.tab.put(Tab::Rules);
                    s.notify("已按进程名添加拦截规则，可在「拦截规则」中调整");
                })}
            }
        }
    }
}
