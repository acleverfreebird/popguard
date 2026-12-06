//! 系统托盘：常驻图标 + 悬停提示 + 右键菜单。
//!
//! 托盘回调必须落在一个有消息循环的线程上，所以托盘窗口挂在监控线程（`win::hook_loop`）
//! 里创建：一个隐藏的顶层窗口接收 `WM_APP+1` 回调，由该线程的 GetMessage 循环分发。
//! 托盘不直接改界面状态，只往命令队列里塞 `TrayCmd`，由 UI 线程在下一帧取出执行。

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{
    ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, FindWindowW, GetCursorPos, PostMessageW, RegisterClassExW, SetForegroundWindow,
    ShowWindow, HICON, ICONINFO, MF_SEPARATOR, MF_STRING, SW_SHOW, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WM_APP, WM_CONTEXTMENU, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSEXW,
};

use crate::ui::icon::{app_icon, paused_icon, IconImage};

const WM_TRAY: u32 = WM_APP + 1;
/// 另一个实例请求把主窗口叫出来（跨进程 PostMessage）
const WM_TRAY_SHOW: u32 = WM_APP + 2;
const TRAY_CLASS: &str = "PopGuardTrayWindow";
const TRAY_ID: u32 = 1;
const MENU_SHOW: usize = 1;
const MENU_TOGGLE: usize = 2;
const MENU_SNIP: usize = 3;
const MENU_EXIT: usize = 4;

/// 托盘 → UI 的命令
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrayCmd {
    /// 左键点击：显示并激活主窗口
    Show,
    /// 暂停 / 恢复拦截
    ToggleIntercept,
    Exit,
}

static QUEUE: Mutex<VecDeque<TrayCmd>> = Mutex::new(VecDeque::new());
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);
static PAUSED: AtomicBool = AtomicBool::new(false);
static EXIT_ACKED: AtomicBool = AtomicBool::new(false);

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let n = dst.len() - 1;
    for (i, u) in s
        .encode_utf16()
        .take(n)
        .chain(std::iter::once(0))
        .enumerate()
    {
        dst[i] = u;
    }
}

pub fn push(cmd: TrayCmd) {
    if let Ok(mut q) = QUEUE.lock() {
        q.push_back(cmd);
    }
}

/// UI 线程每帧取走待执行的托盘命令
pub fn drain() -> Vec<TrayCmd> {
    match QUEUE.lock() {
        Ok(mut q) => q.drain(..).collect(),
        Err(e) => e.into_inner().drain(..).collect(),
    }
}

/// UI 确认已开始退出，取消托盘侧的兜底强退
pub fn exit_acked() {
    EXIT_ACKED.store(true, Ordering::Relaxed);
}

/// 请求正常退出：UI 线程下一帧存盘并退出；1.5 秒内没响应则由后台线程兜底强退。
///
/// 托盘菜单「退出」和「关闭即退出」配置下的关闭键都走这里——两条路径都在非 UI 线程上，
/// 不能直接 `process::exit`（会丢掉 500ms 内的配置改动），所以要排队交给 UI 线程。
pub fn request_exit() {
    EXIT_ACKED.store(false, Ordering::Relaxed);
    push(TrayCmd::Exit);
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        if !EXIT_ACKED.load(Ordering::Relaxed) {
            remove();
            std::process::exit(0);
        }
    });
}

/// 由监控线程调用：创建托盘窗口并添加图标。失败只影响托盘，不影响拦截。
pub fn start() -> bool {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let class = wide_z(TRAY_CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(tray_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        if RegisterClassExW(&wc) == 0 {
            return false;
        }
        // 隐藏的顶层窗口（不是 message-only）：弹出菜单需要能调用 SetForegroundWindow
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide_z("").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return false;
        }
        let icon = make_icon(&app_icon());
        TRAY_HWND.store(hwnd as isize, Ordering::Relaxed);
        TRAY_ICON.store(icon as isize, Ordering::Relaxed);

        // Win11 默认把新图标收进溢出区：先把本程序的条目设为"常驻显示"再注册
        promote();
        let ok = add_icon();
        // Explorer 在图标注册后才会写入偏好条目，稍后再查一次；若有改动就重注册使其立即生效
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(2500));
            if tray_hwnd().is_null() {
                return;
            }
            if promote() {
                remove_icon();
                add_icon();
            }
        });
        ok
    }
}

unsafe fn add_icon() -> bool {
    let hwnd = tray_hwnd();
    if hwnd.is_null() {
        return false;
    }
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = TRAY_ICON.load(Ordering::Relaxed) as HICON;
    {
        let t = tip_now();
        copy_wide(&mut nid.szTip, &t);
    }
    Shell_NotifyIconW(NIM_ADD, &nid) != 0
}

unsafe fn remove_icon() {
    let hwnd = tray_hwnd();
    if hwnd.is_null() {
        return;
    }
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ID;
    Shell_NotifyIconW(NIM_DELETE, &nid);
}

