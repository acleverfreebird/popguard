//! 自动更新：检查 GitHub Release、下载、就地替换 / 静默安装。
//!
//! 传输走系统自带的 WinHTTP（winhttp.dll），不引入额外 HTTP 依赖，也自动复用系统
//! 代理与根证书；JSON 解析用已有的 serde_json。
//!
//! 两种安装形态的落地方式不同：
//! - 安装版（装在 `%LOCALAPPDATA%\Programs\PopGuard`）：下载 Inno 安装包并静默启动，
//!   安装包的 `PrepareToInstall` 会先 taskkill 本进程，所以本进程启动安装程序后直接退出。
//!   安装包用固定 AppId，升级是覆盖安装，不会并存。
//! - 便携版（exe 放在任意目录）：下载同名新 exe 到 `*.new.exe`，再落一份批处理，
//!   等本进程退出后 move 覆盖并重新启动。
//!
//! 主线程（UI）只做三件事：看 [`snapshot`]、发起 [`check_async`] / [`download_async`]、
//! 在用户点「立即重启并安装」时调 [`apply`]。所有网络与磁盘操作都在后台线程，
//! 进度写进 [`View`]，配 [`set_wake`] 注册的回调即时唤醒界面。

use std::ffi::c_void;
use std::fs;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

pub const RELEASES_PAGE: &str = "https://github.com/acleverfreebird/popguard/releases";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

const API_LATEST: &str = "https://api.github.com/repos/acleverfreebird/popguard/releases/latest";
const UA: &str = "PopGuard-Updater (Windows; +https://github.com/acleverfreebird/popguard)";
const SUMS_ASSET: &str = "SHA256SUMS.txt";
/// 创建进程时不弹控制台窗口（便携版替换脚本要用）
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// 自动检查的最小间隔：24 小时
pub const CHECK_INTERVAL_SECS: i64 = 24 * 3600;

// ---------- 对外类型 ----------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// 安装版：装在自己目录里，用安装包升级
    Installed,
    /// 便携版：直接替换 exe
    Portable,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Installed => "安装版",
            Mode::Portable => "便携版",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Phase {
    /// 还没检查过
    Idle,
    Checking,
    Downloading {
        got: u64,
        total: u64,
    },
    /// 已确认有新版本（还没下载）
    Available,
    /// 已下载完成，可以安装
    Ready,
    UpToDate,
    Failed {
        stage: &'static str,
        message: String,
    },
}

impl Phase {
    pub fn is_busy(&self) -> bool {
        matches!(self, Phase::Checking | Phase::Downloading { .. })
    }
}

/// 一次发布的关键信息
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Release {
    /// 去掉 `v` 前缀的版本号，如 `0.4.0`
    pub version: String,
    /// 原始 tag，如 `v0.4.0`
    pub tag: String,
    pub notes: String,
    pub page: String,
    pub asset: String,
    pub url: String,
    pub size: u64,
    /// 这个版本里有没有便携版 / 安装包
    pub has_setup: bool,
}

/// 界面每次 tick 读一份的快照
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct View {
    pub phase: Phase,
    pub latest: Option<Release>,
    /// 已下载文件的落地路径
    pub ready_path: Option<String>,
    /// 下载内容是否通过 SHA256SUMS 校验（没有该文件时为 false）
    pub checksum: bool,
    /// 最近一次检查的时间（unix 秒，0 = 从未）
    pub checked_at: i64,
    pub current: String,
    pub mode: Mode,
}

// ---------- 状态 ----------

static VIEW: Mutex<Option<View>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static WAKE: OnceLock<fn()> = OnceLock::new();

/// 下载包大小上限：发布资产远小于这个值；超过即视为异常，避免把磁盘写满
const MAX_PACKAGE_BYTES: u64 = 512 * 1024 * 1024;
/// `SHA256SUMS.txt` 是纯文本，1MB 已经非常宽松
const MAX_SUMS_BYTES: usize = 1024 * 1024;

/// 占用 BUSY 标记的 RAII 守卫。
///
/// 后台线程里如果 `run_check` / `run_download` panic（网络层断言、第三方库），
/// 旧实现会把 BUSY 永久留在 true，之后所有检查 / 下载请求都被静默拒绝，
/// 用户只能重启程序。守卫保证任何退出路径都会复位。
struct BusyGuard;

impl BusyGuard {
    fn acquire() -> Option<Self> {
        if BUSY.swap(true, Ordering::SeqCst) {
            None
        } else {
            Some(Self)
        }
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::SeqCst);
    }
}

