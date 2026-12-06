use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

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
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// 跟随系统（读取 HKCU\...\Personalize\AppsUseLightTheme）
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

impl Default for Theme {
    fn default() -> Self {
        Theme::System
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
        }
    }
}

/// 支持 `*` `?` 通配符；无通配符时按子串匹配（不区分大小写）
pub fn pattern_match(pattern: &str, haystack: &str) -> bool {
    let p = pattern.trim();
    if p.is_empty() || haystack.is_empty() {
        return false;
    }
    let p = p.to_lowercase();
    let h = haystack.to_lowercase();
    if p.contains('*') || p.contains('?') {
        wildcard(&p, &h)
    } else {
        h.contains(&p)
    }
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
            serde_json::from_str(text).unwrap_or_else(|e| {
                eprintln!("配置解析失败，使用默认配置: {e}");
                Config::default()
            })
        }
        Err(_) => Config::default(),
    }
}

pub fn save(path: &PathBuf, cfg: &Config) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(cfg).unwrap_or_default();
    fs::write(path, text)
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
}
