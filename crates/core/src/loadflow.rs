//! Tokovi snaga metodom Njutn-Rafson u polarnim koordinatama.

use crate::math::Matrix;
use crate::model::{Element, Id, Kind, Network};
use num_complex::Complex64;
use std::collections::{BTreeMap, HashMap};
use std::f64::consts::PI;

/// Bazna snaga za jedinične vrednosti.
pub const S_BASE_MVA: f64 = 100.0;
pub const TOLERANCE_PU: f64 = 1e-10;
const MAX_ITERATIONS: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BusType {
    Slack,
    Pv,
    Pq,
}

impl BusType {
    pub fn label(self) -> &'static str {
        match self {
            BusType::Slack => "balansni",
            BusType::Pv => "PV",
            BusType::Pq => "PQ",
        }
    }
}

#[derive(Clone, Debug)]
pub struct BusResult {
    pub vm_pu: f64,
    pub va_deg: f64,
    pub vn_kv: f64,
}

/// Snage su pozitivne kada ulaze u granu sa te strane.
#[derive(Clone, Debug)]
pub struct BranchResult {
    pub from: Id,
    pub to: Id,
    pub p_from_mw: f64,
    pub q_from_mvar: f64,
    pub p_to_mw: f64,
    pub q_to_mvar: f64,
    pub i_from_ka: f64,
    pub i_to_ka: f64,
    pub loading_percent: f64,
}

impl BranchResult {
    pub fn loss_mw(&self) -> f64 {
        self.p_from_mw + self.p_to_mw
    }
}

#[derive(Clone, Debug)]
pub struct Iteration {
    /// Najveće odstupanje snage pre ove korekcije, u r.j.
    pub max_mismatch: f64,
    pub voltages: Vec<Complex64>,
}

/// Grana svedena na π-šemu: Yff, Yft, Ytf, Ytt.
#[derive(Clone, Copy, Debug)]
pub struct Admittances {
    pub ff: Complex64,
    pub ft: Complex64,
    pub tf: Complex64,
    pub tt: Complex64,
}

/// Sve što je potrebno da se postupak prikaže, a ne samo krajnji broj.
#[derive(Clone, Debug)]
pub struct Trace {
    pub order: Vec<Id>,
    pub types: Vec<BusType>,
    pub scheduled: Vec<Complex64>,
    pub ybus: Matrix<Complex64>,
    pub iterations: Vec<Iteration>,
    /// Jakobijan u početnoj tački, sa oznakama promenljivih.
    pub jacobian: Option<(Vec<String>, Matrix<f64>)>,
}

#[derive(Clone, Debug)]
pub struct LoadFlow {
    /// Sabirnice bez napajanja ovde ne postoje.
    pub buses: BTreeMap<Id, BusResult>,
    pub branches: BTreeMap<Id, BranchResult>,
    /// Snage koje mreža i generatori predaju, MW i Mvar.
    pub sources: BTreeMap<Id, Complex64>,
    pub unsupplied: Vec<Id>,
    pub trace: Trace,
}

impl LoadFlow {
    pub fn losses_mw(&self) -> f64 {
        self.branches.values().map(BranchResult::loss_mw).sum()
    }
}

pub fn z_base(vn_kv: f64) -> f64 {
    vn_kv * vn_kv / S_BASE_MVA
}

/// Redna impedansa i ukupna otočna admitansa grane u r.j., i prenosni odnos
/// na početku grane (1 za vod).
pub fn branch_parameters(net: &Network, e: &Element) -> Option<(Complex64, Complex64, f64)> {
    match e.kind {
        Kind::Line { from, length_km, r_ohm_km, x_ohm_km, c_nf_km, .. } => {
            let zb = z_base(net.vn(from));
            let z = Complex64::new(r_ohm_km, x_ohm_km) * length_km / zb;
            let b = 2.0 * PI * net.f_hz * c_nf_km * 1e-9 * length_km * zb;
            Some((z, Complex64::new(0.0, b), 1.0))
        }
        Kind::Transformer {
            hv,
            lv,
            sn_mva,
            vn_hv_kv,
            vn_lv_kv,
            vk_percent,
            vkr_percent,
            pfe_kw,
            i0_percent,
            tap_pos,
            tap_step_percent,
            ..
        } => {
            let to_base = (vn_lv_kv / net.vn(lv)).powi(2) * S_BASE_MVA / sn_mva;
            let (zk, rk) = (vk_percent / 100.0, vkr_percent / 100.0);
            let z = Complex64::new(rk, (zk * zk - rk * rk).max(0.0).sqrt()) * to_base;
            let g = pfe_kw / 1000.0 / sn_mva;
            let b = ((i0_percent / 100.0).powi(2) - g * g).max(0.0).sqrt();
            let tap = 1.0 + tap_pos * tap_step_percent / 100.0;
            let ratio = vn_hv_kv * tap / vn_lv_kv * net.vn(lv) / net.vn(hv);
            Some((z, Complex64::new(g, -b) / to_base, ratio))
        }
        _ => None,
    }
}

