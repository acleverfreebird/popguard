//! 截图选取弹窗：抓取整屏 → 置顶选择层（原生 Win32 绘制）→ 框选 / 单击目标窗口。
//! 选定后把窗口信息与缩略图回传给 UI，用于一键生成规则并立即拦截。
//!
//! 交互对齐火绒弹窗拦截的截图模式：
//! - 屏幕整体压暗，鼠标悬停的窗口原样高亮并显示标题/进程；
//! - 单击直接选中悬停窗口，拖动则框选区域（取框中心或相交面积最大的窗口）；
//! - 右键或 Esc 取消；全程不注入任何进程。

use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows_sys::Win32::Foundation::{COLORREF, FALSE, HWND, LPARAM, POINT, RECT, TRUE};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush,
    DeleteDC, DeleteObject, EndPaint, FillRect, GetDC, GetMonitorInfoW, GetStockObject,
    InvalidateRect, MonitorFromPoint, ReleaseDC, RoundRect, SelectObject, SetBkMode, SetTextColor,
    UpdateWindow, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLACK_BRUSH, DEFAULT_CHARSET,
    DIB_RGB_COLORS, DT_CALCRECT, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, FW_NORMAL,
    FW_SEMIBOLD, HBRUSH, HDC, HFONT, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST, NULL_PEN,
    PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    EnumWindows, GetClassNameW, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, LoadCursorW,
    PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow, SetWindowPos, ShowWindow,
    TranslateMessage, HWND_TOPMOST, IDC_CROSS, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW,
    WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT,
    WM_RBUTTONUP, WM_SETCURSOR, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

// ---------- 对外数据 ----------

/// 选中窗口的缩略图（RGBA，已缩放到便于界面展示的尺寸）
#[derive(Clone, Debug)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Picked {
    pub info: crate::win::WinInfo,
    pub preview: Preview,
}

#[derive(Clone, Debug)]
pub enum Outcome {
    Picked(Picked),
    Cancelled,
    Failed(String),
}

// ---------- 全局状态 ----------

static RUNNING: AtomicBool = AtomicBool::new(false);
static QUEUE: Mutex<Vec<Outcome>> = Mutex::new(Vec::new());
/// 界面注入的唤醒钩子：结果就绪时立刻叫醒 UI，不必等下一次轮询
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// 由 UI 在创建时注入，用于热键触发后唤醒界面立即取结果
pub fn set_wake(f: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(f));
}

fn wake() {
    if let Some(f) = WAKE.get() {
        f();
    }
}

pub fn is_running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

/// 在后台线程启动一次截图选择。已有选择进行中时返回 false。
pub fn launch() -> bool {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return false;
    }
    wake();
    let spawned = std::thread::Builder::new()
        .name("popguard-snip".into())
        .spawn(|| {
            // 无论正常结束、提前返回还是 panic，都必须把 RUNNING 复位，
            // 否则截图功能会永久锁死（用户只能重启程序）
            struct Reset(());
            impl Drop for Reset {
                fn drop(&mut self) {
                    RUNNING.store(false, Ordering::SeqCst);
                }
            }
            let _reset = Reset(());
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
                .unwrap_or_else(|_| Outcome::Failed("截屏模块内部错误".into()));
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() >= 8 {
                q.remove(0);
            }
            q.push(outcome);
            drop(q);
            wake();
        });
    if spawned.is_err() {
        RUNNING.store(false, Ordering::SeqCst);
        return false;
    }
    true
}

/// 取出已完成的选择结果（UI 每帧调用）
pub fn drain() -> Vec<Outcome> {
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::take(&mut *q)
}

// ---------- 线程内状态 ----------

thread_local! {
    static STATE: RefCell<Option<State>> = RefCell::new(None);
    static RESULT: RefCell<Option<Outcome>> = RefCell::new(None);
}

struct Layer {
    dc: HDC,
    bmp: windows_sys::Win32::Graphics::Gdi::HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
}

impl Layer {
    unsafe fn new(reference: HDC, w: i32, h: i32) -> Option<Self> {
        let dc = CreateCompatibleDC(reference);
        if dc.is_null() {
            return None;
        }
        let mut bi: BITMAPINFO = zeroed();
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h; // 负值 = 自上而下
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut raw: *mut core::ffi::c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut raw, std::ptr::null_mut(), 0);
        if bmp.is_null() || raw.is_null() {
            DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, bmp as HGDIOBJ);
        Some(Self {
            dc,
            bmp,
            old,
            bits: raw as *mut u32,
        })
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        unsafe {
            if !self.dc.is_null() {
                SelectObject(self.dc, self.old);
                DeleteObject(self.bmp as HGDIOBJ);
                DeleteDC(self.dc);
            }
        }
    }
}

struct State {
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
    orig: Layer,
    dim: Layer,
    /// 合成缓冲：始终保存"此刻应当显示的那一整帧"。
    /// 所有变化都先画进这里，再由 WM_PAINT 一次性贴到窗口；
    /// 屏幕上永远不会出现"先整屏压暗、再把高亮区贴回去"的中间态
    /// —— 那半帧就是移动鼠标时闪烁的根源。
    back: Layer,
    dragging: bool,
    sx: i32,
    sy: i32,
    cx: i32,
    cy: i32,
    hover: Option<RECT>,
    hover_label: String,
    /// 上一帧已经合成进 back 的叠加层，用来精确算出需要还原的矩形。
    shown: Option<Mark>,
    /// hwnd → (标题, 进程名)。命中判定每秒可触发上千次，
    /// 每次 OpenProcess + QueryFullProcessImageNameW 是真正的卡顿源。
    meta: HashMap<isize, (String, String)>,
    f_title: HFONT,
    f_meta: HFONT,
    b_accent: HBRUSH,
    b_dark: HBRUSH,
    b_white: HBRUSH,
}

