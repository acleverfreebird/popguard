//! Win32 侧：窗口枚举、属性读取、销毁动作，以及基于 SetWinEventHook 的全局窗口监控线程。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, GlobalFree, FALSE, HANDLE, HWND, LPARAM, LRESULT, RECT, TRUE, WPARAM,
};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EnumWindows, GetClassNameW, GetMessageW, GetPropW, GetSystemMetrics,
    GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, PostMessageW, SendMessageW,
    SetForegroundWindow, SetPropW, SetWindowPos, ShowWindow, TranslateMessage, GWL_EXSTYLE,
    GWL_STYLE, GW_OWNER, HICON, HWND_NOTOPMOST, HWND_TOPMOST, MSG, SM_CXSCREEN, SM_CYSCREEN,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_MINIMIZE,
    SW_RESTORE, WM_CLOSE, WM_HOTKEY, WM_SETICON, WS_CAPTION, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

use crate::config::{Action, Config, RuleKind};

const EVENT_OBJECT_SHOW: u32 = 0x8002;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;

/// 窗口显示后延迟读属性的时间：不少广告窗先建窗、后写标题
const PROCESS_DELAY: Duration = Duration::from_millis(90);
/// 判定任务队列上限：广告软件短时间内连弹几十个窗时，宁可丢弃超额事件，
/// 也不能像以前那样「一个事件起一个线程」把进程拖进线程风暴
const PROCESS_QUEUE_CAP: usize = 256;
/// 判定工作线程数：单次「关闭」动作会 sleep 150ms 复查，串行一个线程会被拖住
const PROCESS_WORKERS: usize = 4;

/// 系统自身窗口 / 桌面元素：永不处理
const IGNORED_EXE: &[&str] = &[
    "explorer.exe",
    "dwm.exe",
    "winlogon.exe",
    "csrss.exe",
    "TextInputHost.exe",
    "StartMenuExperienceHost.exe",
    "SearchHost.exe",
    "ShellExperienceHost.exe",
    "ApplicationFrameHost.exe",
    "LockApp.exe",
    "SystemSettings.exe",
];

const IGNORED_CLASS: &[&str] = &[
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Progman",
    "WorkerW",
    "TaskListThumbnailWnd",
    "ForegroundStaging",
    "IME",
    "MSCTFIME UI",
    "tooltips_class32",
    "SysShadow",
];

const AD_WORDS: &[&str] = &[
    "广告", "推广", "活动", "福利", "优惠", "红包", "限时", "抽奖", "会员", "特权", "弹窗", "资讯",
    "热点", "推荐", "立即", "领取", "下载", "安装", "升级",
];

/// 设置环境变量 `POPGUARD_TRACE=1` 时，把 hook 事件与判定过程打到 stderr，便于排查
/// （旧名 `DEFILTER_TRACE` 仍然生效）
fn trace_enabled() -> bool {
    static E: OnceLock<bool> = OnceLock::new();
    *E.get_or_init(|| {
        std::env::var("POPGUARD_TRACE")
            .or_else(|_| std::env::var("DEFILTER_TRACE"))
            .is_ok()
    })
}

pub(crate) fn trace(msg: impl AsRef<str>) {
    if trace_enabled() {
        eprintln!("[trace {}] {}", now_str(), msg.as_ref());
    }
}

#[derive(Clone, Debug)]
pub struct WinInfo {
    pub hwnd: isize,
    pub title: String,
    pub class: String,
    pub exe: String,
    pub pid: u32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub style: u32,
    pub exstyle: u32,
    pub has_owner: bool,
    pub iconic: bool,
    /// 启发式得分（自绘无边框/置顶/工具窗/角落小窗/广告词）
    pub score: i32,
}

impl WinInfo {
    pub fn size_label(&self) -> String {
        format!("{}×{}", self.width, self.height)
    }
}

#[derive(Clone, Debug)]
pub struct LogItem {
    pub ts: String,
    pub hit: bool,
    pub action: String,
    pub reason: String,
    pub info: WinInfo,
}

pub struct Shared {
    /// `Arc<Config>`：窗口事件线程只读不克隆；改配置时整体替换，读侧不受写侧影响
    pub cfg: RwLock<Arc<Config>>,
    pub tx: SyncSender<LogItem>,
    pub hits: AtomicU64,
    pub seen: AtomicU64,
    /// 全局热键 Ctrl+Alt+P 的临时暂停（与配置里的总开关互相独立）
    pub paused: AtomicBool,
}

