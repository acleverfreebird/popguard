//! 设计令牌与全局样式表。
//!
//! 视觉基调参考 Umami 的仪表盘：接近纯白的画布（`--bg`）+ 纯白面板（`--surface`）、
//! 1px 极浅描边、8px 圆角、无投影（只有卡片与输入框一层几乎看不见的 1px 投影），
//! 表格靠 1px 行分隔线而不是斑马纹，标题字重克制、数字大而实。
//! 强调色只出现在主按钮、开关 on、可交互强调文字与侧栏激活图标四处。
//! 结构上采用「左侧导航 + 右侧页面」：页面顶部是标题页头与右对齐的操作区，
//! 数据先用 KPI 卡概括，再由白色卡片承载表格或表单。
//!
//! 颜色仍只从 [`palette`] 取，输出成 CSS 自定义属性；换主题只改
//! `.app[data-theme]`，不重建样式表。类名即组件规范，页面只组合类名。

/// 一套调色板。所有 UI 颜色都必须来自这里。
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    /// 画布：页面底色、侧栏底色、状态栏底色
    pub bg: &'static str,
    /// 面板 / 卡片 / 表体
    pub surface: &'static str,
    /// 次级表面：悬停、表头、计数徽标
    pub surface2: &'static str,
    /// 按下 / 图标按钮悬停
    pub surface3: &'static str,
    /// 侧栏当前项底色
    pub nav_active: &'static str,
    /// 分段控件轨道（比卡片更沉一档）
    pub seg_track: &'static str,
    /// 分段控件选中滑块（比轨道浮起一档）
    pub seg_thumb: &'static str,
    /// 卡片与控件描边
    pub border: &'static str,
    /// 行分隔线：比 border 更淡
    pub border_soft: &'static str,
    /// 输入框 / 次级按钮描边
    pub border_strong: &'static str,
    pub text: &'static str,
    pub text_muted: &'static str,
    pub text_faint: &'static str,
    /// 品牌 / 主操作
    pub accent: &'static str,
    pub accent_soft: &'static str,
    pub on_accent: &'static str,
    pub ok: &'static str,
    pub ok_soft: &'static str,
    pub danger: &'static str,
    pub danger_soft: &'static str,
    pub warn: &'static str,
    pub warn_soft: &'static str,
    /// 键盘焦点环
    pub focus: &'static str,
    /// 模态遮罩
    pub scrim: &'static str,
    /// 常规投影（卡片、输入框）
    pub shadow: &'static str,
    /// 浮层投影（弹窗、Toast）
    pub shadow_lg: &'static str,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        // 对齐 Umami 深色档位：#111 画布 / #191919 面板 / #222 悬浮
        Palette {
            dark: true,
            bg: "#111111",
            surface: "#191919",
            surface2: "#222222",
            surface3: "#2a2a2a",
            nav_active: "#1d1d1d",
            seg_track: "#101010",
            seg_thumb: "#2c2c2c",
            border: "#2a2a2a",
            border_soft: "#232323",
            border_strong: "#3a3a3a",
            text: "#ededed",
            text_muted: "#a8a8a8",
            text_faint: "#7b7b7b",
            accent: "#5b9dff",
            accent_soft: "#16233a",
            // 深色主按钮用深字，浅蓝底配深字对比更高
            on_accent: "#0b1220",
            ok: "#4ade80",
            ok_soft: "#102418",
            danger: "#f87171",
            danger_soft: "#2a1414",
            warn: "#fbbf24",
            warn_soft: "#2a2110",
            focus: "rgba(91,157,255,0.30)",
            scrim: "rgba(0,0,0,0.62)",
            shadow: "0 1px 2px rgba(0,0,0,0.45)",
            shadow_lg: "0 18px 44px rgba(0,0,0,0.58)",
        }
    } else {
        // Radix gray 档位：#fafafa 画布 / #fff 面板 / #f4f4f4 悬浮 / #e9e9e9 描边
        Palette {
            dark: false,
            bg: "#fafafa",
            surface: "#ffffff",
            surface2: "#f4f4f4",
            surface3: "#ebebeb",
            nav_active: "#ffffff",
            seg_track: "#f2f2f2",
            seg_thumb: "#ffffff",
            border: "#e9e9e9",
            border_soft: "#f1f1f1",
            border_strong: "#dcdcdc",
            text: "#1a1a1a",
            text_muted: "#646464",
            text_faint: "#8d8d8d",
            accent: "#2563eb",
            accent_soft: "#eef3ff",
            on_accent: "#ffffff",
            ok: "#15803d",
            ok_soft: "#f0fdf4",
            danger: "#dc2626",
            danger_soft: "#fef2f2",
            warn: "#b45309",
            warn_soft: "#fffbeb",
            focus: "rgba(37,99,235,0.18)",
            scrim: "rgba(17,17,17,0.34)",
            shadow: "0 1px 2px rgba(17,17,17,0.05),0 1px 3px rgba(17,17,17,0.04)",
            shadow_lg: "0 12px 32px rgba(17,17,17,0.13),0 2px 8px rgba(17,17,17,0.06)",
        }
    }
}