pub fn branch_admittances(net: &Network, e: &Element) -> Option<Admittances> {
    let (z, y, ratio) = branch_parameters(net, e)?;
    let (series, shunt) = if matches!(e.kind, Kind::Transformer { .. }) && y.norm() > 0.0 {
        // T-šema (magnećenje u sredini) preračunata u π.
        let half = z / 2.0;
        let zm = y.inv();
        let sum = half * half + 2.0 * half * zm;
        (zm / sum, half / sum)
    } else {
        (z.inv(), y / 2.0)
    };
    Some(Admittances {
        ff: (series + shunt) / (ratio * ratio),
        ft: -series / ratio,
        tf: -series / ratio,
        tt: series + shunt,
    })
}

pub fn solve(net: &Network) -> Result<LoadFlow, String> {
    solve_with(net, None)
}

/// Stanje u trenutku kad se motor `motor` pokreće, a ostali rade.
pub fn solve_starting(net: &Network, motor: Id) -> Result<LoadFlow, String> {
    solve_with(net, Some(motor))
}

fn solve_with(net: &Network, starting: Option<Id>) -> Result<LoadFlow, String> {
    if let Some(issue) = net.validate().first() {
        return Err(issue.message.clone());
    }
    let slack_buses: Vec<Id> = net
        .active()
        .filter_map(|e| match e.kind {
            Kind::Grid { bus, .. } => Some(bus),
            _ => None,
        })
        .collect();
    if slack_buses.is_empty() {
        return Err("Nema krute mreže u pogonu. Tokovi snaga traže bar jednu, jer ona drži napon i pokriva gubitke.".into());
    }
    let supplied = net.reachable(slack_buses);
    let (order, unsupplied): (Vec<Id>, Vec<Id>) =
        net.active_buses().iter().map(|b| b.id).partition(|id| supplied.contains(id));
    let index: HashMap<Id, usize> = order.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    let n = order.len();

    let mut ybus = Matrix::<Complex64>::zeros(n);
    let mut types = vec![BusType::Pq; n];
    let mut scheduled = vec![Complex64::default(); n];
    let mut loads = vec![Complex64::default(); n];
    let mut vm = vec![1.0; n];
    let mut held_by: Vec<Option<(&str, f64)>> = vec![None; n];
    let mut branches = vec![];

    for e in net.active() {
        let mut hold = |i: usize, value: f64| match held_by[i] {
            Some((other, v)) if v != value => Err(format!(
                "{other} i {} drže različit napon na istoj sabirnici ({v} i {value} p.u.).",
                e.name
            )),
            _ => {
                held_by[i] = Some((&e.name, value));
                vm[i] = value;
                Ok(())
            }
        };
        let buses = e.kind.buses();
        let Some(&i) = buses.first().and_then(|b| index.get(b)) else { continue };
        match e.kind {
            Kind::Grid { vm_pu, .. } => {
                hold(i, vm_pu)?;
                types[i] = BusType::Slack;
            }
            Kind::Generator { p_mw, vm_pu, .. } => {
                hold(i, vm_pu)?;
                scheduled[i].re += p_mw / S_BASE_MVA;
                if types[i] == BusType::Pq {
                    types[i] = BusType::Pv;
                }
            }
            Kind::Motor { .. } if starting == Some(e.id) => {
                let (_, s) = crate::starting::rated(net, &e.kind).expect("jeste motor");
                ybus[(i, i)] += s.conj() / S_BASE_MVA;
            }
            Kind::Load { .. } | Kind::Motor { .. } => {
                let (p_mw, q_mvar) = e.kind.demand().unwrap();
                let s = Complex64::new(p_mw, q_mvar) / S_BASE_MVA;
                scheduled[i] -= s;
                loads[i] += s;
            }
            Kind::Capacitor { q_mvar, .. } => ybus[(i, i)].im += q_mvar / S_BASE_MVA,
            Kind::Line { .. } | Kind::Transformer { .. } => {
                let k = index[&buses[1]];
                let y = branch_admittances(net, e).unwrap();
                ybus[(i, i)] += y.ff;
                ybus[(i, k)] += y.ft;
                ybus[(k, i)] += y.tf;
                ybus[(k, k)] += y.tt;
                branches.push((e, i, k, y));
            }
            Kind::Bus { .. } => unreachable!("sabirnica nije vezana na sabirnicu"),
        }
    }

    // Nepoznate: uglovi svih nebalansnih čvorova, pa moduli PQ čvorova.
    let angles: Vec<usize> = (0..n).filter(|&i| types[i] != BusType::Slack).collect();
    let magnitudes: Vec<usize> = (0..n).filter(|&i| types[i] == BusType::Pq).collect();
    let mut va = vec![0.0; n];
    let mut iterations: Vec<Iteration> = vec![];
    let mut first_jacobian = None;

    let injected = loop {
        let v: Vec<Complex64> = (0..n).map(|i| Complex64::from_polar(vm[i], va[i])).collect();
        let s = injections(&ybus, &v);
        let mismatch: Vec<f64> = angles
            .iter()
            .map(|&i| scheduled[i].re - s[i].re)
            .chain(magnitudes.iter().map(|&i| scheduled[i].im - s[i].im))
            .collect();
        let max_mismatch = mismatch.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
        iterations.push(Iteration { max_mismatch, voltages: v.clone() });
        if max_mismatch < TOLERANCE_PU {
            break s;
        }
        if !max_mismatch.is_finite() || iterations.len() > MAX_ITERATIONS {
            return Err(format!(
                "Proračun ne konvergira posle {} iteracija. Najčešći razlog je preveliko opterećenje za date vodove i transformatore.",
                iterations.len() - 1
            ));
        }
        let j = jacobian(&ybus, &vm, &va, &s, &angles, &magnitudes);
        if first_jacobian.is_none() {
            let labels = angles
                .iter()
                .map(|&i| format!("θ {}", net.name_of(order[i])))
                .chain(magnitudes.iter().map(|&i| format!("U {}", net.name_of(order[i]))))
                .collect();
            first_jacobian = Some((labels, j.clone()));
        }
        let step =
            j.solve(mismatch).ok_or("Jakobijan je singularan: mreža nema rešenje u ovoj tački.")?;
        for (k, &i) in angles.iter().enumerate() {
            va[i] += step[k];
        }
        for (k, &i) in magnitudes.iter().enumerate() {
            vm[i] += step[angles.len() + k];
        }
    };

    if let Some(i) = (0..n).find(|&i| vm[i] <= 0.0) {
        return Err(format!(
            "Rešenje nema fizičkog smisla: napon {} je negativan.",
            net.name_of(order[i])
        ));
    }
    let v = &iterations.last().unwrap().voltages;
    let branch_results = branches
        .iter()
        .map(|&(e, i, k, y)| (e.id, branch_result(net, e, (order[i], v[i]), (order[k], v[k]), y)))
        .collect();

    Ok(LoadFlow {
        buses: (0..n)
            .map(|i| {
                let vn_kv = net.vn(order[i]);
                (order[i], BusResult { vm_pu: vm[i], va_deg: va[i].to_degrees(), vn_kv })
            })
            .collect(),
        branches: branch_results,
        sources: source_powers(net, &index, &types, &injected, &loads),
        unsupplied,
        trace: Trace { order, types, scheduled, ybus, iterations, jacobian: first_jacobian },
    })
}

