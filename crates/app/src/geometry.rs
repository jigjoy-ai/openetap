//! Geometrija šeme u svetskim koordinatama: trase, pogađanje mišem, položaji.
//! Ovde nema GPUI tipova, pa se sve testira bez prozora.

use openetap_core::{Element, Id, Kind, Network};

pub type Point = (f32, f32);

pub const GRID: f32 = 10.0;
const BUS_INSET: f32 = 8.0;
const BUS_HALF_HEIGHT: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// Položaj svetskog koordinatnog početka na platnu, u pikselima.
    pub pan: Point,
    pub zoom: f32,
}

impl Viewport {
    pub const MIN_ZOOM: f32 = 0.2;
    pub const MAX_ZOOM: f32 = 4.0;

    pub fn to_screen(self, p: Point) -> Point {
        (p.0 * self.zoom + self.pan.0, p.1 * self.zoom + self.pan.1)
    }

    pub fn to_world(self, p: Point) -> Point {
        ((p.0 - self.pan.0) / self.zoom, (p.1 - self.pan.1) / self.zoom)
    }

    /// Zumira tako da tačka pod mišem ostane na mestu.
    pub fn zoom_at(&mut self, screen: Point, factor: f32) {
        let anchor = self.to_world(screen);
        self.zoom = (self.zoom * factor).clamp(Self::MIN_ZOOM, Self::MAX_ZOOM);
        self.pan = (screen.0 - anchor.0 * self.zoom, screen.1 - anchor.1 * self.zoom);
    }

    /// Cela mreža na platnu date veličine.
    pub fn fit(net: &Network, size: Point) -> Self {
        let mut min = (f32::MAX, f32::MAX);
        let mut max = (f32::MIN, f32::MIN);
        for e in &net.elements {
            let half = half_size(e);
            min = (min.0.min(e.x - half.0), min.1.min(e.y - half.1));
            max = (max.0.max(e.x + half.0), max.1.max(e.y + half.1));
        }
        if min.0 > max.0 {
            return Self { pan: (size.0 / 2.0, size.1 / 2.0), zoom: 1.0 };
        }
        // Prostor za natpise oko krajnjih elemenata.
        let margin = (130.0, 40.0);
        let zoom = (size.0 / (max.0 - min.0 + 2.0 * margin.0))
            .min(size.1 / (max.1 - min.1 + 2.0 * margin.1))
            .clamp(Self::MIN_ZOOM, 1.5);
        let center = ((min.0 + max.0) / 2.0, (min.1 + max.1) / 2.0);
        Self { pan: (size.0 / 2.0 - center.0 * zoom, size.1 / 2.0 - center.1 * zoom), zoom }
    }
}

pub fn snap(p: Point) -> Point {
    ((p.0 / GRID).round() * GRID, (p.1 / GRID).round() * GRID)
}

/// Polovina gabarita simbola.
pub fn half_size(e: &Element) -> Point {
    match e.kind {
        Kind::Bus { width, .. } => (width / 2.0, BUS_HALF_HEIGHT),
        Kind::Transformer { .. } => (14.0, 22.0),
        Kind::Line { .. } => (0.0, 0.0),
        _ => (14.0, 14.0),
    }
}

/// Tačka na sabirnici najbliža zadatom x.
fn attach(bus: &Element, x: f32) -> f32 {
    let half = (half_size(bus).0 - BUS_INSET).max(0.0);
    x.clamp(bus.x - half, bus.x + half)
}

/// Pravougaona trasa od priključka simbola do sabirnice.
fn lead(x: f32, port: f32, outward: f32, bus: &Element) -> Vec<Point> {
    let ax = attach(bus, x);
    if ax == x {
        return vec![(x, port), (x, bus.y)];
    }
    // Ako je sabirnica sa suprotne strane simbola, prvo se odmakne od njega.
    let toward = (bus.y - port) * outward > 0.0;
    let mid = if toward { (port + bus.y) / 2.0 } else { port + 14.0 * outward };
    vec![(x, port), (x, mid), (ax, mid), (ax, bus.y)]
}

