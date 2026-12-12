//! 界面总装（Dioxus 版）：顶部页签栏（品牌 · 页签 · 状态与主操作）+ 内容区 + 状态栏，
//! 四个页面（规则 / 日志 / 窗口扫描 / 设置），外加 Toast、截屏确认卡片。
//!
//! ## 结构
//! - [`Store`]：全部界面状态，一律用 `Signal` 表达。它实现 `Copy`，可以随意塞进事件闭包。
//! - [`AppCtx`]：进程级只读上下文（后端 `Shared`、日志接收端、配置路径），启动时装进
//!   [`static CTX`]，避免每个回调都要捕获一份。
//! - 轮询：WebView 的 `setInterval` 通过 `document::eval` 把 tick 送回 Rust，驱动日志抽取、
//!   托盘命令、截屏结果、自动保存、主题跟随等「后台 → 界面」的单向同步。
//!
//! ## 与旧版（egui 立即模式）的差异
//! - 布局、间距、配色全部交给 CSS（`theme::BASE_CSS`），表格用 CSS Grid，不再手工测量列宽；
//! - 状态从 `App` 的字段搬进信号，页面是独立组件，只有订阅到变化的页面才会重渲染；
//! - 窗口的显示/隐藏/退出走 tao + Win32，关闭窗口的行为由「隐藏后检测」统一处理。

pub mod icon;
mod logs;
mod rules;
mod scan;
mod settings;
pub(crate) mod theme;
mod widgets;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use dioxus::prelude::*;

use crate::config::{self, Action, Config, Rule, RuleKind, Scope, Theme};
use crate::snip::{self, Outcome};
use crate::tray::{self, TrayCmd};
use crate::update::{self, Phase};
use crate::win::{self, LogItem, Shared};

// ---------- 进程级上下文 ----------

/// 启动时装入：后端共享状态、日志接收端、配置文件路径
pub struct AppCtx {
    pub shared: Arc<Shared>,
    pub rx: Arc<Mutex<Receiver<LogItem>>>,
    pub path: PathBuf,
    pub silent: bool,
    pub initial: Config,
}

static CTX: OnceLock<AppCtx> = OnceLock::new();

pub fn install_ctx(ctx: AppCtx) {
    let _ = CTX.set(ctx);
}

pub(crate) fn ctx() -> &'static AppCtx {
    CTX.get().expect("AppCtx 未初始化")
}

/// 日志保留上限：界面只展示最近 600 条，内存与渲染成本都按这个上界控制
const MAX_LOGS: usize = 600;

// ---------- 页签 ----------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Rules,
    Logs,
    Windows,
    Settings,
}

impl Tab {
    pub fn title(self) -> &'static str {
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

    /// 页头副标题：一句话说明这一页在做什么
    fn subtitle(self) -> &'static str {
        match self {
            Tab::Rules => "命中后按规则执行动作；放行规则优先级高于拦截规则",
            Tab::Logs => "窗口事件与拦截结果的实时记录，行悬停可看判定原因",
            Tab::Windows => "枚举当前桌面上可见的顶层窗口，可疑项按启发式得分标记",
            Tab::Settings => "拦截行为、托盘与启动、外观与配置文件",
        }
    }

    /// 侧边栏图标名（对应 `widgets::nav_icon`）
    fn icon(self) -> &'static str {
        match self {
            Tab::Rules => "rules",
            Tab::Logs => "logs",
            Tab::Windows => "scan",
            Tab::Settings => "settings",
        }
    }

    fn from_env(v: &str) -> Option<Tab> {
        match v {
            "rules" => Some(Tab::Rules),
            "logs" => Some(Tab::Logs),
            "windows" => Some(Tab::Windows),
            "settings" => Some(Tab::Settings),
            _ => None,
        }
    }
}

// ---------- 匹配依据 ----------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PickBasis {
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
            PickBasis::Exe => "进程",
        }
    }

    fn tip(self) -> &'static str {
        match self {
            PickBasis::Title => "按窗口标题匹配：标题常随内容变化，适合稳定的固定标题",
            PickBasis::Class => "按窗口类名匹配：最稳定，推荐",
            PickBasis::Exe => "按进程名匹配：该程序的所有窗口都会命中",
        }
    }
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

/// 截图选中后、确认建规则前的一次待处理目标
#[derive(Clone)]
pub struct PickTarget {
    pub info: win::WinInfo,
    /// PNG data URL；窗口过小或已关闭时为空
    pub preview: Option<String>,
}

// ---------- 状态 ----------