impl Shared {
    pub fn new(cfg: Config, tx: SyncSender<LogItem>) -> Self {
        Self {
            cfg: RwLock::new(Arc::new(cfg)),
            tx,
            hits: AtomicU64::new(0),
            seen: AtomicU64::new(0),
            paused: AtomicBool::new(false),
        }
    }

    pub fn config(&self) -> Config {
        self.cfg
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .clone()
    }

    /// 持锁读配置，不复制规则表。窗口事件每秒可达上千次，一次 `Config::clone`
    /// 会把整张规则表（含每条规则的 String）重新分配一遍。
    pub fn with_config<R>(&self, f: impl FnOnce(&Config) -> R) -> R {
        let guard = self.cfg.read().unwrap_or_else(|e| e.into_inner());
        f(guard.as_ref())
    }

    pub fn set_config(&self, cfg: Config) {
        *self.cfg.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(cfg);
    }
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
/// 主窗口句柄缓存：UI tick 每 150ms 都会问一次「主窗口可见吗」，
/// 每次 EnumWindows 再逐个校验没必要。句柄失效（窗口重建）时自动回退枚举。
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn shared() -> Option<&'static Arc<Shared>> {
    SHARED.get()
}

fn seen_table() -> &'static Mutex<HashMap<isize, Instant>> {
    static T: OnceLock<Mutex<HashMap<isize, Instant>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(HashMap::new()))
}

fn logged_once() -> &'static Mutex<HashMap<isize, Instant>> {
    static T: OnceLock<Mutex<HashMap<isize, Instant>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(HashMap::new()))
}

fn own_exe_name() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    S.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_default()
    })
}

/// 启动监控：必须在有消息循环的线程上安装 hook（无 UI 派发则回调不会到达）
pub fn start(shared: Arc<Shared>) -> bool {
    if SHARED.set(shared).is_err() {
        return false;
    }
    std::thread::Builder::new()
        .name("popguard-hook".into())
        .spawn(|| unsafe { hook_loop() })
        .is_ok()
}

unsafe fn hook_loop() {
    let hook: HWINEVENTHOOK = SetWinEventHook(
        EVENT_OBJECT_SHOW,
        EVENT_OBJECT_SHOW,
        std::ptr::null_mut(),
        Some(win_event_proc),
        0,
        0,
        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
    );
    if hook.is_null() {
        eprintln!("SetWinEventHook failed: {}", GetLastError());
        return;
    }
    trace("SetWinEventHook installed");
    // 全局热键：Ctrl+Alt+P 暂停/恢复；Ctrl+Alt+S 截屏选取弹窗
    const HOTKEY_PAUSE: i32 = 0xB1;
    const HOTKEY_SNIP: i32 = 0xB2;
    let pause_ok = RegisterHotKey(
        std::ptr::null_mut(),
        HOTKEY_PAUSE,
        MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
        0x50, // 'P'
    ) != 0;
    if !pause_ok {
        eprintln!("RegisterHotKey(Ctrl+Alt+P) failed: {}", GetLastError());
    }
    let snip_ok = RegisterHotKey(
        std::ptr::null_mut(),
        HOTKEY_SNIP,
        MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
        0x53, // 'S'
    ) != 0;
    if !snip_ok {
        eprintln!("RegisterHotKey(Ctrl+Alt+S) failed: {}", GetLastError());
    }
    // 托盘图标必须挂在本线程的消息循环上
    if !crate::tray::start() {
        eprintln!("system tray init failed");
    }

    let mut msg: MSG = std::mem::zeroed();
    loop {
        let r = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
        if r == 0 {
            break; // WM_QUIT
        }
        if r == -1 {
            // 消息循环出错：继续跑下去只会空转，直接退出并回收资源
            eprintln!("GetMessageW failed: {}", GetLastError());
            break;
        }
        if msg.message == WM_HOTKEY {
            match msg.wParam as i32 {
                HOTKEY_PAUSE => {
                    if let Some(s) = SHARED.get() {
                        let now = !s.paused.load(Ordering::Relaxed);
                        s.paused.store(now, Ordering::Relaxed);
                    }
                }
                HOTKEY_SNIP => {
                    crate::snip::launch();
                }
                _ => {}
            }
            continue;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    UnregisterHotKey(std::ptr::null_mut(), HOTKEY_PAUSE);
    UnregisterHotKey(std::ptr::null_mut(), HOTKEY_SNIP);
    UnhookWinEvent(hook);
}

/// 判定任务的有界队列。
///
/// 旧实现对每个 `EVENT_OBJECT_SHOW` 都 `thread::spawn` 一个线程再 sleep 90ms：
/// 一个会反复显示/隐藏的广告窗或一次批量弹窗就能在几秒内堆出上百个线程。
/// 现在改成固定 4 个工作线程 + 256 容量队列，队列满时丢弃并记 trace。
fn process_queue() -> Option<&'static std::sync::mpsc::SyncSender<isize>> {
    static Q: OnceLock<Option<std::sync::mpsc::SyncSender<isize>>> = OnceLock::new();
    Q.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<isize>(PROCESS_QUEUE_CAP);
        let rx = Arc::new(Mutex::new(rx));
        let mut started = 0usize;
        for idx in 0..PROCESS_WORKERS {
            let rx = rx.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("popguard-judge-{idx}"))
                .spawn(move || loop {
                    let key = {
                        let guard = rx.lock().unwrap_or_else(|e| e.into_inner());
                        match guard.recv() {
                            Ok(k) => k,
                            Err(_) => return, // 发送端已全部释放
                        }
                    };
                    std::thread::sleep(PROCESS_DELAY);
                    // 单次判定出错（含 panic）不应带走工作线程
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| process(key)));
                });
            if spawned.is_ok() {
                started += 1;
            }
        }
        if started == 0 {
            eprintln!("窗口判定线程启动失败，弹窗拦截不可用");
            None
        } else {
            Some(tx)
        }
    })
    .as_ref()
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if event != EVENT_OBJECT_SHOW || id_object != 0 || id_child != 0 || hwnd.is_null() {
        return;
    }
    let key = hwnd as isize;
    trace(format!("EVENT_OBJECT_SHOW hwnd=#{key:x}"));
    {
        let table = seen_table();
        let mut m = table.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = m.get(&key) {
            if t.elapsed() < Duration::from_millis(1200) {
                return;
            }
        }
        m.insert(key, Instant::now());
        if m.len() > 400 {
            m.retain(|_, t| t.elapsed() < Duration::from_secs(120));
        }
    }
    match process_queue() {
        Some(q) => {
            if q.try_send(key).is_err() {
                trace(format!("#{key:x} 判定队列已满，丢弃该事件"));
            }
        }
        None => {
            // 线程池没能建立：退化为同步判定（会阻塞 hook 回调，但至少功能还在）
            std::thread::sleep(PROCESS_DELAY);
            process(key);
        }
    }
}