/// 叠加层描述（高亮框 / 选框 + 附属标签）。
/// windows-sys 的 RECT 没有 PartialEq，因此比较一律走 rect_eq。
#[derive(Clone, Copy)]
struct Mark {
    /// 0 = 悬停高亮，1 = 拖拽框选
    kind: u8,
    hi: RECT,
    /// 气泡或尺寸标签占据的矩形
    tag: Option<RECT>,
    /// 文字签名：标题变了也必须重画
    sig: u64,
}

/// 气泡 / 尺寸标签的排版结果，绘制与算区域共用同一份几何，
/// 保证"画到哪里"和"失效到哪里"完全一致。
#[derive(Clone, Copy)]
struct BoxG {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    /// 首行文字高度（气泡第二行的定位基准）
    th: i32,
}

impl BoxG {
    fn rect(self) -> RECT {
        RECT {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        unsafe {
            for f in [self.f_title, self.f_meta] {
                if !f.is_null() {
                    DeleteObject(f as HGDIOBJ);
                }
            }
            for b in [self.b_accent, self.b_dark, self.b_white] {
                if !b.is_null() {
                    DeleteObject(b as HGDIOBJ);
                }
            }
        }
    }
}

// ---------- 主流程 ----------

/// 截屏期间临时隐藏主窗口，并在任何退出路径（含 panic）把它恢复回来。
/// 以前恢复代码写在 `with_overlay()` 之后，一旦中途 panic，主窗口会一直隐藏，
/// 用户只能去托盘里再点一次。
struct RestoreMain(HWND);

impl Drop for RestoreMain {
    fn drop(&mut self) {
        if self.0.is_null() {
            return;
        }
        unsafe {
            ShowWindow(self.0, SW_SHOW);
            SetForegroundWindow(self.0);
        }
    }
}

fn run() -> Outcome {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let main = find_main_window();
        let restore = if !main.is_null() && IsWindowVisible(main) != 0 && IsIconic(main) == 0 {
            ShowWindow(main, SW_HIDE);
            // 等 DWM 把主窗口淡出，避免截进自己
            std::thread::sleep(Duration::from_millis(220));
            Some(RestoreMain(main))
        } else {
            None
        };
        let outcome = with_overlay();
        drop(restore);
        outcome
    }
}

