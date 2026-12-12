# PopGuard（弹窗守卫）

[![CI](https://github.com/acleverfreebird/popguard/actions/workflows/ci.yml/badge.svg)](https://github.com/acleverfreebird/popguard/actions/workflows/ci.yml)
[![Release](https://github.com/acleverfreebird/popguard/actions/workflows/release.yml/badge.svg)](https://github.com/acleverfreebird/popguard/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Windows 桌面弹窗拦截器。常驻托盘，按规则关闭 / 隐藏那些不请自来的推广窗、资讯窗、广告窗。

- 不注入任何进程，不装驱动，不需要管理员权限
- 全局窗口事件监听（`SetWinEventHook`），不轮询整个桌面
- 规则用 JSON 描述，可手改、可备份、可版本管理
- 界面基于 Dioxus + WebView2，深浅色跟随系统
- 每次提交跑 CI（格式 / 单元测试 / 构建），打标签自动产出安装包

> 仓库目录名仍沿用历史路径 `de-fillter`，可自行改名；程序本身叫 `popguard.exe`。

---

## 目录

- [安装](#安装)
- [快速开始](#快速开始)
- [界面与快捷键](#界面与快捷键)
- [规则怎么写](#规则怎么写)
- [配置文件](#配置文件)
- [自动更新](#自动更新)
- [工作原理](#工作原理)
- [启发式判定](#启发式判定)
- [命令行参数](#命令行参数)
- [从源码构建](#从源码构建)
- [持续集成与发布](#持续集成与发布)
- [项目结构](#项目结构)
- [已知限制](#已知限制)
- [开发与验证工具](#开发与验证工具)
- [版本变更](#版本变更)
- [许可证](#许可证)

---

## 安装

**安装包（推荐）**：从 [Releases](https://github.com/acleverfreebird/popguard/releases) 下载 `PopGuard-Setup-<版本>-x64.exe`。

- 装到当前用户目录 `%LOCALAPPDATA%\Programs\PopGuard`，**不弹 UAC、不需要管理员权限**
- 可选创建桌面快捷方式；开始菜单里有主程序与卸载入口
- 静默安装：`PopGuard-Setup-0.3.0-x64.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`
- 覆盖安装会自动结束正在托盘运行的旧版本；卸载只删程序，**保留** `popguard_config.json` 里的自定义规则

**绿色版**：下载 `PopGuard-<版本>-portable.exe`，双击即用，配置写在 exe 同目录。

系统要求：Windows 10 1809 及以上（x64），系统内需有 WebView2 运行时（Windows 11 自带，Windows 10 一般随 Edge 安装）。

---

## 快速开始

1. 运行 `popguard.exe`（首次启动会在 exe 同目录生成 `popguard_config.json`；安装包版本会把配置写在安装目录）。
2. 主界面左侧四个页签：**拦截规则 / 实时日志 / 窗口扫描 / 设置**。
3. 遇到弹窗但没被拦下时，按 <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>S</kbd> 截屏选窗：屏幕压暗，鼠标悬停的窗口原样高亮并显示标题与进程，单击选中（或拖动框选），确认后自动生成一条「关闭窗口」规则并立即生效。
4. 关掉主窗口后程序继续在托盘运行。任务栏右端放了**三个图标**：品牌（左键打开主界面）、拦截开关（左键暂停 / 恢复）、滑杆（左键打开设置页）；任意一个右键都是完整菜单：打开主界面 / 暂停拦截 / 截屏选窗 / 桌面悬浮条 / 检查更新 / 退出。
5. 这三个图标**默认收在 Windows 的溢出面板里**（任务栏那个 ^ / ⌃ 按钮），点开面板即可一键操作，不占任务栏可见区；想常驻显示，在「设置 → 个人化 → 任务栏 → 其他系统托盘图标」里把 PopGuard 的条目打开即可。

绿色版删掉 exe 与配置文件即卸载干净。要开机自启，在设置里打开「开机自动启动」。

---

## 界面与快捷键

| 页签 | 内容 |
| --- | --- |
| 拦截规则 | 新建 / 编辑 / 启停 / 删除规则，支持关键词搜索；可一键恢复内置默认规则 |
| 实时日志 | 每次窗口事件与拦截结果，含判定原因（命中哪条规则、哪个匹配范围、或启发式得分）；行内可「加入拦截」，可按关键词筛选、可清空 |
| 窗口扫描 | 枚举当前桌面所有可见顶层窗口，可疑项按启发式得分标记；可「加入拦截」（按进程名建规则）或「关闭一次」（不建规则） |
| 设置 | 学习模式、启发式判定与阈值、关闭是否收进托盘、开机自启、主题、桌面悬浮条（可选，默认关闭）、配置文件路径与操作、工作原理与已知限制 |

| 快捷键 | 作用 |
| --- | --- |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>P</kbd> | 临时暂停 / 恢复拦截（全局热键，界面失焦也有效） |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>S</kbd> | 截屏选窗（全局热键） |
| <kbd>Ctrl</kbd>+<kbd>1</kbd> ~ <kbd>4</kbd> | 切换四个页签 |
| <kbd>Esc</kbd> / <kbd>Enter</kbd> | 截屏确认卡片：取消 / 确认 |

---

## 规则怎么写

规则是一个数组，白名单优先于黑名单：

```json
{
  "enabled": true,
  "kind": "Black",
  "pattern": "广告弹窗",
  "scope": { "title": true, "class": false, "exe": false },
  "action": "Close",
  "note": ""
}
```

| 字段 | 取值 | 说明 |
| --- | --- | --- |
| `enabled` | `true` / `false` | 停用后保留配置但不参与判定 |
| `kind` | `Black` / `White` | `Black` 命中后执行动作；`White` 命中后直接放行，优先级最高 |
| `pattern` | 任意字符串 | 无通配符时按**不区分大小写的子串**匹配；含 `*` `?` 时按通配符匹配（`*` 任意长度，`?` 单字符） |
| `scope` | `title` / `class` / `exe` 三个布尔 | 匹配哪些字段，可多选。三个都为 `false` 等同于全选 |
| `action` | `Close` / `Hide` / `Minimize` / `Offscreen` | 命中后做什么，见下表 |
| `note` | 任意字符串 | 备注，不参与判定 |

动作语义：

| `action` | 实际行为 |
| --- | --- |
| `Close` | 先发 `WM_CLOSE` 礼貌请它自己退出；150ms 后窗口仍在且仍属于同一进程，则强制 `SW_HIDE`。对付不响应关闭消息的广告窗 |
| `Hide` | 直接 `SW_HIDE`，进程照常运行，窗口不可见 |
| `Minimize` | `SW_MINIMIZE`，只最小化，不隐藏 |
| `Offscreen` | 移到 `(-32000, -32000)`，窗口尺寸与 z 序不变，任务栏仍可见 |

常见写法：

```json
"pattern": "*.exe"                // 通配符
"pattern": "cloudmusic.exe"       // 进程名匹配（scope.exe = true）
"pattern": "BandizipADClass"      // 窗口类名匹配（scope.class = true）
"pattern": "热点资讯"              // 标题子串匹配
```

---

## 配置文件

查找顺序（先命中先用）：

1. 环境变量 `POPGUARD_CONFIG` 指定的路径（旧名 `DEFILTER_CONFIG` 仍可用）
2. exe 同目录 `popguard_config.json`（便携模式，首次运行自动生成完整默认配置）
3. `%APPDATA%\PopGuard\config.json`

从旧版本升级时无需手动迁移：exe 同目录的 `defilter_config.json` 会被改名接续，`%APPDATA%\DeFilter\` 目录会被整体改名到 `%APPDATA%\PopGuard\`；改名失败（占用 / 只读）则直接沿用旧文件，不丢规则。

修改规则后 500ms 内自动落盘。删除配置文件即恢复默认规则。

顶层字段：

| 字段 | 默认 | 说明 |
| --- | --- | --- |
| `intercept_enabled` | `true` | 总开关 |
| `learn_mode` | `false` | 学习模式：记录所有新出现的顶层窗口，**不拦截**，用于摸底 |
| `heuristic` | `false` | 启发式判定总开关（无规则命中时按窗口特征打分） |
| `heuristic_threshold` | `5` | 得分 ≥ 该值的窗口被隐藏（界面可调 2–12） |
| `rules` | 见下 | 规则数组 |
| `theme` | `"system"` | `system` / `light` / `dark` |
| `close_to_tray` | `true` | 关闭主窗口时收进托盘；`false` 则关闭即退出进程 |
| `dock_visible` | `false` | 桌面悬浮条：屏幕边缘一条可收起的小横条（暂停 / 设置 / 主界面）。常用入口已在托盘图标里，默认关闭 |
| `dock_auto_hide` | `true` | 悬浮条在鼠标移开后自动缩进屏幕边缘，只留一条窄边 |
| `auto_update_check` | `true` | 启动后自动检查新版本（每 24 小时最多一次） |
| `auto_update_download` | `false` | 发现新版本后自动下载（安装仍需在界面确认） |
| `last_update_check` | `0` | 上次检查更新的 unix 时间戳；`0` 表示从未检查 |

内置默认规则：标题含「广告弹窗」「推广活动」→ 关闭；标题含「热点资讯」→ 隐藏；类名 `Shell_TrayWnd` → 放行（任务栏永不动）。

---

## 自动更新

程序内自带更新器（`src/update.rs`），数据源是 GitHub Releases 的 `/releases/latest`，传输走系统自带的 WinHTTP，不引入额外 HTTP 依赖，自动复用系统代理与根证书。

**入口**

- 设置页「更新」分组：当前版本 / 最新版本 / 状态、检查更新、下载更新、立即重启并安装、打开发布页
- 托盘右键菜单「检查更新（当前 vX.Y.Z）」：直接跳到设置页并发起检查
- 启动后 4 秒自动检查一次（开关可关），24 小时内不重复

**流程**

1. 检查：GET `api.github.com/repos/acleverfreebird/popguard/releases/latest`，解析 `tag_name` 与资产列表；版本号按数字段逐位比较（`0.3.10` > `0.3.9`，短版本补 0）
2. 选包：安装版优先 `PopGuard-Setup-<版本>-x64.exe`，便携版只接受 `PopGuard-<版本>-portable.exe`
3. 下载：流式写入 `%TEMP%\PopGuard\`，界面每 200ms 刷新进度；完成后核对**字节数**、**MZ 头**（防把 HTML 错误页当 exe）、以及发布页 `SHA256SUMS.txt` 里的 **SHA256**（有该文件就必须一致，否则拒绝安装）
4. 安装：
   - **安装版**：以 `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS` 启动安装包，本进程立即退出；安装包的 `PrepareToInstall` 会先结束仍在托盘的旧进程，固定 AppId 保证是覆盖升级
   - **便携版**：把新 exe 拷成 `<名字>.new.exe`，落一份一次性批处理，等本进程退出后 `move /y` 覆盖并重新启动，脚本自删

**注意**

- 更新包不自动安装：自动下载完成后仍需点「立即重启并安装」，避免在用户正用着的时候替换程序
- 便携版所在目录不可写（例如放进了 `Program Files`）时替换会失败并提示，可改用发布页手动下载
- 检查失败（离线、被墙、API 限速 403）只写状态栏与设置页，不打扰；已下载的安装包留在 `%TEMP%\PopGuard\`，确认无误后可手动删除
- `SHA256SUMS.txt` 由发布工作流生成，与安装包、绿色版一起上传

---

## 工作原理

```
SetWinEventHook(EVENT_OBJECT_SHOW)  独立消息循环线程，WINEVENT_OUTOFCONTEXT
        │  窗口显示事件（同进程自身的跳过）
        ▼
延迟 90ms 取样：标题 / 类名 / 进程名 / 窗口样式与矩形 / 是否有 owner / 启发式得分
        │
        ▼
过滤：自身进程、系统外壳进程（explorer、dwm、Shell 体验宿主等）、系统类名（任务栏、桌面、输入法）
        │
        ▼
学习模式 → 只记日志；拦截关闭 / 全局热键暂停 → 直接返回
        │
        ▼
白名单命中 → 放行  →  黑名单命中 → 执行动作  →  启发式达标 → 隐藏
        │
        ▼
写日志（命中原因 + 动作 + 是否生效），命中计数 +1
```

几个刻意的设计：

- **不注入**：只用 `WINEVENT_OUTOFCONTEXT` 的进程外钩子，回调在自家线程里跑，普通权限即可。没有 DLL 注入，没有驱动，安全软件更难误判。
- **延迟 90ms 取样**：窗口刚创建时标题往往还没填、进程信息可能拿不到，等一帧再读，判定准确率明显更高。
- **同一窗口去重**：同一个 `HWND` 在短时间内只处理一次，避免动画窗口反复触发。
- **进程校验**：执行动作前复查 `HWND` 的 pid 未变（`still_same`），防止句柄被复用后误伤别的窗口。
- **关闭键接管**：主窗口的 `WM_CLOSE` 用 Win32 子类化处理，不依赖 tao / Dioxus 的可见性缓存标志——先立即隐藏窗口（WebView 与拦截线程继续跑），再按配置决定收进托盘还是退出。
- **单实例**：`Local\PopGuard_Singleton_v1` 命名互斥量。第二个实例不重复启动监控，只把已有窗口叫出来（静默启动的第二实例不抢窗口，避免自启重复触发时弹界面）。

---

## 启发式判定

默认关闭。开启后，规则没命中时按窗口特征打分，得分 ≥ 阈值（默认 5）的窗口被隐藏；有 owner 的窗口不算（那是对话框，不是独立弹窗）。

| 特征 | 加分 |
| --- | --- |
| `WS_POPUP` 且无标题栏、无粗边框（自绘无边框弹窗），且无 owner | +2 |
| `WS_EX_TOOLWINDOW`（工具窗样式，不出现在任务栏） | +1 |
| `WS_EX_TOPMOST`（置顶） | +1 |
| 尺寸大于 60×20 但小于屏幕的 3/5 | +1 |
| 标题含广告词（广告 / 推广 / 活动 / 福利 / 优惠 / 红包 / 限时 / 抽奖 / 会员 / 特权 / 弹窗 / 资讯 / 热点 / 推荐 / 立即 / 领取 / 下载 / 安装 / 升级） | +2 |
| 类名含 `ad` / `popup` / `toast` / `notify` / `promo` | +1 |

代价是可能误伤正常的自绘窗口（某些播放器、游戏启动器、IDE 浮层）。先开「学习模式」观察日志里的得分，再决定阈值。

---

## 命令行参数

| 参数 | 作用 |
| --- | --- |
| `--silent` / `-s` | 静默启动：只起监控线程与托盘图标，主窗口创建后保持隐藏（开机自启用它） |
| `--console` | 给 GUI 子进程挂一个控制台（优先接父进程，没有则新建），用于看调试输出 |

调试环境变量：

| 变量 | 作用 |
| --- | --- |
| `POPGUARD_TRACE=1` | 把 hook 事件与每次判定过程打到 stderr（旧名 `DEFILTER_TRACE` 同样生效） |
| `POPGUARD_CONFIG=<路径>` | 强制指定配置文件（便携 / 自动化测试用） |
| `POPGUARD_TAB=rules\|logs\|windows\|settings` | 启动时落在指定页签（自动化截图用） |

---

## 从源码构建

依赖：Rust 工具链（edition 2021）、Windows 10 1809 及以上、系统内 WebView2 运行时（Windows 11 自带；Windows 10 一般随 Edge 安装）。

```powershell
cargo build --release
# 产物：target\release\popguard.exe
```

`Cargo.toml` 里有两处 `[patch.crates-io]`，是有意的：`rfd` 与 `av-scenechange` 的构建脚本在部分机器上会被安全软件执行策略拦下，因此改用本地 vendor 副本（`vendor/rfd` 去掉空 build.rs，`vendor/av-scenechange` 去掉汇编探测脚本，走纯 Rust 分支）。界面不使用 AVIF 编码，功能无损。

WebView2 启动参数带 `--no-sandbox`：部分安全软件会拦掉 WebView2 渲染进程的沙箱初始化，表现为窗口空白（有进程、不渲染）。本程序只加载自己生成的本地页面，渲染进程不接触任何外部来源。

本机打安装包（需要先装 [Inno Setup 6](https://jrsoftware.org/isinfo.php)）：

```powershell
cargo build --release
python tools\make_icon.py                      # 生成 installer\popguard.ico（标准库即可，无第三方依赖）
& "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" /DAppVersion=0.3.0 installer\popguard.iss
# 产物：dist\PopGuard-Setup-0.3.0-x64.exe
```

---

## 持续集成与发布

工作流放在 `.github/workflows/`：

**`ci.yml`** — 每次 push 到 `main`、每个 PR、以及手动触发时运行（`windows-latest`）：

1. `cargo fmt --all --check`：格式不通过直接失败
2. `cargo test --release`：单元测试（规则匹配、通配符回溯、作用域选择、动作取值往返、默认规则完整性）
3. `cargo clippy --all-targets`：只输出告警，不阻断（存量告警见任务日志）
4. `cargo build --release --locked` + 产物大小校验（小于 2 MB 视为构建异常）
5. 上传 `popguard-dev-<sha>` 产物，保留 7 天

**`release.yml`** — push 形如 `v*.*.*` 的标签时运行，也可以手动触发：

1. 从 `Cargo.toml` 读版本号，并校验标签必须等于 `v<版本>`
2. 编译 release，用 [rcedit](https://github.com/electron/rcedit) 写入 exe 图标与版本信息（文件版本 / 产品名称）
3. `choco install innosetup` 后编译 `installer/popguard.iss`，产出 `PopGuard-Setup-<版本>-x64.exe`；顺带产出免安装绿色版
4. **`/VERYSILENT` 静默安装到临时目录，核对 `popguard.exe` 真的落地，再静默卸载** —— 安装包坏了这次构建就失败
5. 生成 `SHA256SUMS.txt`（安装包 + 绿色版），随产物一起上传
6. 上传产物，并用 `gh release create` 建 Release，附上安装包、绿色版与校验和

发版流程：

```bash
# 1) 改版本号（Cargo.toml）与 README 的版本变更
# 2) 提交、打标签、推送
git commit -am "chore: release v0.3.1"
git tag v0.3.1
git push origin main --tags
# 3) Actions 里等待 Release 工作流完成，Release 页面即出现安装包
```

标签与 `Cargo.toml` 版本不一致时工作流会直接失败，不会产出对不上号的安装包。

---

## 项目结构

```
src/
  main.rs        进程入口：单实例、控制台挂载、窗口与关闭行为、启动 UI
  config.rs      配置模型（规则 / 作用域 / 动作 / 主题）、JSON 读写、配置路径与旧名迁移
  win.rs         核心：窗口事件钩子、取样与判定、动作执行、托盘联动、自启、深色标题栏、子类化
  tray.rs        三个托盘图标（品牌 / 拦截开关 / 设置）与右键菜单（Shell_NotifyIcon + 自绘菜单）
  dock.rs        可选：屏幕边缘的桌面悬浮条（原生 GDI，展开 / 缩进、拖拽吸附、深浅色跟随）
  snip.rs        截屏选窗：整屏抓取 → 置顶选择层（原生 GDI 绘制）→ 单选 / 框选 → 缩略图回传
  update.rs      自动更新：GitHub Release 检查、WinHTTP 流式下载、SHA256 校验、静默安装 / 便携替换
  ui/
    mod.rs       应用外壳：侧边栏、页签、状态栏、提示条、轮询 tick、快捷键
    rules.rs     拦截规则页
    logs.rs      实时日志页
    scan.rs      窗口扫描页
    settings.rs  设置页
    theme.rs     设计令牌与 CSS（Umami 视觉语言，深浅两套）
    widgets.rs   通用控件（开关行、分段选择、滑块、搜索框、按钮、空状态）
    icon.rs      程序图标（运行时绘制为 HICON）
installer/
  popguard.iss   Inno Setup 安装包脚本（按用户安装、免管理员、带静默安装校验）
  popguard.ico   安装包与快捷方式图标（由 tools/make_icon.py 生成，5 种尺寸）
.github/workflows/
  ci.yml         格式 / 测试 / 构建 / 产物校验
  release.yml    安装包构建、静默安装验证、GitHub Release 发布
tools/           开发期脚本：DPI 感知截图、页签抓图、交互校验、托盘与截屏回归、图标生成
vendor/          rfd / av-scenechange 的本地源码副本（见上文构建说明）
```

运行时数据只有一份配置文件；日志在内存里保留最近 600 条，退出即丢弃，不落盘。

---

## 已知限制

- 以管理员权限运行的广告进程，普通权限下只能关掉它的窗口，不能结束进程。
- UAC 提权对话框、系统通知中心、UWP 通知不是普通顶层窗口，不在监听范围。
- 极少数精简版系统缺少 WebView2 运行时，界面无法启动（拦截与托盘仍可工作）。
- Windows 11 会把新图标收进「溢出」面板，PopGuard 也**主动把三个图标留在面板里**（启动后把 `HKCU\Control Panel\NotifyIconSettings` 里对应条目的 `IsPromoted` 写成 0），这样任务栏不会被占满；要常驻显示就在系统设置里打开对应开关。
- 溢出面板自身会缓存图标：面板开着的时候暂停 / 恢复，图标图案要等面板重开才刷新，功能本身立即生效。
- 只处理窗口「显示」事件；窗口已存在但内容后续变化（例如同一窗口换广告素材）不会重新判定。

---

## 开发与验证工具

`tools/` 下是一套 PowerShell / Python 脚本，用于界面与行为的回归验证（都需要先构建出 exe）：

| 脚本 | 用途 |
| --- | --- |
| `cap.py` / `cap_tabs.py` / `cap_verify.py` | 按窗口标题抓图、逐页签抓图、启动隔离配置的实例做整轮截图核对 |
| `shot_*.ps1` / `shots.ps1` / `fullshot.ps1` | 指定页签与主题截图，产物落在 `tools/shots/` |
| `popup_test.py` | 端到端验证：造一个标题含「广告弹窗」的假弹窗，看是否被关掉 |
| `snip_test.ps1` / `tray_test.ps1` / `tray_tip.ps1` | 截屏选窗、托盘菜单、托盘悬停提示的回归 |
| `shot_tray_icons.ps1` / `shot_panel_zoom.ps1` | 三个托盘图标的注册状态（IsPromoted）与溢出面板截图 |
| `tray_verify.ps1` | 面板里点「拦截开关」→ 校验 `intercept_enabled` 真的翻转，并确认悬浮条默认不出现 |
| `shot_dock.ps1` | 可选悬浮条的展开 / 缩进 / 悬停滑出回归截图 |
| `click.py` / `keycap.py` / `crop.ps1` | 鼠标点击、按键注入、截图裁剪等基础操作 |
| `make_updfix.ps1` / `shot_update_fixture.ps1` / `shot_apply_test.ps1` | 自动更新回归：生成本地假 Release（v9.9.9）→ 起静态服务 → 截图「发现新版本 / 已就绪 / 失败」→ 真点「立即重启并安装」并校验便携版 exe 被替换 |
| `shot_update.ps1` / `shot_tray_menu.ps1` | 真实 GitHub 检查下的设置页截图、托盘右键菜单截图（含「检查更新」项） |
| `make_icon.py` | 用标准库按 `src/ui/icon.rs` 的同一套 SDF 公式渲染 `installer/popguard.ico`（16/24/32/48/64） |

这些脚本一律通过 `POPGUARD_CONFIG` 指向临时配置，不污染日常使用的规则。

---

## 版本变更

**0.3.2**

- 新增自动更新：启动后自动检查 GitHub Releases（24 小时一次，可关），设置页「更新」分组与托盘菜单可手动检查
- 更新包下载到临时目录，校验字节数、MZ 头与发布页 `SHA256SUMS.txt`；可选「发现更新后自动下载」，安装始终由用户确认
- 安装版走 Inno 安装包静默覆盖安装（固定 AppId，先结束托盘旧进程）；便携版用一次性批处理等进程退出后替换 exe 并重启
- 传输使用系统自带 WinHTTP，不新增 HTTP 依赖；`POPGUARD_UPDATE_API` 可把检查地址指向自建镜像（本地夹具测试也用它）
- 发布工作流产出 `SHA256SUMS.txt` 并随 Release 上传；新增配置字段 `auto_update_check` / `auto_update_download` / `last_update_check`

**0.3.1**

- 补 MIT 许可证：新增 `LICENSE`，`Cargo.toml` 补齐 `license` / `repository` / `readme` / `keywords` / `categories` 元数据
- 安装包接入许可协议页（`LicenseFile` 直接引用仓库根目录 `LICENSE`），安装目录同时落一份 `LICENSE`
- README 增加许可证徽章与「许可证」章节

**0.3.0**

- 项目由 `DeFilter` 更名为 **PopGuard（弹窗守卫）**，crate / 可执行文件 / 窗口类名 / 注册表自启项 / 配置文件统一改名
- 旧配置与旧自启项自动接续：`defilter_config.json` → `popguard_config.json`，`%APPDATA%\DeFilter\` → `%APPDATA%\PopGuard\`，注册表 `Run\DeFilter` → `Run\PopGuard`
- 环境变量新增 `POPGUARD_*`，旧 `DEFILTER_*` 继续兼容
- 新增 Windows 安装包（Inno Setup，按用户安装、免管理员、支持静默安装）、多尺寸程序图标
- 新增 GitHub Actions：`ci.yml` 做格式 / 单测 / 构建校验，`release.yml` 打标签自动出安装包并发布

**0.2.0**

- 界面迁移到 Dioxus 桌面端，按 Umami 视觉语言重做，深浅色双主题
- 引入 `rfd` / `av-scenechange` 的本地 vendor 副本，规避构建脚本被拦

**0.1.0**

- 首个可用版本：全局窗口事件监听、规则判定、托盘、截屏选窗、开机自启

---

## 许可证

本项目以 [MIT 许可证](LICENSE) 发布：可以自由使用、修改、再分发（含商业使用），再分发时保留版权声明与许可声明即可。软件按「原样」提供，不附带任何担保。

版权声明：`Copyright (c) 2026 YG (GitHub: acleverfreebird)`。

`vendor/` 下的 `rfd`、`av-scenechange` 是上游 crate 的本地源码副本，各自沿用上游 MIT 许可，许可证文件随副本保留（`vendor/rfd/LICENSE`、`vendor/av-scenechange/LICENSE`）；其余第三方依赖的许可声明见 `Cargo.lock` 中各 crate 的 `license` 字段。