fn process(raw: isize) {
    let Some(shared) = SHARED.get() else { return };
    let hwnd: HWND = raw as HWND;
    unsafe {
        if IsWindow(hwnd) == 0 || IsWindowVisible(hwnd) == 0 {
            trace(format!("#{raw:x} gone/invisible, skip"));
            return;
        }
        let Some(info) = inspect(hwnd) else { return };
        trace(format!(
            "#{raw:x} title={:?} class={} exe={} score={}",
            info.title, info.class, info.exe, info.score
        ));

        if info.exe.eq_ignore_ascii_case(own_exe_name()) {
            trace("  -> own process, skip");
            return;
        }
        if IGNORED_EXE.iter().any(|e| info.exe.eq_ignore_ascii_case(e)) {
            trace("  -> ignored exe, skip");
            return;
        }
        if IGNORED_CLASS.iter().any(|c| info.class == *c) {
            trace("  -> ignored class, skip");
            return;
        }
        if info.title.trim().is_empty() && info.class.is_empty() {
            return;
        }

        let learn = shared.with_config(|c| c.learn_mode);

        if learn {
            let mut m = logged_once().lock().unwrap_or_else(|e| e.into_inner());
            let fresh = match m.get(&info.hwnd) {
                Some(t) => t.elapsed() > Duration::from_secs(60),
                None => true,
            };
            if fresh {
                m.insert(info.hwnd, Instant::now());
                if m.len() > 800 {
                    m.retain(|_, t| t.elapsed() < Duration::from_secs(300));
                }
                drop(m);
                shared.seen.fetch_add(1, Ordering::Relaxed);
                let _ = shared.tx.try_send(LogItem {
                    ts: now_str(),
                    hit: false,
                    action: "记录".into(),
                    reason: if info.score > 0 {
                        format!("启发式评分 {}", info.score)
                    } else {
                        "新窗口".into()
                    },
                    info: info.clone(),
                });
            }
        }

        if !shared.with_config(|c| c.intercept_enabled) || shared.paused.load(Ordering::Relaxed) {
            trace("  -> intercept disabled/paused");
            return;
        }

        // 规则判定整段持读锁完成，不复制规则表（事件频率远高于配置修改频率）
        let hit = shared.with_config(|cfg| {
            // 1) 白名单优先
            if cfg.rules.iter().any(|r| {
                r.enabled
                    && r.kind == RuleKind::White
                    && r.matches(&info.title, &info.class, &info.exe)
            }) {
                return None;
            }

            // 2) 黑名单规则
            for r in cfg
                .rules
                .iter()
                .filter(|r| r.enabled && r.kind == RuleKind::Black)
            {
                if r.matches(&info.title, &info.class, &info.exe) {
                    let scope = r.scope.label();
                    return Some((r.action, format!("规则「{}」·{}", r.pattern, scope)));
                }
            }

            // 3) 启发式（默认关闭）：有 owner 的窗口是对话框 / 子窗，不算弹窗
            if cfg.heuristic && info.score >= cfg.heuristic_threshold && !info.has_owner {
                return Some((Action::Hide, format!("启发式评分 {}", info.score)));
            }
            None
        });

        let Some((action, reason)) = hit else {
            trace("  -> no rule matched");
            return;
        };

        let ok = perform(action, hwnd, info.pid);
        trace(format!(
            "  -> HIT {reason} action={} ok={ok}",
            action.label()
        ));
        shared.hits.fetch_add(1, Ordering::Relaxed);
        let _ = shared.tx.try_send(LogItem {
            ts: now_str(),
            hit: true,
            action: if ok {
                action.label().into()
            } else {
                format!("{}（未生效）", action.label())
            },
            reason,
            info,
        });
    }
}

