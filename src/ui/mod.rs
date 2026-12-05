//! 界面：顶部页签栏（品牌 · 页签 · 状态与主操作）+ 内容区 + 状态栏，四个页面（规则 / 日志 / 窗口扫描 / 设置）。
//! 自绘控件见 `widgets`，调色板与全局样式见 `theme`；系统托盘见 `crate::tray`。

pub mod icon;
mod theme;
mod widgets;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, CentralPanel, Color32, ColorImage, FontId, Frame, Id, Key, Label, Layout,
    Margin, Order, Pos2, Rect, RichText, Rounding, ScrollArea, Sense, Stroke, TextEdit, TextStyle,
    TextureOptions, TopBottomPanel, Vec2, ViewportCommand,
};

use crate::config::{self, Action, Config, Rule, RuleKind, Scope, Theme};
use crate::snip::{self, Outcome};
use crate::tray::{self, TrayCmd};
use crate::win::{self, LogItem, Shared};

use theme::{palette, size, Palette};

/// 截图选择时建议的匹配依据
#[derive(Clone, Copy, PartialEq, Eq)]
enum PickBasis {
    Title,
    Class,
    Exe,
}

impl PickBasis {
    fn value(self, info: &win::WinInfo) -> String {
        match self {
            PickBasis::Title => info.title.clone(),
            PickBasis::Class => info.class.clone(),
            PickBasis::Exe => info.exe.clone(),
        }
    }

    fn scope(self) -> Scope {
        match self {
            PickBasis::Title => Scope {
                title: true,
                ..Default::default()
            },
            PickBasis::Class => Scope {
                class: true,
                ..Default::default()
            },
            PickBasis::Exe => Scope {
                exe: true,
                ..Default::default()
            },
        }
    }

    fn label(self) -> &'static str {
        match self {
            PickBasis::Title => "标题",
            PickBasis::Class => "类名",
            PickBasis::Exe => "进程名",
        }
    }
}

/// 截图选中后、确认建规则前的一次待处理选择
struct PendingPick {
    info: win::WinInfo,
    tex: Option<egui::TextureHandle>,
    basis: PickBasis,
    pattern: String,
    action: Action,
    act_now: bool,
}

/// 优先用窗口类名（精确到同一类弹窗），没有类名时退回进程名，最后才用标题
fn default_basis(info: &win::WinInfo) -> PickBasis {
    if !info.class.trim().is_empty() {
        PickBasis::Class
    } else if !info.exe.trim().is_empty() {
        PickBasis::Exe
    } else {
        PickBasis::Title
    }
}

fn truncated_title(info: &win::WinInfo) -> String {
    let t = info.title.trim();
    if t.is_empty() {
        format!("{}（PID {}）", info.exe, info.pid)
    } else if t.chars().count() > 28 {
        let s: String = t.chars().take(28).collect();
        format!("{s}…")
    } else {
        t.to_string()
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Rules,
    Logs,
    Windows,
    Settings,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Rules, Tab::Logs, Tab::Windows, Tab::Settings];

    fn title(self) -> &'static str {
        match self {
            Tab::Rules => "拦截规则",
            Tab::Logs => "实时日志",
            Tab::Windows => "窗口扫描",
            Tab::Settings => "设置",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Tab::Rules => "Ctrl+1",
            Tab::Logs => "Ctrl+2",
            Tab::Windows => "Ctrl+3",
            Tab::Settings => "Ctrl+4",
        }
    }
}

pub struct App {
    shared: Arc<Shared>,
    rx: Receiver<LogItem>,
    cfg: Config,
    path: PathBuf,
    /// 有未保存修改的时间点（None = 已同步）
    dirty_at: Option<Instant>,
    tab: Tab,
    logs: Vec<LogItem>,
    hits_only: bool,
    log_filter: String,
    n_pattern: String,
    n_scope: Scope,
    n_action: Action,
    n_kind: RuleKind,
    rule_filter: String,
    scan: Vec<win::WinInfo>,
    scan_filter: String,
    scan_suspect: bool,
    status: String,
    toast: Option<(String, Instant)>,
    font_ok: bool,
    autostart: bool,
    /// 系统当前是否为深色（启动时读取一次）
    sys_dark: bool,
    /// 当前生效的深浅色
    dark: bool,
    /// 上次检查系统主题的时间（跟随系统时用于热切换）
    sys_checked_at: Instant,
    reset_confirm_at: Option<Instant>,
    /// 截图选中、等待确认建规则的窗口
    pick: Option<PendingPick>,
    /// 确认卡片期间主窗口是否被临时提到最上层
    pick_on_top: bool,
    /// 上一次所在页面：用于切到「窗口扫描」时自动刷新
    last_tab: Option<Tab>,
    /// 托盘提示已同步到的状态（避免每帧调用 Shell_NotifyIcon）
    tip_state: (u64, bool),
    /// 本会话是否已提示过「程序在托盘运行」
    tray_hint_shown: bool,
    /// 静默启动（开机自启）：首帧再兜底隐藏一次主窗口，之后不再干预
    silent_start: bool,
    /// 主窗口是否已打上跨进程标记
    marked: bool,
}