unsafe fn with_overlay() -> Outcome {
    let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
    let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
    let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
    let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
    if vw <= 0 || vh <= 0 {
        return Outcome::Failed("无法读取屏幕尺寸".into());
    }

    let screen = GetDC(std::ptr::null_mut());
    if screen.is_null() {
        return Outcome::Failed("无法获取屏幕 DC".into());
    }

    let orig = match Layer::new(screen, vw, vh) {
        Some(l) => l,
        None => {
            ReleaseDC(std::ptr::null_mut(), screen);
            return Outcome::Failed("截图缓冲区创建失败".into());
        }
    };
    if BitBlt(orig.dc, 0, 0, vw, vh, screen, vx, vy, SRCCOPY) == 0 {
        ReleaseDC(std::ptr::null_mut(), screen);
        return Outcome::Failed("屏幕截图失败".into());
    }
    let dim = match Layer::new(screen, vw, vh) {
        Some(l) => l,
        None => {
            ReleaseDC(std::ptr::null_mut(), screen);
            return Outcome::Failed("截图缓冲区创建失败".into());
        }
    };
    let back = match Layer::new(screen, vw, vh) {
        Some(l) => l,
        None => {
            ReleaseDC(std::ptr::null_mut(), screen);
            return Outcome::Failed("合成缓冲区创建失败".into());
        }
    };
    ReleaseDC(std::ptr::null_mut(), screen);

    // 压暗：保留一点冷色调，选中区域再贴回原始像素
    let total = (vw as usize) * (vh as usize);
    for i in 0..total {
        let c = *orig.bits.add(i);
        let b = (c & 0xFF) as u32;
        let g = ((c >> 8) & 0xFF) as u32;
        let r = ((c >> 16) & 0xFF) as u32;
        let nb = (b * 46 / 100 + 6).min(255);
        let ng = (g * 40 / 100 + 5).min(255);
        let nr = (r * 34 / 100 + 4).min(255);
        *dim.bits.add(i) = nb | (ng << 8) | (nr << 16);
    }

    let (f_title, f_meta, b_accent, b_dark, b_white) = make_objects();
    let state = State {
        vx,
        vy,
        vw,
        vh,
        orig,
        dim,
        back,
        dragging: false,
        sx: 0,
        sy: 0,
        cx: vw / 2,
        cy: vh / 2,
        hover: None,
        hover_label: String::new(),
        shown: None,
        meta: HashMap::new(),
        f_title,
        f_meta,
        b_accent,
        b_dark,
        b_white,
    };

    let class = wide("PopGuardSnipOverlay");
    let inst = GetModuleHandleW(std::ptr::null());
    let mut wc: WNDCLASSW = zeroed();
    // 不设 CS_HREDRAW | CS_VREDRAW：本窗口尺寸恒定，保留它们只会让
    // 任何尺寸相关消息额外触发一次整窗失效。
    wc.style = 0;
    wc.lpfnWndProc = Some(wndproc);
    wc.hInstance = inst;
    wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_CROSS);
    wc.hbrBackground = GetStockObject(BLACK_BRUSH) as HBRUSH;
    wc.lpszClassName = class.as_ptr();
    RegisterClassW(&wc);

    let title = wide("PopGuard 截屏选择");
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        class.as_ptr(),
        title.as_ptr(),
        WS_POPUP,
        vx,
        vy,
        vw,
        vh,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        inst,
        std::ptr::null(),
    );
    if hwnd.is_null() {
        return Outcome::Failed("选择层创建失败".into());
    }

    STATE.with(|c| *c.borrow_mut() = Some(state));
    RESULT.with(|c| *c.borrow_mut() = None);

    // 先算一次悬停窗口，避免首帧空白
    STATE.with(|c| {
        if let Some(st) = c.borrow_mut().as_mut() {
            update_hover(st);
        }
    });

    // 窗口显示之前就把整帧合成好：显示出来的第一像素就是终态，
    // 不会出现"先黑/先暗、再补图"的开场闪。
    STATE.with(|c| {
        if let Some(st) = c.borrow_mut().as_mut() {
            BitBlt(st.back.dc, 0, 0, st.vw, st.vh, st.dim.dc, 0, 0, SRCCOPY);
            st.shown = mark_of(st, st.back.dc);
            render_mark(st.back.dc, st);
            hint_bar(st.back.dc, st);
        }
    });

    ShowWindow(hwnd, SW_SHOW);
    SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        vx,
        vy,
        vw,
        vh,
        SWP_SHOWWINDOW | SWP_NOACTIVATE,
    );
    BringWindowToTop(hwnd);
    SetForegroundWindow(hwnd);
    SetFocus(hwnd);
    // 先标脏再同步刷：ShowWindow 之后立刻把合成好的一帧推到屏幕，
    // 而不是等消息循环第一次空闲。
    InvalidateRect(hwnd, std::ptr::null(), FALSE);
    UpdateWindow(hwnd);

    let mut msg: MSG = zeroed();
    loop {
        let r = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
        if r == 0 || r == -1 {
            // 0 = WM_QUIT；-1 = 消息循环错误。两种都按「本次取消」收尾，
            // 不能让线程卡在一个永远不会再有消息的循环里。
            break;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    let outcome = RESULT.with(|c| c.borrow_mut().take());
    STATE.with(|c| *c.borrow_mut() = None);
    outcome.unwrap_or(Outcome::Cancelled)
}

unsafe fn make_objects() -> (HFONT, HFONT, HBRUSH, HBRUSH, HBRUSH) {
    let face = wide("Microsoft YaHei UI");
    let f_title = CreateFontW(
        -15,
        0,
        0,
        0,
        FW_SEMIBOLD as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        5,
        0,
        face.as_ptr(),
    );
    let f_meta = CreateFontW(
        -12,
        0,
        0,
        0,
        FW_NORMAL as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        5,
        0,
        face.as_ptr(),
    );
    (
        f_title,
        f_meta,
        CreateSolidBrush(rgb(56, 122, 246)),
        CreateSolidBrush(rgb(24, 27, 34)),
        CreateSolidBrush(rgb(246, 248, 252)),
    )
}

// ---------- 窗口过程 ----------

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        WM_MOUSEMOVE => {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    let mut p = POINT { x: 0, y: 0 };
                    GetCursorPos(&mut p);
                    st.cx = p.x - st.vx;
                    st.cy = p.y - st.vy;
                    if !st.dragging {
                        update_hover(st);
                    }
                }
            });
            // 只有叠加层几何/文字真的变了才会重绘，且只刷变化的那块
            refresh(hwnd);
            0
        }
        WM_LBUTTONDOWN => {
            STATE.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.dragging = true;
                    st.sx = st.cx;
                    st.sy = st.cy;
                }
            });
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
            refresh(hwnd);
            0
        }
        WM_LBUTTONUP => {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
            finish(hwnd);
            0
        }
        WM_RBUTTONUP => {
            cancel(hwnd, Outcome::Cancelled);
            0
        }
        WM_KEYDOWN => {
            if wparam as u16 == VK_ESCAPE {
                cancel(hwnd, Outcome::Cancelled);
            }
            0
        }
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_CROSS));
            TRUE as isize
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn cancel(hwnd: HWND, outcome: Outcome) {
    RESULT.with(|c| *c.borrow_mut() = Some(outcome));
    DestroyWindow(hwnd);
}

unsafe fn finish(hwnd: HWND) {
    let picked = STATE.with(|c| {
        let mut guard = c.borrow_mut();
        let Some(st) = guard.as_mut() else {
            return None;
        };
        let sel = if st.dragging {
            sel_rect(st).filter(|r| (r.right - r.left) > 4 && (r.bottom - r.top) > 4)
        } else {
            None
        };
        let target = pick_target(st, sel);
        target.and_then(|h| build_picked(st, h))
    });
    match picked {
        Some(p) => cancel(hwnd, Outcome::Picked(p)),
        None => cancel(hwnd, Outcome::Cancelled),
    }
}

// ---------- 命中窗口 ----------

unsafe fn pick_target(st: &State, sel: Option<RECT>) -> Option<HWND> {
    if let Some(r) = sel {
        let center = POINT {
            x: st.vx + (r.left + r.right) / 2,
            y: st.vy + (r.top + r.bottom) / 2,
        };
        if let Some(h) = point_window(center) {
            let mut wr: RECT = zeroed();
            GetWindowRect(h, &mut wr);
            if intersect(wr, screen_rect(st, &r)) > 0 {
                return Some(h);
            }
        }
        return best_window(st, r);
    }
    let cursor = POINT {
        x: st.vx + st.cx,
        y: st.vy + st.cy,
    };
    point_window(cursor)
}

struct PtCtx {
    pt: POINT,
    out: HWND,
}

unsafe extern "system" fn pt_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
    let ctx = &mut *(lparam as *mut PtCtx);
    if !ctx.out.is_null() {
        return FALSE;
    }
    if !acceptable(hwnd) {
        return TRUE;
    }
    let mut r: RECT = zeroed();
    if GetWindowRect(hwnd, &mut r) == 0 {
        return TRUE;
    }
    if ctx.pt.x >= r.left && ctx.pt.x < r.right && ctx.pt.y >= r.top && ctx.pt.y < r.bottom {
        ctx.out = hwnd;
        return FALSE;
    }
    TRUE
}