/// Izlomljene linije koje povezuju element sa njegovim sabirnicama. Vod ima
/// jednu, od početka do kraja; transformator dve, prvo VN pa NN.
pub fn routes(net: &Network, e: &Element) -> Vec<Vec<Point>> {
    let buses: Vec<&Element> = e.kind.buses().iter().filter_map(|&b| net.get(b)).collect();
    match (&e.kind, &buses[..]) {
        (Kind::Line { .. }, [a, b]) => {
            let (ax, bx) = (attach(a, e.x), attach(b, e.x));
            vec![vec![(ax, a.y), (ax, e.y), (bx, e.y), (bx, b.y)]]
        }
        (Kind::Transformer { .. }, [hv, lv]) => {
            let hv_side = if hv_on_top(net, e) { -1.0 } else { 1.0 };
            let half = half_size(e).1;
            vec![
                lead(e.x, e.y + hv_side * half, hv_side, hv),
                lead(e.x, e.y - hv_side * half, -hv_side, lv),
            ]
        }
        (_, [bus]) => {
            let side = if faces_up(net, e) { -1.0 } else { 1.0 };
            vec![lead(e.x, e.y + side * half_size(e).1, side, bus)]
        }
        _ => vec![],
    }
}

pub fn hv_on_top(net: &Network, e: &Element) -> bool {
    match e.kind.buses()[..] {
        [hv, lv] => match (net.get(hv), net.get(lv)) {
            (Some(hv), Some(lv)) => hv.y <= lv.y,
            _ => true,
        },
        _ => true,
    }
}

/// Simbol je priključkom okrenut nagore, tj. visi ispod sabirnice.
pub fn faces_up(net: &Network, e: &Element) -> bool {
    e.kind.buses().first().and_then(|&b| net.get(b)).is_none_or(|b| b.y <= e.y)
}

/// Element visi o levoj polovini svoje sabirnice.
pub fn label_on_left(net: &Network, e: &Element) -> bool {
    match e.kind.buses()[..] {
        [bus] => net.get(bus).is_some_and(|b| e.x < b.x),
        _ => false,
    }
}