/// 当前悬停提示（暂停状态会变）
fn tip_now() -> String {
    if PAUSED.load(Ordering::Relaxed) {
        "PopGuard · 已暂停".into()
    } else {
        "PopGuard · 正在运行".into()
    }
}

/// 把本程序的托盘图标设为「常驻显示」（等价于设置 → 任务栏 → 其他系统托盘图标 打开开关）。
/// Explorer 为每个图标在 `HKCU\Control Panel\NotifyIconSettings\<id>` 存一条偏好，
/// 以可执行文件路径 + UID 识别。返回 true 表示本次修改了偏好（需重注册图标才生效）。
fn promote() -> bool {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_SZ,
    };

    /// 读 REG_SZ → String（去掉结尾 NUL）
    fn sz(root: HKEY, sub: &[u16], value: &[u16]) -> Option<String> {
        let b = unsafe { raw(root, sub, value, REG_SZ as u32)? };
        let u: Vec<u16> = b
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = u.iter().position(|&c| c == 0).unwrap_or(u.len());
        Some(String::from_utf16_lossy(&u[..end]))
    }
    /// 读 REG_DWORD
    fn dw(root: HKEY, sub: &[u16], value: &[u16]) -> Option<u32> {
        let b = unsafe { raw(root, sub, value, REG_DWORD as u32)? };
        if b.len() < 4 {
            return None;
        }
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    unsafe fn raw(root: HKEY, sub: &[u16], value: &[u16], want: u32) -> Option<Vec<u8>> {
        let mut key = std::ptr::null_mut();
        if RegOpenKeyExW(root, sub.as_ptr(), 0, KEY_QUERY_VALUE, &mut key) != ERROR_SUCCESS {
            return None;
        }
        let mut ty = 0u32;
        let mut buf = vec![0u8; 1024];
        let mut len = buf.len() as u32;
        let st = RegQueryValueExW(
            key,
            value.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            buf.as_mut_ptr(),
            &mut len,
        );
        RegCloseKey(key);
        if st != ERROR_SUCCESS || (ty & 0xffff) != want {
            return None;
        }
        buf.truncate(len as usize);
        Some(buf)
    }
    unsafe fn set_dword(root: HKEY, sub: &[u16], value: &[u16], v: u32) -> bool {
        let mut key = std::ptr::null_mut();
        if RegOpenKeyExW(root, sub.as_ptr(), 0, KEY_SET_VALUE, &mut key) != ERROR_SUCCESS {
            return false;
        }
        let st = RegSetValueExW(
            key,
            value.as_ptr(),
            0,
            REG_DWORD,
            &v as *const u32 as *const u8,
            4,
        );
        RegCloseKey(key);
        st == ERROR_SUCCESS
    }

    let exe = match std::env::current_exe() {
        Ok(p) => p.to_string_lossy().to_lowercase(),
        Err(_) => return false,
    };
    let file = exe.rsplit(['\\', '/']).next().unwrap_or("").to_string();

    let base = wide_z("Control Panel\\NotifyIconSettings");
    let name_val = wide_z("ExecutablePath");
    let uid_val = wide_z("UID");
    let prom_val = wide_z("IsPromoted");
    let mut changed = false;
    unsafe {
        let mut root = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, base.as_ptr(), 0, KEY_READ, &mut root) != ERROR_SUCCESS
        {
            return false;
        }
        for idx in 0..2048u32 {
            let mut name = [0u16; 64];
            let mut len = name.len() as u32;
            let st = RegEnumKeyExW(
                root,
                idx,
                name.as_mut_ptr(),
                &mut len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if st == ERROR_NO_MORE_ITEMS {
                break;
            }
            if st != ERROR_SUCCESS {
                continue;
            }
            let sub = &name[..len as usize];
            let is_ours = dw(root, sub, &uid_val) == Some(TRAY_ID)
                && sz(root, sub, &name_val)
                    .map(|p| p.to_lowercase())
                    .map_or(false, |p| {
                        p == exe || p.ends_with(&format!("\\{}", file)) || p.ends_with(&file)
                    });
            if !is_ours {
                continue;
            }
            if dw(root, sub, &prom_val) != Some(1) && set_dword(root, sub, &prom_val, 1) {
                changed = true;
            }
        }
        RegCloseKey(root);
    }
    changed
}

/// 退出前移除托盘图标，避免残留幽灵图标
pub fn remove() {
    let hwnd = tray_hwnd();
    if hwnd.is_null() {
        return;
    }
    unsafe {
        remove_icon();
        let icon = TRAY_ICON.swap(0, Ordering::Relaxed) as HICON;
        if !icon.is_null() {
            DestroyIcon(icon);
        }
    }
}

fn tray_hwnd() -> HWND {
    TRAY_HWND.load(Ordering::Relaxed) as HWND
}