fn injections(ybus: &Matrix<Complex64>, v: &[Complex64]) -> Vec<Complex64> {
    (0..v.len())
        .map(|i| {
            let current: Complex64 = (0..v.len()).map(|k| ybus[(i, k)] * v[k]).sum();
            v[i] * current.conj()
        })
        .collect()
}

fn jacobian(
    ybus: &Matrix<Complex64>,
    vm: &[f64],
    va: &[f64],
    s: &[Complex64],
    angles: &[usize],
    magnitudes: &[usize],
) -> Matrix<f64> {
    let na = angles.len();
    let mut j = Matrix::zeros(na + magnitudes.len());
    // Zajednički izrazi: a = G cosθ + B sinθ, b = G sinθ - B cosθ.
    let ab = |i: usize, k: usize| {
        let (g, b) = (ybus[(i, k)].re, ybus[(i, k)].im);
        let (sin, cos) = (va[i] - va[k]).sin_cos();
        (g * cos + b * sin, g * sin - b * cos)
    };
    for (row, &i) in angles.iter().enumerate() {
        for (col, &k) in angles.iter().enumerate() {
            j[(row, col)] = if i == k {
                -s[i].im - ybus[(i, i)].im * vm[i] * vm[i]
            } else {
                vm[i] * vm[k] * ab(i, k).1
            };
        }
        for (col, &k) in magnitudes.iter().enumerate() {
            j[(row, na + col)] =
                if i == k { s[i].re / vm[i] + ybus[(i, i)].re * vm[i] } else { vm[i] * ab(i, k).0 };
        }
    }
    for (row, &i) in magnitudes.iter().enumerate() {
        for (col, &k) in angles.iter().enumerate() {
            j[(na + row, col)] = if i == k {
                s[i].re - ybus[(i, i)].re * vm[i] * vm[i]
            } else {
                -vm[i] * vm[k] * ab(i, k).0
            };
        }
        for (col, &k) in magnitudes.iter().enumerate() {
            j[(na + row, na + col)] =
                if i == k { s[i].im / vm[i] - ybus[(i, i)].im * vm[i] } else { vm[i] * ab(i, k).1 };
        }
    }
    j
}