/// 注册「后台有进展」的回调（界面侧传 `win::nudge_ui`）
pub fn set_wake(f: fn()) {
    let _ = WAKE.set(f);
}

fn wake() {
    if let Some(f) = WAKE.get() {
        f();
    }
}

/// 当前 unix 时间（秒）。检查时间戳在 `View` 与配置里都用它。
pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn default_view() -> View {
    View {
        phase: Phase::Idle,
        latest: None,
        ready_path: None,
        checksum: false,
        checked_at: 0,
        current: CURRENT.to_string(),
        mode: detect_mode(),
    }
}

fn with_view<R>(f: impl FnOnce(&mut View) -> R) -> R {
    let mut guard = VIEW.lock().unwrap_or_else(|e| e.into_inner());
    let view = guard.get_or_insert_with(default_view);
    f(view)
}

/// 界面读取当前状态（廉价 clone）
pub fn snapshot() -> View {
    with_view(|v| v.clone())
}

pub fn is_busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

/// 当前进程的安装形态
pub fn detect_mode() -> Mode {
    let Ok(exe) = std::env::current_exe() else {
        return Mode::Portable;
    };
    let Some(dir) = exe.parent() else {
        return Mode::Portable;
    };
    if let Some(base) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let target = base.join("Programs").join("PopGuard");
        if same_path(dir, &target) {
            return Mode::Installed;
        }
    }
    // 兜底：安装包会在目录里放卸载器
    if dir.join("unins000.exe").exists() {
        Mode::Installed
    } else {
        Mode::Portable
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_string()
    };
    norm(a).eq_ignore_ascii_case(&norm(b))
}

// ---------- 对外动作 ----------

/// 后台检查最新版本。已有任务在跑时直接返回。
pub fn check_async() {
    let Some(guard) = BusyGuard::acquire() else {
        return;
    };
    with_view(|v| {
        v.phase = Phase::Checking;
        v.latest = None;
        v.ready_path = None;
        v.checksum = false;
    });
    wake();
    let spawned = std::thread::Builder::new()
        .name("popguard-update-check".into())
        .spawn(move || {
            let _guard = guard;
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run_check));
            wake();
        });
    if spawned.is_err() {
        // 闭包被丢弃时 BusyGuard 已复位 BUSY
        with_view(|v| {
            v.phase = Phase::Failed {
                stage: "启动检查线程",
                message: "系统拒绝创建线程".into(),
            }
        });
    }
}

/// 下载已确认的新版本。需要有 `latest`。
pub fn download_async() {
    let Some(guard) = BusyGuard::acquire() else {
        return;
    };
    let Some(rel) = with_view(|v| v.latest.clone()) else {
        return;
    };
    let mode = detect_mode();
    with_view(|v| {
        v.mode = mode;
        v.phase = Phase::Downloading {
            got: 0,
            total: rel.size,
        };
        v.ready_path = None;
        v.checksum = false;
    });
    wake();
    let spawned = std::thread::Builder::new()
        .name("popguard-update-download".into())
        .spawn(move || {
            let _guard = guard;
            let _ =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_download(&rel, mode)));
            wake();
        });
    if spawned.is_err() {
        with_view(|v| {
            v.phase = Phase::Failed {
                stage: "启动下载线程",
                message: "系统拒绝创建线程".into(),
            }
        });
    }
}