#[derive(Clone, Copy)]
pub struct Store {
    pub cfg: Signal<Config>,
    pub tab: Signal<Tab>,
    pub logs: Signal<Vec<LogItem>>,
    pub status: Signal<String>,
    pub toast: Signal<Option<(String, Instant)>>,
    /// 最后一次修改的时间点（None = 已同步到磁盘）
    pub dirty_at: Signal<Option<Instant>>,
    pub scan: Signal<Vec<win::WinInfo>>,
    pub last_tab: Signal<Option<Tab>>,
    // 新建规则表单
    pub n_pattern: Signal<String>,
    pub n_scope: Signal<Scope>,
    pub n_action: Signal<Action>,
    pub n_kind: Signal<RuleKind>,
    // 列表筛选
    pub rule_filter: Signal<String>,
    pub log_filter: Signal<String>,
    pub hits_only: Signal<bool>,
    pub scan_filter: Signal<String>,
    pub scan_suspect: Signal<bool>,
    // 环境
    pub autostart: Signal<bool>,
    pub dark: Signal<bool>,
    pub sys_dark: Signal<bool>,
    pub sys_checked_at: Signal<Instant>,
    pub reset_confirm_at: Signal<Option<Instant>>,
    pub hits: Signal<u64>,
    pub seen: Signal<u64>,
    pub hot_paused: Signal<bool>,
    pub snip_busy: Signal<bool>,
    pub tray_hint_shown: Signal<bool>,
    // 主窗口可见性（关闭 → 托盘 / 退出 的判定）
    pub visible: Signal<bool>,
    pub hide_by_app: Signal<bool>,
    pub tip_state: Signal<(u64, bool)>,
    // 自动更新
    pub upd: Signal<update::View>,
    /// 本进程启动时刻：自动检查要等界面稳定几秒再发起
    pub boot_at: Signal<Instant>,
    /// 本进程已发起过自动检查（只发起一次）
    pub auto_checked: Signal<bool>,
    /// 已提示过的更新事件 key（避免同一版本反复弹提示）
    pub upd_note: Signal<String>,
    // 截屏确认卡片
    pub pick: Signal<Option<PickTarget>>,
    pub pick_basis: Signal<PickBasis>,
    pub pick_pattern: Signal<String>,
    pub pick_action: Signal<Action>,
    pub pick_act: Signal<bool>,
}

/// `Signal` 的写入方法（`set` / `with_mut` / `write`）取 `&mut self`，而信号句柄本身是
/// `Copy` 的。`Store` 到处以 `&self` 传递，这里补一层 `&self` 的写入入口：
/// 复制一份句柄再写，语义完全等价（副本指向同一块数据）。
pub trait SigExt<T: 'static> {
    fn put(&self, value: T);
    fn edit<O>(&self, f: impl FnOnce(&mut T) -> O) -> O;
}

impl<T: 'static> SigExt<T> for Signal<T> {
    fn put(&self, value: T) {
        let mut sig = *self;
        sig.set(value);
    }

    fn edit<O>(&self, f: impl FnOnce(&mut T) -> O) -> O {
        let mut sig = *self;
        sig.with_mut(f)
    }
}

/// 为每个信号生成一个同名读取方法：`s.cfg()` 等价于 `(s.cfg)()`。
/// 这样调用处读起来像访问器，也不用到处写括号；方法名与字段同名在 Rust 里合法
/// （字段访问 `s.cfg` 与方法调用 `s.cfg()` 各走各的命名空间）。
macro_rules! signal_getters {
    ($($name:ident : $ty:ty),* $(,)?) => {
        impl Store {
            $(
                #[inline]
                pub fn $name(&self) -> $ty {
                    (self.$name)()
                }
            )*
        }
    };
}

signal_getters! {
    cfg: Config,
    tab: Tab,
    logs: Vec<LogItem>,
    status: String,
    toast: Option<(String, Instant)>,
    dirty_at: Option<Instant>,
    scan: Vec<win::WinInfo>,
    last_tab: Option<Tab>,
    n_pattern: String,
    n_scope: Scope,
    n_action: Action,
    n_kind: RuleKind,
    rule_filter: String,
    log_filter: String,
    hits_only: bool,
    scan_filter: String,
    scan_suspect: bool,
    autostart: bool,
    dark: bool,
    sys_dark: bool,
    sys_checked_at: Instant,
    reset_confirm_at: Option<Instant>,
    hits: u64,
    seen: u64,
    hot_paused: bool,
    snip_busy: bool,
    tray_hint_shown: bool,
    visible: bool,
    hide_by_app: bool,
    tip_state: (u64, bool),
    upd: update::View,
    boot_at: Instant,
    auto_checked: bool,
    upd_note: String,
    pick: Option<PickTarget>,
    pick_basis: PickBasis,
    pick_pattern: String,
    pick_action: Action,
    pick_act: bool,
}

impl Store {
    // ---------- 基础操作 ----------

    pub fn touch(&self) {
        let mut snapshot = self.cfg();
        // 界面输入可以粘贴超长文本：交给后台匹配 / 落盘的副本先收敛一次
        snapshot.sanitize();
        ctx().shared.set_config(snapshot);
        self.dirty_at.put(Some(Instant::now()));
    }

    pub fn notify(&self, msg: impl Into<String>) {
        let s = msg.into();
        self.status.put(s.clone());
        self.toast.put(Some((s, Instant::now())));
    }

    pub fn set_status(&self, msg: impl Into<String>) {
        self.status.put(msg.into());
    }

    pub fn toggle_intercept(&self) {
        let now = !self.cfg().intercept_enabled;
        self.cfg.edit(|c| c.intercept_enabled = now);
        ctx().shared.paused.store(false, Ordering::Relaxed);
        self.touch();
        crate::dock::refresh();
        self.notify(if now {
            "已启用拦截"
        } else {
            "已暂停拦截"
        });
    }