fn modify(f: impl FnOnce(&mut NOTIFYICONDATAW)) {
    let hwnd = tray_hwnd();
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ID;
        f(&mut nid);
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

/// 更新悬停提示，例如「PopGuard · 正在运行 · 已拦截 12 次」
pub fn set_tip(text: &str) {
    modify(|nid| {
        nid.uFlags = NIF_TIP;
        copy_wide(&mut nid.szTip, text);
    });
}

/// 切换图标外观：暂停时灰色，运行时蓝色
pub fn set_paused(paused: bool) {
    if PAUSED.swap(paused, Ordering::Relaxed) == paused {
        return;
    }
    let img = if paused { paused_icon() } else { app_icon() };
    let icon = make_icon(&img);
    let old = TRAY_ICON.swap(icon as isize, Ordering::Relaxed) as HICON;
    if !old.is_null() {
        unsafe {
            DestroyIcon(old);
        }
    }
    modify(|nid| {
        nid.uFlags = NIF_ICON;
        nid.hIcon = icon;
    });
}

/// 托盘气泡 / 系统通知
pub fn balloon(title: &str, body: &str) {
    modify(|nid| {
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO;
        copy_wide(&mut nid.szInfoTitle, title);
        copy_wide(&mut nid.szInfo, body);
    });
}

/// 把主窗口显示到前台（Win32 直接操作，不依赖 UI 线程是否在渲染）
pub fn show_main() {
    let hwnd = crate::win::find_main_window();
    if hwnd.is_null() {
        return;
    }
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

/// 第二个实例调用：通知正在运行的实例自己把主窗口叫出来（UI 状态同步），
/// 找不到托盘窗口时退回直接 ShowWindow。
pub fn request_show() {
    unsafe {
        let class = wide_z(TRAY_CLASS);
        let tray = FindWindowW(class.as_ptr(), std::ptr::null());
        if !tray.is_null() {
            PostMessageW(tray, WM_TRAY_SHOW, 0, 0);
            return;
        }
    }
    show_main();
}

/// 程序图标对应的 HICON（窗口标题栏 / 任务栏用，调用方不负责销毁）
pub fn app_hicon() -> HICON {
    make_icon(&app_icon())
}

/// 把 RGBA 像素做成 HICON：32bpp 位图做颜色层 + 单色位图做掩码
fn make_icon(img: &IconImage) -> HICON {
    let w = img.width as i32;
    let h = img.height as i32;
    // CreateBitmap 的 32bpp 像素在内存里是 BGRA 顺序，且位图自下而上存储
    let mut px: Vec<u8> = Vec::with_capacity(img.rgba.len());
    for row in (0..h).rev() {
        let start = row as usize * w as usize * 4;
        for p in img.rgba[start..start + w as usize * 4].chunks_exact(4) {
            px.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    // 单色掩码：每行按 16 位对齐
    let stride = ((w as usize + 15) / 16) * 2;
    let mask = vec![0u8; stride * h as usize];
    unsafe {
        let color = CreateBitmap(w, h, 1, 32, px.as_ptr() as *const _);
        let hmask = CreateBitmap(w, h, 1, 1, mask.as_ptr() as *const _);
        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hmask,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&info);
        if !hmask.is_null() {
            DeleteObject(hmask);
        }
        if !color.is_null() {
            DeleteObject(color);
        }
        icon
    }
}

unsafe extern "system" fn tray_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAY_SHOW => {
            show_main();
            push(TrayCmd::Show);
            0
        }
        WM_TRAY => {
            match lparam as u32 {
                WM_LBUTTONUP => {
                    show_main();
                    push(TrayCmd::Show);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => popup_menu(hwnd),
                _ => {}
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn popup_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let running = is_running();
    let toggle_label = if running {
        "暂停拦截"
    } else {
        "恢复拦截"
    };
    AppendMenuW(menu, MF_STRING, MENU_SHOW, wide_z("打开主界面").as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_TOGGLE, wide_z(toggle_label).as_ptr());
    AppendMenuW(
        menu,
        MF_STRING,
        MENU_SNIP,
        wide_z("截屏选窗  Ctrl+Alt+S").as_ptr(),
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    AppendMenuW(menu, MF_STRING, MENU_EXIT, wide_z("退出 PopGuard").as_ptr());

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    // 经典处理：先把托盘窗口设为前台，菜单在点击其它位置时才能正常收起
    SetForegroundWindow(hwnd);
    PostMessageW(hwnd, WM_NULL, 0, 0);
    let cmd = windows_sys::Win32::UI::WindowsAndMessaging::TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        std::ptr::null(),
    ) as usize;
    DestroyMenu(menu);

    match cmd {
        MENU_SHOW => {
            show_main();
            push(TrayCmd::Show);
        }
        MENU_TOGGLE => push(TrayCmd::ToggleIntercept),
        MENU_SNIP => {
            crate::snip::launch();
        }
        MENU_EXIT => {
            // 先把主窗口叫醒，UI 线程下一帧取到 Exit 后走正常退出流程（保存配置、移除托盘）；
            // 若 1.5 秒内 UI 没有响应（例如被卡住），由托盘线程兜底强退
            show_main();
            request_exit();
        }
        _ => {}
    }
}

fn is_running() -> bool {
    crate::win::shared()
        .map(|s| s.config().intercept_enabled && !s.paused.load(Ordering::Relaxed))
        .unwrap_or(false)
}