unsafe fn point_window(pt: POINT) -> Option<HWND> {
    let mut ctx = PtCtx {
        pt,
        out: std::ptr::null_mut(),
    };
    EnumWindows(Some(pt_proc), &mut ctx as *mut _ as LPARAM);
    if ctx.out.is_null() {
        None
    } else {
        Some(ctx.out)
    }
}

struct BestCtx {
    target: RECT,
    best_area: i64,
    out: HWND,
}

unsafe extern "system" fn best_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
    let ctx = &mut *(lparam as *mut BestCtx);
    if !acceptable(hwnd) {
        return TRUE;
    }
    let mut r: RECT = zeroed();
    if GetWindowRect(hwnd, &mut r) == 0 {
        return TRUE;
    }
    let a = intersect(r, ctx.target);
    if a > ctx.best_area {
        ctx.best_area = a;
        ctx.out = hwnd;
    }
    TRUE
}

unsafe fn best_window(st: &State, sel: RECT) -> Option<HWND> {
    let mut ctx = BestCtx {
        target: screen_rect(st, &sel),
        best_area: 0,
        out: std::ptr::null_mut(),
    };
    EnumWindows(Some(best_proc), &mut ctx as *mut _ as LPARAM);
    if ctx.out.is_null() {
        None
    } else {
        Some(ctx.out)
    }
}

fn intersect(a: RECT, b: RECT) -> i64 {
    let l = a.left.max(b.left);
    let t = a.top.max(b.top);
    let r = a.right.min(b.right);
    let btm = a.bottom.min(b.bottom);
    if r <= l || btm <= t {
        0
    } else {
        (r - l) as i64 * (btm - t) as i64
    }
}

// ---------- 矩形工具（windows-sys 的 RECT 无 PartialEq / Debug） ----------

