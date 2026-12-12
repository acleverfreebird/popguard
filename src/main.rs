// 始终以 Windows 子系统方式构建：任何启动路径（含开机自启）都不会弹控制台窗口。
// 需要看 POPGUARD_TRACE 输出时用 `popguard.exe --console` 临时挂一个控制台。
#![windows_subsystem = "windows"]

mod config;
mod dock;
mod snip;
mod tray;
mod ui;
mod update;
mod win;

use std::sync::{Arc, Mutex};

use dioxus::desktop::{Config as DesktopConfig, LogicalSize, WindowBuilder, WindowCloseBehaviour};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn has_flag(name: &str) -> bool {
    std::env::args()
        .skip(1)
        .any(|a| a.eq_ignore_ascii_case(name))
}

/// 启动期致命错误：进程是 GUI 子系统、没有控制台，用系统对话框把原因交给用户，
/// 而不是静默退出让人以为「双击没反应」。
fn fatal_box(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(message).as_ptr(),
            wide("PopGuard").as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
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
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name = wide("Local\\PopGuard_Singleton_v1");
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if h.is_null() {
            // 5 = ERROR_ACCESS_DENIED：同名互斥体已存在但当前权限打不开，
            // 这仍然是「已有实例」，不能让第二个实例再起一套监控
            return GetLastError() == 5;
        }
        GetLastError() == 183 // ERROR_ALREADY_EXISTS
    }
}

fn main() {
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
        return;
    }

    // 旧版自启项不带 --silent，开机会弹主窗口：静默改写一次
    win::migrate_autostart();

    let path = config::config_path();
    let cfg = config::load(&path);

    // 日志通道有界：界面线程卡住 / 弹窗风暴时宁可丢日志，也不让内存无上限增长
    let (tx, rx) = std::sync::mpsc::sync_channel(2048);
    let shared = Arc::new(win::Shared::new(cfg.clone(), tx));
    if !win::start(shared.clone()) {
        eprintln!("窗口监控线程启动失败");
    }

    // 关闭键的实际处理在 win.rs 的主窗口子类里（WM_CLOSE → 隐藏窗口 → 按配置决定收进托盘
    // 还是退出）。这里的 close_behaviour 只是兜底：万一子类化没装上（comctl32 不可用），
    // 仍然按配置走 Dioxus 自带的「关闭 = 隐藏 / 关闭」。
    let close_behaviour = if cfg.close_to_tray {
        WindowCloseBehaviour::WindowHides
    } else {
        WindowCloseBehaviour::WindowCloses
    };

    // 界面需要的进程级上下文（后端状态、日志接收端、配置路径）
    ui::install_ctx(ui::AppCtx {
        shared,
        rx: Arc::new(Mutex::new(rx)),
        path,
        silent,
        initial: cfg,
    });

    // 桌面悬浮条：独立线程 + 原生 GDI 窗口，与 WebView 主界面互不影响。
    // 放在 install_ctx 之后：它要从进程上下文里取配置路径与共享状态。
    dock::start();

    // 窗口：尺寸 / 最小尺寸 / 标题 / 静默启动时创建但不显示
    let window = WindowBuilder::new()
        .with_inner_size(LogicalSize::new(1000.0, 660.0))
        .with_min_inner_size(LogicalSize::new(760.0, 520.0))
        .with_title("PopGuard")
        .with_visible(!silent)
        .with_focused(!silent);

    let desktop = DesktopConfig::new()
        .with_window(window)
        // 关闭窗口 = 隐藏窗口：进程与拦截线程继续在托盘里运行；
        // 取消「收进托盘」后改为真正的关闭（进程退出）
        .with_close_behaviour(close_behaviour)
        // 不要 WebView 自带的原生菜单（Window / Edit / Help），界面自己提供全部入口
        .with_menu(None)
        // 桌面应用不需要 WebView 的右键菜单（后退/刷新/检查）
        .with_disable_context_menu(true)
        // 与深色表面同色，避免首帧白闪
        .with_background_color((36, 38, 41, 255))
        // WebView2 的启动参数：
        // - `--no-sandbox`：部分安全软件会拦截 WebView2 渲染进程的沙箱初始化，
        //   表现为窗口一片空白（有进程、不渲染）。本程序只加载自己生成的本地页面，
        //   renderer 不接触任何外部来源，因此这里关掉沙箱换取「在任何机器上都能出画面」。
        // - 其余三项：窗口收进托盘（WebView 被隐藏）后仍然按 150ms 节奏跑 tick，
        //   否则「关闭即退出」「自动保存」「托盘状态同步」会被浏览器的后台节流拖到秒级。
        .with_windows_browser_args(
            "--no-sandbox \
             --disable-background-timer-throttling \
             --disable-renderer-backgrounding \
             --disable-backgrounding-occluded-windows",
        );

    // WebView2 缺失 / 渲染进程初始化失败时，Dioxus 会在 launch 里 panic。
    // 兜住它并给出可读提示，避免「双击 exe 什么都没有发生」。
    let launched = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        dioxus::LaunchBuilder::new()
            .with_cfg(desktop)
            .launch(ui::root);
    }));
    if launched.is_err() {
        fatal_box(
            "界面启动失败：WebView2 运行时不可用或初始化被拦截。\n\n\
             可安装 Microsoft Edge WebView2 Runtime 后重新启动 PopGuard。",
        );
        std::process::exit(1);
    }
}