/// 尺寸与密度令牌。数据行 44px、控件 30px、卡片内边距 16px，整屏按 4px 网格对齐。
pub mod size {
    pub const SIDEBAR_W: &str = "216px";
    pub const STATUS_H: &str = "28px";
    pub const PAD_X: &str = "24px";
    pub const PAD_Y: &str = "16px";
    pub const ROW_H: &str = "44px";
    pub const RADIUS: &str = "6px";
    pub const RADIUS_CARD: &str = "8px";
}

fn tokens(p: &Palette) -> String {
    format!(
        concat!(
            "--bg:{bg};--surface:{surface};--surface-2:{surface2};--surface-3:{surface3};",
            "--nav-active:{nav_active};--seg-track:{seg_track};--seg-thumb:{seg_thumb};",
            "--border:{border};--border-soft:{border_soft};--border-strong:{border_strong};",
            "--text:{text};--text-muted:{muted};--text-faint:{faint};",
            "--accent:{accent};--accent-soft:{accent_soft};--on-accent:{on_accent};",
            "--ok:{ok};--ok-soft:{ok_soft};--danger:{danger};--danger-soft:{danger_soft};",
            "--warn:{warn};--warn-soft:{warn_soft};--focus:{focus};--scrim:{scrim};",
            "--shadow:{shadow};--shadow-lg:{shadow_lg};"
        ),
        bg = p.bg,
        surface = p.surface,
        surface2 = p.surface2,
        surface3 = p.surface3,
        nav_active = p.nav_active,
        seg_track = p.seg_track,
        seg_thumb = p.seg_thumb,
        border = p.border,
        border_soft = p.border_soft,
        border_strong = p.border_strong,
        text = p.text,
        muted = p.text_muted,
        faint = p.text_faint,
        accent = p.accent,
        accent_soft = p.accent_soft,
        on_accent = p.on_accent,
        ok = p.ok,
        ok_soft = p.ok_soft,
        danger = p.danger,
        danger_soft = p.danger_soft,
        warn = p.warn,
        warn_soft = p.warn_soft,
        focus = p.focus,
        scrim = p.scrim,
        shadow = p.shadow,
        shadow_lg = p.shadow_lg,
    )
}

/// 尺寸令牌。与颜色分开：切主题不重复输出，媒体查询里能整体覆盖。
fn metrics() -> String {
    format!(
        concat!(
            "--sidebar-w:{};--status-h:{};--row-h:{};--pad-x:{};--pad-y:{};",
            "--radius:{};--radius-card:{};"
        ),
        size::SIDEBAR_W,
        size::STATUS_H,
        size::ROW_H,
        size::PAD_X,
        size::PAD_Y,
        size::RADIUS,
        size::RADIUS_CARD,
    )
}

/// 完整样式表：两套主题的变量块 + 组件样式。启动时生成一次。
pub fn stylesheet() -> String {
    let light = palette(false);
    let dark = palette(true);
    let mut s = String::with_capacity(BASE_CSS.len() + 2048);
    // `color-scheme` 让 WebView 的原生控件（滚动条、选区、下拉箭头）跟随主题
    s.push_str(":root{color-scheme:");
    s.push_str(if light.dark { "dark" } else { "light" });
    s.push(';');
    s.push_str(&tokens(&light));
    s.push_str(&metrics());
    s.push_str("}\n.app[data-theme=\"dark\"]{color-scheme:");
    s.push_str(if dark.dark { "dark" } else { "light" });
    s.push(';');
    s.push_str(&tokens(&dark));
    s.push_str("}\n");
    s.push_str(BASE_CSS);
    s
}