fn rect_eq(a: &RECT, b: &RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

fn union_rect(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn grow(r: RECT, n: i32) -> RECT {
    RECT {
        left: r.left - n,
        top: r.top - n,
        right: r.right + n,
        bottom: r.bottom + n,
    }
}

fn clamp_to(r: RECT, vw: i32, vh: i32) -> RECT {
    RECT {
        left: r.left.clamp(0, vw),
        top: r.top.clamp(0, vh),
        right: r.right.clamp(0, vw),
        bottom: r.bottom.clamp(0, vh),
    }
}

/// FNV-1a：只用来判断标签文字是否变化，不做安全用途。
fn hash_str(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

unsafe fn acceptable(hwnd: HWND) -> bool {
    if hwnd.is_null() || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
        return false;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == 0 || pid == GetCurrentProcessId() {
        return false;
    }
    let mut cbuf = [0u16; 256];
    let cn = GetClassNameW(hwnd, cbuf.as_mut_ptr(), cbuf.len() as i32);
    let class = if cn > 0 {
        String::from_utf16_lossy(&cbuf[..cn as usize])
    } else {
        String::new()
    };
    if matches!(
        class.as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "ForegroundStaging"
            | "TaskListThumbnailWnd"
            | "SysShadow"
            | "tooltips_class32"
    ) {
        return false;
    }
    let mut r: RECT = zeroed();
    if GetWindowRect(hwnd, &mut r) == 0 {
        return false;
    }
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    if w < 24 || h < 16 {
        return false;
    }
    let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN) as i64;
    let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN) as i64;
    if (w as i64) * (h as i64) >= vw * vh * 98 / 100 {
        return false; // 桌面本体
    }
    true
}

// ---------- 缩略图 ----------

unsafe fn build_picked(st: &State, hwnd: HWND) -> Option<Picked> {
    let info = crate::win::describe(hwnd as isize)?;
    let preview = crop_preview(st, info.x, info.y, info.width, info.height);
    Some(Picked { info, preview })
}

unsafe fn crop_preview(st: &State, wx: i32, wy: i32, ww: i32, wh: i32) -> Preview {
    if st.orig.bits.is_null() || st.vw <= 0 || st.vh <= 0 {
        return Preview {
            width: 0,
            height: 0,
            rgba: Vec::new(),
        };
    }
    let mut left = wx.max(st.vx);
    let mut top = wy.max(st.vy);
    let mut right = (wx + ww).min(st.vx + st.vw);
    let mut bottom = (wy + wh).min(st.vy + st.vh);
    if right <= left || bottom <= top {
        return Preview {
            width: 0,
            height: 0,
            rgba: Vec::new(),
        };
    }
    // 极薄的窗口放宽一点，保证预览可读
    if right - left < 40 {
        let mid = (left + right) / 2;
        left = (mid - 20).max(st.vx);
        right = (mid + 20).min(st.vx + st.vw);
    }
    if bottom - top < 30 {
        let mid = (top + bottom) / 2;
        top = (mid - 15).max(st.vy);
        bottom = (mid + 15).min(st.vy + st.vh);
    }
    let sw = right - left;
    let sh = bottom - top;
    let scale = (480.0 / sw as f32).min(300.0 / sh as f32).min(1.0);
    let dw = ((sw as f32 * scale).round() as i32).max(1);
    let dh = ((sh as f32 * scale).round() as i32).max(1);
    let mut rgba = Vec::with_capacity((dw * dh * 4) as usize);
    let total = (st.vw as usize) * (st.vh as usize);
    for y in 0..dh {
        let sy = (top - st.vy + y * sh / dh).clamp(0, st.vh - 1);
        for x in 0..dw {
            let sx = (left - st.vx + x * sw / dw).clamp(0, st.vw - 1);
            let idx = sy as usize * st.vw as usize + sx as usize;
            let c = if idx < total {
                *st.orig.bits.add(idx)
            } else {
                0
            };
            rgba.push(((c >> 16) & 0xFF) as u8);
            rgba.push(((c >> 8) & 0xFF) as u8);
            rgba.push((c & 0xFF) as u8);
            rgba.push(255);
        }
    }
    Preview {
        width: dw as u32,
        height: dh as u32,
        rgba,
    }
}

// ---------- 绘制 ----------

unsafe fn paint(hwnd: HWND) {
    STATE.with(|c| {
        let mut guard = c.borrow_mut();
        let Some(st) = guard.as_mut() else {
            return;
        };
        let mut ps: PAINTSTRUCT = zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_null() {
            EndPaint(hwnd, &ps);
            return;
        }

        // 关键：窗口只接收一次"已经全部画好"的位块传送。
        // 以前这里是「整屏贴 dim → 再把高亮区贴回 orig」，两段之间
        // 屏幕上是全暗的，鼠标一动就闪一下。现在 dim/高亮/标签
        // 全部在 back 里合成完毕，这里只做最后一步搬运。
        let r = ps.rcPaint;
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        if w > 0 && h > 0 {
            BitBlt(hdc, r.left, r.top, w, h, st.back.dc, r.left, r.top, SRCCOPY);
        }

        EndPaint(hwnd, &ps);
    });
}

/// 增量刷新：把"应显示的画面"里变化的那一小块重新合成，然后只失效那一块。
/// 返回前会同步把窗口刷出来，避免 WM_PAINT 被连续的鼠标消息饿死导致画面滞后。
unsafe fn refresh(hwnd: HWND) {
    let changed = STATE.with(|c| {
        let mut guard = c.borrow_mut();
        let Some(st) = guard.as_mut() else {
            return false;
        };
        // 先做一次零开销的比较：同一窗口内移动鼠标时几何完全不变，
        // 这里直接返回，一次 GDI 调用都不会发生。
        if key_matches(st.shown.as_ref(), current_key(st).as_ref()) {
            return false;
        }
        let next = mark_of(st, st.back.dc);
        let area = damage_area(st.vw, st.vh, st.shown.as_ref(), next.as_ref());
        match area {
            Some(a) if a.right > a.left && a.bottom > a.top => {
                // 1) 用压暗底图把这一块恢复成干净的背景
                BitBlt(
                    st.back.dc,
                    a.left,
                    a.top,
                    a.right - a.left,
                    a.bottom - a.top,
                    st.dim.dc,
                    a.left,
                    a.top,
                    SRCCOPY,
                );
                // 2) 重新叠加新内容（含常驻提示条，它可能被上一步擦掉）
                render_mark(st.back.dc, st);
                hint_bar(st.back.dc, st);
                st.shown = next;
                let mut inv = a;
                InvalidateRect(hwnd, &mut inv, FALSE);
                true
            }
            _ => {
                st.shown = next;
                false
            }
        }
    });
    if changed {
        UpdateWindow(hwnd);
    }
}

/// 当前状态下叠加层的"身份"：拖拽优先，其次悬停。
fn current_key(st: &State) -> Option<(u8, RECT, u64)> {
    if st.dragging {
        sel_rect(st).map(|r| (1u8, r, 0u64))
    } else {
        st.hover.map(|r| (0u8, r, hash_str(&st.hover_label)))
    }
}

fn key_matches(shown: Option<&Mark>, key: Option<&(u8, RECT, u64)>) -> bool {
    match (shown, key) {
        (None, None) => true,
        (Some(m), Some((kind, rect, sig))) => {
            m.kind == *kind && rect_eq(&m.hi, rect) && m.sig == *sig
        }
        _ => false,
    }
}

/// 旧叠加区 ∪ 新叠加区。旧的必须一起还原，否则上一次的气泡/边框会留在屏幕上。
fn damage_area(vw: i32, vh: i32, prev: Option<&Mark>, next: Option<&Mark>) -> Option<RECT> {
    let a = prev.map(|m| mark_bounds(vw, vh, m));
    let b = next.map(|m| mark_bounds(vw, vh, m));
    match (a, b) {
        (None, None) => None,
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (Some(x), Some(y)) => Some(clamp_to(union_rect(x, y), vw, vh)),
    }
}

fn mark_bounds(vw: i32, vh: i32, m: &Mark) -> RECT {
    let mut b = grow(m.hi, 4);
    if let Some(t) = m.tag {
        b = union_rect(b, grow(t, 3));
    }
    clamp_to(b, vw, vh)
}

unsafe fn mark_of(st: &State, hdc: HDC) -> Option<Mark> {
    if st.dragging {
        let r = sel_rect(st).filter(|r| r.right - r.left > 1 && r.bottom - r.top > 1)?;
        let tag = size_tag_geom(hdc, st, &r).rect();
        Some(Mark {
            kind: 1,
            hi: r,
            tag: Some(tag),
            sig: 0,
        })
    } else {
        let r = st.hover?;
        let tag = if st.hover_label.is_empty() {
            None
        } else {
            Some(bubble_geom(hdc, st, &r, &st.hover_label).rect())
        };
        Some(Mark {
            kind: 0,
            hi: r,
            tag,
            sig: hash_str(&st.hover_label),
        })
    }
}

unsafe fn render_mark(hdc: HDC, st: &State) {
    if st.dragging {
        if let Some(r) = sel_rect(st) {
            let w = r.right - r.left;
            let h = r.bottom - r.top;
            if w > 1 && h > 1 {
                BitBlt(hdc, r.left, r.top, w, h, st.orig.dc, r.left, r.top, SRCCOPY);
                frame(hdc, st, &r);
                size_tag(hdc, st, &r);
            }
        }
    } else if let Some(r) = st.hover {
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        if w > 1 && h > 1 {
            BitBlt(hdc, r.left, r.top, w, h, st.orig.dc, r.left, r.top, SRCCOPY);
            frame(hdc, st, &r);
            if !st.hover_label.is_empty() {
                bubble(hdc, st, &r, &st.hover_label);
            }
        }
    }
}

fn sel_rect(st: &State) -> Option<RECT> {
    let l = st.sx.min(st.cx).clamp(0, st.vw);
    let t = st.sy.min(st.cy).clamp(0, st.vh);
    let r = st.sx.max(st.cx).clamp(0, st.vw);
    let b = st.sy.max(st.cy).clamp(0, st.vh);
    if r <= l || b <= t {
        None
    } else {
        Some(RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        })
    }
}