    /// 显示 / 隐藏桌面悬浮条
    pub fn toggle_dock(&self) {
        let now = !self.cfg().dock_visible;
        self.cfg.edit(|c| c.dock_visible = now);
        self.touch();
        crate::dock::refresh();
        self.notify(if now {
            "悬浮条已显示"
        } else {
            "悬浮条已隐藏，可在设置 → 外观里重新打开"
        });
    }

    fn save_now(&self) {
        let mut cfg = self.cfg();
        cfg.sanitize();
        match config::save(&ctx().path, &cfg) {
            Ok(_) => self.dirty_at.put(None),
            Err(e) => {
                // 保留「未保存」状态，但把重试时间往后推 2 秒：
                // 否则配置文件被占用 / 目录只读时，tick 每 150ms 就会重试并刷一次提示
                self.dirty_at
                    .put(Some(Instant::now() + Duration::from_secs(2)));
                self.set_status(format!("配置保存失败：{e}"));
            }
        }
    }

    // ---------- 托盘 / 窗口 ----------

    fn hide_to_tray(&self) {
        if self.dirty_at().is_some() {
            self.save_now();
        }
        self.hide_by_app.put(true);
        win::hide_main_window();
        if !self.tray_hint_shown() {
            self.tray_hint_shown.put(true);
            tray::balloon(
                "PopGuard 仍在后台运行",
                "关闭窗口不会退出程序。左键托盘图标打开主界面，右键可暂停拦截或退出。",
            );
        }
    }

    fn quit(&self) -> ! {
        self.save_now();
        tray::exit_acked();
        tray::remove();
        std::process::exit(0)
    }

    /// 关闭窗口 → 收进托盘 / 直接退出（沿用配置语义）
    fn watch_visibility(&self) {
        let visible = win::main_window_visible();
        if visible == self.visible() {
            return;
        }
        self.visible.put(visible);
        if visible {
            return;
        }
        // 自己主动隐藏的不算「用户关窗」
        if self.hide_by_app() {
            self.hide_by_app.put(false);
            return;
        }
        if !self.cfg().close_to_tray {
            self.quit();
        }
        if !self.tray_hint_shown() {
            self.tray_hint_shown.put(true);
            tray::balloon(
                "PopGuard 仍在后台运行",
                "关闭窗口不会退出程序。左键托盘图标打开主界面，右键可暂停拦截或退出。",
            );
        }
    }

    fn handle_tray(&self) {
        for cmd in tray::drain() {
            match cmd {
                TrayCmd::Show => {
                    win::show_main_window();
                    self.visible.put(true);
                    refocus();
                }
                TrayCmd::ToggleIntercept => self.toggle_intercept(),
                TrayCmd::ShowSettings => {
                    win::show_main_window();
                    self.visible.put(true);
                    self.tab.put(Tab::Settings);
                    refocus();
                }
                TrayCmd::ToggleDock => self.toggle_dock(),
                TrayCmd::CheckUpdate => {
                    self.tab.put(Tab::Settings);
                    self.check_update();
                }
                TrayCmd::Exit => self.quit(),
            }
        }
    }

    fn sync_tray(&self) {
        let hits = self.hits();
        let hot = self.hot_paused();
        let enabled = self.cfg().intercept_enabled;
        let paused = !enabled || hot;
        if self.tip_state() == (hits, paused) {
            return;
        }
        self.tip_state.put((hits, paused));
        let state = if !enabled {
            "已暂停"
        } else if hot {
            "热键暂停中"
        } else {
            "正在运行"
        };
        let rules = self.cfg().rules.iter().filter(|r| r.enabled).count();
        tray::set_tip(&format!(
            "PopGuard {} · {state} · 已拦截 {hits} 次 · {rules} 条规则",
            env!("CARGO_PKG_VERSION")
        ));
        tray::set_paused(paused);
    }

    // ---------- 自动更新 ----------

    /// 手动检查（设置页按钮 / 托盘菜单 / 关于里的入口都走这里）
    pub fn check_update(&self) {
        self.auto_checked.put(true);
        if update::is_busy() {
            self.notify("更新任务正在进行中，请稍候");
            return;
        }
        self.set_status("正在检查新版本…");
        update::check_async();
    }

    /// 下载已确认的新版本
    pub fn download_update(&self) {
        if update::is_busy() {
            self.notify("更新任务正在进行中，请稍候");
            return;
        }
        if self.upd().latest.is_none() {
            self.check_update();
            return;
        }
        self.set_status("正在下载新版本…");
        update::download_async();
    }

    /// 装已下载的更新：先落盘配置，再交给安装包 / 替换脚本，本进程立即退出
    pub fn install_update(&self) {
        if self.dirty_at().is_some() {
            self.save_now();
            // 配置没写成功就退出 = 用户最近的设置直接丢失，宁可不装
            if self.dirty_at().is_some() {
                self.notify("配置保存失败，已取消安装；请检查配置文件权限后重试");
                return;
            }
        }
        match update::apply() {
            Ok(()) => {
                tray::exit_acked();
                tray::remove();
                std::process::exit(0)
            }
            Err(e) => self.notify(format!("安装失败：{e}")),
        }
    }