/// 执行已下载的更新：安装版静默装、便携版换文件。
///
/// 调用方保存好配置后应立刻退出进程（安装包会 taskkill 本进程；便携版的批处理
/// 也在等本进程消失）。
pub fn apply() -> Result<(), String> {
    let (path, mode) = with_view(|v| (v.ready_path.clone(), detect_mode()));
    let Some(path) = path else {
        return Err("还没有下载好的更新包".into());
    };
    let path = PathBuf::from(path);
    if !path.is_file() {
        return Err("更新包已被清理，请重新下载".into());
    }
    match mode {
        Mode::Installed => {
            // /CLOSEAPPLICATIONS 让安装包处理仍在运行的旧进程；PrepareToInstall 里还会 taskkill
            Command::new(&path)
                .args([
                    "/VERYSILENT",
                    "/SUPPRESSMSGBOXES",
                    "/NORESTART",
                    "/CLOSEAPPLICATIONS",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("启动安装包失败：{e}"))?;
            Ok(())
        }
        Mode::Portable => apply_portable(&path),
    }
}

fn apply_portable(package: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("定位当前程序失败：{e}"))?;
    let dir = exe
        .parent()
        .ok_or_else(|| "当前程序没有所在目录".to_string())?;
    let stem = exe
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "popguard".into());
    let new_exe = dir.join(format!("{stem}.new.exe"));

    // 落地前再确认一次 PE 头：临时目录可能被清理 / 被替换成错误页
    {
        let mut head = [0u8; 2];
        let mut f = fs::File::open(package).map_err(|e| format!("读取更新包失败：{e}"))?;
        f.read_exact(&mut head)
            .map_err(|e| format!("读取更新包失败：{e}"))?;
        if &head != b"MZ" {
            return Err("更新包不是有效的 Windows 可执行文件".into());
        }
    }
    // 上一次失败可能留下同名文件；copy 会覆盖，但先删掉可以避免继承旧文件的只读属性
    let _ = fs::remove_file(&new_exe);
    fs::copy(package, &new_exe).map_err(|e| {
        format!(
            "写入 {} 失败：{e}（程序目录不可写时可手动下载覆盖）",
            new_exe.display()
        )
    })?;

    // 批处理：反复尝试 move（运行中的 exe 被映像锁占用，失败就等下一轮），
    // 成功即启动新版本并删掉自己；最终仍失败则留一条日志，便于用户排查。
    let script_name = format!("{stem}-update.cmd");
    let script = dir.join(&script_name);
    let target = format!("{stem}.exe");
    // 批处理里 `%` 是变量展开符：文件名带 % 时必须写成 %%
    let escape = |s: &str| s.replace('%', "%%");
    let new_name = escape(&new_exe.file_name().unwrap_or_default().to_string_lossy());
    let target_esc = escape(&target);
    let log_esc = escape(&format!("{stem}-update.log"));
    let body = format!(
        "@echo off\r\n\
         setlocal\r\n\
         cd /d \"%~dp0\"\r\n\
         for /L %%i in (1,1,300) do (\r\n\
         \x20 move /y \"{new}\" \"{target}\" >nul 2>&1 && goto done\r\n\
         \x20 ping -n 1 -w 500 127.0.0.1 >nul\r\n\
         )\r\n\
         echo [%date% %time%] update failed: cannot replace {target} >> \"{log}\"\r\n\
         goto end\r\n\
         :done\r\n\
         start \"\" \"%~dp0{target}\"\r\n\
         :end\r\n\
         del \"%~f0\"\r\n",
        new = new_name,
        target = target_esc,
        log = log_esc
    );
    fs::write(&script, body).map_err(|e| format!("写入更新脚本失败：{e}"))?;

    let mut cmd = Command::new("cmd.exe");
    cmd.arg("/C").arg(&script).creation_flags(CREATE_NO_WINDOW);
    cmd.spawn().map_err(|e| format!("启动更新脚本失败：{e}"))?;
    Ok(())
}

// ---------- 检查 ----------

#[derive(Deserialize)]
struct GhRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

fn run_check() {
    let mut body = Vec::new();
    let res = http_get(&api_latest(), &[], |chunk| {
        body.extend_from_slice(chunk);
        if body.len() > 4 * 1024 * 1024 {
            return Err("发布信息过大".into());
        }
        Ok(())
    });
    // 无论成败都记下时间：失败也不要每次启动都打一遍 API
    let checked = now_secs();
    match res {
        Err(e) => fail("检查更新", e, checked),
        Ok(_) => {
            let rel: GhRelease = match serde_json::from_slice(&body) {
                Ok(r) => r,
                Err(e) => {
                    fail("解析发布信息", format!("{e}"), checked);
                    return;
                }
            };
            let version = rel
                .tag_name
                .trim_start_matches(['v', 'V'])
                .trim()
                .to_string();
            if version.is_empty() {
                fail("解析发布信息", "发布缺少版本号", checked);
                return;
            }
            let out = with_view(|v| v.mode);
            let Some(asset) = pick_asset(&rel.assets, out) else {
                fail(
                    "选择下载文件",
                    "该版本没有提供可用的安装包或便携版",
                    checked,
                );
                return;
            };
            let has_setup = rel.assets.iter().any(|a| is_setup(&a.name));
            let info = Release {
                version: version.clone(),
                tag: rel.tag_name.clone(),
                notes: rel.body.clone(),
                page: if rel.html_url.is_empty() {
                    RELEASES_PAGE.to_string()
                } else {
                    rel.html_url.clone()
                },
                asset: asset.name.clone(),
                url: asset.browser_download_url.clone(),
                size: asset.size,
                has_setup,
            };
            let newer = is_newer(&version, CURRENT);
            with_view(|v| {
                v.checked_at = checked;
                v.latest = Some(info);
                v.phase = if newer {
                    Phase::Available
                } else {
                    Phase::UpToDate
                };
            });
            wake();
        }
    }
}