/// Sredina najduže deonice voda i jedinični smer od početka ka kraju.
pub fn line_middle(route: &[Point]) -> (Point, Point) {
    let length = |s: &[Point]| (s[1].0 - s[0].0).abs() + (s[1].1 - s[0].1).abs();
    let Some(s) = route.windows(2).max_by(|a, b| length(a).total_cmp(&length(b))) else {
        return ((0.0, 0.0), (1.0, 0.0));
    };
    let len = length(s).max(f32::EPSILON);
    (
        ((s[0].0 + s[1].0) / 2.0, (s[0].1 + s[1].1) / 2.0),
        ((s[1].0 - s[0].0) / len, (s[1].1 - s[0].1) / len),
    )
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

fn in_box(p: Point, e: &Element, pad: f32) -> bool {
    let half = half_size(e);
    (p.0 - e.x).abs() <= half.0 + pad && (p.1 - e.y).abs() <= half.1 + pad
}

pub fn hit_bus(net: &Network, p: Point, tolerance: f32) -> Option<Id> {
    net.elements
        .iter()
        .rev()
        .find(|e| matches!(e.kind, Kind::Bus { .. }) && in_box(p, e, tolerance))
        .map(|e| e.id)
}

/// Element pod tačkom: simboli pre sabirnica, sabirnice pre vodova.
pub fn hit(net: &Network, p: Point, tolerance: f32) -> Option<Id> {
    let symbol = net.elements.iter().rev().find(|e| {
        !matches!(e.kind, Kind::Bus { .. } | Kind::Line { .. }) && in_box(p, e, tolerance / 2.0)
    });
    symbol.map(|e| e.id).or_else(|| hit_bus(net, p, tolerance)).or_else(|| {
        net.elements
            .iter()
            .rev()
            .filter(|e| matches!(e.kind, Kind::Line { .. }))
            .find(|e| {
                routes(net, e)
                    .iter()
                    .any(|r| r.windows(2).any(|s| distance_to_segment(p, s[0], s[1]) <= tolerance))
            })
            .map(|e| e.id)
    })
}

/// Pomera element. Uz sabirnicu idu priključeni elementi, a grane za pola
/// puta, pa šema zadržava oblik.
pub fn move_by(net: &mut Network, id: Id, (dx, dy): Point) {
    let is_bus = net.get(id).is_some_and(|e| matches!(e.kind, Kind::Bus { .. }));
    for e in &mut net.elements {
        let share = match e.kind.buses()[..] {
            _ if e.id == id => 1.0,
            [bus] if is_bus && bus == id => 1.0,
            [a, b] if is_bus && (a == id || b == id) => 0.5,
            _ => continue,
        };
        e.x += dx * share;
        e.y += dy * share;
    }
}

/// Mesto za nov element na jednoj sabirnici: izvori iznad, ostalo ispod.
pub fn place_on_bus(net: &Network, bus: Id, x: f32, above: bool) -> Point {
    let Some(b) = net.get(bus) else { return (x, 0.0) };
    let y = b.y + if above { -80.0 } else { 80.0 };
    free_spot(net, (snap((attach(b, x), 0.0)).0, y), 60.0)
}

/// Mesto za novu granu između dve sabirnice.
pub fn place_between(net: &Network, a: Id, b: Id) -> Point {
    let (Some(a), Some(b)) = (net.get(a), net.get(b)) else { return (0.0, 0.0) };
    let (ha, hb) = (half_size(a).0, half_size(b).0);
    let (left, right) = ((a.x - ha).max(b.x - hb), (a.x + ha).min(b.x + hb));
    // Kad se sabirnice ne preklapaju, grana ide ispod one bliže sredini.
    let x = if left < right { (left + right) / 2.0 } else { (a.x + b.x) / 2.0 };
    let y = if (a.y - b.y).abs() < 60.0 { a.y.max(b.y) + 80.0 } else { (a.y + b.y) / 2.0 };
    free_spot(net, snap((x, y)), 60.0)
}

fn free_spot(net: &Network, start: Point, step: f32) -> Point {
    let taken = |p: Point| {
        net.elements.iter().any(|e| {
            !matches!(e.kind, Kind::Bus { .. })
                && (e.x - p.0).abs() < step
                && (e.y - p.1).abs() < step
        })
    };
    // Naizmenično desno i levo od polazne tačke.
    (0..20)
        .map(|i| {
            let side = if i % 2 == 1 { 1.0 } else { -1.0 };
            (start.0 + side * ((i + 1) / 2) as f32 * step, start.1)
        })
        .find(|&p| !taken(p))
        .unwrap_or(start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openetap_core::catalog::{catalog, defaults};

    #[test]
    fn zoom_keeps_point_under_cursor() {
        let mut v = Viewport { pan: (30.0, -10.0), zoom: 1.0 };
        let before = v.to_world((200.0, 100.0));
        v.zoom_at((200.0, 100.0), 1.7);
        let after = v.to_world((200.0, 100.0));
        assert!((before.0 - after.0).abs() < 1e-3 && (before.1 - after.1).abs() < 1e-3);
        v.zoom_at((0.0, 0.0), 1000.0);
        assert_eq!(v.zoom, Viewport::MAX_ZOOM);
    }

    #[test]
    fn routes_end_on_their_buses() {
        for example in &catalog().examples {
            let net = example.build().unwrap();
            for e in &net.elements {
                let routes = routes(&net, e);
                let ends: Vec<Point> = match e.kind {
                    Kind::Bus { .. } => vec![],
                    Kind::Line { .. } => vec![routes[0][0], *routes[0].last().unwrap()],
                    _ => routes.iter().map(|r| *r.last().unwrap()).collect(),
                };
                assert_eq!(ends.len(), e.kind.buses().len());
                for (end, bus) in ends.iter().zip(e.kind.buses()) {
                    let bus = net.get(bus).unwrap();
                    assert_eq!(end.1, bus.y);
                    assert!((end.0 - bus.x).abs() <= half_size(bus).0);
                }
            }
        }
    }

    #[test]
    fn every_element_can_be_clicked() {
        for example in &catalog().examples {
            let net = example.build().unwrap();
            for e in &net.elements {
                let p = match e.kind {
                    Kind::Line { .. } => line_middle(&routes(&net, e)[0]).0,
                    // Sredina sabirnice može biti ispod priključka, ali i dalje je sabirnica.
                    _ => (e.x, e.y),
                };
                assert_eq!(hit(&net, p, 4.0), Some(e.id), "{} u „{}“", e.name, example.title);
            }
            assert_eq!(hit(&net, (5000.0, 5000.0), 4.0), None);
        }
    }

    #[test]
    fn moving_bus_carries_attached_elements() {
        let mut net = catalog().examples[0].build().unwrap();
        let before = net.clone();
        let bus = net.elements[1].id;
        move_by(&mut net, bus, (20.0, 40.0));
        let shift = |i: usize| {
            (net.elements[i].x - before.elements[i].x, net.elements[i].y - before.elements[i].y)
        };
        assert_eq!(shift(0), (0.0, 0.0));
        assert_eq!(shift(1), (20.0, 40.0));
        assert_eq!(shift(3), (10.0, 20.0)); // trafo
        assert_eq!(shift(4), (20.0, 40.0)); // potrošač
    }

    #[test]
    fn new_elements_do_not_overlap() {
        let mut net = Network::default();
        let bus = net.add(defaults::bus(10.0), 0.0, 0.0);
        for _ in 0..4 {
            let (x, y) = place_on_bus(&net, bus, 0.0, false);
            net.add(defaults::load(bus, 10.0), x, y);
        }
        let mut xs: Vec<i32> = net.elements[1..].iter().map(|e| e.x as i32).collect();
        xs.sort();
        xs.dedup();
        assert_eq!(xs.len(), 4);
    }
}