pub fn now_str() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

unsafe fn inspect(hwnd: HWND) -> Option<WinInfo> {
    if IsWindow(hwnd) == 0 {
        return None;
    }
    let mut tbuf = [0u16; 1024];
    let tn = GetWindowTextW(hwnd, tbuf.as_mut_ptr(), tbuf.len() as i32);
    let title = if tn > 0 {
        String::from_utf16_lossy(&tbuf[..tn as usize])
    } else {
        String::new()
    };

    let mut cbuf = [0u16; 256];
    let cn = GetClassNameW(hwnd, cbuf.as_mut_ptr(), cbuf.len() as i32);
    let class = if cn > 0 {
        String::from_utf16_lossy(&cbuf[..cn as usize])
    } else {
        String::new()
    };

    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    let exe = exe_name(pid);

    let mut rect: RECT = std::mem::zeroed();
    GetWindowRect(hwnd, &mut rect);
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;

    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    let exstyle = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let owner = GetWindow(hwnd, GW_OWNER);
    let has_owner = !owner.is_null();
    let iconic = IsIconic(hwnd) != 0;

    let info = WinInfo {
        hwnd: hwnd as isize,
        title,
        class,
        exe,
        pid,
        x: rect.left,
        y: rect.top,
        width,
        height,
        style,
        exstyle,
        has_owner,
        iconic,
        score: 0,
    };
    let score = score_of(&info);
    Some(WinInfo { score, ..info })
}

/// 供截图选择层复用：读取任意窗口的标题 / 类名 / 进程 / 位置。
pub fn describe(raw: isize) -> Option<WinInfo> {
    if raw == 0 {
        return None;
    }
    unsafe { inspect(raw as HWND) }
}

/// 广告弹窗的特征打分：自绘无边框 + 置顶 + 工具窗 + 小面积 + 广告词
fn score_of(info: &WinInfo) -> i32 {
    let mut s = 0;
    let popup_like = info.style & WS_POPUP != 0
        && info.style & WS_THICKFRAME == 0
        && info.style & WS_CAPTION == 0;
    if popup_like && !info.has_owner {
        s += 2;
    }
    if info.exstyle & WS_EX_TOOLWINDOW != 0 {
        s += 1;
    }
    if info.exstyle & WS_EX_TOPMOST != 0 {
        s += 1;
    }
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        if info.width > 60
            && info.height > 20
            && info.width < sw * 3 / 5
            && info.height < sh * 3 / 5
        {
            s += 1;
        }
    }
    if AD_WORDS.iter().any(|w| info.title.contains(w)) {
        s += 2;
    }
    let lc = info.class.to_lowercase();
    if ["ad", "popup", "toast", "notify", "promo"]
        .iter()
        .any(|k| lc.contains(k))
    {
        s += 1;
    }
    s
}