fn fail(stage: &'static str, message: impl Into<String>, checked_at: i64) {
    let message = message.into();
    eprintln!("[update] {stage}：{message}");
    with_view(|v| {
        if checked_at > 0 {
            v.checked_at = checked_at;
        }
        v.phase = Phase::Failed { stage, message };
    });
    wake();
}

/// 发布信息地址：测试 / 自建镜像可以用环境变量指到别处
fn api_latest() -> String {
    std::env::var("POPGUARD_UPDATE_API").unwrap_or_else(|_| API_LATEST.to_string())
}

/// 校验和文件与资产同目录（GitHub 上是 `.../releases/download/<tag>/`）
fn sums_url(rel: &Release) -> Option<String> {
    let cut = rel.url.rfind('/')?;
    Some(format!("{}/{SUMS_ASSET}", &rel.url[..cut]))
}

fn is_setup(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("popguard-setup-") && n.ends_with(".exe")
}

fn is_portable(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("popguard-") && n.ends_with("-portable.exe")
}

/// 按安装形态挑资产：便携版只接受便携 exe，安装版优先安装包
fn pick_asset(assets: &[GhAsset], mode: Mode) -> Option<&GhAsset> {
    let setup = assets.iter().find(|a| is_setup(&a.name));
    let portable = assets.iter().find(|a| is_portable(&a.name));
    match mode {
        Mode::Installed => setup.or(portable),
        Mode::Portable => portable,
    }
}

/// 版本比较：去掉前缀 v，按数字段逐位比较，短的一方补 0
pub fn is_newer(latest: &str, current: &str) -> bool {
    version_key(latest) > version_key(current)
}

fn version_key(v: &str) -> Vec<u64> {
    let mut parts: Vec<u64> = v
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        // 版本号段数不会超过 8；异常 tag 不应让比较退化成长向量
        .take(8)
        .map(|seg| {
            let digits: String = seg
                .chars()
                .take_while(|c| c.is_ascii_digit())
                // u64 最多 20 位，取 18 位足以区分；超长数字串按饱和处理
                .take(18)
                .collect();
            digits.parse::<u64>().unwrap_or(0)
        })
        .collect();
    while parts.len() < 4 {
        parts.push(0);
    }
    parts
}

// ---------- 下载 ----------

fn run_download(rel: &Release, mode: Mode) {
    if rel.size > MAX_PACKAGE_BYTES {
        fail(
            "校验下载大小",
            format!("发布资产 {} 字节，超过上限", rel.size),
            0,
        );
        return;
    }
    let dir = std::env::temp_dir().join("PopGuard");
    if let Err(e) = fs::create_dir_all(&dir) {
        fail("准备下载目录", format!("{}：{e}", dir.display()), 0);
        return;
    }
    let target = dir.join(&rel.asset);
    let part = dir.join(format!("{}.part", rel.asset));
    let mut file = match fs::File::create(&part) {
        Ok(f) => f,
        Err(e) => {
            fail("创建下载文件", format!("{}：{e}", part.display()), 0);
            return;
        }
    };

    let mut got: u64 = 0;
    let mut last = Instant::now();
    let mut last_pct: u64 = u64::MAX;
    let total = rel.size;
    let res = http_get(&rel.url, &[], |chunk| {
        got += chunk.len() as u64;
        if got > MAX_PACKAGE_BYTES {
            return Err("更新包超过大小上限，已中止下载".into());
        }
        file.write_all(chunk)
            .map_err(|e| format!("写入下载文件失败：{e}"))?;
        let pct = got.saturating_mul(100).checked_div(total).unwrap_or(0);
        if last.elapsed() >= Duration::from_millis(200) || pct != last_pct {
            last = Instant::now();
            last_pct = pct;
            with_view(|v| {
                v.phase = Phase::Downloading { got, total };
            });
            wake();
        }
        Ok(())
    });
    // 先确认写入缓冲全部落到磁盘，再判断成功：sync 失败等同于下载失败
    let synced = file.sync_all();
    drop(file);

    if let Err(e) = res {
        let _ = fs::remove_file(&part);
        fail("下载更新包", e, 0);
        return;
    }
    if let Err(e) = synced {
        let _ = fs::remove_file(&part);
        fail("写入更新包", format!("{}：{e}", part.display()), 0);
        return;
    }

    // 大小核对：GitHub 给的大小和实际字节数应一致（部分镜像会用 chunked 传输）
    if total > 0 && got != total {
        let _ = fs::remove_file(&part);
        fail(
            "校验下载大小",
            format!("预期 {total} 字节，实际 {got} 字节"),
            0,
        );
        return;
    }

    // PE 头：防把 HTML 错误页当成 exe
    match fs::read(&part) {
        Ok(bytes) if bytes.starts_with(b"MZ") => {}
        _ => {
            let _ = fs::remove_file(&part);
            fail("校验下载内容", "下载结果不是有效的 Windows 可执行文件", 0);
            return;
        }
    }

    // SHA256SUMS.txt（可选）：有就校验，没有也允许继续；有但不匹配则拒绝安装
    let checksum = verify_checksum(rel, &part);
    if checksum == Some(false) {
        let _ = fs::remove_file(&part);
        fail(
            "校验 SHA256",
            format!("{} 与发布页的 SHA256SUMS.txt 不一致", rel.asset),
            0,
        );
        return;
    }

    if let Err(e) = persist(&part, &target) {
        let _ = fs::remove_file(&part);
        fail("保存更新包", format!("{}：{e}", target.display()), 0);
        return;
    }
    with_view(|v| {
        v.phase = Phase::Ready;
        v.ready_path = Some(target.display().to_string());
        v.checksum = checksum == Some(true);
        v.mode = mode;
    });
    wake();
}