    pub fn open_releases(&self) {
        let _ = std::process::Command::new("explorer.exe")
            .arg(update::RELEASES_PAGE)
            .spawn();
    }

    /// 更新相关的周期调度：自动检查（启动 4 秒后、24 小时内最多一次）、
    /// 自动下载、记录检查时间、发现新版本时提示一次。
    fn schedule_update(&self, v: &update::View) {
        let cfg = self.cfg();

        // 自动检查
        if cfg.auto_update_check
            && !self.auto_checked()
            && !update::is_busy()
            && self.boot_at().elapsed() >= Duration::from_secs(4)
        {
            let now = update::now_secs();
            let due = cfg.last_update_check <= 0
                || now.saturating_sub(cfg.last_update_check) >= update::CHECK_INTERVAL_SECS;
            if due {
                self.auto_checked.put(true);
                update::check_async();
            }
        }

        // 自动下载：只在「发现新版本且还没下载」时触发一次；下载失败会落到 Failed，不会重试
        if cfg.auto_update_download
            && v.phase == Phase::Available
            && v.ready_path.is_none()
            && !update::is_busy()
        {
            update::download_async();
        }

        // 检查时间回写配置（同一秒内只写一次，避免反复 touch）
        if v.checked_at > cfg.last_update_check && !update::is_busy() {
            self.cfg.edit(|c| c.last_update_check = v.checked_at);
            self.touch();
        }

        // 新版本 / 下载完成各提示一次
        if let Some(rel) = &v.latest {
            let key = match &v.phase {
                Phase::Available => format!("new-{}", rel.version),
                Phase::Ready => format!("ready-{}", rel.version),
                _ => String::new(),
            };
            if !key.is_empty() && self.upd_note() != key {
                self.upd_note.put(key);
                if v.phase == Phase::Ready {
                    self.notify(format!(
                        "PopGuard {} 已下载，点「立即重启并安装」完成更新",
                        rel.version
                    ));
                    tray::balloon(
                        &format!("PopGuard {} 已下载", rel.version),
                        "打开主界面 → 设置 → 更新，点「立即重启并安装」。",
                    );
                } else {
                    self.notify(format!("发现新版本 {}", rel.version));
                    tray::balloon(
                        &format!("PopGuard {} 可用", rel.version),
                        "打开主界面 → 设置 → 更新，可下载并安装。",
                    );
                }
            }
        }
    }

    // ---------- 截屏选窗 ----------

    pub fn start_snip(&self) {
        if snip::is_running() {
            self.notify("截屏选择已经在进行中");
            return;
        }
        if snip::launch() {
            self.set_status("截屏选择中：单击弹窗或拖动框选，右键 / Esc 取消");
        } else {
            self.notify("截屏选择启动失败");
        }
    }

    fn drain_snip(&self) {
        for out in snip::drain() {
            match out {
                Outcome::Picked(p) => {
                    let basis = default_basis(&p.info);
                    let pattern = basis.value(&p.info);
                    let title = if p.info.title.trim().is_empty() {
                        "（无标题窗口）".to_string()
                    } else {
                        p.info.title.clone()
                    };
                    // 选中的弹窗常常是置顶窗：确认期间把自己提到最上层，免得卡片被挡住
                    win::raise_main_window();
                    let preview = png_data_url(p.preview.width, p.preview.height, &p.preview.rgba);
                    self.pick.put(Some(PickTarget {
                        info: p.info,
                        preview,
                    }));
                    self.pick_basis.put(basis);
                    self.pick_pattern.put(pattern);
                    self.pick_action.put(Action::Close);
                    self.pick_act.put(true);
                    self.set_status(format!("已选中「{title}」，确认后建立规则"));
                }
                Outcome::Cancelled => self.set_status("已取消截屏选择"),
                Outcome::Failed(e) => self.notify(format!("截屏选择失败：{e}")),
            }
        }
    }

    pub fn close_pick(&self) {
        if self.pick().is_some() {
            self.pick.put(None);
            win::drop_main_window_topmost();
        }
    }

    /// Enter / 「添加规则」：建立规则（可选立即处理一次）
    pub fn commit_pick(&self) {
        let Some(target) = self.pick() else { return };
        let pattern = self.pick_pattern().trim().to_string();
        if pattern.is_empty() {
            return;
        }
        let basis = self.pick_basis();
        let action = self.pick_action();
        let act_now = self.pick_act();
        let scope = basis.scope();
        // 重复点「添加规则」/ 重复截同一窗口时不要堆出一模一样的规则
        let exists = self.cfg().rules.iter().any(|r| {
            r.kind == RuleKind::Black
                && r.scope == scope
                && r.action == action
                && r.pattern.eq_ignore_ascii_case(&pattern)
        });
        if !exists {
            self.cfg.edit(|c| {
                c.rules
                    .push(Rule::new(RuleKind::Black, pattern, scope, action))
            });
            self.touch();
        }
        if act_now {
            win::perform_async(&target.info, action);
        }
        self.pick.put(None);
        win::drop_main_window_topmost();
        self.tab.put(Tab::Rules);
        let what = basis.label();
        let base = basis.value(&target.info);
        if exists {
            self.notify(format!("{what}「{base}」的规则已存在"));
        } else {
            self.notify(format!("已按{what}「{base}」添加规则"));
        }
    }

