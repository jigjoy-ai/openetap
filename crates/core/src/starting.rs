//! Pokretanje asinhronih motora: struja, pad napona i polazni moment.
//!
//! Svaki motor se pokreće posebno, dok ostali rade. Motor pri polasku je
//! konstantna impedansa Un/(√3·k·In), pa mu struja opada sa naponom.

use crate::devices::Protection;
use crate::loadflow;
use crate::model::{Id, Kind, Network};
use crate::standard::key;
use num_complex::Complex64;

#[derive(Clone, Debug)]
pub struct Start {
    pub motor: Id,
    pub bus: Id,
    /// Nazivna struja, A.
    pub in_a: f64,
    /// Struja iz mreže pri polasku, za nazivni i za stvarni napon, A.
    pub rated_start_a: f64,
    pub start_a: f64,
    /// Napon motora pre pokretanja i u trenutku polaska, p.u.
    pub before_pu: f64,
    pub during_pu: f64,
    /// Polazni moment prema onom pri nazivnom naponu i direktnom polasku.
    pub torque_ratio: f64,
    /// Najniži napon na nekoj drugoj sabirnici.
    pub worst_other: Option<(Id, f64)>,
    pub time_s: f64,
    /// Najkraće vreme za koje bi neka zaštita ispred motora isključila polaznu
    /// struju, i element na kom je ta zaštita.
    pub trips_after_s: Option<f64>,
    pub trips_at: Option<Id>,
    /// Dozvoljeni padovi napona na motoru i na ostalim sabirnicama, %.
    pub motor_limit_percent: f64,
    pub bus_limit_percent: f64,
}

impl Start {
    pub fn drop_percent(&self) -> f64 {
        (1.0 - self.during_pu) * 100.0
    }

    pub fn trips(&self) -> bool {
        self.trips_after_s.is_some_and(|t| t <= self.time_s)
    }

    pub fn failed(&self) -> bool {
        self.trips()
            || self.drop_percent() > self.motor_limit_percent
            || self.worst_other.is_some_and(|(_, v)| (1.0 - v) * 100.0 > self.bus_limit_percent)
    }
}

/// Nazivna struja i polazna snaga iz mreže pri nazivnom naponu, A i MVA.
pub fn rated(net: &Network, kind: &Kind) -> Option<(f64, Complex64)> {
    let Kind::Motor { bus, ik_in, cos_start, star_delta, .. } = *kind else { return None };
    let (p, q) = kind.demand()?;
    let per_amp = 3f64.sqrt() * net.vn(bus) / 1000.0;
    // U zvezdi motor iz mreže vuče trećinu struje.
    let s = p.hypot(q) * ik_in / if star_delta { 3.0 } else { 1.0 };
    Some((p.hypot(q) / per_amp, Complex64::from_polar(s, cos_start.acos())))
}

pub fn solve(net: &Network) -> Result<Vec<Start>, String> {
    let normal = loadflow::solve(net)?;
    let mut out = vec![];
    for e in net.active() {
        let Kind::Motor { bus, star_delta, t_start_s, .. } = e.kind else { continue };
        let Some(before) = normal.buses.get(&bus) else { continue };
        let (in_a, s) = rated(net, &e.kind).expect("jeste motor");
        let lf = loadflow::solve_starting(net, e.id)
            .map_err(|why| format!("{} ne može da se pokrene: {why}", e.name))?;
        let u = lf.buses[&bus].vm_pu;
        let rated_start_a = in_a * s.norm() / e.kind.demand().map_or(1.0, |(p, q)| p.hypot(q));
        let start_a = rated_start_a * u;
        // Polaznu struju vide sklopka motora, glavni prekidač i vodovi koji
        // napajaju sabirnicu, ali ne i vodovi koji sa nje odlaze.
        let sees = |l: &&crate::model::Element| {
            l.id == e.id
                || l.id == bus
                || lf.branches.get(&l.id).is_some_and(|b| {
                    (b.to == bus && b.p_to_mw < 0.0) || (b.from == bus && b.p_from_mw < 0.0)
                })
        };
        let fastest = net
            .active()
            .filter(sees)
            .filter_map(|l| Some((l.id, protection(net, l)?.times(start_a).0)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        out.push(Start {
            motor: e.id,
            bus,
            in_a,
            rated_start_a,
            start_a,
            before_pu: before.vm_pu,
            during_pu: u,
            torque_ratio: u * u / if star_delta { 3.0 } else { 1.0 },
            worst_other: lf
                .buses
                .iter()
                .filter(|(id, _)| **id != bus)
                .map(|(&id, b)| (id, b.vm_pu))
                .min_by(|a, b| a.1.total_cmp(&b.1)),
            time_s: t_start_s,
            trips_after_s: fastest.map(|f| f.1),
            trips_at: fastest.map(|f| f.0),
            motor_limit_percent: net.standard.value(key::MOTOR_DROP),
            bus_limit_percent: net.standard.value(key::BUS_DROP),
        });
    }
    if out.is_empty() {
        return Err("Nema motora pod naponom, pa nema šta da se pokrene.".into());
    }
    Ok(out)
}

/// Zaštita na elementu, ako je na niskom naponu i kriva joj je poznata.
pub fn protection(net: &Network, e: &crate::model::Element) -> Option<Protection> {
    let b = e.kind.breaker().filter(|_| net.vn_at(e) < 1.0)?;
    Protection::new(&b.device, b.ir_a, b.ii_a)
}
