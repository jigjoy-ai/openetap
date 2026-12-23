//! Karakteristike vreme-struja niskonaponskih zaštitnih uređaja. Uređaji i
//! njihove krive su u bazi (tabele `device`, `device_rating` i `device_curve`),
//! zajedno sa izvorom iz kog su očitani.

use crate::catalog::catalog;
use crate::model::Breaker;

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// Naziv sa mestom `{in}` za nazivnu struju.
    pub label: String,
    pub fuse: bool,
    pub purpose: Purpose,
    /// Koliko kriva osigurača sme da odstupi po struji.
    pub current_tolerance: f64,
    /// Koliko prag trenutnog okidanja sme da odstupi.
    pub magnetic_tolerance: f64,
    /// Struja sigurnog delovanja u umnošcima podešenja, I2/In.
    pub conventional_ratio: f64,
    pub source: String,
    pub ratings: Vec<Rating>,
    pub curves: Vec<Curve>,
}

/// Čemu je uređaj namenjen; po tome se nudi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Motorna zaštitna sklopka.
    Motor,
    /// Prekidač za razvodne ormare i kablove.
    Distribution,
    General,
}

impl Purpose {
    pub(crate) fn parse(name: &str) -> Self {
        match name {
            "motor" => Self::Motor,
            "distribution" => Self::Distribution,
            _ => Self::General,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rating {
    pub in_a: f64,
    /// Najmanje i najveće podešenje Ir.
    pub ir_min_a: f64,
    pub ir_max_a: f64,
    pub ii_a: f64,
    pub icu_ka: f64,
    /// Najmanje pred-lučno i ukupno I²t osigurača, A²s.
    pub melting_i2t: f64,
    pub total_i2t: f64,
}

/// Šta su x i y opisano je uz tabelu `device_curve`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveKind {
    ThermalMin,
    ThermalMax,
    FastMin,
    FastMax,
    Melting,
    Energy,
}

impl CurveKind {
    pub(crate) fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "thermal_min" => Self::ThermalMin,
            "thermal_max" => Self::ThermalMax,
            "fast_min" => Self::FastMin,
            "fast_max" => Self::FastMax,
            "melting" => Self::Melting,
            "energy" => Self::Energy,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    pub kind: CurveKind,
    /// Podešenja Ir za koja kriva važi.
    pub in_min: f64,
    pub in_max: f64,
    pub points: Vec<(f64, f64)>,
}

/// Uređaj sa svojim podešenjem.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Protection {
    pub device: &'static Device,
    /// Nazivna struja osigurača, odnosno podešenje Ir prekidača, A.
    pub ir_a: f64,
    /// Trenutno okidanje, A. Ne koristi se za osigurače.
    pub ii_a: f64,
    /// Samo za osigurače.
    rating: Option<&'static Rating>,
}

/// Najkraće vreme koje crtamo i poredimo, s.
const FASTEST: f64 = 0.001;

/// Interpolacija u log-log razmeri. Pre prve tačke uređaj ne deluje, a posle
/// poslednje ostaje njena vrednost. Dve tačke sa istim x su skok.
fn curve(points: &[(f64, f64)], x: f64) -> f64 {
    let k = points.partition_point(|p| p.0 <= x);
    if k == 0 {
        return f64::INFINITY;
    }
    let a = points[k - 1];
    match points.get(k) {
        Some(b) => a.1 * (b.1 / a.1).powf((x / a.0).ln() / (b.0 / a.0).ln()),
        None => a.1,
    }
}

impl Device {
    fn points(&self, kind: CurveKind, ir_a: f64) -> &[(f64, f64)] {
        self.curves
            .iter()
            .find(|c| c.kind == kind && c.in_min <= ir_a && ir_a <= c.in_max)
            .map_or(&[], |c| &c.points)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        let fail = |what: &str| Err(format!("Uređaj „{}“ u bazi: {what}.", self.name));
        if self.conventional_ratio <= 0.0 {
            return fail("odnos I2/In mora biti veći od 0");
        }
        for c in &self.curves {
            if c.points.iter().any(|p| p.0 <= 0.0 || p.1 <= 0.0) {
                return fail("tačke krive moraju biti veće od 0");
            }
            if c.points.windows(2).any(|w| w[0].0 > w[1].0) {
                return fail("tačke krive nisu poređane po struji");
            }
        }
        let complete = |r: &Rating| match self.fuse {
            true => {
                !self.points(CurveKind::Melting, r.in_a).is_empty()
                    && r.melting_i2t > 0.0
                    && r.total_i2t >= r.melting_i2t
            }
            false => [CurveKind::ThermalMin, CurveKind::ThermalMax]
                .iter()
                .all(|&k| !self.points(k, r.ir_max_a).is_empty()),
        };
        if !self.ratings.iter().all(complete) {
            return fail("nedostaje kriva za neku nazivnu struju");
        }
        Ok(())
    }
}

impl Protection {
    /// `None` ako kriva uređaja nije poznata.
    pub fn new(device: &str, ir_a: f64, ii_a: f64) -> Option<Self> {
        let device = catalog().device(device).filter(|_| ir_a > 0.0)?;
        let rating = device.ratings.iter().find(|r| r.in_a == ir_a).filter(|_| device.fuse);
        // Van opsega krive ne znamo ništa, a to nije isto što i „ne isključuje“.
        let known = device.fuse || !device.points(CurveKind::ThermalMax, ir_a).is_empty();
        if !known || (device.fuse && rating.is_none()) {
            return None;
        }
        Some(Self { device, ir_a, ii_a, rating })
    }

