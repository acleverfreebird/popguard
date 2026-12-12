//! 程序图标：程序化生成 64×64 的圆角图标，托盘、窗口标题栏、任务栏共用同一套像素数据。
//!
//! 三种图案：
//! - **品牌**：实色圆角底 + 白色圆环斜杠（禁止符），运行中蓝色、暂停时灰色
//! - **拦截开关**：暂停时画「播放」三角（点一下恢复），运行时画两条竖杠（点一下暂停）
//! - **设置**：两条滑杆 + 把手
//!
//! `IconImage` 是与 UI 框架无关的裸 RGBA 结构：Dioxus 侧只在启动后把它交给
//! Win32（WM_SETICON / Shell_NotifyIcon），不依赖任何渲染库的类型。

#[derive(Clone, Debug)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    /// RGBA8，行序自上而下
    pub rgba: Vec<u8>,
}

/// 有符号距离 → 覆盖率（1px 抗锯齿）
fn cov(d: f32) -> f32 {
    let t = (0.5 - d).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

const RUN: (u8, u8, u8) = (45, 108, 200); // 运行中：克制的蓝
const PAUSED: (u8, u8, u8) = (128, 134, 142); // 已暂停：灰
const SETTINGS: (u8, u8, u8) = (74, 80, 92); // 设置：中性石板灰

const S: u32 = 64;

pub fn app_icon() -> IconImage {
    render(RUN, forbid)
}

pub fn paused_icon() -> IconImage {
    render(PAUSED, forbid)
}

/// 拦截开关：运行中画「暂停」双竖杠，暂停时画「播放」三角
pub fn toggle_icon(paused: bool) -> IconImage {
    if paused {
        render(PAUSED, play)
    } else {
        render(RUN, pause_glyph)
    }
}

/// 设置：两条滑杆
pub fn tune_icon() -> IconImage {
    render(SETTINGS, tune)
}

// ---------- 图案（返回白色覆盖率） ----------

/// 圆环 + 斜杠（45°）
fn forbid(px: f32, py: f32) -> f32 {
    let c = S as f32 * 0.5;
    let ring_r = 17.5;
    let band = 5.0;
    let dist = (px - c).hypot(py - c);
    let dr = dist - ring_r;
    let ring = cov(dr - band * 0.5) * cov(-dr - band * 0.5);
    let db = ((px - c) - (py - c)).abs() / std::f32::consts::SQRT_2;
    let inside = cov(dist - (ring_r + band * 0.5 - 0.5));
    let bar = cov(db - band * 0.5) * inside;
    ring.max(bar)
}

/// 两条竖杠
fn pause_glyph(px: f32, py: f32) -> f32 {
    let c = S as f32 * 0.5;
    let d = rr(px, py, c - 7.0, c, 4.0, 13.0, 2.0).min(rr(px, py, c + 7.0, c, 4.0, 13.0, 2.0));
    cov(d)
}

/// 播放三角
fn play(px: f32, py: f32) -> f32 {
    let c = S as f32 * 0.5;
    tri(
        px,
        py,
        (c - 8.0, c - 13.0),
        (c - 8.0, c + 13.0),
        (c + 14.0, c),
    )
}

/// 两条滑杆 + 两个把手
fn tune(px: f32, py: f32) -> f32 {
    let c = S as f32 * 0.5;
    let bar1 = rr(px, py, c, c - 9.0, 16.0, 2.0, 2.0);
    let bar2 = rr(px, py, c, c + 9.0, 16.0, 2.0, 2.0);
    let knob1 = rr(px, py, c - 5.0, c - 9.0, 6.0, 6.0, 6.0);
    let knob2 = rr(px, py, c + 5.0, c + 9.0, 6.0, 6.0, 6.0);
    cov(bar1.min(bar2).min(knob1).min(knob2))
}

/// 圆角矩形的有符号距离
fn rr(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// 三角形的覆盖率：三条边的半平面距离取最紧的一条
fn tri(px: f32, py: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    fn edge(px: f32, py: f32, p: (f32, f32), q: (f32, f32)) -> f32 {
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let len = dx.hypot(dy).max(0.001);
        // 左侧为内部（顶点按顺时针给）
        -((px - p.0) * dy - (py - p.1) * dx) / len
    }
    let d = edge(px, py, a, b)
        .max(edge(px, py, b, c))
        .max(edge(px, py, c, a));
    cov(-d)
}

fn render(bg: (u8, u8, u8), glyph: fn(f32, f32) -> f32) -> IconImage {
    let c = S as f32 * 0.5;
    let half = S as f32 * 0.5 - 1.0; // 留 1px 透明边
    let corner = 14.0;

    let mut rgba = Vec::with_capacity((S * S * 4) as usize);
    for y in 0..S {
        for x in 0..S {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let d_box = rr(px, py, c, c, half, half, corner);
            let a_bg = cov(d_box);
            let m = glyph(px, py).clamp(0.0, 1.0);
            let ch = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * m) as u8;
            rgba.push(ch(bg.0, 255));
            rgba.push(ch(bg.1, 255));
            rgba.push(ch(bg.2, 255));
            rgba.push((a_bg * 255.0) as u8);
        }
    }

    IconImage {
        width: S,
        height: S,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> [(&'static str, IconImage); 5] {
        [
            ("icon_brand", app_icon()),
            ("icon_brand_paused", paused_icon()),
            ("icon_toggle_run", toggle_icon(false)),
            ("icon_toggle_paused", toggle_icon(true)),
            ("icon_tune", tune_icon()),
        ]
    }

    #[test]
    fn icons_are_well_formed() {
        for (name, img) in all() {
            assert_eq!(img.width, 64, "{name} 宽");
            assert_eq!(img.height, 64, "{name} 高");
            assert_eq!(img.rgba.len(), 64 * 64 * 4, "{name} 像素长度");
            // 四角必须透明，中间必须不透明：圆角与底色画对了
            let alpha = |x: usize, y: usize| img.rgba[(y * 64 + x) * 4 + 3];
            assert_eq!(alpha(0, 0), 0, "{name} 左上角应透明");
            assert_eq!(alpha(63, 63), 0, "{name} 右下角应透明");
            assert!(alpha(32, 32) > 200, "{name} 中心应不透明");
        }
    }

    /// 想肉眼看图标：`POPGUARD_ICON_DUMP=target/shots cargo test dump_icons -- --nocapture`
    #[test]
    fn dump_icons() {
        let Ok(dir) = std::env::var("POPGUARD_ICON_DUMP") else {
            return;
        };
        std::fs::create_dir_all(&dir).unwrap();
        for (name, img) in all() {
            let file = std::fs::File::create(format!("{dir}/{name}.png")).unwrap();
            let mut enc = png::Encoder::new(std::io::BufWriter::new(file), img.width, img.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&img.rgba).unwrap();
        }
    }
}
