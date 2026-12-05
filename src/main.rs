// 始终以 Windows 子系统方式构建：任何启动路径（含开机自启）都不会弹控制台窗口。
// 需要看 DEFILTER_TRACE 输出时用 `defilter.exe --console` 临时挂一个控制台。
#![windows_subsystem = "windows"]

mod config;
mod snip;
mod tray;
mod ui;
mod win;

use std::sync::mpsc::channel;
use std::sync::Arc;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn has_flag(name: &str) -> bool {
    std::env::args()
        .skip(1)
        .any(|a| a.eq_ignore_ascii_case(name))
}

/// `--console`：给 GUI 子系统进程挂一个控制台（优先接父进程，没有就新建），用于调试输出
fn attach_console() {
    use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::System::Console::{
        AllocConsole, AttachConsole, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
        STD_OUTPUT_HANDLE,
    };
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            AllocConsole();
        }
        let conout = wide("CONOUT$");
        let h = CreateFileW(
            conout.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if !h.is_null() && h != INVALID_HANDLE_VALUE {
            SetStdHandle(STD_OUTPUT_HANDLE, h);
            SetStdHandle(STD_ERROR_HANDLE, h);
        }
    }
}

fn already_running() -> bool {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name = wide("Local\\DeFilter_Singleton_v1");
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if h.is_null() {
            return false;
        }
        windows_sys::Win32::Foundation::GetLastError() == 183 // ERROR_ALREADY_EXISTS
    }
}

fn main() -> eframe::Result<()> {
    // 开机自启（以及任何"只想让它在后台跑"的场景）都带 --silent
    let silent = has_flag(win::SILENT_ARG) || has_flag("-s");
    if has_flag("--console") {
        attach_console();
    }

    if already_running() {
        // 已有实例在运行：它可能只是收进了托盘，直接把主窗口叫出来。
        // 静默启动的第二实例不抢窗口，免得自启被重复触发时又弹一次界面。
        if !silent {
            crate::tray::request_show();
        }
        return Ok(());
    }

    // 旧版自启项不带 --silent，开机会弹主窗口：静默改写一次
    win::migrate_autostart();

    let path = config::config_path();
    let cfg = config::load(&path);

    let (tx, rx) = channel();
    let shared = Arc::new(win::Shared::new(cfg.clone(), tx));
    if !win::start(shared.clone()) {
        eprintln!("窗口监控线程启动失败");
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 660.0])
            .with_min_inner_size([760.0, 520.0])
            .with_title("DeFilter")
            .with_icon(ui::icon::app_icon())
            // 静默启动：窗口照常创建（托盘"打开主界面"要用），但从一开始就不显示、不抢焦点
            .with_visible(!silent)
            .with_active(!silent),
        ..Default::default()
    };

    eframe::run_native(
        "DeFilter",
        options,
        Box::new(move |cc| {
            Ok(Box::new(ui::App::new(cc, shared, rx, cfg, path, silent)))
        }),
    )
}