fn screen_rect(st: &State, r: &RECT) -> RECT {
    RECT {
        left: r.left + st.vx,
        top: r.top + st.vy,
        right: r.right + st.vx,
        bottom: r.bottom + st.vy,
    }
}

fn client_rect(st: &State, r: &RECT) -> RECT {
    RECT {
        left: r.left - st.vx,
        top: r.top - st.vy,
        right: r.right - st.vx,
        bottom: r.bottom - st.vy,
    }
}

unsafe fn update_hover(st: &mut State) {
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    st.cx = p.x - st.vx;
    st.cy = p.y - st.vy;
    if st.cx < 0 || st.cy < 0 || st.cx >= st.vw || st.cy >= st.vh {
        st.hover = None;
        st.hover_label.clear();
        return;
    }
    match point_window(p) {
        Some(h) => {
            let mut wr: RECT = zeroed();
            if GetWindowRect(h, &mut wr) == 0 {
                st.hover = None;
                st.hover_label.clear();
                return;
            }
            let mut cr = client_rect(st, &wr);
            cr.left = cr.left.clamp(0, st.vw);
            cr.top = cr.top.clamp(0, st.vh);
            cr.right = cr.right.clamp(0, st.vw);
            cr.bottom = cr.bottom.clamp(0, st.vh);
            if cr.right - cr.left < 2 || cr.bottom - cr.top < 2 {
                st.hover = None;
                st.hover_label.clear();
                return;
            }
            st.hover = Some(cr);
            // 以前每个 WM_MOUSEMOVE 都 describe() 一次 → OpenProcess +
            // QueryFullProcessImageNameW，安全软件在场时单次可达数十毫秒，
            // 消息循环被拖住，重绘就表现为卡顿式闪烁。这里按 hwnd 缓存。
            let key = h as isize;
            let (title, exe, ok) = match st.meta.get(&key) {
                Some((t, e)) => (t.clone(), e.clone(), true),
                None => match crate::win::describe(key) {
                    Some(info) => {
                        let v = (info.title.clone(), info.exe.clone());
                        if st.meta.len() >= 512 {
                            st.meta.clear();
                        }
                        st.meta.insert(key, v.clone());
                        (v.0, v.1, true)
                    }
                    None => (String::new(), String::new(), false),
                },
            };
            st.hover_label = if ok {
                let t = if title.trim().is_empty() {
                    "(无标题窗口)".to_string()
                } else {
                    clip(&title, 56)
                };
                format!(
                    "{}\n{}  ·  {}×{}",
                    t,
                    exe,
                    wr.right - wr.left,
                    wr.bottom - wr.top
                )
            } else {
                String::new()
            };
        }
        None => {
            st.hover = None;
            st.hover_label.clear();
        }
    }
}

unsafe fn frame(hdc: HDC, st: &State, r: &RECT) {
    let t = 2;
    let bars = [
        RECT {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.top + t,
        },
        RECT {
            left: r.left,
            top: r.bottom - t,
            right: r.right,
            bottom: r.bottom,
        },
        RECT {
            left: r.left,
            top: r.top,
            right: r.left + t,
            bottom: r.bottom,
        },
        RECT {
            left: r.right - t,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        },
    ];
    for b in bars {
        FillRect(hdc, &b, st.b_accent);
    }
    let corners = [
        (r.left, r.top),
        (r.right - 10, r.top),
        (r.left, r.bottom - 10),
        (r.right - 10, r.bottom - 10),
    ];
    for (x, y) in corners {
        let outer = RECT {
            left: x,
            top: y,
            right: x + 10,
            bottom: y + 10,
        };
        FillRect(hdc, &outer, st.b_white);
        let inner = RECT {
            left: x + 2,
            top: y + 2,
            right: x + 8,
            bottom: y + 8,
        };
        FillRect(hdc, &inner, st.b_accent);
    }
}

/// 气泡排版（不落笔）。绘制和"失效区域"计算共用这一份几何，
/// 否则文字换行/换标题时会出现区域与实际绘制不一致 → 残影。
unsafe fn bubble_geom(hdc: HDC, st: &State, r: &RECT, text: &str) -> BoxG {
    let (title, meta) = match text.split_once('\n') {
        Some((a, b)) => (a, b),
        None => (text, ""),
    };
    let (tw, th) = measure(hdc, st.f_title, title);
    let (mw, mh) = measure(hdc, st.f_meta, meta);
    let w = (tw.max(mw) + 26).clamp(180, 420);
    let h = th + mh + 16;
    let mut x = r.left;
    let mut y = r.top - h - 8;
    if y < 44 {
        y = (r.top + 10).min(st.vh - h - 10);
    }
    if x + w > st.vw - 10 {
        x = st.vw - w - 10;
    }
    x = x.max(10);
    y = y.max(2);
    BoxG { x, y, w, h, th }
}