unsafe fn exe_name(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    let h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if h.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
    CloseHandle(h);
    if ok == 0 || len == 0 {
        return String::new();
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    full.rsplit('\\').next().unwrap_or(&full).to_string()
}

unsafe fn still_same(hwnd: HWND, pid: u32) -> bool {
    if IsWindow(hwnd) == 0 {
        return false;
    }
    let mut p = 0u32;
    GetWindowThreadProcessId(hwnd, &mut p);
    p == pid
}

/// 执行拦截动作。返回是否成功。Close 会在 150ms 后复查，未退出则强制隐藏。
pub fn perform(action: Action, hwnd: HWND, pid: u32) -> bool {
    unsafe {
        if !still_same(hwnd, pid) {
            return false;
        }
        match action {
            Action::Hide => {
                ShowWindow(hwnd, SW_HIDE);
                IsWindowVisible(hwnd) == 0
            }
            Action::Minimize => {
                ShowWindow(hwnd, SW_MINIMIZE);
                IsIconic(hwnd) != 0
            }
            Action::Offscreen => {
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    -32000,
                    -32000,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                ) != 0
            }
            Action::Close => {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
                std::thread::sleep(Duration::from_millis(150));
                if IsWindow(hwnd) != 0 && IsWindowVisible(hwnd) != 0 && still_same(hwnd, pid) {
                    ShowWindow(hwnd, SW_HIDE);
                }
                IsWindow(hwnd) == 0 || IsWindowVisible(hwnd) == 0
            }
        }
    }
}

/// UI 按钮用：异步执行，避免阻塞界面
pub fn perform_async(info: &WinInfo, action: Action) {
    perform_async_with(info, action, "手动执行");
}

/// 同 `perform_async`，可自定义写入日志的原因（截图选取等场景用）
pub fn perform_async_with(info: &WinInfo, action: Action, reason: &str) {
    let raw = info.hwnd;
    let pid = info.pid;
    let reason = reason.to_string();
    let item = LogItem {
        ts: now_str(),
        hit: true,
        action: action.label().into(),
        reason,
        info: info.clone(),
    };
    std::thread::spawn(move || {
        let hwnd: HWND = raw as HWND;
        let ok = perform(action, hwnd, pid);
        if let Some(s) = shared() {
            let _ = s.tx.try_send(LogItem {
                action: if ok {
                    item.action
                } else {
                    format!("{}（未生效）", item.action)
                },
                ..item
            });
            s.hits.fetch_add(1, Ordering::Relaxed);
        }
    });
}

pub fn top_windows() -> Vec<WinInfo> {
    let mut v: Vec<WinInfo> = Vec::new();
    unsafe {
        EnumWindows(Some(enum_proc), &mut v as *mut _ as LPARAM);
    }
    // 排序键只算一次：比较函数里反复 to_lowercase() 会分配 O(n log n) 次
    v.sort_by_cached_key(|w| (w.exe.to_lowercase(), w.title.clone()));
    v
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
    let v = &mut *(lparam as *mut Vec<WinInfo>);
    if IsWindowVisible(hwnd) != 0 {
        if let Some(info) = inspect(hwnd) {
            if !info.title.trim().is_empty() && !info.iconic {
                v.push(info);
            }
        }
    }
    TRUE
}

#[allow(dead_code)]
pub fn title_length(hwnd: HWND) -> i32 {
    unsafe { GetWindowTextLengthW(hwnd) }
}

// ---------- 自身窗口置顶（截屏确认卡片在置顶弹窗之上） ----------

struct OwnCtx {
    pid: u32,
    out: HWND,
}

unsafe extern "system" fn own_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
    let ctx = &mut *(lparam as *mut OwnCtx);
    if !ctx.out.is_null() {
        return TRUE;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid != ctx.pid {
        return TRUE;
    }
    if GetWindowTextLengthW(hwnd) <= 0 {
        return TRUE;
    }
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    // 必须是完整的标题栏 + 系统菜单：IME / MSCTFIME 之类的辅助窗口只有 WS_BORDER，会被误认
    if style & WS_CAPTION != WS_CAPTION || style & WS_SYSMENU == 0 {
        return TRUE;
    }
    ctx.out = hwnd;
    FALSE
}

/// 窗口属性标记：第二个实例（用户再次双击 exe）靠它跨进程找到已在运行的主窗口
const MAIN_PROP: &str = "PopGuard.MainWindow";

/// 关闭键子类化的 id（本进程内唯一即可）
const MAIN_SUBCLASS_ID: usize = 0x4446_0001;