/// 把 `.part` 落成正式文件。目标已存在时先删（上一次下载的旧包），
/// rename 跨卷 / 被占用失败时退回复制 + 删除源文件。
fn persist(part: &Path, target: &Path) -> std::io::Result<()> {
    if target.exists() {
        fs::remove_file(target)?;
    }
    match fs::rename(part, target) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(part, target)?;
            let _ = fs::remove_file(part);
            Ok(())
        }
    }
}

/// 下载 `SHA256SUMS.txt` 并核对；没有该文件或没有对应条目时返回 `None`
fn verify_checksum(rel: &Release, file: &Path) -> Option<bool> {
    let url = sums_url(rel)?;
    let mut body = Vec::new();
    if http_get(&url, &[], |chunk| {
        if body.len() + chunk.len() > MAX_SUMS_BYTES {
            return Err("校验和文件过大".into());
        }
        body.extend_from_slice(chunk);
        Ok(())
    })
    .is_err()
    {
        return None;
    }
    let text = String::from_utf8_lossy(&body);
    let want = text.lines().find_map(|line| {
        let mut it = line.split_whitespace();
        let hash = it.next()?;
        let name = it.next()?.trim_start_matches('*');
        if name.eq_ignore_ascii_case(&rel.asset) {
            Some(hash.to_ascii_lowercase())
        } else {
            None
        }
    })?;
    // 流式计算，避免把几百 MB 的安装包整个读进内存
    Some(sha256_file(file)? == want)
}

// ---------- HTTP（WinHTTP） ----------

struct Url {
    tls: bool,
    host: String,
    port: u16,
    path: String,
}

fn parse_url(raw: &str) -> Result<Url, String> {
    let raw = raw.trim();
    if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("地址包含空白或控制字符".into());
    }
    let Some((tls, rest)) = strip_scheme(raw) else {
        return Err(format!("不支持的地址：{raw}"));
    };
    let default_port = if tls { 443 } else { 80 };

    // authority 到第一个 / ? # 为止；没有路径时按 "/" 处理
    let mut split = rest.len();
    for (i, ch) in rest.char_indices() {
        if matches!(ch, '/' | '?' | '#') {
            split = i;
            break;
        }
    }
    let hostport = &rest[..split];
    let raw_path = &rest[split..];
    let mut path = if raw_path.is_empty() {
        "/".to_string()
    } else if raw_path.starts_with('?') {
        // 裸查询串：补上根路径，否则 WinHTTP 会把整串当成路径
        format!("/{raw_path}")
    } else {
        raw_path.to_string()
    };
    if let Some(i) = path.find('#') {
        path.truncate(i);
    }
    if path.is_empty() {
        path.push('/');
    }

    let (host, port) = if let Some(v6) = hostport.strip_prefix('[') {
        // IPv6 字面量：[::1]:8080；不能按 ':' 从右往左切
        let Some(end) = v6.find(']') else {
            return Err("IPv6 地址缺少 ]".into());
        };
        let host = &v6[..end];
        let after = &v6[end + 1..];
        let port = if after.is_empty() {
            default_port
        } else if let Some(p) = after.strip_prefix(':') {
            parse_port(p)?
        } else {
            return Err(format!("IPv6 地址后面的内容无法解析：{after}"));
        };
        (host.to_string(), port)
    } else {
        match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), parse_port(p)?),
            None => (hostport.to_string(), default_port),
        }
    };
    if host.is_empty() {
        return Err("地址缺少主机名".into());
    }
    Ok(Url {
        tls,
        host,
        port,
        path,
    })
}

