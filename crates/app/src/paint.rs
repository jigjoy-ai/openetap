//! Crtanje šeme na GPUI platnu.

use crate::geometry::{self, Point, Viewport};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use openetap_core::{Element, Id, Kind, Network};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq)]
pub enum Severity {
    Normal,
    Warning,
    Danger,
}

/// Rezultat ispisan uz element.
pub struct Overlay {
    pub lines: Vec<String>,
    pub severity: Severity,
    /// Smer aktivne snage kroz vod: pozitivno od početka ka kraju.
    pub flow: Option<f64>,
}

/// Sve što je potrebno za jedan kadar.
pub struct Scene {
    pub net: Network,
    pub view: Viewport,
    pub selection: Option<Id>,
    pub overlays: HashMap<Id, Overlay>,
    pub unsupplied: HashSet<Id>,
    /// Sabirnica od koje se upravo povlači grana, i položaj miša.
    pub pending: Option<(Id, Point)>,
    pub hovered: Option<Id>,
}

struct Painter<'a> {
    window: &'a mut Window,
    cx: &'a mut App,
    origin: gpui_kit::Point<Pixels>,
    view: Viewport,
}

impl Painter<'_> {
    fn at(&self, p: Point) -> gpui_kit::Point<Pixels> {
        let p = self.view.to_screen(p);
        point(self.origin.x + px(p.0), self.origin.y + px(p.1))
    }

    fn width(&self, w: f32) -> Pixels {
        px((w * self.view.zoom).max(1.0))
    }

    fn polyline(&mut self, points: &[Point], width: f32, color: Hsla, dashed: bool) {
        let mut path = PathBuilder::stroke(self.width(width));
        if dashed {
            path = path.dash_array(&[px(6.0), px(4.0)]);
        }
        for (i, &p) in points.iter().enumerate() {
            let p = self.at(p);
            if i == 0 { path.move_to(p) } else { path.line_to(p) }
        }
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn polygon(&mut self, points: &[Point], color: Hsla) {
        let points: Vec<_> = points.iter().map(|&p| self.at(p)).collect();
        let mut path = PathBuilder::fill();
        path.add_polygon(&points, true);
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn rect(&mut self, c: Point, half: Point, radius: f32, fill: Hsla, border: Option<Hsla>) {
        let (a, b) = (self.at((c.0 - half.0, c.1 - half.1)), self.at((c.0 + half.0, c.1 + half.1)));
        let border_width = if border.is_some() { self.width(1.6) } else { px(0.0) };
        self.window.paint_quad(quad(
            Bounds::from_corners(a, b),
            px(radius * self.view.zoom),
            fill,
            border_width,
            border.unwrap_or(fill),
            BorderStyle::default(),
        ));
    }

    fn circle(&mut self, c: Point, r: f32, fill: Hsla, border: Hsla) {
        self.rect(c, (r, r), r, fill, Some(border));
    }

    /// Tekst vertikalno centriran na `p`; `align` kaže koji mu je rub na `p.x`.
    fn text(&mut self, text: &str, p: Point, size: f32, color: Hsla, align: TextAlign) {
        let size = px((size * self.view.zoom).clamp(1.0, size * 1.6));
        let run = TextRun {
            len: text.len(),
            font: self.window.text_style().font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line =
            self.window.text_system().shape_line(text.to_string().into(), size, &[run], None);
        let mut at = self.at(p);
        let height = size * 1.3;
        at.y -= height / 2.0;
        match align {
            TextAlign::Center => at.x -= line.width() / 2.0,
            TextAlign::Right => at.x -= line.width(),
            _ => {}
        }
        line.paint(at, height, TextAlign::Left, None, self.window, self.cx).ok();
    }
}

pub fn paint(scene: &Scene, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let theme = cx.theme();
    let (background, foreground, muted, accent) =
        (theme.background, theme.foreground, theme.muted_foreground, theme.blue);
    let (warning, danger) = (theme.warning, theme.danger);
    let grid = theme.border.opacity(0.7);
    let net = &scene.net;
    let mut p = Painter { window, cx, origin: bounds.origin, view: scene.view };

    paint_grid(&mut p, bounds, grid);

    let color_of = |e: &Element| {
        let dead = e.kind.buses().iter().any(|b| scene.unsupplied.contains(b))
            || scene.unsupplied.contains(&e.id);
        if scene.selection == Some(e.id) {
            accent
        } else if !net.is_active(e) || dead {
            muted.opacity(0.6)
        } else {
            match scene.overlays.get(&e.id).map(|o| o.severity) {
                Some(Severity::Danger) => danger,
                Some(Severity::Warning) => warning,
                _ => foreground,
            }
        }
    };

    for e in &net.elements {
        if scene.hovered == Some(e.id) || scene.selection == Some(e.id) {
            let glow = accent.opacity(0.15);
            if matches!(e.kind, Kind::Line { .. }) {
                for r in geometry::routes(net, e) {
                    p.polyline(&r, 10.0, glow, false);
                }
            } else {
                let half = geometry::half_size(e);
                p.rect((e.x, e.y), (half.0 + 6.0, half.1 + 6.0), 6.0, glow, None);
            }
        }
    }
    for e in &net.elements {
        let width = if matches!(e.kind, Kind::Line { .. }) { 2.0 } else { 1.4 };
        for r in geometry::routes(net, e) {
            p.polyline(&r, width, color_of(e), !e.in_service);
        }
    }
    if let Some((from, mouse)) = scene.pending
        && let Some(bus) = net.get(from)
    {
        p.polyline(&[(bus.x, bus.y), mouse], 1.5, accent, true);
    }
    for e in &net.elements {
        let color =
            if scene.pending.is_some_and(|(id, _)| id == e.id) { accent } else { color_of(e) };
        let up = geometry::faces_up(net, e);
        symbol(&mut p, &e.kind, (e.x, e.y), up, color, background);
    }
    if scene.view.zoom > 0.35 {
        for e in &net.elements {
            labels(&mut p, scene, e, color_of(e), foreground, muted);
        }
    }
}

fn paint_grid(p: &mut Painter, bounds: Bounds<Pixels>, color: Hsla) {
    let step = geometry::GRID * if p.view.zoom < 0.7 { 10.0 } else { 5.0 };
    let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let (from, to) = (p.view.to_world((0.0, 0.0)), p.view.to_world(size));
    let mut x = (from.0 / step).ceil() * step;
    while x < to.0 {
        let mut y = (from.1 / step).ceil() * step;
        while y < to.1 {
            let at = p.at((x, y));
            p.window.paint_quad(fill(Bounds::centered_at(at, size_of(1.5)), color));
            y += step;
        }
        x += step;
    }
}

fn size_of(s: f32) -> Size<Pixels> {
    size(px(s), px(s))
}

/// Simbol elementa. `up` znači da mu je priključak gore.
fn symbol(p: &mut Painter, kind: &Kind, (x, y): Point, up: bool, color: Hsla, background: Hsla) {
    let down = if up { 1.0 } else { -1.0 };
    match kind {
        Kind::Bus { .. } => {
            let Kind::Bus { width, .. } = kind else { return };
            p.rect((x, y), (width / 2.0, 3.0), 1.5, color, None);
        }
        Kind::Grid { .. } => {
            p.rect((x, y), (14.0, 14.0), 0.0, background, Some(color));
            for d in [-13.0, 0.0, 13.0] {
                let (a, b) = ((-13.0_f32).max(-13.0 + d), 13.0_f32.min(13.0 + d));
                p.polyline(&[(x + a, y + a - d), (x + b, y + b - d)], 1.0, color, false);
                p.polyline(&[(x + a, y - a + d), (x + b, y - b + d)], 1.0, color, false);
            }
        }
        Kind::Generator { .. } => {
            p.circle((x, y), 14.0, background, color);
            p.text("G", (x, y - 3.0), 12.0, color, TextAlign::Center);
            let wave: Vec<Point> = (0..=12)
                .map(|i| {
                    let t = i as f32 / 12.0;
                    (x - 6.0 + 12.0 * t, y + 7.0 - 2.0 * (t * std::f32::consts::TAU).sin())
                })
                .collect();
            p.polyline(&wave, 1.2, color, false);
        }
        Kind::Motor { .. } => {
            p.circle((x, y), 14.0, background, color);
            p.text("M", (x, y), 13.0, color, TextAlign::Center);
        }
        Kind::Load { .. } => {
            p.polyline(&[(x, y - 14.0 * down), (x, y)], 1.4, color, false);
            p.polygon(
                &[(x - 8.0, y - 2.0 * down), (x + 8.0, y - 2.0 * down), (x, y + 14.0 * down)],
                color,
            );
        }
        Kind::Capacitor { .. } => {
            p.polyline(&[(x, y - 14.0 * down), (x, y - 3.0 * down)], 1.4, color, false);
            p.polyline(
                &[(x - 11.0, y - 3.0 * down), (x + 11.0, y - 3.0 * down)],
                2.4,
                color,
                false,
            );
            p.polyline(
                &[(x - 11.0, y + 3.0 * down), (x + 11.0, y + 3.0 * down)],
                2.4,
                color,
                false,
            );
            p.polyline(&[(x, y + 3.0 * down), (x, y + 10.0 * down)], 1.4, color, false);
            p.polyline(
                &[(x - 8.0, y + 10.0 * down), (x + 8.0, y + 10.0 * down)],
                1.4,
                color,
                false,
            );
            p.polyline(
                &[(x - 4.0, y + 13.5 * down), (x + 4.0, y + 13.5 * down)],
                1.4,
                color,
                false,
            );
        }
        Kind::Transformer { .. } => {
            let none = background.opacity(0.0);
            p.circle((x, y - 8.0), 14.0, background, color);
            p.circle((x, y + 8.0), 14.0, background, color);
            // Gornji krug se vidi kroz donji.
            p.circle((x, y - 8.0), 14.0, none, color);
        }
        Kind::Line { .. } => {}
    }
}

fn labels(p: &mut Painter, scene: &Scene, e: &Element, color: Hsla, foreground: Hsla, muted: Hsla) {
    const LINE: f32 = 13.0;
    use TextAlign::{Left, Right};
    let half = geometry::half_size(e);
    let overlay = scene.overlays.get(&e.id);
    let results = overlay.map_or(&[][..], |o| &o.lines);
    let centered = |y: f32, count: usize| y - count.saturating_sub(1) as f32 * LINE / 2.0;

    // Položaj prvog reda, poravnanje, i ime ako ide u isti blok sa rezultatima.
    let (x, mut y, align, name) = match e.kind {
        // Ime levo od sabirnice, rezultati desno: iznad i ispod nje su priključci.
        Kind::Bus { vn_kv, .. } => {
            let left = e.x - half.0 - 8.0;
            let vn = openetap_core::model::nominal_voltage(vn_kv);
            p.text(&e.name, (left, e.y - LINE / 2.0), 11.0, foreground, Right);
            p.text(&vn, (left, e.y + LINE / 2.0), 10.5, muted, Right);
            (e.x + half.0 + 8.0, centered(e.y, results.len()), Left, None)
        }
        Kind::Line { .. } => {
            let routes = geometry::routes(&scene.net, e);
            let Some(route) = routes.first() else { return };
            let (middle, dir) = geometry::line_middle(route);
            if let Some(flow) = overlay.and_then(|o| o.flow).filter(|f| f.abs() > 1e-6) {
                let s = flow.signum() as f32 * 7.0;
                let (dx, dy) = (dir.0 * s, dir.1 * s);
                p.polygon(
                    &[
                        (middle.0 + dx, middle.1 + dy),
                        (middle.0 - dx - dy, middle.1 - dy + dx),
                        (middle.0 - dx + dy, middle.1 - dy - dx),
                    ],
                    color,
                );
            }
            // Ispod vodoravne deonice, a pored uspravne.
            if dir.0.abs() > dir.1.abs() {
                (middle.0 - 20.0, middle.1 + 15.0, Left, Some(&e.name))
            } else {
                (middle.0 + 12.0, centered(middle.1, results.len() + 1), Left, Some(&e.name))
            }
        }
        _ => {
            let y = centered(e.y, results.len() + 1);
            // Na levoj polovini sabirnice natpis ide ulevo, da ne pređe preko suseda.
            if geometry::label_on_left(&scene.net, e) {
                (e.x - half.0 - 7.0, y, Right, Some(&e.name))
            } else {
                (e.x + half.0 + 7.0, y, Left, Some(&e.name))
            }
        }
    };
    if let Some(name) = name {
        p.text(name, (x, y), 11.0, foreground, align);
        y += LINE;
    }
    let result_color = match overlay.map(|o| o.severity) {
        Some(Severity::Normal) | None => muted,
        _ => color,
    };
    for line in results {
        p.text(line, (x, y), 10.5, result_color, align);
        y += LINE;
    }
}

/// Mali simbol za dugme u paleti.
pub fn icon(kind: Option<Kind>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let (color, background) = (cx.theme().foreground, cx.theme().background);
            let half = (f32::from(bounds.size.width) / 2.0, f32::from(bounds.size.height) / 2.0);
            let zoom = if matches!(kind, Some(Kind::Transformer { .. })) { 0.4 } else { 0.6 };
            let view = Viewport { pan: half, zoom };
            let mut p = Painter { window, cx, origin: bounds.origin, view };
            match &kind {
                Some(Kind::Line { .. }) => {
                    p.polyline(&[(-13.0, 11.0), (13.0, -11.0)], 2.5, color, false)
                }
                Some(kind) => symbol(&mut p, kind, (0.0, 0.0), true, color, background),
                None => p.polygon(&[(-7.0, -13.0), (10.0, 3.0), (1.0, 4.0), (-7.0, 11.0)], color),
            }
        },
    )
    .size(px(20.0))
    .flex_none()
}