    /// 不建规则，只对当前窗口执行一次动作
    pub fn commit_pick_once(&self) {
        let Some(target) = self.pick() else { return };
        let action = self.pick_action();
        self.pick.put(None);
        win::drop_main_window_topmost();
        win::perform_async(&target.info, action);
        self.notify(format!(
            "已对「{}」执行：{}",
            truncated_title(&target.info),
            action.label()
        ));
    }

    pub fn resnip(&self) {
        self.close_pick();
        if !snip::launch() {
            self.notify("截屏选择正在进行中");
        } else {
            self.set_status("已重新进入截屏选择");
        }
    }

    // ---------- 周期任务 ----------

    /// 一次后台 → 界面的同步。由 `setInterval` 驱动（150ms 一次）。
    pub fn tick(&self) {
        // 1) 日志、计数
        let mut fresh: Vec<LogItem> = Vec::new();
        {
            let rx = ctx().rx.lock().unwrap_or_else(|e| e.into_inner());
            while let Ok(item) = rx.try_recv() {
                fresh.push(item);
            }
        }
        if !fresh.is_empty() {
            // 新记录整体插到最前面。以前是逐条 insert(0)，一批 N 条就要搬动 N 次已有元素；
            // 现在是「先反转、再一次性 splice」，O(N + 旧长度)。
            fresh.reverse();
            self.logs.edit(|v| {
                v.splice(0..0, fresh);
                if v.len() > MAX_LOGS {
                    v.truncate(MAX_LOGS);
                }
            });
        }
        let shared = &ctx().shared;
        let hits = shared.hits.load(Ordering::Relaxed);
        if self.hits() != hits {
            self.hits.put(hits);
        }
        let seen = shared.seen.load(Ordering::Relaxed);
        if self.seen() != seen {
            self.seen.put(seen);
        }
        let paused = shared.paused.load(Ordering::Relaxed);
        if self.hot_paused() != paused {
            self.hot_paused.put(paused);
        }

        // 2) 截屏结果 / 托盘命令
        self.drain_snip();
        self.handle_tray();

        // 3) 主题跟随（每 3 秒查一次注册表）
        if self.cfg().theme == Theme::System
            && self.sys_checked_at().elapsed() > Duration::from_secs(3)
        {
            self.sys_checked_at.put(Instant::now());
            let sys = win::system_prefers_dark();
            if sys != self.sys_dark() {
                self.sys_dark.put(sys);
            }
        }
        let want_dark = self.cfg().theme.resolve(self.sys_dark());
        if want_dark != self.dark() {
            self.dark.put(want_dark);
            win::set_dark_titlebar(want_dark);
        }

        // 4) 自动保存：最后一次修改后 500ms 落盘
        if let Some(t) = self.dirty_at() {
            if t.elapsed() >= Duration::from_millis(500) {
                self.save_now();
                self.set_status("配置已自动保存");
            }
        }

        // 5) 托盘提示
        self.sync_tray();

        // 6) 自动更新：进度同步 + 自动检查 / 自动下载 / 提示
        let upd = update::snapshot();
        if upd != self.upd() {
            self.upd.put(upd.clone());
        }
        self.schedule_update(&upd);

        // 7) 关闭窗口后的行为
        self.watch_visibility();

        // 8) 过期清理
        if let Some((_, t0)) = self.toast() {
            if t0.elapsed() > Duration::from_millis(2400) {
                self.toast.put(None);
            }
        }
        if let Some(t) = self.reset_confirm_at() {
            if t.elapsed() > Duration::from_secs(3) {
                self.reset_confirm_at.put(None);
            }
        }
        let busy = snip::is_running();
        if self.snip_busy() != busy {
            self.snip_busy.put(busy);
        }

        // 切到「窗口扫描」时自动刷新，省一次手点
        let tab = self.tab();
        if self.last_tab() != Some(tab) {
            if tab == Tab::Windows {
                self.scan.put(win::top_windows());
            }
            self.last_tab.put(Some(tab));
        }
    }
}

// ---------- 图片：RGBA → PNG data URL ----------

fn png_data_url(width: u32, height: u32, rgba: &[u8]) -> Option<String> {
    use base64::Engine;
    if width == 0 || height == 0 || rgba.len() < (width as usize) * (height as usize) * 4 {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&out);
    Some(format!("data:image/png;base64,{b64}"))
}

/// 把键盘焦点还给根节点，保证 Ctrl+1~4 / Esc / Enter 始终可达
fn refocus() {
    spawn(async move {
        let _ = document::eval("document.getElementById('df-root')?.focus();").await;
    });
}

// ---------- 根组件 ----------