/// 协议前缀大小写不敏感（HTTP 规范允许 `HTTPS://`）
fn strip_scheme(raw: &str) -> Option<(bool, &str)> {
    if raw.len() >= 8 && raw.as_bytes()[..8].eq_ignore_ascii_case(b"https://") {
        Some((true, &raw[8..]))
    } else if raw.len() >= 7 && raw.as_bytes()[..7].eq_ignore_ascii_case(b"http://") {
        Some((false, &raw[7..]))
    } else {
        None
    }
}

fn parse_port(p: &str) -> Result<u16, String> {
    if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("端口无效：{p}"));
    }
    p.parse::<u16>().map_err(|_| format!("端口无效：{p}"))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 关句柄的 RAII 包装：任何早期返回都不会泄漏 WinHTTP 句柄
struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn last_error(what: &str) -> String {
    let code = unsafe { windows_sys::Win32::Foundation::GetLastError() };
    // WinHTTP 的常见错误码给一句人话，剩下的直接报数字
    let hint = match code {
        12002 => "（连接超时，稍后再试）",
        12007 => "（域名解析失败，检查网络与 DNS）",
        12029 => "（连不上服务器，检查网络或代理）",
        12030 => "（连接被中断）",
        12175 => "（TLS 证书校验失败）",
        _ => "",
    };
    format!("{what} 失败（Win32 {code}）{hint}")
}

/// GET 一个地址，边读边把数据交给 `sink`。返回读到的总字节数。
fn http_get(
    url: &str,
    extra: &[(&str, &str)],
    mut sink: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<u64, String> {
    let u = parse_url(url)?;
    unsafe {
        let agent = wide(UA);
        let session = Handle(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        ));
        if session.0.is_null() {
            return Err(last_error("WinHttpOpen"));
        }
        // 解析 / 连接 / 发送 / 接收超时，避免更新线程永久卡住
        WinHttpSetTimeouts(session.0, 10_000, 15_000, 20_000, 60_000);
        // GitHub 的下载地址会 302 到 objects.githubusercontent.com，必须放行重定向
        let policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
        WinHttpSetOption(
            session.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            &policy as *const u32 as *const c_void,
            4,
        );

        let host = wide(&u.host);
        let connect = Handle(WinHttpConnect(session.0, host.as_ptr(), u.port, 0));
        if connect.0.is_null() {
            return Err(last_error("WinHttpConnect"));
        }
        let verb = wide("GET");
        let path = wide(&u.path);
        let request = Handle(WinHttpOpenRequest(
            connect.0,
            verb.as_ptr(),
            path.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            if u.tls { WINHTTP_FLAG_SECURE } else { 0 },
        ));
        if request.0.is_null() {
            return Err(last_error("WinHttpOpenRequest"));
        }

        let mut headers = String::from(
            "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n",
        );
        for (k, v) in extra {
            headers.push_str(&format!("{k}: {v}\r\n"));
        }
        let hdr = wide(&headers);
        WinHttpAddRequestHeaders(request.0, hdr.as_ptr(), u32::MAX, WINHTTP_ADDREQ_FLAG_ADD);

        if WinHttpSendRequest(request.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0 {
            return Err(last_error("WinHttpSendRequest"));
        }
        if WinHttpReceiveResponse(request.0, std::ptr::null_mut()) == 0 {
            return Err(last_error("WinHttpReceiveResponse"));
        }

        let mut status: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        let mut index: u32 = 0;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut len,
            &mut index,
        );
        if status != 200 {
            return Err(match status {
                0 => last_error("查询 HTTP 状态码"),
                404 => "服务端返回 404（发布页地址可能变了）".to_string(),
                403 => "服务端返回 403（请求过快或网络被拦截）".to_string(),
                _ => format!("服务端返回 HTTP {status}"),
            });
        }

        let mut total: u64 = 0;
        // 复用一块 64KB 缓冲：每次循环新建 Vec 会在下载时产生上万次分配
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(request.0, &mut avail) == 0 {
                // 真正的错误（连接中断等）必须上报，不能当成「下载正常结束」，
                // 否则截断的文件会一路走到「校验大小」甚至更后面
                let err = windows_sys::Win32::Foundation::GetLastError();
                if err == 0 {
                    break; // 没有更多数据且无错误
                }
                return Err(last_error("WinHttpQueryDataAvailable"));
            }
            if avail == 0 {
                break;
            }
            let want = avail.min(buf.len() as u32) as usize;
            let mut read: u32 = 0;
            if WinHttpReadData(
                request.0,
                buf.as_mut_ptr() as *mut c_void,
                want as u32,
                &mut read,
            ) == 0
            {
                return Err(last_error("WinHttpReadData"));
            }
            if read == 0 {
                break;
            }
            total += read as u64;
            sink(&buf[..read as usize])?;
        }
        Ok(total)
    }
}

