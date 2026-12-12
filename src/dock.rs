//! 桌面悬浮条（Dock）——屏幕边缘那条四图标小横条。
//!
//! 为什么单独开一个窗口：主界面是 Dioxus + WebView2 的普通窗口，关掉就进托盘了；
//! 而用户最常做的两件事（暂停拦截、看看它还在不在）不该逼人打开主界面。悬浮条用
//! 原生 GDI 自绘，不依赖 WebView2，不占任务栏（`WS_EX_TOOLWINDOW`），不吃焦点
//! （`WS_EX_NOACTIVATE`），常驻置顶。
//!
//! ## 交互
//! - 最左箭头：**缩进去**——整条滑出屏幕边缘，只留 8px 窄条；鼠标碰到窄条自动滑回
//! - 中间方块：暂停 / 恢复拦截（与托盘菜单、Ctrl+Alt+P 同一个开关）
//! - 滑杆：打开设置页
//! - 右侧品牌字：打开主界面；在空白处按住可拖动，松手吸附到最近的屏幕边缘
//! - 右键：同一套动作的菜单
//!
//! ## 状态从哪来
//! 悬浮条不改任何全局状态，点击一律塞 `TrayCmd`，由 UI 线程下一帧执行；
//! 自己每 250ms 从 `Shared` 读一次「是否显示 / 是否自动收起 / 是否正在拦截」，
//! 所以托盘、热键、设置页改了开关，悬浮条最多 250ms 就跟上。

use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};

use serde::{Deserialize, Serialize};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateRoundRectRgn, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint,
    FillRect, GetMonitorInfoW, GetStockObject, InvalidateRect, LineTo, MonitorFromWindow, MoveToEx,
    Polygon, RoundRect, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, UpdateWindow,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, NULL_BRUSH, SRCCOPY,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    GetCursorPos, GetMessageW, GetWindowLongPtrW, GetWindowRect, KillTimer, LoadCursorW,
    PostMessageW, PostQuitMessage, RegisterClassExW, SetCursor, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, GWLP_USERDATA,
    HWND_TOPMOST, IDC_ARROW, IDC_HAND, MF_CHECKED, MF_SEPARATOR, MF_STRING, SWP_NOACTIVATE,
    SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP,
    WM_CAPTURECHANGED, WM_CONTEXTMENU, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NULL, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER,
    WNDCLASSEXW,
};

use crate::tray::{self, TrayCmd};
use crate::ui::theme;

const CLASS: &str = "PopGuardDockWindow";
/// 配置变更后由 UI 线程戳一下，立刻刷新，不必等轮询
const WM_REFRESH: u32 = WM_APP + 21;

/// `WM_MOUSELEAVE` 在 windows-sys 里挂在 `Win32::UI::Controls` 下，
/// 为一个常量开一整个 feature 不值当，直接落字面值
const WM_MOUSELEAVE: u32 = 0x02A3;

const T_ANIM: u32 = 1;
const T_POLL: u32 = 2;
const T_HIDE: u32 = 3;

/// 收起后留在屏幕上的窄条宽度
const SLIVER: i32 = 8;
/// 展开态的基准几何（96 DPI 下的物理像素），实际尺寸按 DPI 缩放
const BASE_H: i32 = 44;
const PAD: i32 = 5;
const GAP: i32 = 4;
const BTN_W: [i32; 4] = [28, 34, 28, 32];
const BASE_W: i32 = PAD * 2 + 28 + 34 + 28 + 32 + GAP * 3;
const CORNER: i32 = 12;
/// 鼠标离开后多久自动收起
const HIDE_MS: u32 = 650;

/// 收起方向
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    fn raw(self) -> &'static str {
        match self {
            Edge::Left => "left",
            Edge::Right => "right",
            Edge::Top => "top",
            Edge::Bottom => "bottom",
        }
    }

    fn parse(s: &str) -> Edge {
        match s {
            "left" => Edge::Left,
            "top" => Edge::Top,
            "bottom" => Edge::Bottom,
            _ => Edge::Right,
        }
    }
}