#[component]
pub fn App() -> Element {
    let boot = ctx();
    let initial = boot.initial.clone();
    let sys0 = win::system_prefers_dark();
    let dark0 = initial.theme.resolve(sys0);
    // 启动时落在哪个页签：POPGUARD_TAB（旧名 DEFILTER_TAB）供自动化截图用
    let tab0 = std::env::var("POPGUARD_TAB")
        .or_else(|_| std::env::var("DEFILTER_TAB"))
        .ok()
        .and_then(|v| Tab::from_env(&v))
        .unwrap_or(Tab::Rules);

    let store = Store {
        cfg: use_signal(|| initial.clone()),
        tab: use_signal(|| tab0),
        logs: use_signal(Vec::new),
        status: use_signal(|| "正在监控全局窗口事件".to_string()),
        toast: use_signal(|| None),
        dirty_at: use_signal(|| None),
        scan: use_signal(win::top_windows),
        last_tab: use_signal(|| Some(tab0)),
        n_pattern: use_signal(String::new),
        n_scope: use_signal(|| Scope::ALL),
        n_action: use_signal(|| Action::Close),
        n_kind: use_signal(|| RuleKind::Black),
        rule_filter: use_signal(String::new),
        log_filter: use_signal(String::new),
        hits_only: use_signal(|| false),
        scan_filter: use_signal(String::new),
        scan_suspect: use_signal(|| false),
        autostart: use_signal(win::autostart_enabled),
        dark: use_signal(|| dark0),
        sys_dark: use_signal(|| sys0),
        sys_checked_at: use_signal(Instant::now),
        reset_confirm_at: use_signal(|| None),
        hits: use_signal(|| boot.shared.hits.load(Ordering::Relaxed)),
        seen: use_signal(|| boot.shared.seen.load(Ordering::Relaxed)),
        hot_paused: use_signal(|| boot.shared.paused.load(Ordering::Relaxed)),
        snip_busy: use_signal(snip::is_running),
        tray_hint_shown: use_signal(|| false),
        visible: use_signal(|| true),
        hide_by_app: use_signal(|| false),
        tip_state: use_signal(|| (u64::MAX, false)),
        pick: use_signal(|| None),
        pick_basis: use_signal(|| PickBasis::Class),
        pick_pattern: use_signal(String::new),
        pick_action: use_signal(|| Action::Close),
        pick_act: use_signal(|| true),
        upd: use_signal(update::snapshot),
        boot_at: use_signal(Instant::now),
        auto_checked: use_signal(|| false),
        upd_note: use_signal(String::new),
    };
    use_context_provider(|| store);

    // 样式表只生成一次（主题切换只改 data-theme，不重建 CSS）
    let css = use_hook(theme::stylesheet);
    // 截图线程完成后轻推界面重绘（tick 也会在一个轮询周期内取到结果）
    use_hook(|| snip::set_wake(win::nudge_ui));
    // 更新线程（检查 / 下载）有进展时同样立刻叫醒界面
    use_hook(|| update::set_wake(win::nudge_ui));

    // 首帧副作用：窗口图标、跨进程标记、静默启动、键盘焦点
    use_effect(move || {
        if boot.silent {
            win::hide_main_window();
        }
        // 记录真实可见状态：静默启动时是「已隐藏」，避免首个 tick 误判成用户关窗
        store.visible.put(win::main_window_visible());
        win::set_main_window_icon(tray::app_hicon());
        win::set_dark_titlebar(store.dark());
        win::mark_main_window();
        refocus();
    });

    // 轮询：setInterval → dioxus.send → Rust
    // 全局快捷键：监听器挂在 window 上（不是根节点），界面失焦后依然有效
    use_future(move || async move {
        let mut ev = document::eval(
            r#"window.addEventListener('keydown', (e) => {
                   dioxus.send({ key: e.key, ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey });
               }, true);"#,
        );
        while let Ok(m) = ev.recv::<KeyMsg>().await {
            handle_key(store, m);
        }
    });
    use_future(move || async move {
        let mut eval = document::eval("setInterval(() => { dioxus.send(0); }, 150)");
        loop {
            if eval.recv::<i64>().await.is_err() {
                break;
            }
            store.tick();
        }
    });

    let is_dark = store.dark();
    let theme_attr = if is_dark { "dark" } else { "light" };
    let tab = store.tab();

    rsx! {
        style { dangerous_inner_html: "{css}" }
        div {
            id: "df-root",
            class: "app",
            "data-theme": "{theme_attr}",
            tabindex: "0",
            spellcheck: "false",
            {sidebar(store)}
            div { class: "main",
                {page_head(store, tab)}
                main { class: "content",
                    div { class: "content-inner", {page_view(tab)} }
                }
                {status_bar(store)}
            }
            {toast_view(store)}
            {pick_dialog(store)}
        }
    }
}

/// 启动入口：把根组件包成 `fn() -> Element` 交给 `LaunchBuilder`
pub fn root() -> Element {
    rsx! { App {} }
}

fn page_view(tab: Tab) -> Element {
    match tab {
        Tab::Rules => rsx! { rules::RulesPage {} },
        Tab::Logs => rsx! { logs::LogsPage {} },
        Tab::Windows => rsx! { scan::ScanPage {} },
        Tab::Settings => rsx! { settings::SettingsPage {} },
    }
}

/// 全局快捷键：Ctrl+1~4 切页，Esc 取消，Enter 确认
///
/// 这些按键由 WebView 里的 `window` 监听转发过来，而不是绑在根节点上：
/// 绑在根节点时只有焦点落在 `.app` 内才生效——截屏选窗（焦点在别的窗口）
/// 或从任务栏切回来之后，快捷键会「失灵」直到用户点一下界面。
#[derive(serde::Deserialize)]
struct KeyMsg {
    key: String,
    #[serde(default)]
    ctrl: bool,
    #[serde(default)]
    alt: bool,
    #[serde(default)]
    shift: bool,
}

