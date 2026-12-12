use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// 单条规则的关键词 / 备注上限：超长文本会拖慢每次窗口事件的全表匹配
const MAX_PATTERN_CHARS: usize = 512;
const MAX_NOTE_CHARS: usize = 512;
/// 规则条数上限：手工编辑或异常文件塞进几万条时，保证每次事件扫描有上界
const MAX_RULES: usize = 2048;
/// 启发式阈值合法区间（界面滑杆是 2~12，这里放宽但拒绝 0 / 负数）
const THRESHOLD_RANGE: std::ops::RangeInclusive<i32> = 1..=100;

/// 命中后对窗口执行的动作
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Action {
    Close,
    Hide,
    Minimize,
    Offscreen,
}

impl Action {
    pub const ALL: [Action; 4] = [
        Action::Close,
        Action::Hide,
        Action::Minimize,
        Action::Offscreen,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Action::Close => "关闭窗口",
            Action::Hide => "隐藏窗口",
            Action::Minimize => "最小化",
            Action::Offscreen => "移出屏幕",
        }
    }

    /// 稳定的机器取值：界面 `select` 的 value 用它，避免和本地化文案耦合
    pub fn raw(self) -> &'static str {
        match self {
            Action::Close => "close",
            Action::Hide => "hide",
            Action::Minimize => "minimize",
            Action::Offscreen => "offscreen",
        }
    }

    pub fn from_raw(raw: &str) -> Option<Action> {
        Action::ALL.iter().copied().find(|a| a.raw() == raw)
    }
}

/// 匹配范围：标题 / 窗口类名 / 进程名，可多选
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
pub struct Scope {
    pub title: bool,
    pub class: bool,
    pub exe: bool,
}

impl Scope {
    pub const ALL: Scope = Scope {
        title: true,
        class: true,
        exe: true,
    };

    pub fn any(self) -> bool {
        self.title || self.class || self.exe
    }

