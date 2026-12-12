//! 页面：设置。
//!
//! 五个分组：拦截行为（学习模式 / 启发式阈值）、托盘与启动、外观、配置文件、关于。
//! 所有开关都是「先改信号、再 touch()」，由 tick 里的 500ms 去抖统一落盘。

use dioxus::prelude::*;

use dioxus::desktop::WindowCloseBehaviour;

use crate::config::{Config, Theme};
use crate::ui::{ctx, widgets, SigExt, Store};
use crate::update::Phase;
use crate::win;

#[component]
pub fn SettingsPage() -> Element {
    let s = use_context::<Store>();
    let cfg: Config = s.cfg();
    let theme = cfg.theme;
    let sys_dark = s.sys_dark();
    let dark = s.dark();
    let autostart = s.autostart();
    let reset_pending = s
        .reset_confirm_at()
        .map(|t| t.elapsed().as_secs() < 3)
        .unwrap_or(false);
    let path_text = ctx().path.display().to_string();

    // ---- 拦截行为 ----
    let learn = widgets::switch_row(
        "学习模式",
        "记录所有新出现的顶层窗口，不自动拦截；日志每行可一键「加入拦截」",
        cfg.learn_mode,
        move |_| {
            s.cfg.edit(|c| c.learn_mode = !c.learn_mode);
            s.touch();
        },
    );
    let heuristic = widgets::switch_row(
        "启发式判定",
        "按窗口特征打分：自绘无边框 + 无父窗 + 置顶 + 工具窗样式 + 小面积 + 标题含广告词。对所有程序生效，可能误伤正常的自绘窗口，默认关闭",
        cfg.heuristic,
        move |_| {
            s.cfg.edit(|c| c.heuristic = !c.heuristic);
            s.touch();
        },
    );
    let th = cfg.heuristic_threshold;
    let heuristic_on = cfg.heuristic;
    // 不可用时不靠整体降透明，而是在副行里说明前置条件
    let threshold_note = if heuristic_on {
        format!("分数 ≥ {th} 的窗口会被隐藏")
    } else {
        format!("需先开启「启发式判定」才会按 ≥ {th} 分隐藏")
    };
    let slider_cls = if heuristic_on {
        "slider"
    } else {
        "slider disabled"
    };
    let slider = rsx! {
        div { class: "{slider_cls}",
            span { class: "lbl", "最低得分" }
            {widgets::slider(th, 2, 12, !heuristic_on, move |e| {
                if let Ok(v) = e.value().parse::<i32>() {
                    // 与 config::Config::sanitize 的合法区间保持一致
                    s.cfg.edit(|c| c.heuristic_threshold = v.clamp(1, 100));
                    s.touch();
                }
            })}
            span { class: "val", "{th}" }
            span { class: "note", "{threshold_note}" }
        }
    };
    let behavior = rsx! {
        {learn}
        {widgets::hairline()}
        {heuristic}
        {slider}
    };

    // ---- 托盘与启动 ----
    // 关闭行为要在点击时立刻切换；这里一次性取出窗口句柄，避免在事件回调里再解析上下文
    let desktop = dioxus::desktop::window();
    let close_to_tray = widgets::switch_row(
        "关闭窗口时收进托盘",
        "关闭主窗口后程序继续在后台拦截，任务栏右下角的托盘图标表示正在运行：左键打开主界面，右键可暂停拦截或退出；取消勾选则关闭窗口即退出",
        cfg.close_to_tray,
        move |_| {
            s.cfg.edit(|c| c.close_to_tray = !c.close_to_tray);
            // 关闭行为要立刻跟着变，否则要等到下次启动才生效
            let to_tray = s.cfg().close_to_tray;
            desktop.set_close_behavior(if to_tray {
                WindowCloseBehaviour::WindowHides
            } else {
                WindowCloseBehaviour::WindowCloses
            });
            s.touch();
        },
    );
    let autostart_row = widgets::switch_row(
        "开机自动启动",
        "写入当前用户注册表 HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run，不需要管理员权限。开机时以 --silent 静默启动：只起拦截与托盘图标，不弹主窗口",
        autostart,
        move |_| {
            let want = !autostart;
            if win::set_autostart(want) {
                s.autostart.put(want);
                s.notify(if want { "已设置开机自启" } else { "已取消开机自启" });
            } else {
                s.notify("注册表写入失败");
            }
        },
    );
    let startup = rsx! {
        {close_to_tray}
        {widgets::hairline()}
        {autostart_row}
        div { class: "hint",
            "任务栏右端的托盘区放了三个图标：品牌图标（打开主界面）、拦截开关（点一下暂停/恢复）、滑杆（打开本页）。它们默认收在 Windows 的溢出面板里——点任务栏的 ^ 就能看到；想直接摆在任务栏上，可在「设置 → 个人化 → 任务栏 → 其他系统托盘图标」里打开。"
        }
    };

    // ---- 外观 ----
    let theme_note = format!(
        "当前显示：{}（系统偏好：{}）",
        if dark { "深色" } else { "浅色" },
        if sys_dark { "深色" } else { "浅色" }
    );
    let dock_row = widgets::switch_row(
        "桌面悬浮条",
        "可选：在屏幕边缘常驻一条小横条（暂停/恢复拦截、打开设置、打开主界面），鼠标离开会自动缩进屏幕边缘。默认关闭——同样的入口已经在托盘图标里",
        cfg.dock_visible,
        move |_| {
            s.toggle_dock();
        },
    );
    let dock_hide_row = widgets::switch_row(
        "悬浮条自动缩进",
        "鼠标移开后 0.65 秒，悬浮条缩进最近的屏幕边缘；关掉则一直完整显示。也可以直接点悬浮条最左边的箭头手动收起",
        cfg.dock_auto_hide,
        move |_| {
            s.cfg.edit(|c| c.dock_auto_hide = !c.dock_auto_hide);
            s.touch();
            crate::dock::refresh();
        },
    );
    let appearance = rsx! {
        div { class: "rowline",
            div { class: "seg",
                {widgets::chip("跟随系统", theme == Theme::System, "由 Windows 应用深浅色偏好决定", move |_| {
                    s.cfg.edit(|c| c.theme = Theme::System);
                    s.touch();
                })}
                {widgets::chip("浅色", theme == Theme::Light, "始终使用浅色", move |_| {
                    s.cfg.edit(|c| c.theme = Theme::Light);
                    s.touch();
                })}
                {widgets::chip("深色", theme == Theme::Dark, "始终使用深色", move |_| {
                    s.cfg.edit(|c| c.theme = Theme::Dark);
                    s.touch();
                })}
            }
            span { class: "hint", "{theme_note}" }
        }
        {widgets::hairline()}
        {dock_row}
        {widgets::hairline()}
        {dock_hide_row}
    };

    // ---- 配置文件 ----
    let reset_btn: Element = if reset_pending {
        widgets::danger_btn(
            "再次点击确认恢复",
            false,
            "3 秒内再点一次才会生效",
            move |_| {
                s.cfg.edit(|c| c.rules = Config::default().rules);
                s.reset_confirm_at.put(None);
                s.touch();
                s.notify("已恢复默认规则");
            },
        )
    } else {
        widgets::ghost_btn(
            "恢复默认规则",
            false,
            "用内置的默认规则替换当前全部规则（其它设置保留）",
            move |_| {
                s.reset_confirm_at.put(Some(std::time::Instant::now()));
            },
        )
    };
    let config_block = rsx! {
        div { class: "rowline",
            div { class: "path selectable", "{path_text}" }
            div { class: "spacer" }
            {reset_btn}
            {widgets::text_btn("打开所在文件夹", "", "在资源管理器中定位配置文件", move |_| {
                let path = ctx().path.clone();
                let _ = std::process::Command::new("explorer.exe")
                    .arg(format!("/select,{}", path.display()))
                    .spawn();
            })}
            {widgets::text_btn("复制路径", "", "复制配置文件路径到剪贴板", move |_| {
                if win::set_clipboard_text(&ctx().path.display().to_string()) {
                    s.notify("路径已复制到剪贴板");
                } else {
                    s.notify("剪贴板写入失败");
                }
            })}
        }
        div { class: "hint", "修改后 500ms 内自动保存；删除该文件即可恢复默认规则" }
    };

    // ---- 更新 ----
    let upd = s.upd();
    let busy = upd.phase.is_busy();
    let last_check = fmt_ts(upd.checked_at.max(s.cfg().last_update_check));
    let (state_text, state_tone) = match &upd.phase {
        Phase::Idle => ("尚未检查".to_string(), ""),
        Phase::Checking => ("正在检查…".to_string(), ""),
        Phase::UpToDate => (format!("已是最新版 v{}", upd.current), "ok"),
        Phase::Available => {
            let v = upd
                .latest
                .as_ref()
                .map(|r| r.version.clone())
                .unwrap_or_default();
            (format!("发现新版本 v{v}"), "accent")
        }
        Phase::Downloading { got, total } => {
            if *total > 0 {
                (format!("下载中 {:.1} / {:.1} MB", mb(*got), mb(*total)), "")
            } else {
                (format!("下载中 {:.1} MB", mb(*got)), "")
            }
        }
        Phase::Ready => ("更新包已就绪".to_string(), "ok"),
        Phase::Failed { stage, message } => {
            (ellipsize(&format!("{stage}：{message}"), 120), "danger")
        }
    };
    // 失败原因可能很长：单独用可换行的胶囊，避免撑破卡片
    let state_pill: Element = if state_tone == "danger" {
        let tip = state_text.clone();
        rsx! { span { class: "pill danger wrap", title: "{tip}", "{state_text}" } }
    } else {
        widgets::pill(&state_text, state_tone)
    };

    let progress: Option<(String, String)> = match &upd.phase {
        Phase::Downloading { got, total } if *total > 0 => {
            let pct = (*got as f64 / *total as f64 * 100.0).clamp(0.0, 100.0);
            Some((format!("{pct:.1}%"), format!("width:{pct:.1}%")))
        }
        _ => None,
    };

    let check_btn = widgets::ghost_btn(
        if busy { "检查中…" } else { "检查更新" },
        busy,
        "向 GitHub Releases 查询最新版本（每 24 小时最多自动检查一次）",
        move |_| s.check_update(),
    );
    let action_btn: Element = match &upd.phase {
        Phase::Ready => widgets::primary_btn(
            "立即重启并安装",
            false,
            "退出 PopGuard 并运行更新：安装版静默覆盖安装，便携版替换 exe 后自动重启",
            move |_| s.install_update(),
        ),
        Phase::Available => widgets::primary_btn(
            "下载更新",
            false,
            "下载到临时目录；下载完再点「立即重启并安装」",
            move |_| s.download_update(),
        ),
        // 下载失败但已经知道有新版本：给一个直接重试的入口
        Phase::Failed { .. } if upd.latest.is_some() => widgets::primary_btn(
            "重试下载",
            false,
            "重新下载这个版本（检查本身失败时先点「检查更新」）",
            move |_| s.download_update(),
        ),
        _ => rsx! {},
    };
    let release_row: Element = match &upd.latest {
        Some(rel) => {
            let notes = truncate_chars(&rel.notes, 1600);
            let has_notes = !notes.trim().is_empty();
            let asset = rel.asset.clone();
            let size = if rel.size > 0 {
                format!("{:.1} MB", mb(rel.size))
            } else {
                "大小未知".to_string()
            };
            rsx! {
                div { class: "rowline",
                    span { class: "hint",
                        "最新版本 v{rel.version} · {asset} · {size}"
                    }
                    if upd.checksum {
                        {widgets::pill("SHA256 已校验", "ok")}
                    }
                }
                if has_notes {
                    details { class: "acc",
                        summary { "更新说明" }
                        div {
                            class: "hint",
                            style: "white-space:pre-wrap;max-height:220px;overflow:auto",
                            "{notes}"
                        }
                    }
                }
            }
        }
        None => rsx! {
            div { class: "hint", "还没有查询过发布信息" }
        },
    };
    let progress_row: Element = match progress {
        Some((label, style)) => rsx! {
            div { class: "updbar", title: "下载进度 {label}",
                i { style: "{style}" }
            }
        },
        None => rsx! {},
    };
    let auto_check = widgets::switch_row(
        "启动时自动检查更新",
        "程序启动 4 秒后在后台向 GitHub Releases 查询一次，24 小时内不重复检查；静默启动（开机自启）同样生效，发现新版本时用托盘气泡提示",
        cfg.auto_update_check,
        move |_| {
            s.cfg.edit(|c| c.auto_update_check = !c.auto_update_check);
            s.touch();
        },
    );
    let auto_download = widgets::switch_row(
        "发现更新后自动下载",
        "只下载不安装：下载完成后在设置页点「立即重启并安装」才会真正替换程序，避免打断正在使用的窗口拦截",
        cfg.auto_update_download,
        move |_| {
            s.cfg.edit(|c| c.auto_update_download = !c.auto_update_download);
            s.touch();
        },
    );
    let update_block = rsx! {
        div { class: "rowline",
            span { class: "hint", "当前版本 v{upd.current} · {upd.mode.label()}" }
            {state_pill}
            div { class: "spacer" }
            div {
                style: "display:flex;align-items:center;gap:8px;flex:0 0 auto",
                {action_btn}
            }
        }
        {progress_row}
        {release_row}
        {widgets::hairline()}
        {auto_check}
        {widgets::hairline()}
        {auto_download}
        div { class: "rowline",
            span { class: "hint", "上次检查：{last_check}。更新包下载到系统临时目录，安装前请保留当前版本以便回滚。" }
            div { class: "spacer" }
            {widgets::text_btn("打开发布页", "", "在浏览器中打开发布页，可手动下载安装包或便携版", move |_| s.open_releases())}
        }
    };

    // ---- 关于 ----
    let version = env!("CARGO_PKG_VERSION");
    let about = rsx! {
        div { class: "hint",
            "PopGuard {version} · Windows 桌面弹窗拦截器 · 不注入、不提权、无驱动"
        }
        details { class: "acc",
            summary { "工作原理" }
            ul {
                li { "通过 SetWinEventHook(EVENT_OBJECT_SHOW) 在独立线程监听全局顶层窗口显示事件，不注入任何进程，普通权限即可运行。" }
                li { "窗口显示后延迟 90ms 读取标题 / 类名 / 进程名 / 窗口样式，再按规则表判定。" }
                li { "「关闭窗口」先发 WM_CLOSE；150ms 后窗口仍在则强制隐藏，用于对抗不响应关闭消息的广告窗。" }
                li { "全局热键 Ctrl+Alt+P 临时暂停 / 恢复拦截；页面快捷键 Ctrl+1 ~ Ctrl+4。" }
            }
        }
        details { class: "acc",
            summary { "已知限制" }
            ul {
                li { "管理员权限运行的广告进程，普通权限下只能关闭其窗口，无法结束进程。" }
                li { "以 UAC 提权对话框、系统通知中心、UWP 通知形式出现的推广内容不在窗口事件范畴。" }
                li { "Windows 11 默认可能把托盘图标收进「溢出」区域，可在任务栏设置中把 PopGuard 设为始终显示。" }
                li { "界面基于 WebView2 渲染；极少数精简版系统若缺少 WebView2 运行时会无法启动界面（拦截与托盘仍可工作）。" }
            }
        }
    };

    rsx! {
        div { class: "settings",
            {widgets::section("拦截行为", None, rsx! {}, behavior)}
            {widgets::section("托盘与启动", None, rsx! {}, startup)}
            {widgets::section("外观", None, rsx! {}, appearance)}
            {widgets::section("配置文件", None, rsx! {}, config_block)}
            {widgets::section("更新", None, rsx! { {check_btn} }, update_block)}
            {widgets::section("关于", None, rsx! {}, about)}
        }
    }
}

/// 字节 → MB（保留 1 位小数由调用方的格式串负责）
fn mb(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// unix 秒 → 本地时间文案；0 表示从未检查
fn fmt_ts(ts: i64) -> String {
    use chrono::TimeZone;
    if ts <= 0 {
        return "从未检查".into();
    }
    chrono::Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "—".into())
}

/// 按字符（不是字节）截断，避免切碎中文
fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push_str("\n…（完整说明见发布页）");
    out
}

/// 单行截断：只补省略号，用于状态胶囊里的短提示
fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push('…');
    out
}