unsafe fn bubble(hdc: HDC, st: &State, r: &RECT, text: &str) {
    let (title, meta) = match text.split_once('\n') {
        Some((a, b)) => (a, b),
        None => (text, ""),
    };
    let g = bubble_geom(hdc, st, r, text);
    let (x, y, w, h, th) = (g.x, g.y, g.w, g.h, g.th);
    round_box(hdc, st.b_dark, x, y, w, h);
    let bar = RECT {
        left: x,
        top: y + 8,
        right: x + 3,
        bottom: y + h - 8,
    };
    FillRect(hdc, &bar, st.b_accent);
    SetBkMode(hdc, TRANSPARENT as i32);
    SetTextColor(hdc, rgb(244, 247, 252));
    let old = SelectObject(hdc, st.f_title as HGDIOBJ);
    let mut tr = RECT {
        left: x + 12,
        top: y + 6,
        right: x + w - 8,
        bottom: y + 6 + th,
    };
    let wt = wide(title);
    draw_line(hdc, &wt, &mut tr);
    SelectObject(hdc, old);
    if !meta.is_empty() {
        let (_, mh) = measure(hdc, st.f_meta, meta);
        SetTextColor(hdc, rgb(158, 169, 186));
        let old = SelectObject(hdc, st.f_meta as HGDIOBJ);
        let mut mr = RECT {
            left: x + 12,
            top: y + 6 + th + 2,
            right: x + w - 8,
            bottom: y + 6 + th + 2 + mh,
        };
        let wm = wide(meta);
        draw_line(hdc, &wm, &mut mr);
        SelectObject(hdc, old);
    }
}

unsafe fn size_tag_geom(hdc: HDC, st: &State, r: &RECT) -> BoxG {
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    let text = format!("{} × {}", w, h);
    let (tw, th) = measure(hdc, st.f_meta, &text);
    let bw = tw + 18;
    let bh = th + 10;
    let mut x = r.right + 10;
    let mut y = r.bottom + 10;
    if x + bw > st.vw - 8 {
        x = r.right - bw - 10;
    }
    if y + bh > st.vh - 8 {
        y = r.bottom - bh - 10;
    }
    x = x.max(8);
    y = y.max(44);
    BoxG {
        x,
        y,
        w: bw,
        h: bh,
        th,
    }
}

unsafe fn size_tag(hdc: HDC, st: &State, r: &RECT) {
    let g = size_tag_geom(hdc, st, r);
    let (x, y, bw, bh) = (g.x, g.y, g.w, g.h);
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    let text = format!("{} × {}", w, h);
    round_box(hdc, st.b_dark, x, y, bw, bh);
    SetBkMode(hdc, TRANSPARENT as i32);
    SetTextColor(hdc, rgb(244, 247, 252));
    let old = SelectObject(hdc, st.f_meta as HGDIOBJ);
    let mut tr = RECT {
        left: x + 9,
        top: y + 5,
        right: x + bw - 4,
        bottom: y + bh - 2,
    };
    let wt = wide(&text);
    draw_line(hdc, &wt, &mut tr);
    SelectObject(hdc, old);
}

unsafe fn hint_bar(hdc: HDC, st: &State) {
    // 左上角品牌
    let brand = "PopGuard · 截屏选择";
    let (bw, bh) = measure(hdc, st.f_meta, brand);
    let w = bw + 30;
    let h = bh + 12;
    round_box(hdc, st.b_dark, 22, 20, w, h);
    let dot = RECT {
        left: 32,
        top: 20 + h / 2 - 3,
        right: 38,
        bottom: 20 + h / 2 + 3,
    };
    FillRect(hdc, &dot, st.b_accent);
    SetBkMode(hdc, TRANSPARENT as i32);
    SetTextColor(hdc, rgb(236, 241, 249));
    let old = SelectObject(hdc, st.f_meta as HGDIOBJ);
    let mut r = RECT {
        left: 44,
        top: 20 + 5,
        right: 22 + w - 6,
        bottom: 20 + h - 4,
    };
    let wt = wide(brand);
    draw_line(hdc, &wt, &mut r);

    // 顶部提示
    let hint = "拖动框选弹窗  ·  单击直接选中  ·  右键 / Esc 取消";
    let (tw, th) = measure(hdc, st.f_title, hint);
    let hw = tw + 34;
    let hh = th + 14;
    let x = (st.vw - hw) / 2;
    round_box(hdc, st.b_dark, x.max(10), 20, hw, hh);
    SetTextColor(hdc, rgb(240, 244, 250));
    SelectObject(hdc, st.f_title as HGDIOBJ);
    let mut hr = RECT {
        left: x + 17,
        top: 20 + 5,
        right: x + hw - 10,
        bottom: 20 + hh - 5,
    };
    let wh = wide(hint);
    draw_line(hdc, &wh, &mut hr);
    SelectObject(hdc, old);
}

unsafe fn round_box(hdc: HDC, brush: HBRUSH, x: i32, y: i32, w: i32, h: i32) {
    let old_b = SelectObject(hdc, brush as HGDIOBJ);
    let old_p = SelectObject(hdc, GetStockObject(NULL_PEN));
    RoundRect(hdc, x, y, x + w, y + h, 10, 10);
    SelectObject(hdc, old_p);
    SelectObject(hdc, old_b);
}

unsafe fn measure(hdc: HDC, font: HFONT, text: &str) -> (i32, i32) {
    let mut r: RECT = zeroed();
    let old = SelectObject(hdc, font as HGDIOBJ);
    let w = wide(text);
    windows_sys::Win32::Graphics::Gdi::DrawTextW(
        hdc,
        w.as_ptr(),
        -1,
        &mut r,
        DT_CALCRECT | DT_SINGLELINE | DT_LEFT,
    );
    SelectObject(hdc, old);
    (r.right - r.left, r.bottom - r.top)
}

/// 在给定矩形内单行绘制（超长自动省略）
unsafe fn draw_line(hdc: HDC, text: &[u16], rect: &mut RECT) {
    windows_sys::Win32::Graphics::Gdi::DrawTextW(
        hdc,
        text.as_ptr(),
        -1,
        rect,
        DT_SINGLELINE | DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS,
    );
}

// ---------- 杂项 ----------

