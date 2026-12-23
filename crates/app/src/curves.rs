//! Dijagram vreme-struja u log-log razmeri.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use openetap_core::devices::Protection;

const T_MIN: f64 = 0.001;
const T_MAX: f64 = 10_000.0;

pub struct Curve {
    pub name: String,
    pub protection: Protection,
    /// Najveća struja kvara koju uređaj vidi, A.
    pub ik_max_a: f64,
    /// k²·S² kabla, A²s; nula ako nije poznato.
    pub cable: f64,
}

/// Struja i trajanje zaleta motora.
pub struct StartPoint {
    pub name: String,
    pub in_a: f64,
    pub start_a: f64,
    pub time_s: f64,
}

pub struct Chart {
    pub curves: Vec<Curve>,
    pub starts: Vec<StartPoint>,
}

pub fn colors(cx: &App) -> [Hsla; 5] {
    let t = cx.theme();
    [t.blue, t.red, t.green, t.magenta, t.cyan]
}

pub fn paint(chart: &Chart, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let theme = cx.theme();
    let (border, muted, foreground) = (theme.border, theme.muted_foreground, theme.foreground);
    let colors = colors(cx);
    let low = chart.curves.iter().map(|c| c.protection.ir_a).fold(f64::INFINITY, f64::min);
    let high = chart.curves.iter().map(|c| c.ik_max_a).fold(0.0, f64::max);
    if !low.is_finite() {
        return;
    }
    let (i_min, i_max) = (10f64.powf(low.log10().floor()), 10f64.powf(high.log10().ceil()));
    let (left, bottom) = (f32::from(bounds.left()) + 56.0, f32::from(bounds.bottom()) - 34.0);
    let (right, top) = (f32::from(bounds.right()) - 16.0, f32::from(bounds.top()) + 10.0);
    let at = |i: f64, t: f64| {
        let x = (i / i_min).ln() / (i_max / i_min).ln();
        let y = (t / T_MIN).ln() / (T_MAX / T_MIN).ln();
        point(px(left + (right - left) * x as f32), px(bottom - (bottom - top) * y as f32))
    };
    let line = |window: &mut Window,
                points: &[gpui_kit::Point<Pixels>],
                width: f32,
                color: Hsla,
                dashed: bool| {
        if points.len() < 2 {
            return;
        }
        let mut path = PathBuilder::stroke(px(width));
        if dashed {
            path = path.dash_array(&[px(5.0), px(4.0)]);
        }
        path.move_to(points[0]);
        points[1..].iter().for_each(|&p| path.line_to(p));
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };

    // Mreža po dekadama, sa brojevima na osama.
    let decades = |from: f64, to: f64| {
        let (a, b) = (from.log10().round() as i32, to.log10().round() as i32);
        (a..=b).map(|e| 10f64.powi(e))
    };
    for i in decades(i_min, i_max) {
        for k in 1..10 {
            let i = i * k as f64;
            if i <= i_max * 1.001 {
                let color = if k == 1 { border } else { border.opacity(0.4) };
                line(window, &[at(i, T_MIN), at(i, T_MAX)], 1.0, color, false);
            }
        }
        let text = if i >= 1000.0 { format!("{} kA", i / 1000.0) } else { format!("{i} A") };
        label(&text, at(i, T_MIN) + point(px(0.0), px(6.0)), TextAlign::Center, muted, window, cx);
    }
    for t in decades(T_MIN, T_MAX) {
        line(window, &[at(i_min, t), at(i_max, t)], 1.0, border, false);
        let text = format!("{t} s").replace('.', ",");
        label(&text, at(i_min, t) - point(px(6.0), px(7.0)), TextAlign::Right, muted, window, cx);
    }

    for (n, c) in chart.curves.iter().enumerate() {
        let color = colors[n % colors.len()];
        let steps = 700;
        let mut fast = vec![];
        let mut slow = vec![];
        for k in 0..=steps {
            let i = i_min * (c.ik_max_a / i_min).powf(k as f64 / steps as f64);
            let (min, max) = c.protection.times(i);
            if min <= T_MAX {
                fast.push(at(i, min));
            }
            if max <= T_MAX {
                slow.push(at(i, max));
            }
        }
        // Pojas tolerancije je između najbržeg i najsporijeg delovanja.
        if fast.len() > 1 && slow.len() > 1 {
            let mut band = PathBuilder::fill();
            band.move_to(fast[0]);
            fast[1..].iter().chain(slow.iter().rev()).for_each(|&p| band.line_to(p));
            band.close();
            if let Ok(band) = band.build() {
                window.paint_path(band, color.opacity(0.15));
            }
        }
        line(window, &fast, 1.5, color, false);
        line(window, &slow, 1.5, color, false);
        // Do te energije kabl izdrži: t = k²S²/I², a pravilo važi do 5 s.
        if c.cable > 0.0 {
            let from = (c.cable / 5.0).sqrt().max(i_min);
            let to = (c.cable / T_MIN).sqrt().min(i_max);
            if from < to {
                let ends = [from, to].map(|i| at(i, c.cable / (i * i)));
                line(window, &ends, 1.5, color, true);
            }
        }
    }
    for s in &chart.starts {
        let points = [
            at(s.start_a.max(i_min), T_MIN),
            at(s.start_a.max(i_min), s.time_s),
            at(s.in_a.max(i_min), s.time_s),
            at(s.in_a.max(i_min), T_MAX),
        ];
        line(window, &points, 1.5, foreground, true);
        let p = points[2] + point(px(4.0), px(-16.0));
        label(&s.name, p, TextAlign::Left, foreground, window, cx);
    }
}

fn label(
    text: &str,
    mut at: gpui_kit::Point<Pixels>,
    align: TextAlign,
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let run = TextRun {
        len: text.len(),
        font: window.text_style().font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(text.to_string().into(), px(11.0), &[run], None);
    match align {
        TextAlign::Center => at.x -= line.width() / 2.0,
        TextAlign::Right => at.x -= line.width(),
        _ => {}
    }
    line.paint(at, px(14.0), TextAlign::Left, None, window, cx).ok();
}