    pub fn label(self) -> String {
        if !self.any() {
            return "全部".into();
        }
        let mut v = Vec::new();
        if self.title {
            v.push("标题");
        }
        if self.class {
            v.push("类名");
        }
        if self.exe {
            v.push("进程");
        }
        v.join("+")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum RuleKind {
    Black,
    White,
}

impl RuleKind {
    pub fn label(self) -> &'static str {
        match self {
            RuleKind::Black => "拦截",
            RuleKind::White => "放行",
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Rule {
    pub enabled: bool,
    pub kind: RuleKind,
    pub pattern: String,
    pub scope: Scope,
    pub action: Action,
    #[serde(default)]
    pub note: String,
}

impl Rule {
    pub fn new(kind: RuleKind, pattern: impl Into<String>, scope: Scope, action: Action) -> Self {
        Self {
            enabled: true,
            kind,
            pattern: pattern.into(),
            scope,
            action,
            note: String::new(),
        }
    }

    pub fn matches(&self, title: &str, class: &str, exe: &str) -> bool {
        if self.pattern.trim().is_empty() {
            return false;
        }
        let s = if self.scope.any() {
            self.scope
        } else {
            Scope::ALL
        };
        (s.title && pattern_match(&self.pattern, title))
            || (s.class && pattern_match(&self.pattern, class))
            || (s.exe && pattern_match(&self.pattern, exe))
    }
}

/// 界面主题
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// 跟随系统（读取 HKCU\...\Personalize\AppsUseLightTheme）
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub fn resolve(self, system_dark: bool) -> bool {
        match self {
            Theme::System => system_dark,
            Theme::Light => false,
            Theme::Dark => true,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Config {
    /// 总开关
    pub intercept_enabled: bool,
    /// 学习模式：记录所有新出现的顶层窗口，不拦截
    pub learn_mode: bool,
    /// 行为启发式判定（无规则时按窗口特征打分）
    pub heuristic: bool,
    pub heuristic_threshold: i32,
    pub rules: Vec<Rule>,
    /// 界面主题
    pub theme: Theme,
    /// 关闭主窗口时最小化到托盘而不是退出
    pub close_to_tray: bool,
    /// 桌面悬浮条（可选）：常驻屏幕边缘的小横条。默认关闭——
    /// 常用的暂停 / 设置已经做成托盘图标，收在系统溢出面板里
    pub dock_visible: bool,
    /// 悬浮条在鼠标离开后自动缩进屏幕边缘
    pub dock_auto_hide: bool,
    /// 启动后自动检查新版本（每 24 小时最多一次）
    pub auto_update_check: bool,
    /// 发现新版本后自动下载（安装仍需用户确认）
    pub auto_update_download: bool,
    /// 上次检查更新的时间（unix 秒，0 = 从未检查）
    pub last_update_check: i64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            intercept_enabled: true,
            learn_mode: false,
            heuristic: false,
            heuristic_threshold: 5,
            rules: vec![
                Rule::new(
                    RuleKind::Black,
                    "广告弹窗",
                    Scope {
                        title: true,
                        ..Default::default()
                    },
                    Action::Close,
                ),
                Rule::new(
                    RuleKind::Black,
                    "推广活动",
                    Scope {
                        title: true,
                        ..Default::default()
                    },
                    Action::Close,
                ),
                Rule::new(
                    RuleKind::Black,
                    "热点资讯",
                    Scope {
                        title: true,
                        ..Default::default()
                    },
                    Action::Hide,
                ),
                Rule::new(
                    RuleKind::White,
                    "Shell_TrayWnd",
                    Scope {
                        class: true,
                        ..Default::default()
                    },
                    Action::Close,
                ),
            ],
            theme: Theme::System,
            close_to_tray: true,
            dock_visible: false,
            dock_auto_hide: true,
            auto_update_check: true,
            auto_update_download: false,
            last_update_check: 0,
        }
    }
}

impl Config {
    /// 收敛来自磁盘 / 手工编辑的异常值。
    ///
    /// 规则文件是用户可以随手编辑的明文 JSON，这里必须假设它可能被写坏：
    /// 阈值越界会让启发式「命中一切」，几万条规则或超长关键词会让每次窗口
    /// 事件的全表匹配退化。修正只做有界截断与钳制，不删除用户的规则。
    pub fn sanitize(&mut self) {
        if !THRESHOLD_RANGE.contains(&self.heuristic_threshold) {
            self.heuristic_threshold = self
                .heuristic_threshold
                .clamp(*THRESHOLD_RANGE.start(), *THRESHOLD_RANGE.end());
        }
        if self.rules.len() > MAX_RULES {
            self.rules.truncate(MAX_RULES);
        }
        for rule in &mut self.rules {
            rule.pattern = bounded_text(&rule.pattern, MAX_PATTERN_CHARS);
            rule.note = bounded_text(&rule.note, MAX_NOTE_CHARS);
        }
    }
}

/// 去首尾空白 + 按字符截断（不切断 UTF-8 / 代理对）
fn bounded_text(s: &str, max_chars: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max_chars {
        t.to_string()
    } else {
        t.chars().take(max_chars).collect()
    }
}

/// 支持 `*` `?` 通配符；无通配符时按子串匹配（不区分大小写）
///
/// 纯 ASCII 走零分配快路径：窗口类名 / 进程名几乎都是 ASCII，而每次窗口事件
/// 都要对每条规则比对字段，任何一次 `to_lowercase()` 的堆分配都会被放大成
/// 每秒几百次的分配压力。含非 ASCII 时仍退回小写化比较，语义与原来一致。
pub fn pattern_match(pattern: &str, haystack: &str) -> bool {
    let p = pattern.trim();
    if p.is_empty() || haystack.is_empty() {
        return false;
    }
    if p.is_ascii() && haystack.is_ascii() {
        let (pb, hb) = (p.as_bytes(), haystack.as_bytes());
        return if p.contains(['*', '?']) {
            wildcard_bytes(pb, hb)
        } else {
            contains_ignore_ascii(hb, pb)
        };
    }
    let p = p.to_lowercase();
    let h = haystack.to_lowercase();
    if p.contains('*') || p.contains('?') {
        wildcard(&p, &h)
    } else {
        h.contains(&p)
    }
}

/// 不区分 ASCII 大小写的子串查找（不分配）
fn contains_ignore_ascii(hay: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > hay.len() {
        return false;
    }
    hay.windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

/// `*` / `?` 通配匹配的字节版：只用于「模式与目标都是 ASCII」的快路径，
/// 此时一个字节恰好等于一个字符，与字符版语义完全相同。
fn wildcard_bytes(p: &[u8], h: &[u8]) -> bool {
    let (mut pi, mut hi) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while hi < h.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi].eq_ignore_ascii_case(&h[hi])) {
            pi += 1;
            hi += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star = pi;
            mark = hi;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            hi = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

fn wildcard(p: &str, h: &str) -> bool {
    let pb: Vec<char> = p.chars().collect();
    let hb: Vec<char> = h.chars().collect();
    let (mut pi, mut hi) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while hi < hb.len() {
        if pi < pb.len() && (pb[pi] == '?' || pb[pi] == hb[hi]) {
            pi += 1;
            hi += 1;
        } else if pi < pb.len() && pb[pi] == '*' {
            star = pi;
            mark = hi;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            hi = mark;
        } else {
            return false;
        }
    }
    while pi < pb.len() && pb[pi] == '*' {
        pi += 1;
    }
    pi == pb.len()
}

/// 改名前的配置位置（DeFilter）。首次以新名字启动时自动接续，用户不必重配规则。
const LEGACY_FILE: &str = "defilter_config.json";
const LEGACY_DIR: &str = "DeFilter";

pub const CONFIG_FILE: &str = "popguard_config.json";

/// 配置持久化路径：优先 exe 同目录（便携模式），不可写时回退 %APPDATA%。
/// 环境变量 `POPGUARD_CONFIG` 可强制指定路径（便携 / 自动化测试用）。
pub fn config_path() -> PathBuf {
    // 旧变量名仍然接受，避免已有脚本 / 快捷方式失效
    for var in ["POPGUARD_CONFIG", "DEFILTER_CONFIG"] {
        if let Some(p) = std::env::var_os(var) {
            return PathBuf::from(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(CONFIG_FILE);
            if candidate.exists() {
                return candidate;
            }
            // 旧名配置存在则改名接续；改名失败（占用 / 只读）就直接沿用旧文件
            let legacy = dir.join(LEGACY_FILE);
            if legacy.exists() {
                if fs::rename(&legacy, &candidate).is_err() {
                    return legacy;
                }
                return candidate;
            }
            // 首次运行直接落一份完整默认配置，方便用户手工编辑
            if let Ok(text) = serde_json::to_string_pretty(&Config::default()) {
                if fs::write(&candidate, text).is_ok() {
                    return candidate;
                }
            }
        }
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("PopGuard");
    // 新目录不存在而旧目录有配置：整目录改名接续（失败则继续用旧目录）
    if !dir.exists() {
        let legacy = base.join(LEGACY_DIR);
        if legacy.is_dir() {
            if fs::rename(&legacy, &dir).is_err() {
                return legacy.join("config.json");
            }
        }
    }
    let _ = fs::create_dir_all(&dir);
    dir.join("config.json")
}

pub fn load(path: &PathBuf) -> Config {
    match fs::read_to_string(path) {
        // 容忍记事本 / PowerShell 写入的 UTF-8 BOM
        Ok(text) => {
            let text = text.trim_start_matches('\u{feff}');
            match serde_json::from_str::<Config>(text) {
                Ok(mut cfg) => {
                    cfg.sanitize();
                    cfg
                }
                Err(e) => {
                    eprintln!("配置解析失败，使用默认配置: {e}");
                    // 坏文件留一份副本再继续：直接用默认配置覆盖写盘会丢掉用户手工改的内容
                    backup_broken_config(path);
                    Config::default()
                }
            }
        }
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                eprintln!("读取配置失败（{}）：{e}", path.display());
            }
            Config::default()
        }
    }
}

/// 把解析失败的配置另存为 `<原名>.broken`，方便用户手工找回规则
fn backup_broken_config(path: &Path) {
    let mut name = path.as_os_str().to_owned();
    name.push(".broken");
    let dest = PathBuf::from(name);
    if fs::copy(path, &dest).is_ok() {
        eprintln!("已备份损坏的配置到 {}", dest.display());
    }
}

/// 落盘：先写临时文件并 flush，再原子替换正式文件。
///
/// 直接 `fs::write` 会先截断目标文件，进程在写入中途被结束（关机 / 杀软结束进程）
/// 就会留下半截 JSON，下次启动只能回退默认配置。这里用「临时文件 + rename」，
/// 任何时刻磁盘上的正式配置要么是旧版本、要么是新版本，不会是半截。
pub fn save(path: &PathBuf, cfg: &Config) -> io::Result<()> {
    let text = serde_json::to_string_pretty(cfg)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = fs::create_dir_all(dir);
    }
    let tmp = sibling(path, ".tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    // 保留上一份成功配置，最坏情况下用户还能手工回滚
    if path.exists() {
        let _ = fs::copy(path, sibling(path, ".bak"));
    }
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            // 极少数环境（跨卷 / 被安全软件短暂锁住）rename 失败：退回直接覆盖
            let res = fs::write(path, text.as_bytes());
            let _ = fs::remove_file(&tmp);
            if res.is_err() {
                eprintln!("配置保存失败（{}）：rename: {e}", path.display());
            }
            res
        }
    }
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substring_match_is_case_insensitive() {
        assert!(pattern_match("广告弹窗", "【广告弹窗】今日推荐"));
        assert!(pattern_match("CLOUDMUSIC.EXE", "cloudmusic.exe"));
        assert!(!pattern_match("广告", ""));
        assert!(!pattern_match("", "广告"));
        assert!(!pattern_match("   ", "广告"));
    }

    #[test]
    fn wildcard_covers_whole_field() {
        assert!(pattern_match("*.exe", "cloudmusic.exe"));
        assert!(pattern_match("cloud*", "cloudmusic.exe"));
        assert!(pattern_match("c?oud*", "cloudmusic.exe"));
        assert!(pattern_match("*广告*", "右下角广告弹窗"));
        assert!(!pattern_match("*.dll", "cloudmusic.exe"));
        assert!(!pattern_match("广告弹出", "广告弹窗"));
    }

    #[test]
    fn wildcard_backtracking_handles_multiple_stars() {
        assert!(pattern_match("a*b*c", "aXXbYYc"));
        assert!(!pattern_match("a*b*c", "aXXbYY"));
        assert!(pattern_match("*", "任意内容"));
        assert!(pattern_match("a**b", "ab"));
        assert!(!pattern_match("a**b", "a"));
    }

    #[test]
    fn scope_limits_which_field_matches() {
        let title_only = Rule::new(
            RuleKind::Black,
            "广告",
            Scope {
                title: true,
                ..Default::default()
            },
            Action::Close,
        );
        assert!(title_only.matches("广告弹窗", "SomeClass", "app.exe"));
        assert!(!title_only.matches("正常窗口", "广告", "广告.exe"));

        // 三个布尔全为 false 等同全选，类名命中即算命中
        let any_field = Rule::new(RuleKind::Black, "广告", Scope::default(), Action::Close);
        assert!(any_field.matches("正常窗口", "广告", "app.exe"));
        assert!(any_field.matches("正常窗口", "SomeClass", "广告.exe"));
    }

    #[test]
    fn disabled_or_empty_rule_never_matches() {
        let empty = Rule::new(RuleKind::Black, "", Scope::ALL, Action::Close);
        assert!(!empty.matches("广告弹窗", "广告", "广告.exe"));
    }

    #[test]
    fn action_raw_values_round_trip() {
        for a in Action::ALL {
            assert_eq!(Action::from_raw(a.raw()), Some(a));
        }
        assert_eq!(Action::from_raw("bogus"), None);
    }

    #[test]
    fn default_config_keeps_taskbar_whitelisted() {
        let cfg = Config::default();
        let tray = cfg
            .rules
            .iter()
            .find(|r| r.pattern == "Shell_TrayWnd")
            .expect("默认规则应包含任务栏白名单");
        assert_eq!(tray.kind, RuleKind::White);
        assert!(tray.scope.class);
        assert!(!tray.scope.title);
    }

    #[test]
    fn sanitize_clamps_threshold_and_truncates_fields() {
        let mut cfg = Config {
            heuristic_threshold: -7,
            rules: vec![Rule::new(
                RuleKind::Black,
                "长".repeat(MAX_PATTERN_CHARS + 40),
                Scope::ALL,
                Action::Close,
            )],
            ..Config::default()
        };
        cfg.rules[0].note = "注".repeat(MAX_NOTE_CHARS + 10);
        cfg.sanitize();
        assert_eq!(cfg.heuristic_threshold, 1);
        assert_eq!(cfg.rules[0].pattern.chars().count(), MAX_PATTERN_CHARS);
        assert_eq!(cfg.rules[0].note.chars().count(), MAX_NOTE_CHARS);

        cfg.heuristic_threshold = 10_000;
        cfg.sanitize();
        assert_eq!(cfg.heuristic_threshold, 100);
    }

    #[test]
    fn sanitize_caps_rule_count() {
        let mut cfg = Config {
            rules: (0..MAX_RULES + 64)
                .map(|i| Rule::new(RuleKind::Black, format!("r{i}"), Scope::ALL, Action::Close))
                .collect(),
            ..Config::default()
        };
        cfg.sanitize();
        assert_eq!(cfg.rules.len(), MAX_RULES);
    }

    #[test]
    fn ascii_fast_path_matches_like_lowercase_path() {
        // ASCII：零分配快路径
        assert!(pattern_match("CLOUDMUSIC.EXE", "cloudmusic.exe"));
        assert!(pattern_match("*.EXE", "CloudMusic.EXE"));
        assert!(pattern_match("c?oud*", "CLOUDMUSIC.EXE"));
        // 非 ASCII：小写化回退路径
        assert!(pattern_match("*广告*", "右下角广告弹窗"));
        assert!(pattern_match("广告弹窗", "【广告弹窗】今日推荐"));
    }

    #[test]
    fn save_and_load_round_trip_is_atomic() {
        let dir = std::env::temp_dir().join(format!("popguard-cfg-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let mut cfg = Config {
            heuristic_threshold: 9,
            ..Config::default()
        };
        cfg.rules.truncate(1);

        save(&path, &cfg).expect("首次保存");
        let loaded = load(&path);
        assert_eq!(loaded.heuristic_threshold, 9);
        assert_eq!(loaded.rules.len(), 1);

        // 第二次保存应留下 .bak，且正式文件保持可解析
        save(&path, &cfg).expect("再次保存");
        assert!(dir.join("config.json.bak").exists());
        assert!(serde_json::from_str::<Config>(&fs::read_to_string(&path).unwrap()).is_ok());
        assert!(!dir.join("config.json.tmp").exists(), "临时文件不应残留");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_config_is_backed_up_and_falls_back_to_default() {
        let dir = std::env::temp_dir().join(format!("popguard-bad-cfg-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        fs::write(&path, "{ this is not json").unwrap();

        let cfg = load(&path);
        assert!(cfg.intercept_enabled, "坏文件应回退到默认配置");
        assert!(dir.join("config.json.broken").exists(), "坏文件应留副本");

        let _ = fs::remove_dir_all(&dir);
    }
}