    /// Najkraće i najduže vreme isključenja pri struji `i_a`, s. Beskonačno
    /// znači da uređaj ne mora da reaguje.
    pub fn times(&self, i_a: f64) -> (f64, f64) {
        let points = |kind| self.device.points(kind, self.ir_a);
        let (min, max) = if let Some(fuse) = self.rating {
            let melting = points(CurveKind::Melting);
            // Preko poslednje tačke vreme sledi iz energije, a ne sa krive.
            let (last_a, last_s) = melting[melting.len() - 1];
            let time = |i: f64, energy: f64| match i <= last_a {
                true => curve(melting, i),
                false => (energy / (i * i)).min(last_s),
            };
            let tolerance = self.device.current_tolerance;
            let slow = time(i_a * (1.0 - tolerance), fuse.total_i2t);
            let arcing = fuse.total_i2t / (i_a * i_a);
            (time(i_a * (1.0 + tolerance), fuse.melting_i2t), slow.max(arcing))
        } else {
            let thermal = |kind| curve(points(kind), i_a / self.ir_a);
            let fast =
                |kind, tolerance: f64| curve(points(kind), i_a / (self.ii_a * (1.0 + tolerance)));
            let tolerance = self.device.magnetic_tolerance;
            (
                thermal(CurveKind::ThermalMin).min(fast(CurveKind::FastMin, -tolerance)),
                thermal(CurveKind::ThermalMax).min(fast(CurveKind::FastMax, tolerance)),
            )
        };
        (min.max(FASTEST), max.max(FASTEST))
    }

    /// Energija I²t koju uređaj propusti pri kratkom spoju `ik_ka`, A²s, ako je
    /// proizvođač daje.
    pub fn let_through(&self, ik_ka: f64) -> Option<f64> {
        let Some(fuse) = self.rating else {
            let energy = curve(self.device.points(CurveKind::Energy, self.ir_a), ik_ka);
            return energy.is_finite().then_some(energy);
        };
        // Van zone ograničenja merodavno je najduže vreme.
        let i = ik_ka * 1000.0;
        let limiting = self.device.points(CurveKind::Melting, self.ir_a).last()?.0;
        Some(if i > limiting { fuse.total_i2t } else { i * i * self.times(i).1 })
    }

    /// Najveća struja do koje je `self` selektivan prema nizvodnom uređaju, A,
    /// a najviše `up_to`. Poredi se najsporiji nizvodni sa najbržim uzvodnim.
    pub fn selective_up_to(&self, downstream: &Self, up_to: f64) -> f64 {
        let fuses = self.rating.zip(downstream.rating);
        let limiting = downstream
            .device
            .points(CurveKind::Melting, downstream.ir_a)
            .last()
            .map_or(f64::INFINITY, |p| p.0);
        let ok = |i: f64| {
            if let Some((up, down)) = fuses.filter(|_| i > limiting) {
                return down.total_i2t < up.melting_i2t;
            }
            let (up, down) = (self.times(i).0, downstream.times(i).1);
            // Gde nizvodni ne mora da reaguje, dovoljno je da uzvodni ima veći prag.
            if down.is_infinite() { up >= downstream.times(i).0 } else { down < up }
        };
        let start = downstream.ir_a.min(up_to);
        let steps = 2000;
        let current = |k: usize| start * (up_to / start).powf(k as f64 / steps as f64);
        match (0..=steps).find(|&k| !ok(current(k))) {
            None => up_to,
            Some(0) => 0.0,
            Some(k) => current(k - 1),
        }
    }
}

/// Uređaj određene nazivne struje, sa podrazumevanim podešenjem.
#[derive(Clone, Copy, Debug)]
pub struct DeviceType {
    pub device: &'static Device,
    pub rating: &'static Rating,
}

impl DeviceType {
    pub fn name(&self) -> String {
        self.device.label.replace("{in}", &crate::standard::shown(self.rating.in_a))
    }

    /// Naziv sa opsegom podešenja i prekidnom moći.
    pub fn description(&self) -> String {
        let shown = crate::standard::shown;
        let Rating { ir_min_a, ir_max_a, icu_ka, .. } = *self.rating;
        let range = match ir_min_a == ir_max_a {
            true => shown(ir_max_a),
            false => format!("{}–{}", shown(ir_min_a), shown(ir_max_a)),
        };
        format!("{} ({range} A, {} kA)", self.name(), shown(icu_ka))
    }

    /// Prekidač podešen što bliže struji `a`, a da opseg to dozvoljava.
    pub fn set_to(&self, a: f64) -> Breaker {
        Breaker {
            device: self.device.id.clone(),
            ir_a: a.min(self.rating.ir_max_a).max(self.rating.ir_min_a),
            ii_a: self.rating.ii_a,
            icu_ka: self.rating.icu_ka,
        }
    }
}

/// Svi uređaji date namene, redom iz baze.
pub fn devices_with(purpose: Purpose) -> impl Iterator<Item = DeviceType> {
    let devices = catalog().devices.iter().filter(move |d| d.purpose == purpose);
    devices
        .flat_map(|device| device.ratings.iter().map(move |rating| DeviceType { device, rating }))
}

/// Uređaji koji mogu da štite kabl dozvoljene struje `iz_a`.
pub fn devices_for(purpose: Purpose, iz_a: f64) -> Vec<DeviceType> {
    devices_with(purpose)
        .filter(|d| d.rating.ir_min_a <= iz_a && d.rating.in_a >= 0.3 * iz_a)
        .collect()
}