/// 箭头指向：收起时朝屏幕外，展开时朝屏幕内
enum Dir {
    Up,
    Right,
    Down,
    Left,
}

/// 落到磁盘的只有「贴哪条边、沿边偏移、是否收起」三件事，
/// 与主配置分开存：主配置由 UI 线程整体落盘，两个线程写同一文件会互相覆盖。
#[derive(Serialize, Deserialize, Default)]
struct Saved {
    edge: String,
    pos: i32,
    collapsed: bool,
}

static DOCK_HWND: AtomicIsize = AtomicIsize::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 启动悬浮条线程。失败只影响悬浮条，拦截与托盘照常工作。
pub fn start() {
    if DOCK_HWND.load(Ordering::Relaxed) != 0 {
        return;
    }
    let ctx = crate::ui::ctx();
    let path = ctx
        .path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("popguard_dock.json"))
        .unwrap_or_else(|| PathBuf::from("popguard_dock.json"));
    let spawned = std::thread::Builder::new()
        .name("popguard-dock".into())
        .spawn(move || unsafe { run(path) });
    if spawned.is_err() {
        eprintln!("悬浮条线程启动失败");
    }
}

/// 让悬浮条立刻重读配置（显示/隐藏、自动收起、拦截状态）
pub fn refresh() {
    let h = DOCK_HWND.load(Ordering::Relaxed) as HWND;
    if !h.is_null() {
        unsafe {
            PostMessageW(h, WM_REFRESH, 0, 0);
        }
    }
}

// ---------- 配色 ----------

fn rgb(hex: &str) -> u32 {
    let h = hex.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0);
    // COLORREF = 0x00BBGGRR
    ((v >> 16) & 0xff) | (v & 0x00ff00) | ((v & 0xff) << 16)
}

/// 一次绘制用到的颜色，全部来自界面调色板，深浅色自动跟随
struct Skin {
    bg: u32,
    border: u32,
    hover: u32,
    ink: u32,
    faint: u32,
    accent: u32,
    on_accent: u32,
    idle: u32,
}

fn skin(dark: bool) -> Skin {
    let p = theme::palette(dark);
    Skin {
        bg: rgb(p.surface),
        border: rgb(p.border),
        hover: rgb(p.surface3),
        ink: rgb(p.text),
        faint: rgb(p.text_faint),
        accent: rgb(p.accent),
        on_accent: rgb(p.on_accent),
        idle: rgb(p.text_faint),
    }
}

// ---------- 状态 ----------

struct Dock {
    hwnd: HWND,
    path: PathBuf,
    edge: Edge,
    /// 沿屏幕边缘的位置（左右边=纵坐标，上下边=横坐标）
    pos: i32,
    /// 目标态：是否完整露出
    expanded: bool,
    /// 当前滑出屏幕的像素数：0 = 完整露出，正向 = 缩进去
    offset: i32,
    aim: i32,
    hover: Option<usize>,
    pressed: Option<usize>,
    dragging: bool,
    drag_from: POINT,
    drag_win: (i32, i32),
    running: bool,
    visible: bool,
    auto_hide: bool,
    dark: bool,
    dpi: i32,
    polls: u32,
}

impl Dock {
    fn s(&self, v: i32) -> i32 {
        (v * self.dpi + 48) / 96
    }

    fn w(&self) -> i32 {
        self.s(BASE_W)
    }

    fn h(&self) -> i32 {
        self.s(BASE_H)
    }

    fn hidden(&self) -> i32 {
        (self.w() - self.s(SLIVER)).max(0)
    }

    /// 当前显示器的工作区（不含任务栏）
    unsafe fn work(&self) -> RECT {
        let mon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if !mon.is_null() && GetMonitorInfoW(mon, &mut mi) != 0 {
            return mi.rcWork;
        }
        RECT {
            left: 0,
            top: 0,
            right: self.s(1920),
            bottom: self.s(1080),
        }
    }