/// 组件样式。`--*` 变量已在上面的两个主题块里定义。
const BASE_CSS: &str = r#"
*,*::before,*::after{box-sizing:border-box}
html,body{margin:0;padding:0;height:100%;overflow:hidden;background:var(--bg)}
body{
  font-family:"Inter","Segoe UI Variable Text","Segoe UI","Microsoft YaHei UI","Microsoft YaHei",system-ui,-apple-system,"PingFang SC",sans-serif;
  font-size:13.5px;line-height:1.55;color:var(--text);
  -webkit-font-smoothing:antialiased;-moz-osx-font-smoothing:grayscale;
  font-feature-settings:"cv05" 1,"cv08" 1,"ss01" 1;
  user-select:none;-webkit-user-select:none;cursor:default;
}
button,input,select,textarea{font-family:inherit;font-size:inherit;color:inherit}
:focus{outline:none}
:focus-visible{outline:2px solid var(--accent);outline-offset:1px;border-radius:4px}
::selection{background:var(--accent-soft);color:var(--text)}
.app .selectable{user-select:text;-webkit-user-select:text}
.app{
  height:100vh;display:flex;align-items:stretch;
  background:var(--bg);color:var(--text);
  --ease:cubic-bezier(.2,.7,.3,1);
}
/* ---------- 左侧导航：与画布同色，只靠 1px 分隔线切分 ---------- */
.sidebar{
  flex:0 0 var(--sidebar-w);width:var(--sidebar-w);min-height:0;
  display:flex;flex-direction:column;padding:14px 12px 12px;
  background:var(--bg);border-right:1px solid var(--border);
}
.side-brand{display:flex;align-items:center;gap:10px;height:44px;padding:0 8px;flex:0 0 auto}
.brand-mark{
  width:26px;height:26px;border-radius:7px;background:var(--accent);
  display:grid;place-items:center;flex:0 0 auto;box-shadow:var(--shadow);
}
.brand-mark svg{display:block}
.brand-text{min-width:0;display:flex;flex-direction:column}
.brand-name{font-size:13.5px;font-weight:600;letter-spacing:-.012em;line-height:1.3}
.brand-sub{font-size:11px;color:var(--text-faint);line-height:1.3;font-variant-numeric:tabular-nums}
.side-nav{display:flex;flex-direction:column;gap:2px;min-height:0;overflow-y:auto;overflow-x:hidden;padding-top:2px}
.nav-group{
  font-size:11px;color:var(--text-faint);letter-spacing:.06em;
  padding:16px 9px 6px;flex:0 0 auto;font-weight:500;
}
.nav-item{
  display:flex;align-items:center;gap:10px;width:100%;height:34px;padding:0 9px;
  border:0;border-radius:var(--radius);background:transparent;cursor:pointer;text-align:left;
  color:var(--text-muted);font-size:13.5px;white-space:nowrap;
  transition:background .12s var(--ease),color .12s var(--ease),box-shadow .12s var(--ease);
}
.nav-item svg{flex:0 0 auto;stroke:currentColor;opacity:.66;transition:opacity .12s var(--ease),color .12s var(--ease)}
.nav-item .label{min-width:0;overflow:hidden;text-overflow:ellipsis}
.nav-item:hover{background:var(--surface-2);color:var(--text)}
.nav-item:hover svg{opacity:.9}
/* 激活项：白色面板托起（深色下是 #191919），不用大面积色块 */
.nav-item.active{
  background:var(--nav-active);color:var(--text);font-weight:500;
  box-shadow:inset 0 0 0 1px var(--border),var(--shadow);
}
.nav-item.active svg{opacity:1;color:var(--accent)}
.side-foot{
  margin-top:auto;flex:0 0 auto;padding:12px 9px 2px;border-top:1px solid var(--border);
  display:flex;flex-direction:column;gap:4px;font-size:11.5px;color:var(--text-faint);
  font-variant-numeric:tabular-nums;line-height:1.45;
}
/* ---------- 右侧主区 ---------- */
.main{flex:1 1 auto;min-width:0;display:flex;flex-direction:column;min-height:0;background:var(--bg)}
.pagehead{
  flex:0 0 auto;display:flex;align-items:center;gap:12px;
  padding:22px var(--pad-x) 16px;
}
.pagehead .titles{min-width:0}
.page-title{margin:0;font-size:22px;font-weight:600;letter-spacing:-.018em;line-height:1.25}
.page-sub{font-size:12.5px;color:var(--text-muted);margin-top:6px;line-height:1.55}
.pagehead .actions{
  margin-left:auto;display:flex;align-items:center;gap:10px;
  flex-wrap:wrap;justify-content:flex-end;
}
.content{flex:1 1 auto;min-height:0;overflow-y:auto;overflow-x:hidden;padding:0 var(--pad-x) 20px}
.content-inner{max-width:1180px}
/* 状态胶囊：绿点 = 拦截生效；无描边、无底色，只有悬停才浮出浅底 */
.status-chip{
  display:inline-flex;align-items:center;gap:8px;height:30px;padding:0 10px;
  border:0;background:transparent;border-radius:var(--radius);cursor:pointer;
  color:var(--text-muted);font-size:12.5px;white-space:nowrap;
  transition:background .12s var(--ease),color .12s var(--ease);
}
.status-chip:hover{background:var(--surface-2);color:var(--text)}
.status-chip .dot{width:7px;height:7px;border-radius:50%;background:var(--ok);position:relative;flex:0 0 auto}
/* 运行中给一个像 Umami 「live」一样的呼吸圈；暂停时不闪 */
.status-chip .dot::after{
  content:"";position:absolute;inset:0;border-radius:50%;background:var(--ok);
  animation:pulse 2.4s var(--ease) infinite;
}
@keyframes pulse{0%{transform:scale(1);opacity:.55}70%{transform:scale(2.4);opacity:0}100%{opacity:0}}
.status-chip.paused .dot{background:var(--text-faint)}
.status-chip.paused .dot::after{display:none}
.status-chip.hot .dot{background:var(--warn)}
.status-chip.hot .dot::after{background:var(--warn)}
/* ---------- KPI 卡：标签 / 数值 / 副行 ---------- */
.stats{
  display:grid;grid-template-columns:repeat(auto-fit,minmax(158px,1fr));
  gap:14px;margin-bottom:14px;
}
.stat{
  position:relative;background:var(--surface);border:1px solid var(--border);
  border-radius:var(--radius-card);padding:15px 16px 14px;min-width:0;
  box-shadow:var(--shadow);
}
.stat .label{
  font-size:12.5px;color:var(--text-muted);
  white-space:nowrap;overflow:hidden;text-overflow:ellipsis;
}
.stat .value{
  font-size:27px;font-weight:600;letter-spacing:-.03em;line-height:1.15;margin-top:6px;
  font-variant-numeric:tabular-nums;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;
}
/* 副行始终存在：中性说明用 .note，带色调时用 .badge 胶囊 */
.stat .note{
  font-size:11.5px;line-height:1.5;margin-top:7px;color:var(--text-faint);
  white-space:nowrap;overflow:hidden;text-overflow:ellipsis;
}
.stat .badge{
  display:inline-flex;align-items:center;height:20px;padding:0 6px;border-radius:5px;
  font-size:11.5px;line-height:1;margin-top:7px;background:var(--surface-2);color:var(--text-muted);
  font-variant-numeric:tabular-nums;white-space:nowrap;max-width:100%;font-weight:500;
}
.stat .badge.ok{background:var(--ok-soft);color:var(--ok)}
.stat .badge.danger{background:var(--danger-soft);color:var(--danger)}
.stat .badge.warn{background:var(--warn-soft);color:var(--warn)}
.stat .badge.accent{background:var(--accent-soft);color:var(--accent)}
/* ---------- 卡片容器 ---------- */
.card{
  background:var(--surface);border:1px solid var(--border);border-radius:var(--radius-card);
  margin-bottom:14px;min-width:0;box-shadow:var(--shadow);
}
.card:last-child{margin-bottom:0}
.card-head{
  display:flex;align-items:center;gap:8px;flex-wrap:wrap;
  min-height:48px;padding:11px 16px;border-bottom:1px solid var(--border);
}
.card-title{font-size:14px;font-weight:600;letter-spacing:-.01em}
.card-count{
  font-size:11.5px;color:var(--text-muted);background:var(--surface-2);border-radius:5px;
  padding:1px 6px;line-height:17px;font-variant-numeric:tabular-nums;
}
.card-actions{margin-left:auto;display:flex;align-items:center;gap:8px;flex-wrap:wrap}
.card-body{padding:16px}
/* 表格铺满卡片：抵消 card-body 的内边距 */
.card-body>.table{margin:-16px -16px}
.card-body>.table:last-child{margin-bottom:-16px}
/* ---------- 按钮：30px 高、6px 圆角、只保留 1px 描边 ---------- */
.btn{
  display:inline-flex;align-items:center;justify-content:center;gap:6px;
  height:30px;padding:0 12px;border-radius:var(--radius);border:1px solid transparent;
  background:transparent;font-size:13px;font-weight:500;white-space:nowrap;cursor:pointer;
  transition:background .12s var(--ease),border-color .12s var(--ease),color .12s var(--ease),filter .12s var(--ease);
}
.btn svg{display:block;flex:0 0 auto}
/* 强调色落点之一：主按钮填充 */
.btn.primary{background:var(--accent);color:var(--on-accent);font-weight:500;box-shadow:var(--shadow)}
.btn.primary:hover:not(:disabled){filter:brightness(1.07)}
.btn.primary:active:not(:disabled){filter:brightness(.95)}
.btn.ghost{background:var(--surface);border-color:var(--border-strong);color:var(--text)}
.btn.ghost:hover:not(:disabled){background:var(--surface-2)}
.btn.ghost:active:not(:disabled){background:var(--surface-3)}
.btn.danger{background:var(--danger);color:#fff;box-shadow:var(--shadow)}
.btn.danger:hover:not(:disabled){filter:brightness(1.06)}
.btn.text{color:var(--text-muted);padding:0 8px;font-size:12.5px;height:26px;border-radius:5px;font-weight:500}
.btn.text:hover:not(:disabled){background:var(--surface-2);color:var(--text)}
.btn.text.accent{color:var(--accent)}
.btn.text.accent:hover:not(:disabled){background:var(--accent-soft)}
.btn.text.plain{color:var(--text-muted)}
.btn.text.dangerish{color:var(--danger)}
.btn.icon{
  width:24px;height:24px;padding:0;font-size:12.5px;line-height:1;
  color:var(--text-muted);border-radius:5px;flex:0 0 auto;
}
.btn.icon:hover:not(:disabled){background:var(--surface-2);color:var(--text)}
.btn.icon.tray{width:30px;height:30px;border:1px solid var(--border);background:var(--surface);box-shadow:var(--shadow)}
.btn.icon.tray:hover:not(:disabled){background:var(--surface-2);border-color:var(--border-strong)}
.btn.icon.tone-danger:hover:not(:disabled){color:var(--danger);background:var(--danger-soft)}
.btn.icon.del{margin-left:2px}
/* 行内「上移 / 下移」成对按钮 */
.order{display:flex;align-items:center;gap:1px}
.btn:disabled{opacity:.5;cursor:default;box-shadow:none}
/* ---------- 输入 ---------- */
.input{
  height:30px;padding:0 10px;border:1px solid var(--border-strong);border-radius:var(--radius);
  background:var(--surface);color:var(--text);font-size:13px;width:100%;
  transition:border-color .12s var(--ease),box-shadow .12s var(--ease);
}
.input:hover:not(:disabled){border-color:var(--text-faint)}
.input:focus{border-color:var(--accent);box-shadow:0 0 0 3px var(--focus);outline:none}
.input::placeholder{color:var(--text-faint)}
.input.flat{border-color:transparent;background:transparent;padding:0 8px;height:28px}
.input.flat:hover{border-color:var(--border-strong)}
.input.flat:focus{border-color:var(--accent);background:var(--surface);box-shadow:0 0 0 3px var(--focus)}
.input.search{
  padding-left:29px;background-repeat:no-repeat;background-position:10px center;background-size:13px 13px;
  background-image:url("data:image/svg+xml;charset=utf-8,%3Csvg xmlns='http://www.w3.org/2000/svg' width='13' height='13' viewBox='0 0 13 13' fill='none' stroke='%238d8d8d' stroke-width='1.4' stroke-linecap='round'%3E%3Ccircle cx='5.6' cy='5.6' r='3.9'/%3E%3Cpath d='M8.5 8.5 11.4 11.4'/%3E%3C/svg%3E");
}
select.input{
  appearance:none;-webkit-appearance:none;padding-right:26px;cursor:pointer;
  background-repeat:no-repeat;background-position:right 8px center;background-size:9px 9px;
  background-image:url("data:image/svg+xml;charset=utf-8,%3Csvg xmlns='http://www.w3.org/2000/svg' width='9' height='9' viewBox='0 0 9 9' fill='none' stroke='%238d8d8d' stroke-width='1.5' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpath d='M1.5 3.2 4.5 6.2 7.5 3.2'/%3E%3C/svg%3E");
}
/* ---------- 芯片 / 胶囊 / 开关 ---------- */
/* 关闭态：白底 + 1px 描边；开启态：浅强调底 + 强调字，不用实心色块 */
.chip{
  display:inline-flex;align-items:center;justify-content:center;height:26px;padding:0 10px;
  border:1px solid var(--border-strong);border-radius:var(--radius);background:var(--surface);
  color:var(--text-muted);font-size:12.5px;white-space:nowrap;cursor:pointer;
  transition:background .12s var(--ease),border-color .12s var(--ease),color .12s var(--ease);
}
.chip:hover{background:var(--surface-2);color:var(--text);border-color:var(--border-strong)}
.chip.on{background:var(--accent-soft);border-color:transparent;color:var(--accent);font-weight:500}
.chip.on:hover{background:var(--accent-soft);color:var(--accent)}
.chip.sm{height:22px;padding:0 8px;font-size:11.5px}
/* 分段控件：浅灰轨道 + 白色滑块（相邻选项只差一个 1px 内描边），
   与 30px 的输入框、按钮同高，用于互斥选项组（拦截/放行、筛选、主题） */
.seg{
  display:inline-flex;align-items:center;gap:2px;flex:0 0 auto;
  height:30px;padding:2px;border-radius:8px;background:var(--seg-track);
  box-shadow:inset 0 0 0 1px var(--border);
}
.seg>.chip{
  border:0;border-radius:6px;height:26px;background:transparent;padding:0 11px;
  color:var(--text-muted);font-size:12.5px;box-shadow:none;
}
.seg>.chip:hover{background:transparent;color:var(--text);border-color:transparent}
.seg>.chip.on,.seg>.chip.on:hover{
  background:var(--seg-thumb);color:var(--text);font-weight:500;
  box-shadow:inset 0 0 0 1px var(--border),var(--shadow);
}
/* 表格里的范围芯片再收一档，保证三枚塞进 152px 的列 */
.grid-rules .cell .chip{height:24px;padding:0 8px;font-size:12px}
.pill{
  display:inline-flex;align-items:center;height:21px;padding:0 7px;border-radius:5px;
  border:0;font-size:11.5px;line-height:1;font-weight:500;
  font-variant-numeric:tabular-nums;white-space:nowrap;
  background:var(--surface-2);color:var(--text-muted);
}
button.pill{cursor:pointer}
button.pill:hover{filter:brightness(.97)}
.pill.danger{background:var(--danger-soft);color:var(--danger)}
/* 长文本胶囊（例如更新失败原因）：允许换行，不再撑破卡片 */
.pill.wrap{white-space:normal;height:auto;min-height:21px;padding:3px 8px;line-height:1.5;max-width:100%;word-break:break-word}
.pill.ok{background:var(--ok-soft);color:var(--ok)}
.pill.accent{background:var(--accent-soft);color:var(--accent)}
.pill.warn{background:var(--warn-soft);color:var(--warn)}
.switch{
  position:relative;width:36px;height:20px;border-radius:10px;border:0;padding:0;
  background:var(--border-strong);cursor:pointer;flex:0 0 auto;
  transition:background .13s var(--ease);
}
.switch:hover{filter:brightness(.97)}
/* 强调色落点之一：开关 on */
.switch.on{background:var(--accent)}
.switch .knob{
  position:absolute;top:3px;left:3px;width:14px;height:14px;border-radius:50%;
  background:#fff;box-shadow:0 1px 2px rgba(16,24,40,.28);
  transition:transform .13s var(--ease);
}
.switch.on .knob{transform:translateX(16px)}
.switch-row{display:flex;align-items:flex-start;gap:12px;padding:10px 0}
/* 说明文字限宽保证一行不过长；开关统一贴到卡片右缘，各行对齐成一列 */
.switch-row .text{flex:1 1 auto;min-width:0;max-width:600px}
.switch-row .switch{margin-left:auto;margin-top:2px}
.switch-row .title{font-size:13.5px;font-weight:500;color:var(--text)}
.switch-row .desc{font-size:12.5px;color:var(--text-muted);margin-top:3px;line-height:1.65}
.hairline{height:1px;background:var(--border-soft);margin:2px 0}
/* ---------- 表格：表头浅灰细字，行间 1px 分隔，悬停只加浅底 ---------- */
.table{display:flex;flex-direction:column;position:relative}
.thead,.row{display:grid;align-items:center;gap:8px;padding:0 16px}
.thead{
  position:sticky;top:0;z-index:2;height:38px;
  background:var(--surface);border-bottom:1px solid var(--border);
  font-size:12px;color:var(--text-muted);letter-spacing:.01em;font-weight:500;
}
.thead .cell{display:flex;align-items:center}
.thead .cell.center{justify-content:center}
.row{
  position:relative;min-height:var(--row-h);padding-top:5px;padding-bottom:5px;
  border-bottom:1px solid var(--border-soft);
  transition:background .07s linear;
}
.row:last-child{border-bottom:0}
.row:hover{background:var(--surface-2)}
/* 命中 / 可疑行：左缘 2px 竖条，不用整行染色 */
.row.accent-danger::before,.row.accent-ok::before{
  content:"";position:absolute;left:0;top:9px;bottom:9px;width:2px;border-radius:2px;
}
.row.accent-danger::before{background:var(--danger)}
.row.accent-ok::before{background:var(--ok)}
.row:hover::before{top:7px;bottom:7px}
.cell{min-width:0;display:flex;align-items:center;gap:4px}
.cell .btn.text{padding:0 7px}
.cell .btn.text.accent{padding-right:9px}
.cell.center{justify-content:center}
.truncate{display:block;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.muted{color:var(--text-muted)}
.faint{color:var(--text-faint)}
.mono{font-family:"JetBrains Mono","Cascadia Mono",Consolas,ui-monospace,monospace;font-size:12px}
.num{font-variant-numeric:tabular-nums}
.grid-rules{grid-template-columns:36px minmax(0,1.6fr) 58px 152px minmax(96px,112px) 52px 28px}
.grid-logs{grid-template-columns:64px 52px 80px minmax(0,1.7fr) minmax(0,1fr) minmax(0,1.2fr) 40px 82px}
.grid-scan{grid-template-columns:minmax(0,1.5fr) minmax(0,1.1fr) minmax(0,1.2fr) 80px 42px 164px}
/* ---------- 空状态：图标 → 标题 12 / 标题 → 说明 6 / 说明 → 按钮 12 ---------- */
.empty{
  display:flex;flex-direction:column;align-items:center;justify-content:center;
  min-height:240px;padding:28px 16px;text-align:center;
}
.empty svg{stroke:var(--text-faint);margin-bottom:14px;flex:0 0 auto;opacity:.85}
.empty .t{font-size:13.5px;font-weight:500;color:var(--text)}
.empty .h{font-size:12.5px;color:var(--text-muted);margin-top:7px;line-height:1.65;max-width:420px}
.empty .btn{margin-top:14px}
/* ---------- 状态栏 ---------- */
.statusbar{
  flex:0 0 auto;height:var(--status-h);display:flex;align-items:center;gap:8px;
  padding:0 var(--pad-x);border-top:1px solid var(--border);background:var(--bg);
  font-size:11.5px;color:var(--text-muted);
}
.statusbar .msg{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.statusbar .msg.warn{color:var(--danger)}
.statusbar .right{margin-left:auto;display:flex;align-items:center;gap:8px;white-space:nowrap;font-size:11px}
.statusbar .sep{color:var(--border-strong)}
.statusbar .hits{color:var(--danger);font-weight:500}
.statusbar .hint{color:var(--text-faint)}
/* ---------- Toast ---------- */
.toast{
  position:fixed;left:50%;bottom:46px;transform:translateX(-50%);
  max-width:480px;padding:10px 15px;border-radius:var(--radius-card);
  background:var(--surface);border:1px solid var(--border);
  box-shadow:var(--shadow-lg);
  font-size:12.5px;color:var(--text);pointer-events:none;z-index:60;
  animation:toast 2.4s var(--ease) forwards;
}
@keyframes toast{
  0%{opacity:0;transform:translate(-50%,10px)}
  6%{opacity:1;transform:translate(-50%,0)}
  83%{opacity:1;transform:translate(-50%,0)}
  100%{opacity:0;transform:translate(-50%,-4px)}
}
/* ---------- 模态：截屏确认卡片 ---------- */
.scrim{position:fixed;inset:0;background:var(--scrim);z-index:40;backdrop-filter:blur(1.5px)}
.dialog{
  position:fixed;left:50%;top:50%;transform:translate(-50%,-52%);
  width:min(560px,calc(100vw - 40px));max-height:calc(100vh - 48px);overflow:auto;
  padding:20px;border-radius:10px;background:var(--surface);
  border:1px solid var(--border);box-shadow:var(--shadow-lg);
  z-index:41;animation:pop .13s var(--ease);
}
@keyframes pop{from{opacity:0;transform:translate(-50%,-50%) scale(.985)}to{opacity:1;transform:translate(-50%,-52%) scale(1)}}
.dialog-head{display:flex;align-items:center;gap:8px}
.dialog-title{font-size:16px;font-weight:600;letter-spacing:-.012em}
.dialog-head .btn.icon{margin-left:auto}
.dialog-sub{font-size:12.5px;color:var(--text-muted);margin-top:4px}
.preview{
  margin-top:14px;padding:6px;border:1px solid var(--border);border-radius:var(--radius);
  background:var(--bg);display:flex;align-items:center;justify-content:center;
  min-height:64px;max-height:232px;overflow:hidden;
}
.preview img{max-width:100%;max-height:220px;border-radius:4px;display:block}
.preview .none{font-size:12.5px;color:var(--text-faint);padding:18px 0}
.kv{display:grid;grid-template-columns:56px 1fr;gap:6px 10px;margin-top:14px;font-size:12.5px}
.kv .k{color:var(--text-faint)}
.kv .v{color:var(--text);min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.dialog-row{display:flex;align-items:center;gap:8px;margin-top:12px;font-size:12.5px;color:var(--text-muted)}
.rule-preview{margin-top:12px;font-size:12.5px;color:var(--accent);line-height:1.6}
.dialog-foot{display:flex;align-items:center;gap:8px;margin-top:18px}
.dialog-foot .hint{font-size:11.5px;color:var(--text-faint)}
.dialog-foot .acts{margin-left:auto;display:flex;align-items:center;gap:8px}
/* ---------- 设置页细节 ---------- */
.path{
  font-family:"JetBrains Mono","Cascadia Mono",Consolas,ui-monospace,monospace;font-size:12px;
  color:var(--text);word-break:break-all;line-height:1.6;max-width:470px;
}
.acc{margin-top:6px}
.acc summary{cursor:pointer;font-size:13px;color:var(--text);padding:5px 0;list-style-position:inside}
.acc summary::marker{color:var(--text-faint)}
.acc ul{margin:4px 0 8px;padding-left:18px}
.acc li{font-size:12.5px;color:var(--text-muted);line-height:1.8}
.slider{display:flex;align-items:center;gap:10px;flex-wrap:wrap;row-gap:4px;padding:2px 0 10px 2px}
.slider input[type=range]{width:184px;height:20px;accent-color:var(--accent);cursor:pointer;background:transparent}
.slider .lbl{font-size:12.5px;color:var(--text-muted);min-width:56px}
.slider .val{font-size:12.5px;color:var(--text);font-variant-numeric:tabular-nums;min-width:18px;text-align:right}
.slider .note{font-size:12px;color:var(--text-faint)}
/* 不可用：只降滑轨与标签，不用 opacity 一刀切，说明文字仍保持可读 */
.slider.disabled .lbl{color:var(--text-muted)}
.slider.disabled input[type=range]{accent-color:var(--border-strong);pointer-events:none}
.slider.disabled .val{color:var(--text-muted)}
.slider.disabled .note{color:var(--text-muted)}
/* ---------- 行内表单 ---------- */
.rowline{display:flex;align-items:center;gap:8px;flex-wrap:wrap;margin-bottom:8px}
.rowline.gap-sm{gap:4px}
.input.grow{flex:1 1 200px;width:auto;min-width:150px}
.spacer{flex:1 1 auto}
/* 右贴版位：换行后整行被它占满，内部按钮仍停在右端 */
.spacer.end{display:flex;justify-content:flex-end;min-width:0}
.hint{font-size:12px;color:var(--text-faint);line-height:1.7}
/* 下载进度：底槽 + 填充，total 未知时用一段匀速滑动的条 */
.updbar{position:relative;height:6px;border-radius:999px;background:var(--surface-3);overflow:hidden;margin:2px 0 10px}
.updbar>i{position:absolute;top:0;bottom:0;left:0;background:var(--accent);border-radius:999px;transition:width .2s linear}
/* ---------- 滚动条：Umami 式细轨，滑块留 3px 内缩 ---------- */
.content::-webkit-scrollbar,.dialog::-webkit-scrollbar,.side-nav::-webkit-scrollbar{width:10px;height:10px}
.content::-webkit-scrollbar-track,.dialog::-webkit-scrollbar-track,.side-nav::-webkit-scrollbar-track{background:transparent}
.content::-webkit-scrollbar-thumb,.dialog::-webkit-scrollbar-thumb,.side-nav::-webkit-scrollbar-thumb{
  background:var(--border-strong);border-radius:6px;border:3px solid transparent;background-clip:content-box;
}
.content::-webkit-scrollbar-thumb:hover,.dialog::-webkit-scrollbar-thumb:hover,.side-nav::-webkit-scrollbar-thumb:hover{
  background:var(--text-faint);background-clip:content-box;
}
/* ---------- 响应式 ---------- */
/* 侧边栏收成图标轨道 */
@media (max-width:880px){
  .app{--sidebar-w:60px}
  .sidebar{padding:14px 8px 12px}
  .brand-text,.nav-item .label,.nav-group,.side-foot{display:none}
  .side-brand{justify-content:center;padding:0}
  .nav-item{justify-content:center;padding:0}
  .nav-item.active{box-shadow:inset 0 0 0 1px var(--border)}
}
@media (max-width:900px){
  /* 扫描页去掉「类名」列：6 → 5 轨 */
  .grid-scan{grid-template-columns:minmax(0,1.6fr) minmax(0,1.2fr) 80px 42px 164px}
  .col-class{display:none !important}
}
@media (max-width:860px){
  /* 日志页去掉「类名」列：8 → 7 轨（类名只在扫描/日志上，900 的规则对两者同值） */
  .grid-logs{grid-template-columns:64px 52px 80px minmax(0,1.7fr) minmax(0,1.2fr) 40px 82px}
  .statusbar .hint{display:none}
}
@media (max-width:820px){
  .app{--pad-x:16px}
  .pagehead{padding-top:18px}
  .page-title{font-size:20px}
  .btn.icon.tray{display:none}
}
@media (max-width:760px){
  /* 再收掉扫描页「尺寸」列与页头副标题 */
  .grid-scan{grid-template-columns:minmax(0,1.6fr) minmax(0,1.2fr) 42px 156px}
  .col-size{display:none !important}
  .page-sub{display:none}
  .stats{grid-template-columns:repeat(auto-fit,minmax(132px,1fr));gap:10px}
  .stat{padding:13px 14px 12px}
  .stat .value{font-size:23px}
  .dialog{width:calc(100vw - 24px);padding:14px}
}
@media (max-width:680px){
  .grid-rules{grid-template-columns:36px minmax(0,1.6fr) 58px minmax(96px,112px) 52px 28px}
  .col-scope{display:none !important}
  .pagehead .status-chip{display:none}
}
@media (max-height:560px){
  .content{--pad-y:10px}
  .pagehead{padding:14px var(--pad-x) 10px}
}
@media (prefers-reduced-motion:reduce){
  *,*::before,*::after{animation-duration:.01ms !important;transition-duration:.01ms !important}
}
"#;