fn branch_result(
    net: &Network,
    e: &Element,
    (from, vf): (Id, Complex64),
    (to, vt): (Id, Complex64),
    y: Admittances,
) -> BranchResult {
    let i_f = y.ff * vf + y.ft * vt;
    let i_t = y.tf * vf + y.tt * vt;
    let (sf, st) = (vf * i_f.conj() * S_BASE_MVA, vt * i_t.conj() * S_BASE_MVA);
    let ka = |i: Complex64, bus: Id| i.norm() * S_BASE_MVA / (3f64.sqrt() * net.vn(bus));
    let (i_from_ka, i_to_ka) = (ka(i_f, from), ka(i_t, to));
    let loading = match e.kind {
        Kind::Line { max_i_ka, k_load, .. } => i_from_ka.max(i_to_ka) / (max_i_ka * k_load),
        Kind::Transformer { sn_mva, vn_hv_kv, vn_lv_kv, .. } => {
            (i_from_ka * vn_hv_kv).max(i_to_ka * vn_lv_kv) * 3f64.sqrt() / sn_mva
        }
        _ => 0.0,
    };
    BranchResult {
        from,
        to,
        p_from_mw: sf.re,
        q_from_mvar: sf.im,
        p_to_mw: st.re,
        q_to_mvar: st.im,
        i_from_ka,
        i_to_ka,
        loading_percent: loading * 100.0,
    }
}

/// Raspodela snage čvora na izvore. Kruta mreža uzima ostatak aktivne snage, a
/// reaktivna se deli ravnomerno na sve izvore koji drže napon te sabirnice.
fn source_powers(
    net: &Network,
    index: &HashMap<Id, usize>,
    types: &[BusType],
    injected: &[Complex64],
    loads: &[Complex64],
) -> BTreeMap<Id, Complex64> {
    let mut at_bus: HashMap<usize, Vec<&Element>> = HashMap::new();
    for e in net.active() {
        if let Kind::Grid { bus, .. } | Kind::Generator { bus, .. } = e.kind
            && let Some(&i) = index.get(&bus)
        {
            at_bus.entry(i).or_default().push(e);
        }
    }
    let mut result = BTreeMap::new();
    for (i, sources) in at_bus {
        let total = (injected[i] + loads[i]) * S_BASE_MVA;
        let generated: f64 = sources
            .iter()
            .map(|e| if let Kind::Generator { p_mw, .. } = e.kind { p_mw } else { 0.0 })
            .sum();
        let grids = sources.iter().filter(|e| matches!(e.kind, Kind::Grid { .. })).count();
        debug_assert!(grids > 0 || types[i] == BusType::Pv);
        for e in &sources {
            let p = match e.kind {
                Kind::Generator { p_mw, .. } => p_mw,
                _ => (total.re - generated) / grids as f64,
            };
            result.insert(e.id, Complex64::new(p, total.im / sources.len() as f64));
        }
    }
    result
}
