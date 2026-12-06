//! 页面：设置。
//!
//! 五个分组：拦截行为（学习模式 / 启发式阈值）、托盘与启动、外观、配置文件、关于。
//! 所有开关都是「先改信号、再 touch()」，由 tick 里的 500ms 去抖统一落盘。

use dioxus::prelude::*;

use dioxus::desktop::WindowCloseBehaviour;

use crate::config::{Config, Theme};
use crate::ui::{ctx, widgets, SigExt, Store};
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
                    s.cfg.edit(|c| c.heuristic_threshold = v);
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
    };

    // ---- 外观 ----
    let theme_note = format!(
        "当前显示：{}（系统偏好：{}）",
        if dark { "深色" } else { "浅色" },
        if sys_dark { "深色" } else { "浅色" }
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
            {widgets::section("关于", None, rsx! {}, about)}
        }
    }
}