pub fn install_fonts(ctx: &egui::Context) -> bool {
    // egui 自带字体无中文，必须挂一个系统 TTF（ttc 集合不被 ab_glyph 支持）
    let candidates = [
        "C:/Windows/Fonts/msyh.ttf",
        "C:/Windows/Fonts/simhei.ttf",
        "C:/Windows/Fonts/Deng.ttf",
        "C:/Windows/Fonts/simkai.ttf",
        "C:/Windows/Fonts/simfang.ttf",
    ];
    for p in candidates {
        if let Ok(bytes) = std::fs::read(p) {
            if bytes.len() < 4096 {
                continue;
            }
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("cjk".to_owned(), egui::FontData::from_owned(bytes));
            for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts
                    .families
                    .entry(fam)
                    .or_default()
                    .insert(0, "cjk".to_owned());
            }
            ctx.set_fonts(fonts);
            return true;
        }
    }
    false
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        shared: Arc<Shared>,
        rx: Receiver<LogItem>,
        cfg: Config,
        path: PathBuf,
        silent: bool,
    ) -> Self {
        let font_ok = install_fonts(&cc.egui_ctx);
        snip::set_wake_ctx(cc.egui_ctx.clone());

        let sys_dark = win::system_prefers_dark();
        let dark = cfg.theme.resolve(sys_dark);
        theme::apply(&cc.egui_ctx, &palette(dark));

        let tab = match std::env::var("DEFILTER_TAB").unwrap_or_default().as_str() {
            "logs" => Tab::Logs,
            "windows" => Tab::Windows,
            "settings" => Tab::Settings,
            _ => Tab::Rules,
        };

        Self {
            shared,
            rx,
            cfg,
            path,
            dirty_at: None,
            tab,
            logs: Vec::new(),
            hits_only: false,
            log_filter: String::new(),
            n_pattern: String::new(),
            n_scope: Scope::ALL,
            n_action: Action::Close,
            n_kind: RuleKind::Black,
            rule_filter: String::new(),
            scan: win::top_windows(),
            scan_filter: String::new(),
            scan_suspect: false,
            status: if font_ok {
                "正在监控全局窗口事件".into()
            } else {
                "未找到中文字体，界面可能出现方块".into()
            },
            toast: None,
            font_ok,
            autostart: win::autostart_enabled(),
            sys_dark,
            dark,
            sys_checked_at: Instant::now(),
            reset_confirm_at: None,
            pick: None,
            pick_on_top: false,
            last_tab: Some(tab),
            tip_state: (u64::MAX, false),
            tray_hint_shown: false,
            silent_start: silent,
            marked: false,
        }
    }

    // ---------- 状态 ----------

    fn touch(&mut self) {
        self.dirty_at = Some(Instant::now());
        self.shared.set_config(self.cfg.clone());
    }

    fn notify(&mut self, msg: impl Into<String>) {
        let s = msg.into();
        self.status = s.clone();
        self.toast = Some((s, Instant::now()));
    }

    fn toggle_intercept(&mut self) {
        self.cfg.intercept_enabled = !self.cfg.intercept_enabled;
        self.shared.paused.store(false, Ordering::Relaxed);
        self.touch();
        self.notify(if self.cfg.intercept_enabled {
            "已启用拦截"
        } else {
            "已暂停拦截"
        });
    }

    fn pump(&mut self) {
        while let Ok(item) = self.rx.try_recv() {
            self.logs.insert(0, item);
        }
        if self.logs.len() > 600 {
            self.logs.truncate(600);
        }
    }

    fn save_now(&mut self) {
        match config::save(&self.path, &self.cfg) {
            Ok(_) => self.dirty_at = None,
            Err(e) => self.notify(format!("配置保存失败：{e}")),
        }
    }

    fn persist(&mut self) {
        if let Some(t) = self.dirty_at {
            if t.elapsed() < Duration::from_millis(500) {
                return;
            }
            self.save_now();
            self.status = "配置已自动保存".into();
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        let mut goto: Option<Tab> = None;
        ctx.input(|i| {
            if i.modifiers.ctrl && !i.modifiers.shift && !i.modifiers.alt {
                for (key, tab) in [
                    (Key::Num1, Tab::Rules),
                    (Key::Num2, Tab::Logs),
                    (Key::Num3, Tab::Windows),
                    (Key::Num4, Tab::Settings),
                ] {
                    if i.key_pressed(key) {
                        goto = Some(tab);
                    }
                }
            }
        });
        if let Some(t) = goto {
            self.tab = t;
        }
    }

    // ---------- 托盘 ----------

    /// 把主窗口收进托盘（仍在后台拦截）
    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        if self.dirty_at.is_some() {
            self.save_now();
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        if !self.tray_hint_shown {
            self.tray_hint_shown = true;
            tray::balloon(
                "DeFilter 仍在后台运行",
                "关闭窗口不会退出程序。左键托盘图标打开主界面，右键可暂停拦截或退出。",
            );
        }
    }

    fn exit(&mut self, ctx: &egui::Context) {
        self.save_now();
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn handle_tray(&mut self, ctx: &egui::Context) {
        let mut exit = false;
        for cmd in tray::drain() {
            match cmd {
                TrayCmd::Show => {
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                TrayCmd::ToggleIntercept => self.toggle_intercept(),
                TrayCmd::Exit => exit = true,
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.cfg.close_to_tray {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_to_tray(ctx);
            } else {
                exit = true;
            }
        }
        if exit {
            self.exit(ctx);
        }
    }

    /// 托盘提示与图标随运行状态变化
    fn sync_tray(&mut self) {
        let hits = self.shared.hits.load(Ordering::Relaxed);
        let hot_paused = self.shared.paused.load(Ordering::Relaxed);
        let paused = !self.cfg.intercept_enabled || hot_paused;
        if self.tip_state == (hits, paused) {
            return;
        }
        self.tip_state = (hits, paused);
        let state = if !self.cfg.intercept_enabled {
            "已暂停"
        } else if hot_paused {
            "热键暂停中"
        } else {
            "正在运行"
        };
        let rules = self.cfg.rules.iter().filter(|r| r.enabled).count();
        tray::set_tip(&format!(
            "DeFilter {} · {state} · 已拦截 {hits} 次 · {rules} 条规则",
            env!("CARGO_PKG_VERSION")
        ));
        tray::set_paused(paused);
    }

    // ---------- 骨架 ----------

    /// 页签项：文字 + 选中时底部 2px 品牌色短线
    fn tab_item(ui: &mut egui::Ui, p: &Palette, label: &str, hint: &str, selected: bool) -> bool {
        let fg = if selected { p.accent } else { p.text_muted };
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), FontId::proportional(14.0), fg);
        let w = galley.size().x + 28.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, size::TAB_H), Sense::click());
        let painter = ui.painter();
        if resp.hovered() && !selected {
            let r = egui::Rect::from_min_max(
                Pos2::new(rect.left() + 2.0, rect.top() + 8.0),
                Pos2::new(rect.right() - 2.0, rect.bottom() - 4.0),
            );
            painter.rect_filled(r, Rounding::same(4.0), p.surface2);
        }
        if selected {
            let bar = egui::Rect::from_min_max(
                Pos2::new(rect.left() + 8.0, rect.bottom() - 2.0),
                Pos2::new(rect.right() - 8.0, rect.bottom()),
            );
            painter.rect_filled(bar, Rounding::ZERO, p.accent);
        }
        painter.galley(rect.center() - galley.size() / 2.0, galley, fg);
        resp.on_hover_text(hint).clicked()
    }

    fn tab_bar(&mut self, ctx: &egui::Context, p: &Palette) {
        let tab = self.tab;
        let enabled = self.cfg.intercept_enabled;
        let hot_paused = self.shared.paused.load(Ordering::Relaxed);
        let snip_busy = snip::is_running();
        let mut clicked: Option<Tab> = None;
        let mut toggle = false;
        let mut snip_now = false;
        let mut hide = false;

        TopBottomPanel::top("tabbar")
            .frame(
                Frame::default()
                    .fill(p.surface)
                    .inner_margin(Margin::symmetric(size::PAD_X, 0.0)),
            )
            .show(ctx, |ui| {
                let width = ui.available_width();
                let show_brand = width > 700.0;
                let show_tray_btn = width > 820.0;
                ui.horizontal(|ui| {
                    ui.set_height(size::TAB_H);
                    ui.spacing_mut().item_spacing.x = 0.0;

                    if show_brand {
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::hover());
                        let painter = ui.painter();
                        painter.rect_filled(rect, Rounding::same(5.0), p.accent);
                        painter.circle_stroke(rect.center(), 5.5, Stroke::new(1.5_f32, p.on_accent));
                        let d = Vec2::new(4.2, -4.2);
                        painter.line_segment(
                            [rect.center() - d * 0.8, rect.center() + d * 0.8],
                            Stroke::new(1.5_f32, p.on_accent),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("DeFilter")
                                .size(14.0)
                                .strong()
                                .color(p.text),
                        );
                        ui.add_space(20.0);
                    }

                    for t in Tab::ALL {
                        if Self::tab_item(ui, p, t.title(), t.hint(), tab == t) {
                            clicked = Some(t);
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        if show_tray_btn
                            && widgets::text_btn(ui, p, "收进托盘", p.text_muted)
                                .on_hover_text("最小化到系统托盘，程序继续在后台拦截（关闭窗口同样如此）")
                                .clicked()
                        {
                            hide = true;
                        }
                        if ui
                            .add_enabled(!snip_busy, widgets::primary("截屏选窗", p))
                            .on_hover_text("Ctrl+Alt+S · 在屏幕上单击或框选目标弹窗，直接生成拦截规则")
                            .on_disabled_hover_text("截屏选择进行中")
                            .clicked()
                        {
                            snip_now = true;
                        }

                        // 运行状态：圆点 + 文字，点击切换拦截开关
                        let (color, text) = if !enabled {
                            (p.text_faint, "已暂停")
                        } else if hot_paused {
                            (p.warn, "热键暂停中")
                        } else {
                            (p.ok, "正在运行")
                        };
                        let w = if hot_paused && enabled { 104.0 } else { 88.0 };
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
                        if resp.hovered() {
                            ui.painter()
                                .rect_filled(rect, Rounding::same(4.0), p.surface2);
                        }
                        let painter = ui.painter();
                        painter.circle_filled(Pos2::new(rect.left() + 12.0, rect.center().y), 4.0, color);
                        let g = painter.layout_no_wrap(
                            text.to_owned(),
                            FontId::proportional(size::TEXT_S),
                            if enabled { p.text_muted } else { color },
                        );
                        painter.galley(
                            Pos2::new(rect.left() + 22.0, rect.center().y - g.size().y / 2.0),
                            g,
                            p.text_muted,
                        );
                        if resp
                            .on_hover_text("点击暂停 / 恢复拦截 · 全局热键 Ctrl+Alt+P 临时暂停")
                            .clicked()
                        {
                            toggle = true;
                        }
                    });
                });
                widgets::hairline(ui, p);
            });

        if let Some(t) = clicked {
            self.tab = t;
        }
        if toggle {
            self.toggle_intercept();
        }
        if snip_now {
            self.start_snip();
        }
        if hide {
            self.hide_to_tray(ctx);
        }
    }

    fn status_bar(&mut self, ctx: &egui::Context, p: &Palette) {
        let n_rules = self.cfg.rules.len();
        let hits = self.shared.hits.load(Ordering::Relaxed);
        let seen = self.shared.seen.load(Ordering::Relaxed);
        let save_state = if self.dirty_at.is_some() {
            "保存中…"
        } else {
            "自动保存已开启"
        };
        let warn = self.status.contains("失败") || self.status.contains("未找到");

        TopBottomPanel::bottom("statusbar")
            .frame(
                Frame::default()
                    .fill(p.surface)
                    .inner_margin(Margin::symmetric(size::PAD_X, 0.0)),
            )
            .show(ctx, |ui| {
                let top = ui.available_rect_before_wrap();
                ui.painter().rect_filled(
                    Rect::from_min_size(top.min, Vec2::new(top.width(), 1.0)),
                    Rounding::ZERO,
                    p.border,
                );
                ui.add_space(1.0);
                let roomy = top.width() > 900.0;
                ui.horizontal(|ui| {
                    ui.set_height(size::STATUS_H);
                    ui.add(Label::new(
                        RichText::new(&self.status)
                            .size(size::TEXT_S)
                            .color(if warn { p.danger } else { p.text_muted }),
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let dot = |ui: &mut egui::Ui| {
                            ui.label(RichText::new("·").size(size::TEXT_S).color(p.text_faint));
                        };
                        if roomy {
                            ui.label(
                                RichText::new("Ctrl+1~4 切换页面 · Ctrl+Alt+S 截屏选窗 · Ctrl+Alt+P 暂停")
                                    .size(size::TEXT_XS)
                                    .color(p.text_faint),
                            );
                            dot(ui);
                        }
                        ui.label(
                            RichText::new(save_state).size(size::TEXT_S).color(p.text_muted),
                        );
                        dot(ui);
                        ui.label(
                            RichText::new(format!("已记录 {seen}"))
                                .size(size::TEXT_S)
                                .color(p.text_muted),
                        );
                        dot(ui);
                        ui.label(
                            RichText::new(format!("已拦截 {hits}"))
                                .size(size::TEXT_S)
                                .color(if hits > 0 { p.danger } else { p.text_muted }),
                        );
                        dot(ui);
                        ui.label(
                            RichText::new(format!("{n_rules} 条规则"))
                                .size(size::TEXT_S)
                                .color(p.text_muted),
                        );
                    });
                });
            });
    }

    fn show_toast(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some((msg, t0)) = self.toast.clone() else {
            return;
        };
        let e = t0.elapsed().as_secs_f32();
        if e > 2.4 {
            self.toast = None;
            return;
        }
        let alpha = if e < 0.15 {
            e / 0.15
        } else if e > 2.0 {
            ((2.4 - e) / 0.4).max(0.0)
        } else {
            1.0
        };
        let dy = (1.0 - alpha) * 8.0;

        egui::Area::new(Id::new("defilter_toast"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -54.0 + dy))
            .order(Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                ui.multiply_opacity(alpha);
                Frame::default()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .rounding(6.0)
                    .inner_margin(Margin::symmetric(14.0, 8.0))
                    .shadow(p.shadow)
                    .show(ui, |ui| {
                        ui.label(RichText::new(msg).size(size::TEXT).color(p.text));
                    });
            });
    }

    /// 表格容器：先占表头位，再画数据行，最后用真实列坐标补表头文字
    fn table(
        ui: &mut egui::Ui,
        p: &Palette,
        id: &str,
        has_rows: bool,
        cols: &[(f32, &str, bool)],
        rows: impl FnOnce(&mut egui::Ui),
    ) {
        ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let hdr = if has_rows { Some(widgets::header_slot(ui)) } else { None };
                ui.add_space(2.0);
                rows(ui);
                if let Some(h) = hdr {
                    widgets::header_over(ui, p, h, cols);
                }
            });
    }

    // ---------- 截图选窗 ----------

    /// 取出后台截图线程完成的结果，做成预览纹理并进入确认流程
    fn drain_picks(&mut self, ctx: &egui::Context) {
        for out in snip::drain() {
            match out {
                Outcome::Picked(p) => {
                    let basis = default_basis(&p.info);
                    let pattern = basis.value(&p.info);
                    let tex = if p.preview.is_empty() {
                        None
                    } else {
                        let img = ColorImage::from_rgba_unmultiplied(
                            [p.preview.width as usize, p.preview.height as usize],
                            &p.preview.rgba,
                        );
                        Some(ctx.load_texture(
                            "defilter_pick_preview",
                            img,
                            TextureOptions::LINEAR,
                        ))
                    };
                    let title = if p.info.title.trim().is_empty() {
                        "（无标题窗口）".to_string()
                    } else {
                        p.info.title.clone()
                    };
                    self.status = format!("已选中「{title}」，确认后建立规则");
                    self.pick = Some(PendingPick {
                        info: p.info,
                        tex,
                        basis,
                        pattern,
                        action: Action::Close,
                        act_now: true,
                    });
                }
                Outcome::Cancelled => {
                    self.status = "已取消截屏选择".into();
                }
                Outcome::Failed(e) => {
                    self.notify(format!("截屏选择失败：{e}"));
                }
            }
        }
    }

    /// 截屏选中窗口后的确认卡片
    fn pick_card(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut pick) = self.pick.take() else {
            return;
        };
        // 选中的弹窗常常是置顶窗：确认期间把自己提到最上层，免得卡片被它挡住
        if !self.pick_on_top {
            win::raise_main_window();
            self.pick_on_top = true;
        }
        let mut keep = true;
        let mut resnip = false;
        let mut add: Option<Rule> = None;
        let mut once = false;
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));

        // 背景压暗，把注意力收到卡片上
        egui::Area::new(Id::new("defilter_pick_scrim"))
            .fixed_pos(Pos2::ZERO)
            .order(Order::Middle)
            .interactable(false)
            .show(ctx, |ui| {
                let screen = ctx.screen_rect();
                ui.painter().rect_filled(
                    Rect::from_min_size(screen.min, screen.size()),
                    0.0,
                    Color32::from_black_alpha(if p.dark { 120 } else { 40 }),
                );
            });

        let win = egui::Window::new("确认拦截目标")
            .id(Id::new("defilter_pick_card"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::new(0.0, -12.0))
            .collapsible(false)
            .resizable(false)
            .movable(true)
            .title_bar(false)
            .min_width(540.0)
            .max_width(540.0)
            .frame(
                Frame::default()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .rounding(8.0)
                    .shadow(p.shadow)
                    .inner_margin(Margin::same(18.0)),
            );

        let kv = |ui: &mut egui::Ui, k: &str, v: &str| {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [56.0, 18.0],
                    Label::new(RichText::new(k).size(size::TEXT_S).color(p.text_faint)),
                );
                ui.add(Label::new(RichText::new(v).size(size::TEXT_S).color(p.text)).truncate());
            });
        };

        win.show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(Label::new(
                    RichText::new("确认拦截目标")
                        .size(16.0)
                        .strong()
                        .color(p.text),
                ));
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if widgets::icon_btn(ui, p, "✕", p.danger)
                        .on_hover_text("取消（Esc）")
                        .clicked()
                    {
                        keep = false;
                    }
                });
            });
            ui.add_space(2.0);
            ui.add(Label::new(
                RichText::new("已截取屏幕上的这个窗口，确认后生成规则")
                    .size(size::TEXT_S)
                    .color(p.text_muted),
            ));
            ui.add_space(10.0);

            Frame::default()
                .fill(p.bg)
                .stroke(Stroke::new(1.0_f32, p.border))
                .rounding(4.0)
                .inner_margin(Margin::same(6.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some(tex) = &pick.tex {
                        let sz = tex.size_vec2();
                        let scale = (ui.available_width() / sz.x)
                            .min(220.0 / sz.y)
                            .min(1.0);
                        ui.vertical_centered(|ui| {
                            ui.add(
                                egui::Image::new(tex)
                                    .fit_to_exact_size(sz * scale)
                                    .rounding(3.0),
                            );
                        });
                    } else {
                        ui.add_space(10.0);
                        ui.vertical_centered(|ui| {
                            ui.add(Label::new(
                                RichText::new("该窗口尺寸过小或已关闭，没有可用预览图")
                                    .size(size::TEXT_S)
                                    .color(p.text_faint),
                            ));
                        });
                        ui.add_space(10.0);
                    }
                });

            ui.add_space(10.0);
            let info = pick.info.clone();
            kv(ui, "标题", if info.title.is_empty() { "（空）" } else { &info.title });
            kv(ui, "类名", if info.class.is_empty() { "（空）" } else { &info.class });
            kv(ui, "进程", &format!("{}  ·  PID {}", info.exe, info.pid));
            kv(ui, "尺寸", &format!("{} × {} px", info.width, info.height));
            if info.score >= 4 {
                ui.horizontal(|ui| {
                    ui.add_space(56.0);
                    widgets::pill(ui, &format!("可疑度 {}", info.score), p.danger, p.danger_soft);
                });
            }

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.add(Label::new(
                    RichText::new("匹配依据").size(size::TEXT_S).color(p.text_muted),
                ));
                for (b, text, tip) in [
                    (PickBasis::Title, "标题", "按窗口标题匹配：标题常随内容变化，适合稳定的固定标题"),
                    (PickBasis::Class, "类名", "按窗口类名匹配：最稳定，推荐"),
                    (PickBasis::Exe, "进程名", "按进程名匹配：该程序的所有窗口都会命中"),
                ] {
                    if widgets::chip(ui, p, pick.basis == b, text)
                        .on_hover_text(tip)
                        .clicked()
                        && pick.basis != b
                    {
                        pick.basis = b;
                        pick.pattern = b.value(&info);
                    }
                }
            });
            ui.add_space(6.0);
            ui.add(
                TextEdit::singleline(&mut pick.pattern)
                    .hint_text("匹配内容：支持 * ? 通配符，无通配符时按子串匹配")
                    .desired_width(ui.available_width()),
            );
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                ui.add(Label::new(
                    RichText::new("执行动作").size(size::TEXT_S).color(p.text_muted),
                ));
                egui::ComboBox::from_id_salt("pick_action")
                    .selected_text(pick.action.label())
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for a in Action::ALL {
                            ui.selectable_value(&mut pick.action, a, a.label());
                        }
                    });
                ui.add_space(8.0);
                let mut act = pick.act_now;
                if widgets::switch(ui, p, &mut act)
                    .on_hover_text("开启后，本次选中的窗口立刻按所选动作处理一次")
                    .clicked()
                {
                    pick.act_now = act;
                }
                ui.add(Label::new(
                    RichText::new("同时立即处理该窗口")
                        .size(size::TEXT_S)
                        .color(if pick.act_now { p.text } else { p.text_faint }),
                ));
            });

            ui.add_space(14.0);
            let preview = if pick.pattern.trim().is_empty() {
                format!("规则：{} 包含 «（空）» → {}", pick.basis.label(), pick.action.label())
            } else {
                format!(
                    "规则：{} 包含 «{}» → {}",
                    pick.basis.label(),
                    pick.pattern.trim(),
                    pick.action.label()
                )
            };
            ui.add(Label::new(
                RichText::new(preview).size(size::TEXT_S).color(p.accent),
            ));

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add(Label::new(
                    RichText::new("Enter 添加 · Esc 取消")
                        .size(size::TEXT_XS)
                        .color(p.text_faint),
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_add = !pick.pattern.trim().is_empty();
                    if ui
                        .add_enabled(can_add, widgets::primary("添加规则", p))
                        .on_disabled_hover_text("匹配内容为空")
                        .clicked()
                    {
                        add = Some(Rule::new(
                            RuleKind::Black,
                            pick.pattern.trim(),
                            pick.basis.scope(),
                            pick.action,
                        ));
                        keep = false;
                    }
                    if ui
                        .add(widgets::ghost("仅处理这一次", p, p.text))
                        .on_hover_text("不建立规则，只对当前这个窗口执行一次动作")
                        .clicked()
                    {
                        once = true;
                        keep = false;
                    }
                    if widgets::text_btn(ui, p, "重新截取", p.text_muted).clicked() {
                        resnip = true;
                        keep = false;
                    }
                    if widgets::text_btn(ui, p, "取消", p.text_muted).clicked() {
                        keep = false;
                    }
                });
            });
        });

        if esc {
            keep = false;
        }
        if enter && add.is_none() && keep && !pick.pattern.trim().is_empty() {
            add = Some(Rule::new(
                RuleKind::Black,
                pick.pattern.trim(),
                pick.basis.scope(),
                pick.action,
            ));
            keep = false;
        }

        if let Some(rule) = add {
            let saved_once = pick.act_now;
            self.cfg.rules.push(rule);
            self.touch();
            if saved_once {
                win::perform_async(&pick.info, pick.action);
            }
            let what = pick.basis.label();
            let base = pick.basis.value(&pick.info);
            self.tab = Tab::Rules;
            self.notify(format!("已按{what}「{base}」添加规则"));
        } else if once {
            win::perform_async(&pick.info, pick.action);
            self.notify(format!(
                "已对「{}」执行：{}",
                truncated_title(&pick.info),
                pick.action.label()
            ));
        } else if resnip {
            if !snip::launch() {
                self.notify("截屏选择正在进行中");
            } else {
                self.status = "已重新进入截屏选择".into();
            }
        } else if !keep {
            self.status = "已取消".into();
        }

        if keep {
            self.pick = Some(pick);
            ctx.request_repaint();
        } else if self.pick_on_top {
            win::drop_main_window_topmost();
            self.pick_on_top = false;
        }
    }

    // ---------- 页面：规则 ----------

    fn rules_page(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut changed = false;
        let mut msg: Option<String> = None;
        let rules = &mut self.cfg.rules;
        let rule_filter = &mut self.rule_filter;
        let n_pattern = &mut self.n_pattern;
        let n_scope = &mut self.n_scope;
        let n_action = &mut self.n_action;
        let n_kind = &mut self.n_kind;

        widgets::section(ui, p, "新建规则", |_| {}, |ui| {
            let fixed = 110.0 + 120.0 + 140.0 + 92.0 + 96.0 + 6.0 * 8.0;
            let input_w = (ui.available_width() - fixed).max(160.0);
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(n_pattern)
                        .hint_text("输入关键词，例如：广告弹窗")
                        .desired_width(input_w)
                        .font(TextStyle::Body),
                );
                let black = *n_kind == RuleKind::Black;
                if widgets::chip(ui, p, black, "拦截")
                    .on_hover_text("命中后执行所选动作")
                    .clicked()
                {
                    *n_kind = RuleKind::Black;
                }
                if widgets::chip(ui, p, !black, "放行")
                    .on_hover_text("命中后永不处理，优先级高于拦截规则")
                    .clicked()
                {
                    *n_kind = RuleKind::White;
                }
                egui::ComboBox::from_id_salt("new_action")
                    .selected_text(n_action.label())
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for a in Action::ALL {
                            ui.selectable_value(n_action, a, a.label());
                        }
                    });
                ui.spacing_mut().item_spacing.x = 4.0;
                for (on, label) in [
                    (&mut n_scope.title, "标题"),
                    (&mut n_scope.class, "类名"),
                    (&mut n_scope.exe, "进程"),
                ] {
                    if widgets::chip(ui, p, *on, label).clicked() {
                        *on = !*on;
                    }
                }
                ui.spacing_mut().item_spacing.x = 8.0;
                let can_add = !n_pattern.trim().is_empty() && n_scope.any();
                // 剩余宽度内右对齐：添加按钮固定在行尾
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(can_add, widgets::ghost("添加规则", p, p.text))
                        .on_disabled_hover_text("请输入关键词并至少选择一个匹配范围")
                        .clicked()
                    {
                        rules.push(Rule::new(*n_kind, n_pattern.trim(), *n_scope, *n_action));
                        n_pattern.clear();
                        changed = true;
                        msg = Some("规则已添加".into());
                    }
                });
            });
            ui.add_space(6.0);
            ui.add(Label::new(
                RichText::new("匹配标题 / 类名 / 进程名；支持 * ? 通配符，无通配符时按子串匹配（不区分大小写）")
                    .size(size::TEXT_S)
                    .color(p.text_faint),
            ));
        });

        ui.add_space(20.0);

        let n = rules.len();
        let filter = rule_filter.trim().to_lowercase();
        let mut remove: Option<usize> = None;
        let mut mv: Option<(usize, isize)> = None;

        widgets::section(
            ui,
            p,
            &format!("规则列表  {n}"),
            |ui| {
                widgets::search_box(ui, rule_filter, "搜索规则", 180.0);
            },
            |ui| {
                let (c_switch, c_kind, c_scope, c_action, c_order, c_del, gap) =
                    (36.0, 56.0, 140.0, 104.0, 48.0, 28.0, 8.0);
                let c_pattern = (ui.available_width() - 10.0
                    - (c_switch + c_kind + c_scope + c_action + c_order + c_del + gap * 6.0))
                .max(110.0);
                let cols: [(f32, &str, bool); 7] = [
                    (c_switch, "", false),
                    (c_pattern, "匹配内容", false),
                    (c_kind, "类型", false),
                    (c_scope, "范围", false),
                    (c_action, "动作", false),
                    (c_order, "顺序", true),
                    (c_del, "", true),
                ];

                Self::table(ui, p, "rules_scroll", n > 0, &cols, |ui| {
                    if n == 0 {
                        widgets::empty_state(
                            ui,
                            p,
                            "还没有规则",
                            "在上方输入关键词添加一条，或点「截屏选窗」直接选中弹窗",
                        );
                        return;
                    }
                    let mut shown = 0;
                    for (i, rule) in rules.iter_mut().enumerate() {
                        if !filter.is_empty() && !rule.pattern.to_lowercase().contains(&filter) {
                            continue;
                        }
                        shown += 1;
                        let accent = if !rule.enabled {
                            None
                        } else if rule.kind == RuleKind::Black {
                            Some(p.danger)
                        } else {
                            Some(p.ok)
                        };
                        widgets::row(ui, p, size::ROW_H, accent, |ui| {
                            widgets::cell(ui, c_switch, |ui| {
                                if widgets::switch(ui, p, &mut rule.enabled).clicked() {
                                    changed = true;
                                }
                            });
                            widgets::cell(ui, c_pattern, |ui| {
                                if ui
                                    .add(
                                        TextEdit::singleline(&mut rule.pattern)
                                            .frame(false)
                                            .hint_text("关键词")
                                            .desired_width(c_pattern - 12.0)
                                            .font(TextStyle::Body),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            });
                            widgets::cell(ui, c_kind, |ui| {
                                let black = rule.kind == RuleKind::Black;
                                if widgets::pill(
                                    ui,
                                    rule.kind.label(),
                                    if black { p.danger } else { p.ok },
                                    if black { p.danger_soft } else { p.ok_soft },
                                )
                                .on_hover_text("点击切换「拦截 / 放行」")
                                .clicked()
                                {
                                    rule.kind = if black {
                                        RuleKind::White
                                    } else {
                                        RuleKind::Black
                                    };
                                    changed = true;
                                }
                            });
                            widgets::cell(ui, c_scope, |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for (on, label) in [
                                    (&mut rule.scope.title, "标题"),
                                    (&mut rule.scope.class, "类名"),
                                    (&mut rule.scope.exe, "进程"),
                                ] {
                                    if widgets::chip(ui, p, *on, label).clicked() {
                                        *on = !*on;
                                        changed = true;
                                    }
                                }
                            });
                            widgets::cell(ui, c_action, |ui| {
                                let mut action = rule.action;
                                egui::ComboBox::from_id_salt(("act", i))
                                    .selected_text(action.label())
                                    .width(c_action - 8.0)
                                    .show_ui(ui, |ui| {
                                        for a in Action::ALL {
                                            ui.selectable_value(&mut action, a, a.label());
                                        }
                                    });
                                if action != rule.action {
                                    rule.action = action;
                                    changed = true;
                                }
                            });
                            widgets::cell(ui, c_order, |ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                if widgets::icon_btn(ui, p, "▲", p.text)
                                    .on_hover_text("上移：更早匹配")
                                    .clicked()
                                    && i > 0
                                {
                                    mv = Some((i, -1));
                                }
                                if widgets::icon_btn(ui, p, "▼", p.text)
                                    .on_hover_text("下移：更晚匹配")
                                    .clicked()
                                    && i + 1 < n
                                {
                                    mv = Some((i, 1));
                                }
                            });
                            widgets::cell(ui, c_del, |ui| {
                                if widgets::icon_btn(ui, p, "×", p.danger)
                                    .on_hover_text("删除这条规则")
                                    .clicked()
                                {
                                    remove = Some(i);
                                }
                            });
                        });
                    }
                    if shown == 0 {
                        widgets::empty_state(ui, p, "没有匹配的规则", "换一个关键词搜索");
                    }
                });
            },
        );

        if let Some(i) = remove {
            self.cfg.rules.remove(i);
            changed = true;
            msg = Some("规则已删除".into());
        }
        if let Some((i, d)) = mv {
            let j = (i as isize + d) as usize;
            self.cfg.rules.swap(i, j);
            changed = true;
        }
        if changed {
            self.touch();
        }
        if let Some(m) = msg {
            self.notify(m);
        }
    }

    fn start_snip(&mut self) {
        if snip::is_running() {
            self.notify("截屏选择已经在进行中");
            return;
        }
        if snip::launch() {
            self.status = "截屏选择中：单击弹窗或拖动框选，右键 / Esc 取消".into();
        } else {
            self.notify("截屏选择启动失败");
        }
    }

    // ---------- 页面：日志 ----------

    fn logs_page(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let logs = &self.logs;
        let log_filter = &mut self.log_filter;
        let hits_only = &mut self.hits_only;
        let thr = self.cfg.heuristic_threshold;
        let hits_n = logs.iter().filter(|l| l.hit).count();
        let total = logs.len();
        let filter = log_filter.trim().to_lowercase();
        let mut add_rule: Option<Rule> = None;
        let mut clear = false;
        let hits_only_flag = std::cell::Cell::new(*hits_only);

        widgets::section(
            ui,
            p,
            &format!("拦截与记录  {total}"),
            |ui| {
                if widgets::text_btn(ui, p, "清空", p.text_muted)
                    .on_hover_text("清空内存中的日志（不影响规则）")
                    .clicked()
                {
                    clear = true;
                }
                widgets::search_box(ui, log_filter, "搜索标题 / 类名 / 进程", 220.0);
                if widgets::chip(ui, p, hits_only_flag.get(), &format!("仅拦截 {hits_n}"))
                    .on_hover_text("只显示命中规则的记录")
                    .clicked()
                {
                    hits_only_flag.set(!hits_only_flag.get());
                }
                if widgets::chip(ui, p, !hits_only_flag.get(), "全部")
                    .on_hover_text("显示拦截记录与学习模式记录")
                    .clicked()
                {
                    hits_only_flag.set(false);
                }
            },
            |ui| {
                let avail = ui.available_width() - 10.0;
                let wide = avail > 760.0;
                let (c_time, c_type, c_action, c_exe, c_score, c_ops, gap) =
                    (64.0, 52.0, 80.0, 160.0, 40.0, 76.0, 8.0);
                let c_class = if wide { 150.0 } else { 0.0 };
                let c_title = (avail
                    - (c_time + c_type + c_action + c_class + c_exe + c_score + c_ops)
                    - gap * 7.0)
                    .max(120.0);
                let mut cols: Vec<(f32, &str, bool)> = vec![
                    (c_time, "时间", false),
                    (c_type, "类型", false),
                    (c_action, "动作", false),
                    (c_title, "标题", false),
                ];
                if wide {
                    cols.push((c_class, "类名", false));
                }
                cols.push((c_exe, "进程", false));
                cols.push((c_score, "得分", true));
                cols.push((c_ops, "", true));

                Self::table(ui, p, "logs_scroll", total > 0, &cols, |ui| {
                    if total == 0 {
                        widgets::empty_state(
                            ui,
                            p,
                            "暂无记录",
                            "弹窗被拦截、或开启「学习模式」后新窗口出现时，会记录在这里",
                        );
                        return;
                    }
                    let mut shown = 0;
                    for item in logs.iter() {
                        if hits_only_flag.get() && !item.hit {
                            continue;
                        }
                        if !filter.is_empty() {
                            let hay = format!(
                                "{} {} {}",
                                item.info.title, item.info.class, item.info.exe
                            )
                            .to_lowercase();
                            if !hay.contains(&filter) {
                                continue;
                            }
                        }
                        shown += 1;
                        let accent = if item.hit { Some(p.danger) } else { None };
                        let title = if item.info.title.is_empty() {
                            "(无标题)".to_string()
                        } else {
                            item.info.title.clone()
                        };
                        let reason = item.reason.clone();
                        let exe = format!("{} ({})", item.info.exe, item.info.pid);
                        let suspect = item.info.score >= thr;

                        let resp = widgets::row(ui, p, size::ROW_H, accent, |ui| {
                            widgets::cell(ui, c_time, |ui| {
                                ui.add(Label::new(
                                    RichText::new(&item.ts)
                                        .monospace()
                                        .size(size::TEXT_XS)
                                        .color(p.text_faint),
                                ));
                            });
                            widgets::cell(ui, c_type, |ui| {
                                if item.hit {
                                    widgets::pill(ui, "拦截", p.danger, p.danger_soft);
                                } else {
                                    widgets::pill(ui, "记录", p.text_muted, p.surface3);
                                }
                            });
                            widgets::cell(ui, c_action, |ui| {
                                ui.add(Label::new(
                                    RichText::new(&item.action).size(size::TEXT_S).color(p.text),
                                ));
                            });
                            widgets::cell(ui, c_title, |ui| {
                                ui.add(Label::new(RichText::new(&title).size(size::TEXT_S)).truncate());
                            });
                            if wide {
                                widgets::cell(ui, c_class, |ui| {
                                    ui.add(
                                        Label::new(
                                            RichText::new(&item.info.class)
                                                .size(size::TEXT_S)
                                                .color(p.text_muted),
                                        )
                                        .truncate(),
                                    );
                                });
                            }
                            widgets::cell(ui, c_exe, |ui| {
                                ui.add(
                                    Label::new(
                                        RichText::new(&exe).size(size::TEXT_S).color(p.text_muted),
                                    )
                                    .truncate(),
                                );
                            });
                            widgets::cell(ui, c_score, |ui| {
                                let (fg, bg) = if suspect {
                                    (p.danger, p.danger_soft)
                                } else {
                                    (p.text_faint, p.surface2)
                                };
                                widgets::pill(ui, &item.info.score.to_string(), fg, bg);
                            });
                            widgets::cell(ui, c_ops, |ui| {
                                if widgets::text_btn(ui, p, "加入拦截", p.accent)
                                    .on_hover_text(format!("按进程名 {} 建立关闭规则", item.info.exe))
                                    .clicked()
                                {
                                    add_rule = Some(Rule::new(
                                        RuleKind::Black,
                                        item.info.exe.clone(),
                                        Scope {
                                            exe: true,
                                            ..Default::default()
                                        },
                                        Action::Close,
                                    ));
                                }
                            });
                        });
                        resp.on_hover_text(reason.as_str());
                    }
                    if shown == 0 {
                        widgets::empty_state(ui, p, "没有匹配的记录", "调整筛选或搜索关键词");
                    }
                });
            },
        );

        self.hits_only = hits_only_flag.get();
        if clear {
            self.logs.clear();
            self.notify("日志已清空");
        }
        if let Some(r) = add_rule {
            self.cfg.rules.push(r);
            self.touch();
            self.notify("已按进程名添加拦截规则，可在「拦截规则」中调整");
        }
    }

    // ---------- 页面：窗口扫描 ----------

    fn windows_page(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let scan = &self.scan;
        let scan_filter = &mut self.scan_filter;
        let scan_suspect = &mut self.scan_suspect;
        let total = scan.len();
        let thr = self.cfg.heuristic_threshold;
        let filter = scan_filter.trim().to_lowercase();
        let mut refresh = false;
        let mut add_rule: Option<Rule> = None;
        let mut close: Option<win::WinInfo> = None;
        let suspect_flag = std::cell::Cell::new(*scan_suspect);

        widgets::section(
            ui,
            p,
            &format!("当前桌面  {total} 个可见窗口"),
            |ui| {
                if widgets::text_btn(ui, p, "刷新", p.text_muted)
                    .on_hover_text("重新枚举当前桌面上所有可见的顶层窗口")
                    .clicked()
                {
                    refresh = true;
                }
                widgets::search_box(ui, scan_filter, "过滤：标题 / 类名 / 进程", 220.0);
                if widgets::chip(ui, p, suspect_flag.get(), "仅可疑")
                    .on_hover_text(format!("只显示启发式得分 ≥ {thr} 的窗口"))
                    .clicked()
                {
                    suspect_flag.set(!suspect_flag.get());
                }
            },
            |ui| {
                let avail = ui.available_width() - 10.0;
                let wide = avail > 700.0;
                let (c_exe, c_score, c_ops, gap) = (160.0, 44.0, 136.0, 8.0);
                let (c_class, c_size) = if wide { (150.0, 80.0) } else { (0.0, 0.0) };
                let c_title = (avail - (c_exe + c_score + c_ops + c_class + c_size) - gap * 5.0)
                    .max(120.0);

                let mut cols: Vec<(f32, &str, bool)> = vec![(c_title, "标题", false)];
                if wide {
                    cols.push((c_class, "类名", false));
                }
                cols.push((c_exe, "进程", false));
                if wide {
                    cols.push((c_size, "尺寸", false));
                }
                cols.push((c_score, "得分", true));
                cols.push((c_ops, "操作", true));

                Self::table(ui, p, "scan_scroll", total > 0, &cols, |ui| {
                    if total == 0 {
                        widgets::empty_state(ui, p, "还没有扫描", "点击「刷新」枚举当前桌面上可见的顶层窗口");
                        return;
                    }
                    let mut shown = 0;
                    for info in scan.iter() {
                        if suspect_flag.get() && info.score < thr {
                            continue;
                        }
                        if !filter.is_empty() {
                            let hay = format!("{} {} {}", info.title, info.class, info.exe)
                                .to_lowercase();
                            if !hay.contains(&filter) {
                                continue;
                            }
                        }
                        shown += 1;
                        let suspect = info.score >= thr;
                        let accent = if suspect { Some(p.danger) } else { None };
                        let title = if info.title.is_empty() {
                            "(无标题)".to_string()
                        } else {
                            info.title.clone()
                        };
                        let exe = format!("{} ({})", info.exe, info.pid);
                        let size = info.size_label();

                        let resp = widgets::row(ui, p, size::ROW_H, accent, |ui| {
                            widgets::cell(ui, c_title, |ui| {
                                ui.add(Label::new(RichText::new(&title).size(size::TEXT_S)).truncate());
                            });
                            if wide {
                                widgets::cell(ui, c_class, |ui| {
                                    ui.add(
                                        Label::new(
                                            RichText::new(&info.class)
                                                .size(size::TEXT_S)
                                                .color(p.text_muted),
                                        )
                                        .truncate(),
                                    );
                                });
                            }
                            widgets::cell(ui, c_exe, |ui| {
                                ui.add(
                                    Label::new(RichText::new(&exe).size(size::TEXT_S).color(p.text_muted))
                                        .truncate(),
                                );
                            });
                            if wide {
                                widgets::cell(ui, c_size, |ui| {
                                    ui.add(Label::new(
                                        RichText::new(&size).size(size::TEXT_S).color(p.text_faint),
                                    ));
                                });
                            }
                            widgets::cell(ui, c_score, |ui| {
                                let (fg, bg) = if suspect {
                                    (p.danger, p.danger_soft)
                                } else {
                                    (p.text_faint, p.surface2)
                                };
                                widgets::pill(ui, &info.score.to_string(), fg, bg);
                            });
                            widgets::cell(ui, c_ops, |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if widgets::text_btn(ui, p, "加入拦截", p.accent)
                                    .on_hover_text(format!("按进程名 {} 建立关闭规则", info.exe))
                                    .clicked()
                                {
                                    add_rule = Some(Rule::new(
                                        RuleKind::Black,
                                        info.exe.clone(),
                                        Scope {
                                            exe: true,
                                            ..Default::default()
                                        },
                                        Action::Close,
                                    ));
                                }
                                if widgets::text_btn(ui, p, "关闭一次", p.text_muted)
                                    .on_hover_text("立即关闭这个窗口（不建立规则）")
                                    .clicked()
                                {
                                    close = Some(info.clone());
                                }
                            });
                        });
                        resp.on_hover_text(format!(
                            "得分 {} · {}×{} · {}",
                            info.score, info.width, info.height, info.class
                        ));
                    }
                    if shown == 0 {
                        widgets::empty_state(ui, p, "没有匹配的窗口", "调整过滤词或关闭「仅可疑」");
                    }
                });
            },
        );

        self.scan_suspect = suspect_flag.get();
        if refresh {
            self.scan = win::top_windows();
            self.notify(format!("已扫描到 {} 个可见窗口", self.scan.len()));
        }
        if let Some(r) = add_rule {
            self.cfg.rules.push(r);
            self.touch();
            self.notify("已按进程名添加拦截规则");
        }
        if let Some(info) = close {
            win::perform_async(&info, Action::Close);
            self.notify(format!("已向「{}」发送关闭指令", info.exe));
        }
    }

    // ---------- 页面：设置 ----------

    fn settings_page(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut changed = false;
        let mut auto: Option<bool> = None;
        let mut reset = false;
        let sys_dark = self.sys_dark;
        let dark = self.dark;

        ScrollArea::vertical()
            .id_salt("settings_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(760.0);

                widgets::section(ui, p, "拦截行为", |_| {}, |ui| {
                    if widgets::switch_row(
                        ui,
                        p,
                        "学习模式",
                        "记录所有新出现的顶层窗口，不自动拦截；日志每行可一键「加入拦截」",
                        &mut self.cfg.learn_mode,
                    ) {
                        changed = true;
                    }
                    widgets::hairline(ui, p);
                    if widgets::switch_row(
                        ui,
                        p,
                        "启发式判定",
                        "按窗口特征打分：自绘无边框 + 无父窗 + 置顶 + 工具窗样式 + 小面积 + 标题含广告词。\
                         对所有程序生效，可能误伤正常的自绘窗口，默认关闭",
                        &mut self.cfg.heuristic,
                    ) {
                        changed = true;
                    }
                    ui.add_enabled_ui(self.cfg.heuristic, |ui| {
                        ui.horizontal(|ui| {
                            ui.add_space(4.0);
                            ui.add(Label::new(
                                RichText::new("命中阈值").size(size::TEXT).color(p.text),
                            ));
                            let before = self.cfg.heuristic_threshold;
                            ui.add(
                                egui::Slider::new(&mut self.cfg.heuristic_threshold, 2..=12)
                                    .show_value(true),
                            );
                            if before != self.cfg.heuristic_threshold {
                                changed = true;
                            }
                            ui.add(Label::new(
                                RichText::new(format!(
                                    "分数 ≥ {} 的窗口会被隐藏",
                                    self.cfg.heuristic_threshold
                                ))
                                .size(size::TEXT_S)
                                .color(p.text_muted),
                            ));
                        });
                    });
                });

                ui.add_space(22.0);
                widgets::section(ui, p, "托盘与启动", |_| {}, |ui| {
                    if widgets::switch_row(
                        ui,
                        p,
                        "关闭窗口时收进托盘",
                        "关闭主窗口后程序继续在后台拦截，任务栏右下角的托盘图标表示正在运行：\
                         左键打开主界面，右键可暂停拦截或退出；取消勾选则关闭窗口即退出",
                        &mut self.cfg.close_to_tray,
                    ) {
                        changed = true;
                    }
                    widgets::hairline(ui, p);
                    if widgets::switch_row(
                        ui,
                        p,
                        "开机自动启动",
                        "写入当前用户注册表 HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run，\
                         不需要管理员权限。开机时以 --silent 静默启动：只起拦截与托盘图标，不弹主窗口，\
                         左键托盘图标即可打开界面",
                        &mut self.autostart,
                    ) {
                        auto = Some(self.autostart);
                    }
                });

                ui.add_space(22.0);
                widgets::section(ui, p, "外观", |_| {}, |ui| {
                    ui.horizontal(|ui| {
                        let th = self.cfg.theme;
                        if widgets::chip(ui, p, th == Theme::System, "跟随系统").clicked() {
                            self.cfg.theme = Theme::System;
                            changed = true;
                        }
                        if widgets::chip(ui, p, th == Theme::Light, "浅色").clicked() {
                            self.cfg.theme = Theme::Light;
                            changed = true;
                        }
                        if widgets::chip(ui, p, th == Theme::Dark, "深色").clicked() {
                            self.cfg.theme = Theme::Dark;
                            changed = true;
                        }
                        ui.add(Label::new(
                            RichText::new(format!(
                                "当前显示：{}（系统偏好：{}）",
                                if dark { "深色" } else { "浅色" },
                                if sys_dark { "深色" } else { "浅色" }
                            ))
                            .size(size::TEXT_S)
                            .color(p.text_muted),
                        ));
                    });
                });

                ui.add_space(22.0);
                widgets::section(ui, p, "配置文件", |_| {}, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width(440.0);
                            ui.add(
                                Label::new(
                                    RichText::new(self.path.display().to_string())
                                        .monospace()
                                        .size(size::TEXT_S)
                                        .color(p.text),
                                )
                                .wrap(),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let confirming = self
                                .reset_confirm_at
                                .map_or(false, |t| t.elapsed() < Duration::from_secs(3));
                            let btn = if confirming {
                                widgets::danger("再次点击确认恢复", p)
                            } else {
                                widgets::ghost("恢复默认规则", p, p.danger)
                            };
                            if ui
                                .add(btn)
                                .on_hover_text("用内置的默认规则替换当前全部规则（其它设置保留）")
                                .clicked()
                            {
                                if confirming {
                                    reset = true;
                                    self.reset_confirm_at = None;
                                } else {
                                    self.reset_confirm_at = Some(Instant::now());
                                }
                            }
                            if widgets::text_btn(ui, p, "打开所在文件夹", p.text_muted)
                                .on_hover_text("在资源管理器中定位配置文件")
                                .clicked()
                            {
                                let path = self.path.clone();
                                let _ = std::process::Command::new("explorer.exe")
                                    .arg(format!("/select,{}", path.display()))
                                    .spawn();
                            }
                            if widgets::text_btn(ui, p, "复制路径", p.text_muted).clicked() {
                                ui.ctx().copy_text(self.path.display().to_string());
                                self.notify("路径已复制到剪贴板");
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.add(Label::new(
                        RichText::new("修改后 500ms 内自动保存；删除该文件即可恢复默认规则")
                            .size(size::TEXT_S)
                            .color(p.text_faint),
                    ));
                });

                ui.add_space(22.0);
                widgets::section(ui, p, "关于", |_| {}, |ui| {
                    ui.add(Label::new(
                        RichText::new(format!(
                            "DeFilter {} · Windows 桌面弹窗拦截器 · 不注入、不提权、无驱动",
                            env!("CARGO_PKG_VERSION")
                        ))
                        .size(size::TEXT_S)
                        .color(p.text_muted),
                    ));
                    ui.add_space(4.0);
                    egui::CollapsingHeader::new(
                        RichText::new("工作原理").size(size::TEXT_S).color(p.text),
                    )
                    .id_salt("how_it_works")
                    .default_open(false)
                    .show(ui, |ui| {
                        for line in [
                            "通过 SetWinEventHook(EVENT_OBJECT_SHOW) 在独立线程监听全局顶层窗口显示事件，不注入任何进程，普通权限即可运行。",
                            "窗口显示后延迟 90ms 读取标题 / 类名 / 进程名 / 窗口样式，再按规则表判定。",
                            "「关闭窗口」先发 WM_CLOSE；150ms 后窗口仍在则强制隐藏，用于对抗不响应关闭消息的广告窗。",
                            "全局热键 Ctrl+Alt+P 临时暂停 / 恢复拦截；页面快捷键 Ctrl+1 ~ Ctrl+4。",
                        ] {
                        ui.add(Label::new(
                            RichText::new(format!("· {line}"))
                                .size(size::TEXT_S)
                                .color(p.text_muted),
                        ));
                        }
                    });
                    egui::CollapsingHeader::new(
                        RichText::new("已知限制").size(size::TEXT_S).color(p.text),
                    )
                    .id_salt("limits")
                    .default_open(false)
                    .show(ui, |ui| {
                        for line in [
                            "管理员权限运行的广告进程，普通权限下只能关闭其窗口，无法结束进程。",
                            "以 UAC 提权对话框、系统通知中心、UWP 通知形式出现的推广内容不在窗口事件范畴。",
                            "Windows 11 默认可能把托盘图标收进「溢出」区域，可在任务栏设置中把 DeFilter 设为始终显示。",
                        ] {
                        ui.add(Label::new(
                            RichText::new(format!("· {line}"))
                                .size(size::TEXT_S)
                                .color(p.text_muted),
                        ));
                        }
                    });
                    if !self.font_ok {
                        ui.add_space(6.0);
                        ui.add(Label::new(
                            RichText::new(
                                "未加载到中文字体，界面可能出现方块。请确认 C:\\Windows\\Fonts\\simhei.ttf 存在。",
                            )
                            .color(p.danger)
                            .size(size::TEXT_S),
                        ));
                    }
                });
                ui.add_space(16.0);
            });

        if let Some(v) = auto {
            if win::set_autostart(v) {
                self.notify(if v { "已设置开机自启" } else { "已取消开机自启" });
            } else {
                self.autostart = !v;
                self.notify("注册表写入失败");
            }
        }
        if reset {
            self.cfg.rules = Config::default().rules;
            changed = true;
            self.notify("已恢复默认规则");
        }
        if changed {
            self.touch();
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 静默启动兜底：窗口即使被后端按默认方式显示出来，也在第一帧立刻收回，
        // 不弹主窗口、不抢焦点；托盘图标与拦截线程照常工作。
        if self.silent_start {
            self.silent_start = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        // 给主窗口打标记，第二次双击 exe 时才能跨进程把它叫出来
        if !self.marked {
            self.marked = true;
            win::mark_main_window();
        }

        self.pump();
        self.drain_picks(ctx);
        self.handle_keys(ctx);
        self.handle_tray(ctx);

        // 跟随系统时，系统切换深浅色要跟着走（每 3 秒查一次注册表）
        if self.cfg.theme == Theme::System && self.sys_checked_at.elapsed() > Duration::from_secs(3) {
            self.sys_checked_at = Instant::now();
            self.sys_dark = win::system_prefers_dark();
        }
        let dark = self.cfg.theme.resolve(self.sys_dark);
        if dark != self.dark {
            self.dark = dark;
            theme::apply(ctx, &palette(dark));
        }
        let p = palette(dark);

        // 切到「窗口扫描」时自动刷新，省一次手点
        if self.last_tab != Some(self.tab) {
            if self.tab == Tab::Windows {
                self.scan = win::top_windows();
            }
            self.last_tab = Some(self.tab);
        }

        self.tab_bar(ctx, &p);
        self.status_bar(ctx, &p);

        CentralPanel::default()
            .frame(
                Frame::default()
                    .fill(p.surface)
                    .inner_margin(Margin::symmetric(size::PAD_X, size::PAD_Y)),
            )
            .show(ctx, |ui| match self.tab {
                Tab::Rules => self.rules_page(ui, &p),
                Tab::Logs => self.logs_page(ui, &p),
                Tab::Windows => self.windows_page(ui, &p),
                Tab::Settings => self.settings_page(ui, &p),
            });

        self.persist();
        self.pick_card(ctx, &p);
        self.show_toast(ctx, &p);
        self.sync_tray();

        let busy = self.toast.is_some()
            || self.dirty_at.is_some()
            || self.reset_confirm_at.is_some()
            || self.pick.is_some()
            || snip::is_running();
        ctx.request_repaint_after(Duration::from_millis(if busy { 50 } else { 250 }));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        tray::exit_acked();
        tray::remove();
        let _ = config::save(&self.path, &self.cfg);
    }
}