    fn clamp_pos(&self, work: RECT) -> i32 {
        let (w, h) = (self.w(), self.h());
        match self.edge {
            Edge::Left | Edge::Right => self.pos.clamp(work.top, (work.bottom - h).max(work.top)),
            Edge::Top | Edge::Bottom => self.pos.clamp(work.left, (work.right - w).max(work.left)),
        }
    }

    fn target_xy(&self, off: i32) -> (i32, i32) {
        unsafe {
            let work = self.work();
            let (w, h) = (self.w(), self.h());
            let pos = self.clamp_pos(work);
            match self.edge {
                // 贴右边缘：往右滑出屏幕
                Edge::Right => (work.right - w + off, pos),
                Edge::Left => (work.left - off, pos),
                Edge::Top => (pos, work.top - off),
                Edge::Bottom => (pos, work.bottom - h + off),
            }
        }
    }

    unsafe fn apply(&self) {
        if !self.visible {
            return;
        }
        let (x, y) = self.target_xy(self.offset);
        SetWindowPos(
            self.hwnd,
            HWND_TOPMOST,
            x,
            y,
            self.w(),
            self.h(),
            SWP_NOACTIVATE,
        );
    }

    /// 圆角外形跟着尺寸走（不做逐像素透明，圆角用窗口区域裁出来）
    unsafe fn set_shape(&self) {
        let r = self.s(CORNER);
        let rgn = CreateRoundRectRgn(0, 0, self.w() + 1, self.h() + 1, r * 2, r * 2);
        if !rgn.is_null() {
            SetWindowRgn(self.hwnd, rgn, 0);
        }
    }

    unsafe fn invalidate(&self) {
        InvalidateRect(self.hwnd, std::ptr::null(), 0);
        UpdateWindow(self.hwnd);
    }