/// 主窗口子类过程：接管 `WM_CLOSE`。
///
/// 关闭键不能交给 tao / Dioxus 的 `WindowCloseBehaviour` 处理。它们的
/// `Window::set_visible(false)` 只有在自身缓存的 `WindowFlags::VISIBLE` 发生变化时才会真正
/// 调用 `ShowWindow(SW_HIDE)`（tao `window_state.rs::apply_diff` 在 diff 为空时直接 return）。
/// 而本程序从托盘线程 / 第二个实例恢复窗口时拿不到 tao 的 `Window`（`!Send`），只能用
/// `ShowWindow(SW_SHOW/SW_RESTORE)`，tao 的标志就永远停在 `false`。此后再点关闭键，
/// `set_visible(false)` 判定为「没有变化」→ 什么都不做，表现为「按关闭键没有任何反应」。
///
/// 所以这里用 Win32 子类化把关闭键彻底接管，不再依赖任何缓存标志：
/// 先隐藏窗口（立即生效，WebView 与拦截线程继续跑），再按配置决定后续动作。
unsafe extern "system" fn main_wnd_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_CLOSE {
        let to_tray = shared().map(|s| s.config().close_to_tray).unwrap_or(true);
        ShowWindow(hwnd, SW_HIDE);
        if !to_tray {
            // 配置为「关闭即退出」：让 UI 线程存盘后正常退出，超时由托盘侧兜底强退
            crate::tray::request_exit();
        }
        // 收进托盘时不用额外通知：UI 线程下一帧的 watch_visibility 会看到「用户关窗」，
        // 弹出一次托盘提示；配置为退出时 handle_tray 会先于它拿到 Exit 命令
        return 0;
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

/// 首帧调用一次：给主窗口打上标记 + 挂关闭键子类
pub fn mark_main_window() {
    let hwnd = own_main_window();
    if hwnd.is_null() {
        return;
    }
    unsafe {
        SetPropW(hwnd, wide_z(MAIN_PROP).as_ptr(), 1 as *mut std::ffi::c_void);
        // 子类化可能因为 comctl32 不可用而失败；失败时退回 Dioxus 的 WindowHides
        // （只有在窗口从未被 Win32 直接显示/隐藏过时才是可靠的，聊胜于无）
        let ok = SetWindowSubclass(hwnd, Some(main_wnd_subclass), MAIN_SUBCLASS_ID, 0);
        if ok == 0 {
            // 装不上就退回 Dioxus 的 WindowHides（只在窗口没被 Win32 直接动过时可靠）
            trace(format!("SetWindowSubclass failed on #{:x}", hwnd as isize));
        }
    }
}

/// 隐藏主窗口（收进托盘）：直接用 Win32，不依赖 UI 线程/WebView 状态
pub fn hide_main_window() {
    let hwnd = own_main_window();
    if hwnd.is_null() {
        return;
    }
    unsafe {
        ShowWindow(hwnd, SW_HIDE);
    }
}

/// 显示并激活主窗口（托盘左键 / 第二个实例 / 截屏确认）
pub fn show_main_window() {
    let hwnd = own_main_window();
    if hwnd.is_null() {
        return;
    }
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
}

/// 主窗口当前是否可见（关闭窗口 → 托盘 / 退出的判定依据）
pub fn main_window_visible() -> bool {
    let hwnd = own_main_window();
    if hwnd.is_null() {
        return false;
    }
    unsafe { IsWindowVisible(hwnd) != 0 }
}

/// 从别的线程轻推一下界面重绘（截屏线程完成时用）
pub fn nudge_ui() {
    let hwnd = own_main_window();
    if hwnd.is_null() {
        return;
    }
    unsafe {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

/// 深色标题栏。
///
/// Windows 10 1809 起支持，属性号先试 20（20H1+）再退 19（1809）；两个都失败就保持
/// 系统默认配色，不影响功能。标题栏跟随应用主题，避免深色界面顶着一条白色标题栏。
pub fn set_dark_titlebar(dark: bool) {
    let hwnd = own_main_window();
    if hwnd.is_null() {
        return;
    }
    let value: i32 = i32::from(dark);
    unsafe {
        let p = &value as *const i32 as *const std::ffi::c_void;
        if DwmSetWindowAttribute(hwnd, 20, p, 4) != 0 {
            DwmSetWindowAttribute(hwnd, 19, p, 4);
        }
    }
}

/// 给主窗口设置标题栏 / 任务栏图标（HICON 生命周期由调用方持有，这里不销毁）
pub fn set_main_window_icon(icon: HICON) {
    let hwnd = own_main_window();
    if hwnd.is_null() || icon.is_null() {
        return;
    }
    unsafe {
        SendMessageW(hwnd, WM_SETICON, 0, icon as isize);
        SendMessageW(hwnd, WM_SETICON, 1, icon as isize);
    }
}

/// 把文本写进剪贴板（UTF-16）。失败返回 false
pub fn set_clipboard_text(text: &str) -> bool {
    unsafe {
        // 剪贴板是全局独占资源：别的程序正在读写时 OpenClipboard 会失败，短暂重试
        let mut opened = false;
        for _ in 0..3 {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if !opened {
            return false;
        }
        EmptyClipboard();
        let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = units.len() * std::mem::size_of::<u16>();
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes);
        let mut ok = false;
        if !handle.is_null() {
            let dst = GlobalLock(handle) as *mut u16;
            if dst.is_null() {
                // 锁失败时这块内存仍归本进程，必须自己释放
                GlobalFree(handle);
            } else {
                std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
                GlobalUnlock(handle);
                if SetClipboardData(CF_UNICODETEXT as u32, handle).is_null() {
                    // 只有成功交给系统后所有权才转移；失败要自己释放
                    GlobalFree(handle);
                } else {
                    ok = true;
                }
            }
        }
        CloseClipboard();
        ok
    }
}

unsafe extern "system" fn marked_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
    let out = &mut *(lparam as *mut HWND);
    if !GetPropW(hwnd, wide_z(MAIN_PROP).as_ptr()).is_null() {
        *out = hwnd;
        return FALSE;
    }
    TRUE
}

/// 按标记找主窗口（本进程或另一个实例的都行），找不到再退回本进程枚举
pub(crate) fn find_main_window() -> HWND {
    let mut out: HWND = std::ptr::null_mut();
    unsafe {
        EnumWindows(Some(marked_proc), &mut out as *mut _ as LPARAM);
    }
    if out.is_null() {
        out = own_main_window();
    }
    out
}

/// 找到本进程的主窗口（有标题栏、有标题；隐藏到托盘后同样能找到）
pub(crate) fn own_main_window() -> HWND {
    let pid = unsafe { GetCurrentProcessId() };
    let cached = MAIN_HWND.load(Ordering::Relaxed) as HWND;
    if !cached.is_null() {
        let mut p = 0u32;
        let alive = unsafe {
            if IsWindow(cached) != 0 {
                GetWindowThreadProcessId(cached, &mut p);
                p == pid
            } else {
                false
            }
        };
        if alive {
            return cached;
        }
        MAIN_HWND.store(0, Ordering::Relaxed);
    }
    let mut ctx = OwnCtx {
        pid,
        out: std::ptr::null_mut(),
    };
    unsafe {
        EnumWindows(Some(own_proc), &mut ctx as *mut _ as LPARAM);
    }
    if !ctx.out.is_null() {
        MAIN_HWND.store(ctx.out as isize, Ordering::Relaxed);
    }
    ctx.out
}

/// 截屏确认卡片出现时把主窗口临时提到最上层，避免被选中的置顶弹窗挡住。
pub fn raise_main_window() {
    let hwnd = own_main_window();
    if hwnd.is_null() {
        return;
    }
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        SetForegroundWindow(hwnd);
    }
}

/// 卡片关闭后撤销临时置顶，恢复普通窗口层级。
pub fn drop_main_window_topmost() {
    let hwnd = own_main_window();
    if hwnd.is_null() {
        return;
    }
    unsafe {
        SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
    }
}

// ---------- 开机自启（HKCU\...\Run + --silent，静默起监控与托盘） ----------

use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "PopGuard";
/// 改名前的自启项名字：启动时迁移到 `PopGuard` 并删掉旧值，避免任务管理器里出现两条
const LEGACY_RUN_VALUE: &str = "DeFilter";
/// 任务管理器「启动」页对 Run 项的启用/禁用状态（REG_BINARY，首字节 0x02 = 启用）
const APPROVED_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
/// 开机自启时附带该参数：只起监控线程与托盘图标，主窗口创建后保持隐藏
pub const SILENT_ARG: &str = "--silent";

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 期望写进注册表的命令行：`"C:\...\popguard.exe" --silent`
fn autostart_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" {SILENT_ARG}", exe.display()))
}