unsafe fn find_main_window() -> HWND {
    struct Ctx {
        pid: u32,
        found: HWND,
    }
    unsafe extern "system" fn proc(hwnd: HWND, lparam: LPARAM) -> i32 {
        let ctx = &mut *(lparam as *mut Ctx);
        if !ctx.found.is_null() {
            return FALSE;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != ctx.pid || IsWindowVisible(hwnd) == 0 {
            return TRUE;
        }
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n > 0 {
            let t = String::from_utf16_lossy(&buf[..n as usize]);
            if t.contains("PopGuard") {
                ctx.found = hwnd;
                return FALSE;
            }
        }
        TRUE
    }
    let mut ctx = Ctx {
        pid: GetCurrentProcessId(),
        found: std::ptr::null_mut(),
    };
    EnumWindows(Some(proc), &mut ctx as *mut _ as LPARAM);
    ctx.found
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

fn clip(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

#[allow(dead_code)]
fn monitor_of_cursor() -> RECT {
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        let mon = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if !mon.is_null() && GetMonitorInfoW(mon, &mut mi) != 0 {
            mi.rcMonitor
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            }
        }
    }
}

// ---------- 单元测试：防闪烁的核心不变量 ----------

#[cfg(test)]
mod tests {
    use super::*;

    fn r(l: i32, t: i32, rr: i32, b: i32) -> RECT {
        RECT {
            left: l,
            top: t,
            right: rr,
            bottom: b,
        }
    }

    /// 悬停在同一窗口内移动鼠标：几何不变 → key 必须命中 → 一次重绘都不发生。
    #[test]
    fn same_hover_does_not_repaint() {
        let hi = r(100, 100, 900, 700);
        let label = "记事本\nnotepad.exe  ·  800×600";
        let key = (0u8, hi, hash_str(label));
        let shown = Mark {
            kind: 0,
            hi,
            tag: Some(r(100, 60, 400, 92)),
            sig: hash_str(label),
        };
        assert!(key_matches(Some(&shown), Some(&key)));
    }

    /// 换了目标窗口但矩形恰好相同：文字签名不同，必须重绘（否则标题显示上一个窗口）。
    #[test]
    fn same_rect_new_title_still_repaints() {
        let hi = r(0, 0, 100, 100);
        let shown = Mark {
            kind: 0,
            hi,
            tag: None,
            sig: hash_str("旧标题"),
        };
        let key = (0u8, hi, hash_str("新标题"));
        assert!(!key_matches(Some(&shown), Some(&key)));
    }

    /// 进入/离开拖拽态：kind 不同必须重绘。
    #[test]
    fn hover_to_drag_repaints() {
        let hi = r(0, 0, 100, 100);
        let shown = Mark {
            kind: 0,
            hi,
            tag: None,
            sig: 0,
        };
        let key = (1u8, hi, 0u64);
        assert!(!key_matches(Some(&shown), Some(&key)));
    }

    /// 首次进入（无旧叠加层）：失效区就是新叠加层的包围盒。
    #[test]
    fn first_mark_damages_its_own_bounds() {
        let m = Mark {
            kind: 0,
            hi: r(200, 200, 400, 300),
            tag: Some(r(200, 160, 380, 192)),
            sig: 1,
        };
        let a = damage_area(1920, 1080, None, Some(&m)).unwrap();
        // hi 外扩 4、气泡外扩 3 后取并集
        assert_eq!((a.left, a.top, a.right, a.bottom), (196, 157, 404, 304));
    }

    /// 两个不相交的旧/新叠加层：失效区必须覆盖两者的并集，否则旧气泡会残留在屏幕上。
    #[test]
    fn damage_covers_old_and_new() {
        let old = Mark {
            kind: 0,
            hi: r(0, 0, 100, 100),
            tag: None,
            sig: 1,
        };
        let new = Mark {
            kind: 0,
            hi: r(500, 500, 600, 600),
            tag: None,
            sig: 2,
        };
        let a = damage_area(1920, 1080, Some(&old), Some(&new)).unwrap();
        assert_eq!((a.left, a.top, a.right, a.bottom), (0, 0, 604, 604));
    }

    /// 离开所有窗口（hover 变成 None）：仍然要把旧高亮区还原掉。
    #[test]
    fn leaving_all_windows_restores_old_area() {
        let old = Mark {
            kind: 0,
            hi: r(10, 10, 210, 110),
            tag: None,
            sig: 1,
        };
        let a = damage_area(1920, 1080, Some(&old), None).unwrap();
        assert_eq!((a.left, a.top, a.right, a.bottom), (6, 6, 214, 114));
    }

    /// 失效区不可越界，否则 BitBlt 会读到 DIB 之外。
    #[test]
    fn damage_is_clamped_to_screen() {
        let m = Mark {
            kind: 0,
            hi: r(-40, -40, 30, 20),
            tag: Some(r(1900, 1070, 1960, 1100)),
            sig: 0,
        };
        let a = damage_area(1920, 1080, None, Some(&m)).unwrap();
        assert_eq!((a.left, a.top, a.right, a.bottom), (0, 0, 1920, 1080));
    }

    /// 矩形工具本身
    #[test]
    fn rect_helpers() {
        assert!(rect_eq(&r(1, 2, 3, 4), &r(1, 2, 3, 4)));
        assert!(!rect_eq(&r(1, 2, 3, 4), &r(1, 2, 3, 5)));
        let u = union_rect(r(0, 0, 10, 10), r(20, 20, 30, 30));
        assert_eq!((u.left, u.top, u.right, u.bottom), (0, 0, 30, 30));
        let g = grow(r(10, 10, 20, 20), 3);
        assert_eq!((g.left, g.top, g.right, g.bottom), (7, 7, 23, 23));
        assert_ne!(hash_str("a"), hash_str("b"));
        assert_eq!(hash_str("同一个标题"), hash_str("同一个标题"));
    }
}