    fn layout(&self) -> [RECT; 4] {
        let cy = self.h() / 2;
        let bh = self.s(30);
        let mut x = self.s(PAD);
        let mut out = [RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        }; 4];
        for (i, slot) in out.iter_mut().enumerate() {
            let bw = self.s(BTN_W[i]);
            *slot = RECT {
                left: x,
                top: cy - bh / 2,
                right: x + bw,
                bottom: cy + bh / 2,
            };
            x += bw + self.s(GAP);
        }
        out
    }

    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        let p = POINT { x, y };
        self.layout()
            .iter()
            .position(|r| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom)
    }

    // ---------- 动作 ----------

    fn animate(&mut self) {
        self.aim = if self.expanded { 0 } else { self.hidden() };
        unsafe {
            SetTimer(self.hwnd, T_ANIM as usize, 15, None);
        }
    }

    fn toggle_collapse(&mut self) {
        self.expanded = !self.expanded;
        self.animate();
        self.save();
        if !self.expanded {
            self.hover = None;
        }
    }

    fn expand(&mut self) {
        if self.expanded {
            return;
        }
        self.expanded = true;
        self.animate();
        self.save();
    }

    fn collapse(&mut self) {
        if !self.expanded {
            return;
        }
        self.expanded = false;
        self.animate();
        self.save();
    }

    fn save(&self) {
        let saved = Saved {
            edge: self.edge.raw().to_string(),
            pos: self.pos,
            collapsed: !self.expanded,
        };
        if let Ok(text) = serde_json::to_string_pretty(&saved) {
            let _ = std::fs::write(&self.path, text);
        }
    }

    fn click(&mut self, i: usize) {
        match i {
            0 => self.toggle_collapse(),
            1 => tray::push(TrayCmd::ToggleIntercept),
            2 => tray::push(TrayCmd::ShowSettings),
            _ => tray::push(TrayCmd::Show),
        }
    }

    /// 松手后吸附到最近的屏幕边缘
    unsafe fn snap(&mut self) {
        let mut rc: RECT = std::mem::zeroed();
        GetWindowRect(self.hwnd, &mut rc);
        let work = self.work();
        let (w, h) = (self.w(), self.h());
        let dl = (rc.left - work.left).abs();
        let dr = (work.right - (rc.left + w)).abs();
        let dt = (rc.top - work.top).abs();
        let db = (work.bottom - (rc.top + h)).abs();
        let (edge, d) = [
            (Edge::Left, dl),
            (Edge::Right, dr),
            (Edge::Top, dt),
            (Edge::Bottom, db),
        ]
        .into_iter()
        .min_by_key(|(_, d)| *d)
        .unwrap_or((Edge::Right, dr));
        let _ = d;
        self.edge = edge;
        self.pos = match edge {
            Edge::Left | Edge::Right => rc.top,
            Edge::Top | Edge::Bottom => rc.left,
        };
        self.pos = self.clamp_pos(work);
        self.offset = if self.expanded { 0 } else { self.hidden() };
        self.apply();
        self.save();
        self.invalidate();
    }

    // ---------- 轮询 ----------

    unsafe fn poll(&mut self) {
        let shared = crate::ui::ctx().shared.clone();
        let (want, auto, enabled) =
            shared.with_config(|c| (c.dock_visible, c.dock_auto_hide, c.intercept_enabled));
        let paused = shared.paused.load(Ordering::Relaxed);
        let running = enabled && !paused;

        // 系统深浅色走注册表，不必每 250ms 读一次：约 4 秒对齐一次
        self.polls = self.polls.wrapping_add(1);
        if self.polls % 16 == 1 {
            let want_dark =
                shared.with_config(|c| c.theme.resolve(crate::win::system_prefers_dark()));
            if want_dark != self.dark {
                self.dark = want_dark;
                self.invalidate();
            }
        }

        self.auto_hide = auto;
        if running != self.running {
            self.running = running;
            self.invalidate();
        }

        if want != self.visible {
            self.visible = want;
            if want {
                self.offset = if self.expanded { 0 } else { self.hidden() };
                self.aim = self.offset;
                self.apply();
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.invalidate();
            } else {
                ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    // ---------- 绘制 ----------

    unsafe fn paint(&self, hdc: windows_sys::Win32::Graphics::Gdi::HDC) {
        let (w, h) = (self.w(), self.h());
        if w <= 0 || h <= 0 {
            return;
        }
        let c = skin(self.dark);

        // 双缓冲：悬停高亮和滑动动画都不闪
        let mdc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mdc, bmp as _);

        let full = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let bg = CreateSolidBrush(c.bg);
        FillRect(mdc, &full, bg);
        DeleteObject(bg as _);

        // 悬停高亮
        if let Some(i) = self.hover {
            if let Some(slot) = self.layout().get(i).copied() {
                let boxr = RECT {
                    left: slot.left - self.s(2),
                    top: slot.top - self.s(1),
                    right: slot.right + self.s(2),
                    bottom: slot.bottom + self.s(1),
                };
                let hb = CreateSolidBrush(c.hover);
                let ob = SelectObject(mdc, hb as _);
                let r = self.s(8);
                RoundRect(
                    mdc,
                    boxr.left,
                    boxr.top,
                    boxr.right,
                    boxr.bottom,
                    r * 2,
                    r * 2,
                );
                SelectObject(mdc, ob);
                DeleteObject(hb as _);
            }
        }

        // 1px 描边 + 圆角
        let pen = CreatePen(0 /* PS_SOLID */, 1, c.border);
        let op = SelectObject(mdc, pen as _);
        let ob = SelectObject(mdc, GetStockObject(NULL_BRUSH));
        let r = self.s(CORNER);
        RoundRect(mdc, 0, 0, w, h, r * 2, r * 2);
        SelectObject(mdc, ob);
        SelectObject(mdc, op);
        DeleteObject(pen as _);

        let slots = self.layout();
        self.paint_collapse(mdc, slots[0], &c);
        self.paint_status(mdc, slots[1], &c);
        self.paint_tune(mdc, slots[2], &c);
        self.paint_brand(mdc, slots[3], &c);

        BitBlt(hdc, 0, 0, w, h, mdc, 0, 0, SRCCOPY);
        SelectObject(mdc, old_bmp);
        DeleteObject(bmp as _);
        DeleteDC(mdc);
    }

    fn pen_w(&self) -> i32 {
        self.s(2).max(1)
    }

    unsafe fn polyline(
        &self,
        hdc: windows_sys::Win32::Graphics::Gdi::HDC,
        pts: &[POINT],
        color: u32,
    ) {
        let pen = CreatePen(0, self.pen_w(), color);
        let old = SelectObject(hdc, pen as _);
        MoveToEx(hdc, pts[0].x, pts[0].y, std::ptr::null_mut());
        for p in &pts[1..] {
            LineTo(hdc, p.x, p.y);
        }
        SelectObject(hdc, old);
        DeleteObject(pen as _);
    }

    unsafe fn chevron(
        &self,
        hdc: windows_sys::Win32::Graphics::Gdi::HDC,
        r: RECT,
        dir: Dir,
        color: u32,
    ) {
        let cx = (r.left + r.right) / 2;
        let cy = (r.top + r.bottom) / 2;
        let a = self.s(4);
        let b = self.s(4);
        let pts = match dir {
            Dir::Up => [
                POINT {
                    x: cx - a,
                    y: cy + b,
                },
                POINT { x: cx, y: cy - b },
                POINT {
                    x: cx + a,
                    y: cy + b,
                },
            ],
            Dir::Right => [
                POINT {
                    x: cx - b,
                    y: cy - a,
                },
                POINT { x: cx + b, y: cy },
                POINT {
                    x: cx - b,
                    y: cy + a,
                },
            ],
            Dir::Down => [
                POINT {
                    x: cx - a,
                    y: cy - b,
                },
                POINT { x: cx, y: cy + b },
                POINT {
                    x: cx + a,
                    y: cy - b,
                },
            ],
            Dir::Left => [
                POINT {
                    x: cx + b,
                    y: cy - a,
                },
                POINT { x: cx - b, y: cy },
                POINT {
                    x: cx + b,
                    y: cy + a,
                },
            ],
        };
        self.polyline(hdc, &pts, color);
    }

    unsafe fn paint_collapse(
        &self,
        hdc: windows_sys::Win32::Graphics::Gdi::HDC,
        r: RECT,
        c: &Skin,
    ) {
        // 展开时箭头朝屏幕外（提示「收进去」），收起时朝屏幕内（提示「拉出来」）
        let dir = match (self.edge, self.expanded) {
            (Edge::Right, true) => Dir::Right,
            (Edge::Right, false) => Dir::Left,
            (Edge::Left, true) => Dir::Left,
            (Edge::Left, false) => Dir::Right,
            (Edge::Top, true) => Dir::Up,
            (Edge::Top, false) => Dir::Down,
            (Edge::Bottom, true) => Dir::Down,
            (Edge::Bottom, false) => Dir::Up,
        };
        self.chevron(hdc, r, dir, c.ink);
    }

    unsafe fn paint_status(&self, hdc: windows_sys::Win32::Graphics::Gdi::HDC, r: RECT, c: &Skin) {
        let cx = (r.left + r.right) / 2;
        let cy = (r.top + r.bottom) / 2;
        let side = self.s(24);
        let tile = RECT {
            left: cx - side / 2,
            top: cy - side / 2,
            right: cx + side / 2,
            bottom: cy + side / 2,
        };
        let fill = if self.running { c.accent } else { c.idle };
        let br = CreateSolidBrush(fill);
        let old = SelectObject(hdc, br as _);
        let rad = self.s(7);
        RoundRect(
            hdc,
            tile.left,
            tile.top,
            tile.right,
            tile.bottom,
            rad * 2,
            rad * 2,
        );
        SelectObject(hdc, old);
        DeleteObject(br as _);

        let pen = CreatePen(0, self.pen_w(), c.on_accent);
        let op = SelectObject(hdc, pen as _);
        let ob = SelectObject(hdc, GetStockObject(NULL_BRUSH));

        if self.running {
            // 圆形 + 斜杠：拦截中
            let rr = self.s(5);
            Ellipse(hdc, cx - rr, cy - rr, cx + rr + 1, cy + rr + 1);
            let d = self.s(3);
            self.polyline(
                hdc,
                &[
                    POINT {
                        x: cx - d,
                        y: cy + d,
                    },
                    POINT {
                        x: cx + d,
                        y: cy - d,
                    },
                ],
                c.on_accent,
            );
        } else {
            // 三角形：已暂停，点一下恢复
            let a = self.s(5);
            let pts = [
                POINT {
                    x: cx - a / 2,
                    y: cy - a,
                },
                POINT {
                    x: cx - a / 2,
                    y: cy + a,
                },
                POINT { x: cx + a, y: cy },
            ];
            SelectObject(hdc, GetStockObject(1 /* WHITE_BRUSH */));
            Polygon(hdc, pts.as_ptr(), 3);
        }

        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        DeleteObject(pen as _);
    }

    unsafe fn paint_tune(&self, hdc: windows_sys::Win32::Graphics::Gdi::HDC, r: RECT, c: &Skin) {
        let cx = (r.left + r.right) / 2;
        let cy = (r.top + r.bottom) / 2;
        let half = self.s(7);
        let dy = self.s(4);
        for (y, knob) in [(cy - dy, cx - self.s(3)), (cy + dy, cx + self.s(3))] {
            self.polyline(
                hdc,
                &[POINT { x: cx - half, y }, POINT { x: cx + half, y }],
                c.ink,
            );
            let br = CreateSolidBrush(c.bg);
            let ob = SelectObject(hdc, br as _);
            let pen = CreatePen(0, self.pen_w(), c.ink);
            let op = SelectObject(hdc, pen as _);
            let kr = self.s(3);
            Ellipse(hdc, knob - kr, y - kr, knob + kr + 1, y + kr + 1);
            SelectObject(hdc, op);
            SelectObject(hdc, ob);
            DeleteObject(pen as _);
            DeleteObject(br as _);
        }
    }

    unsafe fn paint_brand(&self, hdc: windows_sys::Win32::Graphics::Gdi::HDC, r: RECT, c: &Skin) {
        let mut rc = r;
        let face = wide("Segoe UI");
        let font = CreateFontW(
            -self.s(12),
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            1, // DEFAULT_CHARSET
            0,
            0,
            5, // CLEARTYPE_QUALITY
            0,
            face.as_ptr(),
        );
        let old = SelectObject(hdc, font as _);
        SetBkMode(hdc, 1 /* TRANSPARENT */);
        SetTextColor(hdc, c.faint);
        let text = wide("PG");
        DrawTextW(hdc, text.as_ptr(), 2, &mut rc, 0x01 | 0x04 | 0x20);
        SelectObject(hdc, old);
        DeleteObject(font as _);
    }

    // ---------- 消息 ----------

    unsafe fn on_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_PAINT => {
                let mut ps: windows_sys::Win32::Graphics::Gdi::PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(self.hwnd, &mut ps);
                self.paint(hdc);
                EndPaint(self.hwnd, &ps);
                0
            }
            WM_ERASEBKGND => 1,
            WM_MOUSEMOVE => {
                let x = (lparam & 0xffff) as i16 as i32;
                let y = ((lparam >> 16) & 0xffff) as i16 as i32;
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
                KillTimer(self.hwnd, T_HIDE as usize);

                if self.dragging {
                    let mut pt = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut pt);
                    let nx = self.drag_win.0 + (pt.x - self.drag_from.x);
                    let ny = self.drag_win.1 + (pt.y - self.drag_from.y);
                    SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE,
                    );
                    return 0;
                }

                if !self.expanded {
                    self.expand();
                }
                let now = self.hit(x, y);
                if now != self.hover {
                    self.hover = now;
                    self.invalidate();
                }
                0
            }
            WM_MOUSELEAVE => {
                if self.hover.is_some() {
                    self.hover = None;
                    self.invalidate();
                }
                if self.auto_hide && self.expanded && !self.dragging {
                    SetTimer(self.hwnd, T_HIDE as usize, HIDE_MS, None);
                }
                0
            }
            WM_LBUTTONDOWN => {
                let x = (lparam & 0xffff) as i16 as i32;
                let y = ((lparam >> 16) & 0xffff) as i16 as i32;
                // 收起状态下整条几乎在屏幕外，任何点击都视为「拉出来」
                if !self.expanded {
                    self.expand();
                    return 0;
                }
                KillTimer(self.hwnd, T_HIDE as usize);
                match self.hit(x, y) {
                    Some(i) => {
                        self.pressed = Some(i);
                        self.hover = Some(i);
                    }
                    None => {
                        // 空白处按下 = 拖动
                        self.dragging = true;
                        GetCursorPos(&mut self.drag_from);
                        let mut rc: RECT = std::mem::zeroed();
                        GetWindowRect(self.hwnd, &mut rc);
                        self.drag_win = (rc.left, rc.top);
                        SetCapture(self.hwnd);
                    }
                }
                self.invalidate();
                0
            }
            WM_LBUTTONUP => {
                if self.dragging {
                    self.dragging = false;
                    ReleaseCapture();
                    self.snap();
                    return 0;
                }
                if let Some(i) = self.pressed.take() {
                    let x = (lparam & 0xffff) as i16 as i32;
                    let y = ((lparam >> 16) & 0xffff) as i16 as i32;
                    if self.hit(x, y) == Some(i) {
                        self.click(i);
                    }
                    self.invalidate();
                }
                0
            }
            WM_CAPTURECHANGED => {
                self.dragging = false;
                0
            }
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                self.menu();
                0
            }
            WM_SETCURSOR => {
                let hand = LoadCursorW(std::ptr::null_mut(), IDC_HAND);
                let ptr = if self.hover.is_some() || !self.expanded {
                    hand
                } else {
                    LoadCursorW(std::ptr::null_mut(), IDC_ARROW)
                };
                SetCursor(ptr);
                1
            }
            WM_TIMER => {
                match wparam as u32 {
                    T_ANIM => {
                        let delta = self.aim - self.offset;
                        if delta == 0 {
                            KillTimer(self.hwnd, T_ANIM as usize);
                        } else {
                            let step = (delta.abs() / 3).max(self.s(4));
                            self.offset += step * delta.signum();
                            if (self.aim - self.offset).abs() <= self.s(2) {
                                self.offset = self.aim;
                                KillTimer(self.hwnd, T_ANIM as usize);
                            }
                            self.apply();
                            self.invalidate();
                        }
                    }
                    T_HIDE => {
                        KillTimer(self.hwnd, T_HIDE as usize);
                        if self.auto_hide && self.expanded && !self.dragging && self.hover.is_none()
                        {
                            self.collapse();
                        }
                    }
                    T_POLL => self.poll(),
                    _ => {}
                }
                0
            }
            WM_REFRESH => {
                self.poll();
                0
            }
            WM_DPICHANGED => {
                let dpi = (wparam & 0xffff) as i32;
                if dpi > 0 {
                    self.dpi = dpi;
                    self.set_shape();
                    self.offset = if self.expanded { 0 } else { self.hidden() };
                    self.aim = self.offset;
                    self.apply();
                    self.invalidate();
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(self.hwnd, msg, wparam, lparam),
        }
    }

    unsafe fn menu(&mut self) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let running = self.running;
        let toggle = if running {
            "暂停拦截"
        } else {
            "恢复拦截"
        };
        let fold = if self.expanded {
            "收起悬浮条"
        } else {
            "展开悬浮条"
        };
        AppendMenuW(menu, MF_STRING, 1, wide("打开主界面").as_ptr());
        AppendMenuW(menu, MF_STRING, 2, wide("设置").as_ptr());
        AppendMenuW(menu, MF_STRING, 3, wide(toggle).as_ptr());
        AppendMenuW(menu, MF_STRING, 4, wide(fold).as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(
            menu,
            MF_STRING | MF_CHECKED,
            5,
            wide("隐藏悬浮条（可在设置里重新打开）").as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, 6, wide("退出 PopGuard").as_ptr());

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(self.hwnd);
        PostMessageW(self.hwnd, WM_NULL, 0, 0);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            self.hwnd,
            std::ptr::null(),
        ) as usize;
        DestroyMenu(menu);

        match cmd {
            1 => tray::push(TrayCmd::Show),
            2 => tray::push(TrayCmd::ShowSettings),
            3 => tray::push(TrayCmd::ToggleIntercept),
            4 => self.toggle_collapse(),
            5 => tray::push(TrayCmd::ToggleDock),
            6 => tray::request_exit(),
            _ => {}
        }
    }
}