/// REG_SZ 数据需带结尾 \0（UTF-16LE）
fn write_run_value(cmd: &str) -> bool {
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        let sub = wide_z(RUN_KEY);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            0,
            KEY_SET_VALUE | KEY_QUERY_VALUE,
            &mut key,
        ) != 0
        {
            return false;
        }
        let name = wide_z(RUN_VALUE);
        let mut data: Vec<u8> = Vec::with_capacity(cmd.len() * 2 + 2);
        for unit in cmd.encode_utf16().chain(std::iter::once(0u16)) {
            data.extend_from_slice(&unit.to_le_bytes());
        }
        let ok = RegSetValueExW(
            key,
            name.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr(),
            data.len() as u32,
        ) == 0;
        RegCloseKey(key);
        ok
    }
}

/// 读回 Run 项的原始命令行（去掉结尾 NUL）
fn read_run_value() -> Option<String> {
    read_run_value_named(RUN_VALUE)
}

fn read_run_value_named(value: &str) -> Option<String> {
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        let sub = wide_z(RUN_KEY);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        ) != 0
        {
            return None;
        }
        let name = wide_z(value);
        let mut ty: u32 = 0;
        let mut size: u32 = 0;
        let rc = RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null(),
            &mut ty,
            std::ptr::null_mut(),
            &mut size,
        );
        if rc != 0 || size < 2 {
            RegCloseKey(key);
            return None;
        }
        let mut buf = vec![0u8; size as usize + 2];
        let mut len = buf.len() as u32;
        let rc = RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null(),
            &mut ty,
            buf.as_mut_ptr(),
            &mut len,
        );
        RegCloseKey(key);
        if rc != 0 {
            return None;
        }
        let units: Vec<u16> = buf[..len as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        Some(String::from_utf16_lossy(&units[..end]))
    }
}