fn handle_key(s: Store, m: KeyMsg) {
    if m.ctrl && !m.alt && !m.shift {
        match m.key.as_str() {
            "1" => {
                s.tab.put(Tab::Rules);
                return;
            }
            "2" => {
                s.tab.put(Tab::Logs);
                return;
            }
            "3" => {
                s.tab.put(Tab::Windows);
                return;
            }
            "4" => {
                s.tab.put(Tab::Settings);
                return;
            }
            _ => {}
        }
    }
    if s.pick().is_some() {
        match m.key.as_str() {
            "Escape" => {
                s.close_pick();
                s.set_status("已取消");
            }
            "Enter" => s.commit_pick(),
            _ => {}
        }
    }
}

// ---------- 左侧导航 ----------

fn sidebar(s: Store) -> Element {
    let tab = s.tab();
    let hits = s.hits();
    let version = env!("CARGO_PKG_VERSION");

    let mut items: Vec<Element> = Vec::new();
    for t in [Tab::Rules, Tab::Logs, Tab::Windows] {
        items.push(widgets::nav_item(
            t.title(),
            t.icon(),
            tab == t,
            format!("{} · {}", t.title(), t.hint()),
            move |_| s.tab.put(t),
        ));
    }
    let mut setting_items: Vec<Element> = Vec::new();
    for t in [Tab::Settings] {
        setting_items.push(widgets::nav_item(
            t.title(),
            t.icon(),
            tab == t,
            format!("{} · {}", t.title(), t.hint()),
            move |_| s.tab.put(t),
        ));
    }

    rsx! {
        aside { class: "sidebar",
            div { class: "side-brand",
                {widgets::brand_mark()}
                div { class: "brand-text",
                    span { class: "brand-name", "PopGuard" }
                    span { class: "brand-sub", "v{version}" }
                }
            }
            nav { class: "side-nav",
                div { class: "nav-group", "监控" }
                for i in items { {i} }
                div { class: "nav-group", "配置" }
                for i in setting_items { {i} }
            }
            div { class: "side-foot",
                span { "已拦截 {hits} 次" }
                span { "Ctrl+1~4 切换页面" }
            }
        }
    }
}

// ---------- 页面标题栏 ----------

/// 页头：左侧大标题 + 副标题，右侧状态胶囊与全局操作
fn page_head(s: Store, tab: Tab) -> Element {
    let cfg = s.cfg();
    let hot = s.hot_paused();
    let snip_busy = s.snip_busy();
    let enabled = cfg.intercept_enabled;
    let (status_cls, status_text) = if !enabled {
        ("status-chip paused", "已暂停")
    } else if hot {
        ("status-chip hot", "热键暂停中")
    } else {
        ("status-chip", "正在运行")
    };

    rsx! {
        header { class: "pagehead",
            div { class: "titles",
                h1 { class: "page-title", "{tab.title()}" }
                div { class: "page-sub", "{tab.subtitle()}" }
            }
            div { class: "actions",
                button {
                    class: "{status_cls}",
                    r#type: "button",
                    title: "点击暂停 / 恢复拦截 · 全局热键 Ctrl+Alt+P 临时暂停",
                    onclick: move |_| s.toggle_intercept(),
                    span { class: "dot" }
                    span { "{status_text}" }
                }
                {widgets::tray_btn(
                    "最小化到系统托盘，程序继续在后台拦截（关闭窗口同样如此）",
                    move |_| s.hide_to_tray(),
                )}
                {widgets::primary_icon_btn(
                    "截屏选窗",
                    "snip",
                    snip_busy,
                    "Ctrl+Alt+S · 在屏幕上单击或框选目标弹窗，直接生成拦截规则",
                    move |_| s.start_snip(),
                )}
            }
        }
    }
}

// ---------- 状态栏 ----------

fn status_bar(s: Store) -> Element {
    let status = s.status();
    let warn = status.contains("失败") || status.contains("未找到");
    let save_state = if s.dirty_at().is_some() {
        "保存中…"
    } else {
        "自动保存已开启"
    };
    let hits = s.hits();
    let seen = s.seen();
    let rules = s.cfg().rules.len();
    let msg_cls = if warn { "msg warn" } else { "msg" };
    let hits_cls = if hits > 0 { "hits num" } else { "num" };

    rsx! {
        footer { class: "statusbar",
            span { class: "{msg_cls}", "{status}" }
            div { class: "right",
                span { class: "hint", "Ctrl+Alt+S 截屏选窗 · Ctrl+Alt+P 暂停拦截" }
                span { class: "sep", "·" }
                span { "{save_state}" }
                span { class: "sep", "·" }
                span { class: "num", "已记录 {seen}" }
                span { class: "sep", "·" }
                span { class: "{hits_cls}", "已拦截 {hits}" }
                span { class: "sep", "·" }
                span { class: "num", "{rules} 条规则" }
            }
        }
    }
}

// ---------- Toast ----------