unsafe extern "system" fn dock_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Dock;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    (*ptr).on_message(msg, wparam, lparam)
}

unsafe fn run(path: PathBuf) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

    // 与截屏选窗同一套做法：只把本线程提到 per-monitor v2。
    // 进程默认感知级别由 Dioxus/tao 决定，可能在主窗口建好之后才生效；
    // 悬浮条先建窗口，若不自己声明，首帧会按虚拟化的 96 DPI 摆位，缩放屏上直接偏半个屏幕。
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

    let hinst = GetModuleHandleW(std::ptr::null());
    let class = wide(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(dock_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: std::ptr::null_mut(),
        hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class.as_ptr(),
        hIconSm: std::ptr::null_mut(),
    };
    if RegisterClassExW(&wc) == 0 {
        return;
    }

    // 上次的位置：读不到就用「右边缘、垂直居中」
    let saved: Saved = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default();
    let edge = Edge::parse(&saved.edge);

    // WS_POPUP + 工具窗 + 置顶 + 不吃焦点：不进任务栏、不进 Alt-Tab、不抢输入
    let hwnd = CreateWindowExW(
        0x0000_0080 | 0x0000_0008 | 0x0800_0000, // WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE
        class.as_ptr(),
        wide("PopGuard 悬浮条").as_ptr(),
        0x8000_0000, // WS_POPUP
        0,
        0,
        BASE_W,
        BASE_H,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        hinst,
        std::ptr::null(),
    );
    if hwnd.is_null() {
        return;
    }

    let dpi = match GetDpiForWindow(hwnd) {
        0 => 96,
        v => v as i32,
    };

    let dock = Box::into_raw(Box::new(Dock {
        hwnd,
        path,
        edge,
        pos: saved.pos,
        expanded: !saved.collapsed,
        offset: 0,
        aim: 0,
        hover: None,
        pressed: None,
        dragging: false,
        drag_from: POINT { x: 0, y: 0 },
        drag_win: (0, 0),
        running: true,
        visible: true,
        auto_hide: true,
        dark: false,
        dpi,
        polls: 0,
    }));

    SetWindowLongPtrW(hwnd, GWLP_USERDATA, dock as isize);
    DOCK_HWND.store(hwnd as isize, Ordering::Relaxed);
    let dock = &mut *dock;

    dock.set_shape();
    dock.offset = if dock.expanded { 0 } else { dock.hidden() };
    dock.aim = dock.offset;
    let work = dock.work();
    if dock.pos == 0 {
        dock.pos = match edge {
            Edge::Left | Edge::Right => (work.top + work.bottom - dock.h()) / 2,
            _ => (work.left + work.right - dock.w()) / 2,
        };
    }
    dock.pos = dock.clamp_pos(work);
    // 先读配置：默认不开悬浮条（常用动作走托盘图标），只有配置里打开才显示
    dock.poll();
    if dock.visible {
        dock.apply();
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        dock.invalidate();
    }
    SetTimer(hwnd, T_POLL as usize, 250, None);

    let mut msg: windows_sys::Win32::UI::WindowsAndMessaging::MSG = std::mem::zeroed();
    loop {
        let r = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
        if r == 0 || r == -1 {
            break;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    DOCK_HWND.store(0, Ordering::Relaxed);
}