/// 任务管理器里被关掉了：Run 项还在，但 StartupApproved 记了禁用
fn startup_approved_disabled() -> bool {
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        let sub = wide_z(APPROVED_KEY);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        ) != 0
        {
            return false;
        }
        let name = wide_z(RUN_VALUE);
        let mut ty: u32 = 0;
        let mut buf = [0u8; 32];
        let mut len = buf.len() as u32;
        let rc = RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null(),
            &mut ty,
            buf.as_mut_ptr(),
            &mut len,
        );
        RegCloseKey(key);
        // 没有条目 = 默认启用；首字节 0x02 = 启用，0x03 / 0x06 = 被禁用
        rc == 0 && len > 0 && buf[0] != 0x02
    }
}

/// 打开自启时顺手清掉任务管理器的禁用标记（不存在即视为启用）
fn clear_startup_approved() {
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        let sub = wide_z(APPROVED_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut key) != 0 {
            return;
        }
        let name = wide_z(RUN_VALUE);
        RegDeleteValueW(key, name.as_ptr());
        RegCloseKey(key);
    }
}

/// 删掉 Run 下指定名字的值；不存在也算成功（幂等）
fn delete_run_value(name: &str) -> bool {
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        let sub = wide_z(RUN_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut key) != 0 {
            return false;
        }
        let name = wide_z(name);
        let rc = RegDeleteValueW(key, name.as_ptr());
        RegCloseKey(key);
        // 2 = ERROR_FILE_NOT_FOUND：本来就没有
        rc == 0 || rc == 2
    }
}

pub fn set_autostart(enable: bool) -> bool {
    if enable {
        let Some(cmd) = autostart_command() else {
            return false;
        };
        if !write_run_value(&cmd) {
            return false;
        }
        clear_startup_approved();
        delete_run_value(LEGACY_RUN_VALUE);
        true
    } else {
        let ok = delete_run_value(RUN_VALUE);
        delete_run_value(LEGACY_RUN_VALUE);
        ok
    }
}

// ---------- 系统主题（深浅色） ----------

/// 读取 Windows 应用深浅色偏好：AppsUseLightTheme = 0 表示深色
pub fn system_prefers_dark() -> bool {
    unsafe {
        let sub = wide_z("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let mut key: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        ) != 0
        {
            return false;
        }
        let name = wide_z("AppsUseLightTheme");
        let mut data: u32 = 1;
        let mut size: u32 = 4;
        let mut ty: u32 = 0;
        let rc = RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null(),
            &mut ty,
            &mut data as *mut u32 as *mut u8,
            &mut size,
        );
        RegCloseKey(key);
        rc == 0 && data == 0
    }
}

pub fn autostart_enabled() -> bool {
    read_run_value().is_some() && !startup_approved_disabled()
}

/// 旧版本写进 Run 的命令行不带 `--silent`（或 exe 已被挪走），开机会弹主窗口。
/// 启动时静默改写一次，已开启自启的用户不需要手动去设置里关掉再打开。
/// 旧名 `DeFilter` 的自启项在这里迁移到 `PopGuard`，并删掉旧值。
pub fn migrate_autostart() {
    let Some(want) = autostart_command() else {
        return;
    };
    let current = read_run_value();
    let legacy = read_run_value_named(LEGACY_RUN_VALUE);
    if current.is_none() {
        // 只有旧值 → 接续到新名字（用户原本开着自启，改名后不该被关掉）
        if legacy.is_some() && write_run_value(&want) {
            delete_run_value(LEGACY_RUN_VALUE);
        }
        return;
    }
    if !current.unwrap_or_default().eq_ignore_ascii_case(&want) {
        write_run_value(&want);
    }
    // 两个值同时存在：清掉旧的，任务管理器里只留一条
    if legacy.is_some() {
        delete_run_value(LEGACY_RUN_VALUE);
    }
}