// ---------- SHA-256 ----------

#[cfg(test)]
fn sha256_hex(data: &[u8]) -> String {
    hex(&sha256(data))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finish()
}

/// 流式计算文件哈希：安装包可能有几百 MB，`fs::read` 整个读进内存会在低配机器上
/// 直接触发提交失败 / 内存峰值。
fn sha256_file(path: &Path) -> Option<String> {
    let mut f = fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(hex(&h.finish()))
}

/// 增量 SHA-256（FIPS 180-4）。不引入外部依赖：更新校验只需要它一个算法。
struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        let (blocks, rest) = data.as_chunks::<64>();
        for block in blocks {
            self.compress(block);
        }
        if !rest.is_empty() {
            self.buf[..rest.len()].copy_from_slice(rest);
            self.buf_len = rest.len();
        }
    }

    fn finish(mut self) -> [u8; 32] {
        let bit_len = self.total.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..] {
                *b = 0;
            }
            let block = self.buf;
            self.compress(&block);
            self.buf = [0u8; 64];
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 32];
        for (i, word) in self.h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let h = &mut self.h;
        let (mut a, mut b, mut c, mut d) = (h[0], h[1], h[2], h[3]);
        let (mut e, mut f, mut g, mut hh) = (h[4], h[5], h[6], h[7]);
        for (i, &wi) in w.iter().enumerate() {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn sha256_streaming_chunks_match_one_shot() {
        let data: Vec<u8> = (0..2049u32).map(|i| (i % 251) as u8).collect();
        let one = sha256(&data);
        for chunk in [1usize, 63, 64, 65, 1024] {
            let mut h = Sha256::new();
            for part in data.chunks(chunk) {
                h.update(part);
            }
            assert_eq!(h.finish(), one, "分块大小 {chunk} 的摘要应与一次性计算一致");
        }
    }

    #[test]
    fn sha256_file_reads_from_disk() {
        let dir = std::env::temp_dir().join(format!("popguard-sha-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("blob.bin");
        let data: Vec<u8> = (0..70_000u32).map(|i| (i % 253) as u8).collect();
        fs::write(&path, &data).unwrap();
        assert_eq!(sha256_file(&path).unwrap(), sha256_hex(&data));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn url_parsing_accepts_uppercase_and_ipv6() {
        let a = parse_url("HTTPS://Example.COM:8443/x?y=1#frag").unwrap();
        assert!(a.tls);
        assert_eq!(a.host, "Example.COM");
        assert_eq!(a.port, 8443);
        assert_eq!(a.path, "/x?y=1");

        let b = parse_url("http://[::1]:8080/a").unwrap();
        assert_eq!(b.host, "::1");
        assert_eq!(b.port, 8080);
        assert_eq!(b.path, "/a");

        let c = parse_url("https://example.com?x=1").unwrap();
        assert_eq!(c.path, "/?x=1");

        assert!(parse_url("https://example.com:abc/").is_err());
        assert!(parse_url("https://exa mple.com/").is_err());
        assert!(parse_url("https://example.com:/x").is_err());
    }

    #[test]
    fn version_compare_handles_v_prefix_and_short_forms() {
        assert!(is_newer("0.4.0", "0.3.1"));
        assert!(is_newer("v0.4.0", "0.3.9"));
        assert!(is_newer("0.3.10", "0.3.9"));
        assert!(is_newer("0.4", "0.3.9"));
        assert!(!is_newer("0.3.1", "0.3.1"));
        assert!(!is_newer("0.3", "0.3.0"));
        assert!(!is_newer("0.2.99", "0.3.0"));
        assert!(!is_newer("garbage", "0.3.0"));
    }

    #[test]
    fn url_parsing_splits_host_port_path() {
        let a = parse_url("https://api.github.com/repos/x/y/releases/latest").unwrap();
        assert!(a.tls);
        assert_eq!(a.host, "api.github.com");
        assert_eq!(a.port, 443);
        assert_eq!(a.path, "/repos/x/y/releases/latest");

        let b = parse_url("https://github.com:8443/a/b?c=1").unwrap();
        assert_eq!(b.port, 8443);
        assert_eq!(b.path, "/a/b?c=1");

        assert!(parse_url("ftp://example.com/x").is_err());
        assert!(parse_url("https:///x").is_err());
    }

    #[test]
    fn asset_picking_respects_mode() {
        let assets = vec![
            GhAsset {
                name: "PopGuard-Setup-0.4.0-x64.exe".into(),
                browser_download_url: "https://example/setup".into(),
                size: 10,
            },
            GhAsset {
                name: "PopGuard-0.4.0-portable.exe".into(),
                browser_download_url: "https://example/portable".into(),
                size: 5,
            },
            GhAsset {
                name: "SHA256SUMS.txt".into(),
                browser_download_url: "https://example/sums".into(),
                size: 1,
            },
        ];
        assert_eq!(
            pick_asset(&assets, Mode::Installed).unwrap().name,
            "PopGuard-Setup-0.4.0-x64.exe"
        );
        assert_eq!(
            pick_asset(&assets, Mode::Portable).unwrap().name,
            "PopGuard-0.4.0-portable.exe"
        );
        assert!(pick_asset(&assets[2..], Mode::Portable).is_none());
    }

    /// 端到端：本地 HTTP 夹具提供 `/releases/latest`、`/pkg.exe`、`/SHA256SUMS.txt`，
    /// 走真实的 check → download → 校验链路（不执行安装）。
    #[test]
    fn check_and_download_against_local_fixture() {
        use std::io::{Read, Write};
        use std::net::{Shutdown, TcpListener};

        let pkg: Vec<u8> = {
            let mut v = b"MZ".to_vec();
            v.extend(std::iter::repeat_n(0x90u8, 4096));
            v
        };
        let hash = sha256_hex(&pkg);
        let listener = TcpListener::bind("127.0.0.1:0").expect("绑定本地端口");
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let json = format!(
            r#"{{"tag_name":"v9.9.9","body":"本地夹具","html_url":"{base}/page","assets":[{{"name":"PopGuard-9.9.9-portable.exe","browser_download_url":"{base}/pkg.exe","size":{}}}]}}"#,
            pkg.len()
        );
        let sums = format!("{hash}  PopGuard-9.9.9-portable.exe\n");
        let routes: Vec<(String, Vec<u8>)> = vec![
            ("/releases/latest".into(), json.into_bytes()),
            ("/pkg.exe".into(), pkg.clone()),
            ("/SHA256SUMS.txt".into(), sums.into_bytes()),
        ];

        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stop_srv = stop.clone();
        let server = std::thread::spawn(move || {
            while !stop_srv.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        // Windows 上 accept 出来的 socket 会继承监听 socket 的非阻塞属性，
                        // 不切回阻塞模式就会读到空请求、回出 404
                        let _ = sock.set_nonblocking(false);
                        let mut buf = [0u8; 4096];
                        let n = sock.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]).to_string();
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/")
                            .to_string();
                        let found = routes.iter().find(|(p, _)| *p == path);
                        let (status, body): (&str, &[u8]) = match found {
                            Some((_, body)) => ("200 OK", body),
                            None => ("404 Not Found", b""),
                        };
                        let head = format!(
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(head.as_bytes());
                        let _ = sock.write_all(body);
                        let _ = sock.flush();
                        let _ = sock.shutdown(Shutdown::Write);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        std::env::set_var("POPGUARD_UPDATE_API", format!("{base}/releases/latest"));
        check_async();
        let mut checked = None;
        for _ in 0..200 {
            let v = snapshot();
            match &v.phase {
                Phase::Available => {
                    checked = Some(v);
                    break;
                }
                Phase::Failed { stage, message } => panic!("检查失败：{stage} {message}"),
                _ => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        let v = checked.expect("等待「发现新版本」超时");
        let rel = v.latest.clone().expect("应带发布信息");
        assert_eq!(rel.version, "9.9.9");
        assert_eq!(rel.asset, "PopGuard-9.9.9-portable.exe");

        download_async();
        let mut ready = None;
        for _ in 0..300 {
            let v = snapshot();
            match &v.phase {
                Phase::Ready => {
                    ready = Some(v);
                    break;
                }
                Phase::Failed { stage, message } => panic!("下载失败：{stage} {message}"),
                _ => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        let v = ready.expect("等待「更新包已就绪」超时");
        assert!(v.checksum, "SHA256SUMS 命中且一致时应标记已校验");
        let path = v.ready_path.expect("应记录落地路径");
        assert!(Path::new(&path).exists(), "下载的文件应存在：{path}");
        let _ = fs::remove_file(&path);

        stop.store(true, Ordering::SeqCst);
        let _ = server.join();
    }
}
