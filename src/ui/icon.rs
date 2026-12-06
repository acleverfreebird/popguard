//! 程序图标：程序化生成 64×64 的「禁止符」图标（实色圆角底 + 白色圆环斜杠）。
//! 托盘、窗口标题栏、任务栏共用同一份像素数据；托盘在暂停时换用灰色底。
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

pub fn app_icon() -> IconImage {
    render(RUN)
}

pub fn paused_icon() -> IconImage {
    render(PAUSED)
}

fn render(bg: (u8, u8, u8)) -> IconImage {
    const S: u32 = 64;
    let c = S as f32 * 0.5;
    let half = S as f32 * 0.5 - 1.0; // 留 1px 透明边
    let corner = 14.0;
    let ring_r = 17.5;
    let band = 5.0;

    let mut rgba = Vec::with_capacity((S * S * 4) as usize);
    for y in 0..S {
        for x in 0..S {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;

            // 圆角方形 SDF
            let qx = (px - c).abs() - (half - corner);
            let qy = (py - c).abs() - (half - corner);
            let d_box = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            let a_bg = cov(d_box);

            // 圆环
            let dist = (px - c).hypot(py - c);
            let dr = dist - ring_r;
            let ring = cov(dr - band * 0.5) * cov(-dr - band * 0.5);

            // 斜杠：从左上到右下，限制在圆环外缘以内
            let db = ((px - c) - (py - c)).abs() / std::f32::consts::SQRT_2;
            let inside = cov(dist - (ring_r + band * 0.5 - 0.5));
            let bar = cov(db - band * 0.5) * inside;

            let m = ring.max(bar);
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
