//! 截图选取弹窗：抓取整屏 → 置顶选择层（原生 Win32 绘制）→ 框选 / 单击目标窗口。
//! 选定后把窗口信息与缩略图回传给 UI，用于一键生成规则并立即拦截。
//!
//! 交互对齐火绒弹窗拦截的截图模式：
//! - 屏幕整体压暗，鼠标悬停的窗口原样高亮并显示标题/进程；
//! - 单击直接选中悬停窗口，拖动则框选区域（取框中心或相交面积最大的窗口）；
//! - 右键或 Esc 取消；全程不注入任何进程。

use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use eframe::egui;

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
    BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows,
    GetClassNameW, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, LoadCursorW, PostQuitMessage,
    RegisterClassW, SetCursor, SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_CROSS, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_SHOWWINDOW,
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

impl Preview {
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0 || self.rgba.is_empty()
    }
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
static WAKE: OnceLock<egui::Context> = OnceLock::new();

/// 由 App 在创建时注入，用于热键触发后唤醒界面立即取结果
pub fn set_wake_ctx(ctx: egui::Context) {
    let _ = WAKE.set(ctx);
}

fn wake() {
    if let Some(ctx) = WAKE.get() {
        ctx.request_repaint();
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
        .name("defilter-snip".into())
        .spawn(|| {
            let outcome = run();
            RUNNING.store(false, Ordering::SeqCst);
            if let Ok(mut q) = QUEUE.lock() {
                if q.len() >= 8 {
                    q.remove(0);
                }
                q.push(outcome);
            }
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
    let mut out = Vec::new();
    if let Ok(mut q) = QUEUE.lock() {
        out.append(&mut *q);
    }
    out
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
    dragging: bool,
    sx: i32,
    sy: i32,
    cx: i32,
    cy: i32,
    hover: Option<RECT>,
    hover_label: String,
    f_title: HFONT,
    f_meta: HFONT,
    b_accent: HBRUSH,
    b_dark: HBRUSH,
    b_white: HBRUSH,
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

fn run() -> Outcome {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let main = find_main_window();
        let hidden = !main.is_null() && IsWindowVisible(main) != 0 && IsIconic(main) == 0;
        if hidden {
            ShowWindow(main, SW_HIDE);
            // 等 DWM 把主窗口淡出，避免截进自己
            std::thread::sleep(Duration::from_millis(220));
        }
        let outcome = with_overlay();
        if hidden {
            ShowWindow(main, SW_SHOW);
            SetForegroundWindow(main);
        }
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
        dragging: false,
        sx: 0,
        sy: 0,
        cx: vw / 2,
        cy: vh / 2,
        hover: None,
        hover_label: String::new(),
        f_title,
        f_meta,
        b_accent,
        b_dark,
        b_white,
    };

    let class = wide("DeFilterSnipOverlay");
    let inst = GetModuleHandleW(std::ptr::null());
    let mut wc: WNDCLASSW = zeroed();
    wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = Some(wndproc);
    wc.hInstance = inst;
    wc.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_CROSS);
    wc.hbrBackground = GetStockObject(BLACK_BRUSH) as HBRUSH;
    wc.lpszClassName = class.as_ptr();
    RegisterClassW(&wc);

    let title = wide("DeFilter 截屏选择");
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
    UpdateWindow(hwnd);
    InvalidateRect(hwnd, std::ptr::null(), FALSE);

    let mut msg: MSG = zeroed();
    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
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
        -15, 0, 0, 0, FW_SEMIBOLD as i32, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, 5, 0,
        face.as_ptr(),
    );
    let f_meta = CreateFontW(
        -12, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, 5, 0,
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
            InvalidateRect(hwnd, std::ptr::null(), FALSE);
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
    for y in 0..dh {
        let sy = top - st.vy + y * sh / dh;
        for x in 0..dw {
            let sx = left - st.vx + x * sw / dw;
            let c = *st.orig.bits.add((sy * st.vw + sx) as usize);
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

        BitBlt(hdc, 0, 0, st.vw, st.vh, st.dim.dc, 0, 0, SRCCOPY);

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

        hint_bar(hdc, st);
        EndPaint(hwnd, &ps);
    });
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
            st.hover_label = match crate::win::describe(h as isize) {
                Some(info) => {
                    let title = if info.title.trim().is_empty() {
                        "(无标题窗口)".to_string()
                    } else {
                        clip(&info.title, 56)
                    };
                    format!("{}\n{}  ·  {}×{}", title, info.exe, info.width, info.height)
                }
                None => String::new(),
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

unsafe fn bubble(hdc: HDC, st: &State, r: &RECT, text: &str) {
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

unsafe fn size_tag(hdc: HDC, st: &State, r: &RECT) {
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
    let brand = "DeFilter · 截屏选择";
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
            if t.contains("DeFilter") {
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
