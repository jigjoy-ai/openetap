//! Provera niskonaponskih kablova i njihove zaštite: trajna struja, pad napona,
//! zagrevanje pri kratkom spoju, prekidna moć i automatsko isključenje.
//! Uz to i kompenzacija reaktivne snage.

use crate::catalog::catalog;
use crate::devices::Protection;
use crate::loadflow;
use crate::model::{Breaker, Element, Id, Kind, Network};
use crate::shortcircuit::{self, Case, ShortCircuit};
use crate::standard::key;
use crate::starting::{self, Start};
use num_complex::Complex64;
use std::collections::{HashMap, VecDeque};

/// Jedan uslov: `left ≤ right`. `ok` je `None` kad nema podataka za proveru.
#[derive(Clone, Debug)]
pub struct Check {
    pub kind: CheckKind,
    pub left: f64,
    pub right: f64,
    pub ok: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckKind {
    /// Ib ≤ Iz, A.
    Ampacity,
    /// Ib ≤ Ir, A.
    ProtectionAboveLoad,
    /// Ir ≤ Iz, A.
    ProtectionBelowCable,
    /// Zbir padova napona ≤ dozvoljeni, %.
    VoltageDrop,
    /// Ith²·t ≤ k²·S², A²s.
    Thermal,
    /// Ik3″ ≤ Icu, kA.
    Breaking,
    /// ip ≤ Icm, kA.
    Making,
    /// Ii ≤ Ik1min, A. Koristi se kad kriva uređaja nije poznata.
    Disconnection,
    /// Vreme isključenja pri Ik1min, s.
    DisconnectionTime,
    /// Podešenje i njemu najbliže koje uređaj dozvoljava, A.
    Setting,
    /// Ir ≤ In transformatora, A.
    TransformerOverload,
    /// Zalet kraći od najkraćeg vremena isključenja, s.
    StartTrip,
}

impl CheckKind {
    /// Šta nije u redu kad uslov nije ispunjen, kratko.
    pub fn failure(self) -> &'static str {
        match self {
            Self::Ampacity => "kabl preopterećen",
            Self::ProtectionAboveLoad => "podešenje ispod struje opterećenja",
            Self::ProtectionBelowCable => "zaštita prevelika za kabl",
            Self::VoltageDrop => "prevelik pad napona",
            Self::Thermal => "kabl se pregreva pri KS",
            Self::Breaking => "mala prekidna moć",
            Self::Making => "mala uklopna moć",
            Self::Disconnection => "struja KS premala za okidanje",
            Self::DisconnectionTime => "presporo isključenje",
            Self::Setting => "podešenje van opsega uređaja",
            Self::TransformerOverload => "prekidač ne štiti trafo",
            Self::StartTrip => "sklopka prekida zalet",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ampacity => "Trajna struja: Ib ≤ Iz [A]",
            Self::ProtectionAboveLoad => "Zaštita iznad opterećenja: Ib ≤ Ir [A]",
            Self::ProtectionBelowCable => "Zaštita ispod kabla: I2/k ≤ Iz [A]",
            Self::VoltageDrop => "Pad napona: Σu ≤ u doz [%]",
            Self::Thermal => "Zagrevanje pri KS: I²t ≤ k²·S² [A²s]",
            Self::Breaking => "Prekidna moć: Ik3″ ≤ Icu [kA]",
            Self::Making => "Uklopna moć: ip ≤ Icm [kA]",
            Self::Disconnection => "Automatsko isključenje: Ii ≤ Ik1min [A]",
            Self::DisconnectionTime => "Automatsko isključenje pri Ik1min: t ≤ t doz [s]",
            Self::Setting => "Podešenje u opsegu uređaja: Ir = najbliže dozvoljeno [A]",
            Self::TransformerOverload => "Zaštita transformatora: Ir ≤ In trafoa [A]",
            Self::StartTrip => "Zalet motora: t zaleta ≤ t isključenja [s]",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LineCheck {
    /// Kraj bliži izvoru; na njemu je zaštita.
    pub start: Id,
    pub end: Id,
    /// Snaga koju kabl predaje na kraju, MW + j·Mvar.
    pub power: Complex64,
    /// Podužni otpor na radnoj temperaturi, Ω/km.
    pub r_hot: f64,
    pub load_a: f64,
    pub capacity_a: f64,
    pub drop_percent: f64,
    /// Zbir padova od transformatora ili izvora do kraja ovog kabla.
    pub total_drop_percent: f64,
    /// Termički ekvivalentna struja, kA.
    pub thermal_ka: f64,
    pub protection: Option<Protection>,
    /// Struja kratkog spoja na početku i najmanja jednopolna na kraju, A.
    pub ik_max_a: f64,
    pub ik1_min_a: Option<f64>,
    /// Energija po katalogu uređaja, A²s; bez nje se računa Ith²·t.
    pub let_through: Option<f64>,
    pub checks: Vec<Check>,
}

impl LineCheck {
    pub fn get(&self, kind: CheckKind) -> Option<&Check> {
        self.checks.iter().find(|c| c.kind == kind)
    }

    pub fn failed(&self) -> bool {
        self.checks.iter().any(|c| c.ok == Some(false))
    }
}

/// Prekidač ispred motora ili na dovodu razvodnog ormara.
#[derive(Clone, Debug)]
pub struct BreakerCheck {
    pub bus: Id,
    pub breaker: Breaker,
    /// Nazivna struja motora, odnosno struja kroz dovod, A.
    pub load_a: f64,
    pub protection: Option<Protection>,
    pub ik_max_a: f64,
    pub checks: Vec<Check>,
}

impl BreakerCheck {
    pub fn get(&self, kind: CheckKind) -> Option<&Check> {
        self.checks.iter().find(|c| c.kind == kind)
    }

    pub fn failed(&self) -> bool {
        self.checks.iter().any(|c| c.ok == Some(false))
    }
}

/// Dva uređaja u nizu: pri kvaru iza nizvodnog treba samo on da isključi.
#[derive(Clone, Debug)]
pub struct Selectivity {
    pub upstream: Id,
    pub downstream: Id,
    /// Struja do koje je to ispunjeno i najveća struja kvara, A.
    pub limit_a: f64,
    pub ik_max_a: f64,
}

impl Selectivity {
    pub fn full(&self) -> bool {
        self.limit_a >= self.ik_max_a
    }
}

#[derive(Clone, Debug)]
pub struct Checks {
    /// Redom od izvora ka potrošačima.
    pub lines: Vec<(Id, LineCheck)>,
    /// Glavni prekidači (id sabirnice) i motorne sklopke (id motora).
    pub breakers: Vec<(Id, BreakerCheck)>,
    pub selectivity: Vec<Selectivity>,
    pub max: ShortCircuit,
    pub min: ShortCircuit,
}

/// Pad napona trofaznog voda, %: 100·l·(P·r + Q·x)/U².
pub fn voltage_drop_percent(power: Complex64, km: f64, r: f64, x: f64, un_kv: f64) -> f64 {
    100.0 * km * (power.re * r + power.im * x) / (un_kv * un_kv)
}

/// Faktor m toplotnog dejstva jednosmerne komponente, IEC 60909-0.
pub fn thermal_dc_factor(kappa: f64, f_hz: f64, t_s: f64) -> f64 {
    let ln = (kappa - 1.0).ln();
    ((4.0 * f_hz * t_s * ln).exp() - 1.0) / (2.0 * f_hz * t_s * ln)
}

struct Arrival {
    drop: f64,
    km: f64,
    own_transformer: bool,
}

pub fn solve(net: &Network) -> Result<Checks, String> {
    let lf = loadflow::solve(net)?;
    let max = shortcircuit::solve(net, Case::Max)?;
    let min = shortcircuit::solve(net, Case::Min)?;

    let mut neighbours: HashMap<Id, Vec<(Id, &Element)>> = HashMap::new();
    let mut queue = VecDeque::new();
    let mut arrivals: HashMap<Id, Arrival> = HashMap::new();
    for e in net.active() {
        match e.kind.buses()[..] {
            [a, b] => {
                neighbours.entry(a).or_default().push((b, e));
                neighbours.entry(b).or_default().push((a, e));
            }
            [bus] if matches!(e.kind, Kind::Grid { .. }) => {
                arrivals.insert(bus, Arrival { drop: 0.0, km: 0.0, own_transformer: false });
                queue.push_back(bus);
            }
            _ => {}
        }
    }

    let mut lines: Vec<(Id, LineCheck)> = vec![];
    while let Some(start) = queue.pop_front() {
        for &(end, e) in neighbours.get(&start).into_iter().flatten() {
            let from = &arrivals[&start];
            let arrival = match e.kind {
                Kind::Line { length_km, .. } => {
                    if lines.iter().any(|(id, _)| *id == e.id) {
                        continue;
                    }
                    let km = from.km + length_km;
                    let own_transformer = from.own_transformer;
                    let check = check_line(net, &lf, &max, &min, e, (start, end), from);
                    let drop = check.total_drop_percent;
                    lines.push((e.id, check));
                    Arrival { drop, km, own_transformer }
                }
                _ => Arrival { drop: 0.0, km: 0.0, own_transformer: true },
            };
            arrivals.entry(end).or_insert_with(|| {
                queue.push_back(end);
                arrival
            });
        }
    }
    // Samo na proveru zaleta motora sa sklopkom se čeka, a ne na svaki motor.
    let guarded =
        |e: &&Element| net.vn_at(e) < 1.0 && e.kind.breaker().is_some_and(|b| !b.is_none());
    let on_motor = |e: &Element| matches!(e.kind, Kind::Motor { .. });
    let starts = match net.active().filter(guarded).any(on_motor) {
        true => starting::solve(net).unwrap_or_default(),
        false => vec![],
    };
    let breakers: Vec<(Id, BreakerCheck)> = net
        .active()
        .filter(guarded)
        .filter_map(|e| Some((e.id, check_breaker(net, &lf, &max, &starts, e)?)))
        .collect();
    if lines.is_empty() && breakers.is_empty() {
        return Err("Nema vodova ni prekidača pod naponom, pa nema šta da se proveri.".into());
    }
    let selectivity = selectivity(&lines, &breakers);
    Ok(Checks { lines, breakers, selectivity, max, min })
}

/// Svaki uređaj prema prvom ispred sebe. Ispred odvoda i motora je glavni
/// prekidač ormara, ako postoji, a inače zaštita dovodnog kabla.
fn selectivity(lines: &[(Id, LineCheck)], breakers: &[(Id, BreakerCheck)]) -> Vec<Selectivity> {
    let mut out = vec![];
    let main = |bus: Id| breakers.iter().find(|(id, _)| *id == bus);
    let feeders = lines.iter().map(|(id, l)| (*id, l.start, l.protection, l.ik_max_a));
    let others = breakers.iter().map(|(id, b)| (*id, b.bus, b.protection, b.ik_max_a));
    for (downstream, bus, down, ik_max_a) in feeders.chain(others) {
        let Some(down) = down else { continue };
        let upstream: Vec<(Id, Option<Protection>)> = match main(bus) {
            Some((id, b)) if *id != downstream => vec![(*id, b.protection)],
            _ => lines
                .iter()
                .filter(|(_, u)| u.end == bus)
                .map(|(id, u)| (*id, u.protection))
                .collect(),
        };
        for (upstream, up) in upstream {
            let Some(up) = up else { continue };
            let limit_a = up.selective_up_to(&down, ik_max_a);
            out.push(Selectivity { upstream, downstream, limit_a, ik_max_a });
        }
    }
    out
}

/// Struja koja u sabirnicu ulazi iz mreže, za nazivni napon, A.
pub fn incoming_a(net: &Network, lf: &loadflow::LoadFlow, bus: Id) -> f64 {
    let into = |p: f64, q: f64| if p < 0.0 { Complex64::new(-p, -q) } else { Complex64::ZERO };
    let branches = lf.branches.values().map(|b| match bus {
        _ if b.from == bus => into(b.p_from_mw, b.q_from_mvar),
        _ if b.to == bus => into(b.p_to_mw, b.q_to_mvar),
        _ => Complex64::ZERO,
    });
    let sources = lf
        .sources
        .iter()
        .filter(|(id, _)| net.get(**id).is_some_and(|e| e.kind.buses().contains(&bus)))
        .map(|(_, s)| *s);
    let s: Complex64 = branches.chain(sources).sum();
    s.norm() / (3f64.sqrt() * net.vn(bus)) * 1000.0
}

/// Nazivna struja transformatora čiji je sekundar na ovoj sabirnici, A.
pub fn transformer_a(net: &Network, bus: Id) -> Option<f64> {
    let rated = net.active().filter_map(|e| match e.kind {
        Kind::Transformer { lv, sn_mva, vn_lv_kv, .. } if lv == bus => {
            Some(sn_mva / (3f64.sqrt() * vn_lv_kv) * 1000.0)
        }
        _ => None,
    });
    rated.reduce(|a, b| a + b)
}

fn check_breaker(
    net: &Network,
    lf: &loadflow::LoadFlow,
    max: &ShortCircuit,
    starts: &[Start],
    e: &Element,
) -> Option<BreakerCheck> {
    let breaker = e.kind.breaker()?;
    let motor = starting::rated(net, &e.kind);
    let bus = if motor.is_some() { e.kind.buses()[0] } else { e.id };
    let fault = max.buses.get(&bus)?;
    let load_a = motor.map_or_else(|| incoming_a(net, lf, bus), |(in_a, _)| in_a);
    let ir_a = breaker.ir_a;
    let mut checks = vec![check(CheckKind::ProtectionAboveLoad, load_a, ir_a, ir_a > 0.0)];
    checks.extend(check_setting(&breaker));
    if let Some(rated) = transformer_a(net, bus).filter(|_| motor.is_none()) {
        checks.push(check(CheckKind::TransformerOverload, ir_a, rated, ir_a > 0.0));
    }
    checks.extend(check_breaking(net, &breaker, fault));
    if motor.is_some() {
        let start = starts.iter().find(|s| s.motor == e.id);
        let trip = starting::protection(net, e).zip(start).map(|(p, s)| p.times(s.start_a).0);
        let time = start.map_or(0.0, |s| s.time_s);
        checks.push(check(CheckKind::StartTrip, time, trip.unwrap_or(0.0), trip.is_some()));
    }
    Some(BreakerCheck {
        bus,
        load_a,
        protection: starting::protection(net, e),
        ik_max_a: fault.ikss_ka * 1000.0,
        checks,
        breaker,
    })
}

/// Nominalna struja i podešenje se često poklapaju, pa ne kažnjavamo zaokruživanje.
fn check(kind: CheckKind, left: f64, right: f64, known: bool) -> Check {
    Check { kind, left, right, ok: known.then_some(left <= right * (1.0 + 1e-9)) }
}

/// Da li uređaj uopšte može da se podesi na upisanu struju.
fn check_setting(b: &Breaker) -> Option<Check> {
    let device = catalog().device(&b.device).filter(|_| b.ir_a > 0.0)?;
    let nearest = device
        .ratings
        .iter()
        .map(|r| b.ir_a.min(r.ir_max_a).max(r.ir_min_a))
        .min_by(|x, y| (x - b.ir_a).abs().total_cmp(&(y - b.ir_a).abs()))?;
    let ok = (nearest - b.ir_a).abs() <= 1e-9 * nearest;
    Some(Check { kind: CheckKind::Setting, left: b.ir_a, right: nearest, ok: Some(ok) })
}

/// Prekidna i uklopna moć.
fn check_breaking(net: &Network, b: &Breaker, fault: &shortcircuit::BusFault) -> Vec<Check> {
    let mut out = vec![check(CheckKind::Breaking, fault.ikss_ka, b.icu_ka, b.icu_ka > 0.0)];
    if !catalog().device(&b.device).is_some_and(|d| d.fuse) {
        // Osigurač se ne proverava na udarnu struju.
        let ratio = net.standard.step(key::MAKING, b.icu_ka).unwrap_or(1.0);
        out.push(check(CheckKind::Making, fault.ip_ka, b.icu_ka * ratio, b.icu_ka > 0.0));
    }
    out
}

fn check_line(
    net: &Network,
    lf: &loadflow::LoadFlow,
    max: &ShortCircuit,
    min: &ShortCircuit,
    e: &Element,
    (start, end): (Id, Id),
    arrival: &Arrival,
) -> LineCheck {
    let Kind::Line {
        length_km,
        r_ohm_km,
        x_ohm_km,
        max_i_ka,
        end_temp_c,
        section_mm2,
        k_sc,
        k_load,
        ref device,
        ir_a,
        ii_a,
        t_trip_s,
        ..
    } = e.kind
    else {
        unreachable!("proveravaju se samo vodovi")
    };
    let vn = net.vn(start);
    let low_voltage = vn < 1.0;
    let b = &lf.branches[&e.id];
    let power = -match b.to == end {
        true => Complex64::new(b.p_to_mw, b.q_to_mvar),
        false => Complex64::new(b.p_from_mw, b.q_from_mvar),
    };
    let load_a = power.norm() / (3f64.sqrt() * vn) * 1000.0;
    let capacity_a = max_i_ka * 1000.0 * k_load;
    let r_hot = r_ohm_km * net.standard.heating(end_temp_c);
    let drop_percent = voltage_drop_percent(power, length_km, r_hot, x_ohm_km, vn);
    let total_drop_percent = arrival.drop + drop_percent;
    let fault = &max.buses[&start];
    let thermal_ka =
        fault.ikss_ka * (1.0 + thermal_dc_factor(fault.kappa, net.f_hz, t_trip_s)).sqrt();

    let mut checks = vec![];
    let mut add = |kind, left, right, known| checks.push(check(kind, left, right, known));
    let protected = ir_a > 0.0;
    let known = catalog().device(device);
    let protection = if low_voltage { Protection::new(device, ir_a, ii_a) } else { None };
    let let_through = protection.and_then(|p| p.let_through(fault.ikss_ka));
    let far = &min.buses[&end];
    let ik1_min_a = far.z0_ohm.map(|_| far.ikss1_ka * 1000.0);
    add(CheckKind::Ampacity, load_a, capacity_a, true);
    if low_voltage {
        add(CheckKind::ProtectionAboveLoad, load_a, ir_a, protected);
        // Uslov I2 ≤ k·Iz: osigurač sigurno deluje tek na 1,6·In, a prekidač na 1,45.
        let factor = net.standard.value(key::I2_FACTOR);
        let settled = ir_a * known.map_or(1.0, |d| d.conventional_ratio / factor);
        add(CheckKind::ProtectionBelowCable, settled, capacity_a, protected);
        let allowed =
            net.standard.allowed_drop_percent(arrival.own_transformer, arrival.km + length_km);
        add(CheckKind::VoltageDrop, total_drop_percent, allowed, true);
    }
    add(
        CheckKind::Thermal,
        let_through.unwrap_or((thermal_ka * 1000.0).powi(2) * t_trip_s),
        (k_sc * section_mm2).powi(2),
        k_sc * section_mm2 > 0.0,
    );
    if low_voltage {
        let breaker = e.kind.breaker().unwrap_or_default();
        checks.extend(check_breaking(net, &breaker, fault));
        // Podešenje se prijavljuje samo kad je pogrešno, da ne guši spisak.
        checks.extend(check_setting(&breaker).filter(|c| c.ok == Some(false)));
        let mut add = |kind, left, right, known| checks.push(check(kind, left, right, known));
        match protection.zip(net.standard.disconnection_s(vn)) {
            Some((p, allowed)) => {
                let t = ik1_min_a.map_or(f64::INFINITY, |i| p.times(i).1);
                add(CheckKind::DisconnectionTime, t, allowed, ik1_min_a.is_some());
            }
            None => {
                let i = ik1_min_a.unwrap_or(0.0);
                add(CheckKind::Disconnection, ii_a, i, ii_a > 0.0 && ik1_min_a.is_some());
            }
        }
    }
    LineCheck {
        start,
        end,
        power,
        r_hot,
        load_a,
        capacity_a,
        drop_percent,
        total_drop_percent,
        thermal_ka,
        protection,
        ik_max_a: fault.ikss_ka * 1000.0,
        ik1_min_a,
        let_through,
        checks,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Compensation {
    pub cos_phi: f64,
    pub target: f64,
    pub current_a: f64,
    pub current_after_a: f64,
    /// Potrebna snaga kondenzatora; nula ako je cos φ već dovoljan.
    pub qc_mvar: f64,
    /// Za koliko se smanje gubici u napojnom vodu, %.
    pub loss_cut_percent: f64,
}

/// Qc = P·(tg φ1 − tg φ2) za potrošač ili motor.
pub fn compensation(net: &Network, e: &Element) -> Option<Compensation> {
    let (p, q) = e.kind.demand()?;
    let (Kind::Load { bus, target_cos_phi: target, .. }
    | Kind::Motor { bus, target_cos_phi: target, .. }) = e.kind
    else {
        return None;
    };
    if p <= 0.0 || q < 0.0 {
        return None;
    }
    let cos_phi = p / p.hypot(q);
    let qc_mvar = (q - p * target.acos().tan()).max(0.0);
    let per_amp = 3f64.sqrt() * net.vn(bus) / 1000.0;
    let (before, after) = (p.hypot(q), p.hypot(q - qc_mvar));
    Some(Compensation {
        cos_phi,
        target,
        current_a: before / per_amp,
        current_after_a: after / per_amp,
        qc_mvar,
        loss_cut_percent: 100.0 * (1.0 - (after / before).powi(2)),
    })
}