fn toast_view(s: Store) -> Element {
    let Some((msg, t0)) = s.toast() else {
        return rsx! {};
    };
    // key 随消息变化，保证同一条消息再次出现时动画重新播放
    let k = format!("{}-{}", t0.elapsed().as_millis(), msg.len());
    rsx! {
        div { class: "toast", key: "{k}", "{msg}" }
    }
}

// ---------- 截屏确认卡片 ----------

fn pick_dialog(s: Store) -> Element {
    let Some(target) = s.pick() else {
        return rsx! {};
    };
    let basis = s.pick_basis();
    let pattern = s.pick_pattern();
    let action = s.pick_action();
    let act = s.pick_act();
    let info = target.info.clone();
    let has_preview = target.preview.is_some();
    let preview_url = target.preview.clone().unwrap_or_default();
    let title = if info.title.is_empty() {
        "（空）".to_string()
    } else {
        info.title.clone()
    };
    let class = if info.class.is_empty() {
        "（空）".to_string()
    } else {
        info.class.clone()
    };
    let can_add = !pattern.trim().is_empty();
    let rule_line = if pattern.trim().is_empty() {
        format!("规则：{} 包含 «（空）» → {}", basis.label(), action.label())
    } else {
        format!(
            "规则：{} 包含 «{}» → {}",
            basis.label(),
            pattern.trim(),
            action.label()
        )
    };
    let action_options = action_options();
    let act_cls = if act { "" } else { "faint" };
    let mut basis_chips: Vec<Element> = Vec::new();
    for b in [PickBasis::Title, PickBasis::Class, PickBasis::Exe] {
        let info = info.clone();
        basis_chips.push(widgets::chip(b.label(), basis == b, b.tip(), move |_| {
            s.pick_basis.put(b);
            s.pick_pattern.put(b.value(&info));
        }));
    }

    rsx! {
        div { class: "scrim" }
        div { class: "dialog",
            div { class: "dialog-head",
                span { class: "dialog-title", "确认拦截目标" }
                {widgets::icon_btn("✕", "tone-danger", "取消（Esc）", move |_| {
                    s.close_pick();
                    s.set_status("已取消");
                })}
            }
            div { class: "dialog-sub", "已截取屏幕上的这个窗口，确认后生成规则" }
            div { class: "preview",
                if has_preview {
                    img { src: "{preview_url}", alt: "窗口预览" }
                } else {
                    div { class: "none", "该窗口尺寸过小或已关闭，没有可用预览图" }
                }
            }
            div { class: "kv",
                span { class: "k", "标题" }
                span { class: "v", "{title}" }
                span { class: "k", "类名" }
                span { class: "v mono", "{class}" }
                span { class: "k", "进程" }
                span { class: "v mono", "{info.exe}  ·  PID {info.pid}" }
                span { class: "k", "尺寸" }
                span { class: "v num", "{info.width} × {info.height} px" }
                if info.score >= 4 {
                    span { class: "k", "可疑度" }
                    span { class: "v", {widgets::pill(&info.score.to_string(), "danger")} }
                }
            }
            div { class: "dialog-row",
                span { "匹配依据" }
                for c in basis_chips { {c} }
            }
            div { style: "margin-top:6px",
                input {
                    class: "input",
                    r#type: "text",
                    style: "width:100%",
                    value: "{pattern}",
                    placeholder: "匹配内容：支持 * ? 通配符，无通配符时按子串匹配",
                    spellcheck: "false",
                    oninput: move |e| s.pick_pattern.put(e.value()),
                }
            }
            div { class: "dialog-row",
                span { "执行动作" }
                {widgets::select(
                    action.raw(),
                    &action_options,
                    "120px",
                    move |e| {
                        if let Some(a) = Action::from_raw(&e.value()) {
                            s.pick_action.put(a);
                        }
                    },
                )}
                span { style: "width:8px" }
                {widgets::switch(act, "开启后，本次选中的窗口立刻按所选动作处理一次", move |_| {
                    s.pick_act.put(!act);
                })}
                span { class: "{act_cls}", "同时立即处理该窗口" }
            }
            div { class: "rule-preview", "{rule_line}" }
            div { class: "dialog-foot",
                span { class: "hint", "Enter 添加 · Esc 取消" }
                div { class: "acts",
                    {widgets::primary_btn("添加规则", !can_add, "匹配内容为空", move |_| s.commit_pick())}
                    {widgets::ghost_btn(
                        "仅处理这一次",
                        false,
                        "不建立规则，只对当前这个窗口执行一次动作",
                        move |_| s.commit_pick_once(),
                    )}
                    {widgets::text_btn("重新截取", "", "", move |_| s.resnip())}
                    {widgets::text_btn("取消", "", "", move |_| {
                        s.close_pick();
                        s.set_status("已取消");
                    })}
                }
            }
        }
    }
}

/// 动作下拉的 (值, 显示文字)，值用 `Action::raw` 稳定编码，与本地化文案解耦
pub fn action_options() -> Vec<(&'static str, &'static str)> {
    Action::ALL.iter().map(|a| (a.raw(), a.label())).collect()
}

// ---------- 供页面复用的小工具 ----------

/// 表格行的强调类名
pub fn row_class(base: &str, tone: Option<&str>) -> String {
    match tone {
        Some(t) => format!("{base} accent-{t}"),
        None => base.to_string(),
    }
}
