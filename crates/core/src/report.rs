//! Postupak proračuna kao dokument: isti sadržaj ide u panel „Postupak“
//! (Markdown) i u izvezeni izveštaj (HTML za štampu).

use crate::catalog::catalog;
use crate::checks::{Check, CheckKind, Checks};
use crate::harmonics;
use crate::loadflow::{self, LoadFlow, S_BASE_MVA, z_base};
use crate::model::{Element, Id, Kind, Network};
use crate::shortcircuit::{self, Case, ShortCircuit, Zero};
use crate::standard::{key, shown};
use crate::starting::Start;
use num_complex::Complex64;
use std::fmt::Write;

pub enum Block {
    Heading(String),
    Text(String),
    Formula(String),
    Table { header: Vec<String>, rows: Vec<Vec<String>> },
}
use Block::*;

/// Matrice veće od ovoga se ne ispisuju, jer ih niko ne čita.
const MAX_MATRIX: usize = 10;

/// Napon u voltima, sa razmakom između hiljada: „9 984 V“ bez jedinice.
pub fn volts(kv: f64) -> String {
    let v = kv * 1000.0;
    let text = num(v, if v.abs() < 1000.0 { 1 } else { 0 });
    let (whole, rest) = text.split_once(',').map_or((text.as_str(), None), |(w, r)| (w, Some(r)));
    let digits = whole.trim_start_matches('-');
    let mut out = String::from(if whole.starts_with('-') { "-" } else { "" });
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    if let Some(rest) = rest {
        out.push(',');
        out += rest;
    }
    out
}

/// Broj sa decimalnim zarezom; vrlo mali brojevi idu u eksponencijalni zapis.
pub fn num(v: f64, decimals: usize) -> String {
    if !v.is_finite() {
        return "–".into();
    }
    // Šum zaokruživanja i negativna nula se pišu kao obična nula.
    let v = if v.abs() < 1e-12 { 0.0 } else { v };
    let smallest = 10f64.powi(-(decimals as i32));
    let text = if v != 0.0 && v.abs() < smallest / 2.0 {
        format!("{v:.1e}")
    } else {
        format!("{v:.decimals$}")
    };
    text.replace('.', ",")
}

pub fn complex(v: Complex64, decimals: usize) -> String {
    let sign = if v.im < 0.0 { '−' } else { '+' };
    format!("{} {sign} j{}", num(v.re, decimals), num(v.im.abs(), decimals))
}

fn table(header: &[&str], rows: Vec<Vec<String>>) -> Block {
    Table { header: header.iter().map(|h| h.to_string()).collect(), rows }
}

pub fn load_flow(net: &Network, lf: &LoadFlow) -> Vec<Block> {
    let t = &lf.trace;
    let name = |id: Id| net.name_of(id).to_string();
    let mut out = vec![
        Heading("1. Nazivni naponi".into()),
        table(
            &["Sabirnica", "Un [kV]"],
            t.order.iter().map(|&b| vec![name(b), num(net.vn(b), 2)]).collect(),
        ),
        Heading("2. Parametri grana".into()),
        Formula("vod: Z = (r + jx)·l,  Y = jω·c·l".into()),
        Formula("trafo: |Z| = uk/100 · Unn²/Sn, na strani sekundara,  t = Uvn·(1 + n·Δu)/Unn".into()),
        table(
            &["Grana", "Od", "Do", "Z [Ω]", "Y [µS]", "t"],
            lf.branches
                .iter()
                .filter_map(|(&id, b)| {
                    let e = net.get(id)?;
                    let (z, y, ratio) = loadflow::branch_parameters(net, e)?;
                    let zb = z_base(net.vn(b.to));
                    let turns = ratio * net.vn(b.from) / net.vn(b.to);
                    Some(vec![
                        name(id),
                        name(b.from),
                        name(b.to),
                        complex(z * zb, 5),
                        complex(y / zb * 1e6, 3),
                        num(turns, 4),
                    ])
                })
                .collect(),
        ),
        Heading("3. Matrica admitansi Y".into()),
        Text("Dijagonalni član je zbir admitansi svih grana na čvoru, a vandijagonalni je negativna admitansa grane između dva čvora, kod trafoa podeljena sa t. Sve je u simensima.".into()),
    ];
    let vn: Vec<f64> = t.order.iter().map(|&b| net.vn(b)).collect();
    let names: Vec<String> = t.order.iter().map(|&b| name(b)).collect();
    if names.len() <= MAX_MATRIX {
        out.push(matrix(&names, |r, c| complex(t.ybus[(r, c)] * S_BASE_MVA / (vn[r] * vn[c]), 4)));
    } else {
        out.push(Text(format!("Matrica je {0}×{0}, pa se ne ispisuje.", names.len())));
    }
    out.extend([
        Heading("4. Tipovi čvorova".into()),
        Text("Balansni čvor drži U i θ, PV čvor drži P i U, PQ čvor drži P i Q. Snage su pozitivne kad ulaze u mrežu. Proračun ne ograničava Q generatora.".into()),
        table(
            &["Sabirnica", "Tip", "P zadato [MW]", "Q zadato [Mvar]"],
            t.order
                .iter()
                .zip(&t.types)
                .zip(&t.scheduled)
                .map(|((&b, ty), s)| {
                    use loadflow::BusType::*;
                    let p = if *ty == Slack { "traži se".into() } else { num(s.re * S_BASE_MVA, 4) };
                    let q = if *ty == Pq { num(s.im * S_BASE_MVA, 4) } else { "traži se".into() };
                    vec![name(b), ty.label().into(), p, q]
                })
                .collect(),
        ),
        Heading("5. Njutn-Rafson".into()),
        Formula("Pi = Ui Σ Uk (Gik cos θik + Bik sin θik)".into()),
        Formula("Qi = Ui Σ Uk (Gik sin θik − Bik cos θik)".into()),
        Formula("J · [Δθ, ΔU] = [ΔP, ΔQ]".into()),
        Text(format!("Kreće se od nazivnog (ili zadatog) napona i θ = 0. Staje se kad je najveće odstupanje snage manje od {} VA.", num(loadflow::TOLERANCE_PU * S_BASE_MVA * 1e6, 2))),
    ]);
    if let Some((labels, j)) = &t.jacobian
        && labels.len() <= MAX_MATRIX
    {
        out.push(Text("Jakobijan u početnoj tački, u MW/rad i MW/kV (za Q u Mvar):".into()));
        // Prvo idu kolone za uglove, pa za napone PQ čvorova.
        let angles = t.types.iter().filter(|ty| **ty != loadflow::BusType::Slack).count();
        let pq = t.types.iter().zip(&vn).filter(|(ty, _)| **ty == loadflow::BusType::Pq);
        let columns: Vec<f64> =
            std::iter::repeat_n(1.0, angles).chain(pq.map(|(_, vn)| *vn)).collect();
        out.push(matrix(labels, |r, c| num(j[(r, c)] * S_BASE_MVA / columns[c], 3)));
    }
    let shown = names.len().min(MAX_MATRIX);
    let mut header = vec!["Iteracija".to_string(), "max |ΔS| [kVA]".to_string()];
    header.extend(names[..shown].iter().map(|n| format!("U {n} [V]")));
    out.push(Table {
        header,
        rows: t
            .iterations
            .iter()
            .enumerate()
            .map(|(k, it)| {
                let mut row = vec![k.to_string(), num(it.max_mismatch * S_BASE_MVA * 1000.0, 6)];
                row.extend(it.voltages[..shown].iter().zip(&vn).map(|(v, vn)| {
                    let (u, angle) = (volts(v.norm() * vn), v.arg().to_degrees());
                    format!("{u} ∠ {}°", num(angle, 3))
                }));
                row
            })
            .collect(),
    });
    out.push(Heading("6. Rezultati".into()));
    out.push(table(
        &["Sabirnica", "U [V]", "ΔU [%]", "θ [°]"],
        lf.buses
            .iter()
            .map(|(&b, r)| {
                vec![
                    name(b),
                    volts(r.vm_pu * r.vn_kv),
                    num((r.vm_pu - 1.0) * 100.0, 2),
                    num(r.va_deg, 3),
                ]
            })
            .collect(),
    ));
    out.push(table(
        &[
            "Grana",
            "P od [MW]",
            "Q od [Mvar]",
            "P do [MW]",
            "Q do [Mvar]",
            "Gubici [kW]",
            "Opterećenje [%]",
        ],
        lf.branches
            .iter()
            .map(|(&id, b)| {
                vec![
                    name(id),
                    num(b.p_from_mw, 4),
                    num(b.q_from_mvar, 4),
                    num(b.p_to_mw, 4),
                    num(b.q_to_mvar, 4),
                    num(b.loss_mw() * 1000.0, 2),
                    num(b.loading_percent, 1),
                ]
            })
            .collect(),
    ));
    out.push(table(
        &["Izvor", "P [MW]", "Q [Mvar]"],
        lf.sources.iter().map(|(&id, s)| vec![name(id), num(s.re, 4), num(s.im, 4)]).collect(),
    ));
    out.push(Text(format!("Ukupni gubici: {} kW.", num(lf.losses_mw() * 1000.0, 2))));
    if !lf.unsupplied.is_empty() {
        let names: Vec<String> = lf.unsupplied.iter().map(|&b| name(b)).collect();
        out.push(Text(format!("Bez napajanja: {}.", names.join(", "))));
    }
    out
}

fn matrix(names: &[String], cell: impl Fn(usize, usize) -> String) -> Block {
    let mut header = vec![String::new()];
    header.extend(names.iter().cloned());
    let rows = names
        .iter()
        .enumerate()
        .map(|(r, name)| {
            let mut row = vec![name.clone()];
            row.extend((0..names.len()).map(|c| cell(r, c)));
            row
        })
        .collect();
    Table { header, rows }
}

pub fn short_circuit(net: &Network, sc: &ShortCircuit) -> Vec<Block> {
    let max = sc.case == Case::Max;
    let mut out = vec![
        Heading("1. Pretpostavke".into()),
        Text(format!(
            "Tropolni, dvopolni i jednopolni (faza–zemlja) kratak spoj postupkom IEC 60909-0, {} struja. Faktori su iz standarda {}{}. Izvor na mestu kvara je c·Un/√3, a opterećenja, kapacitivnosti vodova i položaj regulatora se zanemaruju.",
            if max { "maksimalna" } else { "minimalna" },
            net.standard.name,
            if net.standard.use_kt() { "" } else { ", bez korekcije K_T" }
        )),
        Heading("2. Impedanse elemenata".into()),
    ];
    out.push(all_impedances(net, sc.case));
    out.push(Text("Impedansa transformatora je svedena na nižu naponsku stranu.".into()));
    out.push(Heading("3. Nulte impedanse elemenata".into()));
    out.push(all_zero_impedances(net, sc.case));
    out.push(Heading("4. Ekvivalentna impedansa i struje".into()));
    out.push(Text("Zk je dijagonalni član inverzne matrice admitansi, u Ω na naponu sabirnice sa kvarom. Faktor κ je po metodi C (ekvivalentna učestanost).".into()));
    out.push(Formula("Ik3″ = c·Un / (√3·|Zk|),  Ik2″ = (√3/2)·Ik3″,  Sk″ = √3·Un·Ik3″".into()));
    out.push(Formula("Ik1″ = √3·c·Un / |2·Zk + Z0|".into()));
    out.push(Formula("κ = 1,02 + 0,98·e^(−3R/X),  ip = κ·√2·Ik3″".into()));
    out.push(table(
        &[
            "Sabirnica",
            "Un [kV]",
            "c",
            "Zk [Ω]",
            "|Zk| [Ω]",
            "Ik3″ [kA]",
            "Ik2″ [kA]",
            "Z0 [Ω]",
            "Ik1″ [kA]",
            "Sk″ [MVA]",
            "κ",
            "ip [kA]",
        ],
        sc.buses
            .iter()
            .map(|(&b, f)| {
                vec![
                    net.name_of(b).into(),
                    num(f.vn_kv, 2),
                    num(f.c, 2),
                    complex(f.zk_ohm, 5),
                    num(f.zk_ohm.norm(), 5),
                    num(f.ikss_ka, 3),
                    num(f.ikss2_ka, 3),
                    f.z0_ohm.map_or("∞".into(), |z| complex(z, 5)),
                    num(f.ikss1_ka, 3),
                    num(f.skss_mva, 2),
                    num(f.kappa, 3),
                    num(f.ip_ka, 3),
                ]
            })
            .collect(),
    ));
    if sc.buses.values().any(|f| f.z0_ohm.is_none()) {
        out.push(Text(ISOLATED.into()));
    }
    out
}

const ISOLATED: &str = "Z0 = ∞ znači da nulta struja nema put do uzemljenog zvezdišta (izolovana mreža). Tada kroz mesto jednopolnog kvara teče samo mala kapacitivna struja vodova, koju ovaj proračun ne obuhvata, pa piše 0.";

/// Impedansa sa modulom: „5,4 + j15,4 mΩ“. Ispod 1 Ω je u mΩ.
pub fn impedance(z: Complex64) -> String {
    let (unit, scale) = if z.norm() < 1.0 { ("mΩ", 1000.0) } else { ("Ω", 1.0) };
    format!("{} {unit}", complex(z * scale, 3))
}

/// Podužni otpor voda na temperaturi `t_c`, Ω/km.
pub fn line_resistance(net: &Network, e: &Element, t_c: f64) -> Option<f64> {
    match e.kind {
        Kind::Line { r_ohm_km, .. } => Some(r_ohm_km * net.standard.heating(t_c)),
        _ => None,
    }
}

/// Redovi „R, X, Z“ koje panel prikazuje za jedan element, u Ω na njegovom
/// naponu. Za vod su to samo podužni otpor i reaktansa.
pub fn element_impedance(net: &Network, e: &Element) -> Vec<String> {
    let line = |label: &str, z: Complex64| {
        let (unit, scale) = if z.norm() < 1.0 { ("mΩ", 1000.0) } else { ("Ω", 1.0) };
        format!(
            "{label}: R = {}  X = {}  Z = {} {unit}",
            num(z.re * scale, 2),
            num(z.im * scale, 2),
            num(z.norm() * scale, 2)
        )
    };
    if let Kind::Line { x_ohm_km, end_temp_c, .. } = e.kind {
        return [20.0, end_temp_c]
            .into_iter()
            .map(|t| {
                let r = line_resistance(net, e, t).unwrap_or(f64::NAN);
                format!("{} °C:  r = {}  x = {} Ω/km", shown(t), num(r, 4), num(x_ohm_km, 4))
            })
            .collect();
    }
    let mut out = vec![];
    for (case, label) in [(Case::Max, "Max"), (Case::Min, "Min")] {
        out.extend(shortcircuit::impedance_ohm(net, e, case, false).map(|z| line(label, z)));
    }
    if let Some(zero) = shortcircuit::zero_sequence(net, e, Case::Max) {
        let (Zero::ToEarth(_, z) | Zero::Through(z)) = zero;
        out.push(line("Nulta", z));
    }
    out
}

/// Metoda impedansi za kvar na jednoj sabirnici.
pub fn impedance_method(net: &Network, sc: &ShortCircuit, fault: Id) -> Vec<Block> {
    let Some(f) = sc.buses.get(&fault) else {
        return vec![Text("Ova sabirnica nema napajanje, pa nema ni struje kratkog spoja.".into())];
    };
    // Na niskom naponu su impedanse reda mΩ.
    let (unit, scale) = if f.vn_kv < 1.0 { ("mΩ", 1000.0) } else { ("Ω", 1.0) };
    let z = |v: f64| num(v * scale, 4);
    let mut out = vec![Heading(format!(
        "Kvar na sabirnici {} ({})",
        net.name_of(fault),
        crate::model::nominal_voltage(f.vn_kv)
    ))];
    match shortcircuit::impedance_path(net, sc, fault) {
        Some(steps) => {
            out.push(Text("Put od izvora do mesta kvara je jedinstven, pa se impedanse svih komponenata svode na napon kvara i sabiraju.".into()));
            out.push(Formula(
                "R' = R·m,  X' = X·m,  m = proizvod (U2/U1)² transformatora do mesta kvara".into(),
            ));
            out.push(path_table(net, &steps, unit, scale, |e| impedance_steps(net, e, sc.case)));
        }
        None => {
            out.push(Text("Do mesta kvara vodi više puteva (prsten ili više izvora), pa impedanse ne mogu prosto da se saberu. Ispod su impedanse svih komponenata, a Zk je dobijeno svođenjem cele mreže preko matrice admitansi.".into()));
            out.push(all_impedances(net, sc.case));
        }
    }
    let (r, x, abs) = (f.zk_ohm.re, f.zk_ohm.im, f.zk_ohm.norm());
    out.push(Formula(format!("Zk = √(ΣR² + ΣX²) = √({}² + {}²) = {} {unit}", z(r), z(x), z(abs))));
    out.push(Formula(format!(
        "tropolni:  Ik3″ = c·Un / (√3·Zk) = {}·{} V / (√3·{} Ω) = {} kA",
        num(f.c, 2),
        volts(f.vn_kv),
        num(abs, 6),
        num(f.ikss_ka, 3)
    )));
    out.push(Formula(format!(
        "dvopolni:  Ik2″ = c·Un / (2·Zk) = (√3/2)·Ik3″ = {} kA",
        num(f.ikss2_ka, 3)
    )));
    out.push(Formula(format!(
        "udarna:    ip = κ·√2·Ik3″ = {}·√2·{} = {} kA",
        num(f.kappa, 3),
        num(f.ikss_ka, 3),
        num(f.ip_ka, 3)
    )));
    out.push(Formula(format!("snaga KS:  Sk″ = √3·Un·Ik3″ = {} MVA", num(f.skss_mva, 2))));

    out.push(Heading("Jednopolni kvar (faza–zemlja)".into()));
    let Some(z0) = f.z0_ohm else {
        out.push(Text(ISOLATED.into()));
        return out;
    };
    match shortcircuit::zero_path(net, sc, fault) {
        Some(steps) => {
            out.push(Text("Nulta struja se zatvara od mesta kvara do uzemljenog zvezdišta, pa se sabiraju samo nulte impedanse na tom putu.".into()));
            out.push(path_table(net, &steps, unit, scale, |e| zero_steps(net, e, sc.case)));
        }
        None => {
            out.push(Text("Nulta struja ima više puteva do zemlje, pa je Z0 dobijeno preko nulte matrice admitansi.".into()));
            out.push(all_zero_impedances(net, sc.case));
        }
    }
    let total = 2.0 * f.zk_ohm + z0;
    let loop_ohm = total / 3.0;
    out.push(Formula(format!("Z0 = {} + j{} {unit}", z(z0.re), z(z0.im))));
    out.push(Formula(format!(
        "2·Zk + Z0 = {} + j{},  |2·Zk + Z0| = {} {unit}",
        z(total.re),
        z(total.im),
        z(total.norm())
    )));
    out.push(Formula(format!(
        "jednopolni:  Ik1″ = √3·c·Un / |2·Zk + Z0| = √3·{}·{} V / {} Ω = {} kA",
        num(f.c, 2),
        volts(f.vn_kv),
        num(total.norm(), 6),
        num(f.ikss1_ka, 3)
    )));
    if f.vn_kv < 1.0 {
        let phase = f.vn_kv / 3f64.sqrt();
        out.push(Formula(format!(
            "petlja kvara (TN):  Zs = |2·Zk + Z0|/3 = {} {unit},  I = Uf/Zs = {} V / Zs = {} kA",
            z(loop_ohm.norm()),
            volts(phase),
            num(phase / loop_ohm.norm(), 3)
        )));
    }
    out
}

/// Provera kablova i zaštite, kabl po kabl.
pub fn cable_checks(net: &Network, checks: &Checks) -> Vec<Block> {
    let mut out = vec![Text("Struje opterećenja su iz tokova snaga, za nazivni napon. Najveća struja kratkog spoja uzima se na početku kabla, a najmanja jednopolna na kraju. Gde katalog uređaja daje propuštenu energiju I²t, koristi se ona, a inače Ith²·t bez ograničenja struje, što je na strani sigurnosti.".into())];
    for (id, c) in &checks.lines {
        let Some(e) = net.get(*id) else { continue };
        let Kind::Line {
            length_km, x_ohm_km, max_i_ka, k_load, k_sc, section_mm2, t_trip_s, ..
        } = e.kind
        else {
            continue;
        };
        let un = net.vn(c.start);
        out.push(Heading(format!("{}: {} → {}", e.name, net.name_of(c.start), net.name_of(c.end))));
        out.push(Formula(format!(
            "Ib = √(P² + Q²)/(√3·Un) = √({}² + {}²) kVA / (√3·{} V) = {} A",
            num(c.power.re * 1000.0, 2),
            num(c.power.im * 1000.0, 2),
            volts(un),
            num(c.load_a, 1)
        )));
        out.push(Formula(format!(
            "Iz = I0·k1·k2·k3 = {} A · {} = {} A",
            num(max_i_ka * 1000.0, 1),
            num(k_load, 4),
            num(c.capacity_a, 1)
        )));
        if un < 1.0 {
            out.push(Formula(format!(
                "u = 100·l·(P·r + Q·x)/Un² = {} %,  l = {} km, r = {} Ω/km, x = {} Ω/km;  Σu = {} %",
                num(c.drop_percent, 3),
                num(length_km, 3),
                num(c.r_hot, 4),
                num(x_ohm_km, 4),
                num(c.total_drop_percent, 3)
            )));
        }
        out.push(Formula(format!(
            "Ith = Ik3″·√(m + 1) = {} kA za t = {} s;  k·S = {}·{} A√s",
            num(c.thermal_ka, 3),
            num(t_trip_s, 3),
            num(k_sc, 0),
            num(section_mm2, 0)
        )));
        if let Some(energy) = c.let_through {
            out.push(Formula(format!(
                "propuštena energija po katalogu: I²t = {}·10⁶ A²s pri Ik3″ = {} kA",
                num(energy / 1e6, 3),
                num(c.ik_max_a / 1000.0, 2)
            )));
        }
        out.push(check_table(&c.checks));
    }
    for (id, c) in &checks.breakers {
        let motor = *id != c.bus;
        let name = catalog().device(&c.breaker.device).map_or("prekidač", |d| &d.name);
        out.push(Heading(format!(
            "{}: {name}",
            match motor {
                true => format!("{}, motorna zaštitna sklopka", net.name_of(*id)),
                false => format!("{}, glavni prekidač", net.name_of(*id)),
            }
        )));
        out.push(Formula(format!(
            "{} = {} A;  Ir = {} A,  Ii = {} A,  Icu = {} kA;  Ik3″ = {} kA",
            if motor { "In motora" } else { "Ib dovoda" },
            num(c.load_a, 2),
            shown(c.breaker.ir_a),
            shown(c.breaker.ii_a),
            shown(c.breaker.icu_ka),
            num(c.ik_max_a / 1000.0, 2)
        )));
        out.push(check_table(&c.checks));
    }
    if !checks.selectivity.is_empty() {
        out.push(Heading("Selektivnost".into()));
        out.push(Text("Porede se najduže vreme nizvodnog i najkraće vreme uzvodnog uređaja, sa tolerancijama. Dva osigurača se pri velikim strujama porede po I²t. Proizvođačke tabele selektivnosti dva prekidača mogu dati i više, jer uračunavaju ograničenje struje.".into()));
        out.push(table(
            &["Uzvodno", "Nizvodno", "Selektivno do [kA]", "Najveća Ik [kA]", "Ocena"],
            checks
                .selectivity
                .iter()
                .map(|s| {
                    vec![
                        net.name_of(s.upstream).into(),
                        net.name_of(s.downstream).into(),
                        num(s.limit_a / 1000.0, 2),
                        num(s.ik_max_a / 1000.0, 2),
                        if s.full() { "potpuna" } else { "delimična" }.into(),
                    ]
                })
                .collect(),
        ));
    }
    out
}

/// Jedna strana uslova, sa onoliko decimala koliko uslov traži.
pub fn check_value(check: &Check, v: f64) -> String {
    match check.kind {
        CheckKind::Thermal => format!("{}·10⁶", num(v / 1e6, 2)),
        _ if v.is_infinite() => "∞".into(),
        CheckKind::DisconnectionTime => num(v, 3),
        CheckKind::VoltageDrop | CheckKind::Breaking | CheckKind::Making => num(v, 2),
        CheckKind::StartTrip | CheckKind::Setting => num(v, 2),
        // Male sklopke imaju podešenja ispod jednog ampera.
        _ if v < 10.0 => num(v, 2),
        _ => num(v, 1),
    }
}

fn check_table(checks: &[Check]) -> Block {
    table(
        &["Uslov", "Levo", "Desno", "Ocena"],
        checks
            .iter()
            .map(|check| {
                let verdict = match check.ok {
                    Some(true) => "ispunjen",
                    Some(false) => "NIJE ispunjen",
                    None => "nema podataka",
                };
                vec![
                    check.kind.label().into(),
                    check_value(check, check.left),
                    check_value(check, check.right),
                    verdict.into(),
                ]
            })
            .collect(),
    )
}

/// Pokretanje motora, jedan po jedan.
pub fn motor_starts(net: &Network, starts: &[Start]) -> Vec<Block> {
    let mut out = vec![Text(format!(
        "Motor pri polasku je konstantna impedansa, pa mu struja opada sa naponom. Dozvoljeno je najviše {} % pada na motoru i {} % na ostalim sabirnicama ({}).",
        shown(net.standard.value(key::MOTOR_DROP)),
        shown(net.standard.value(key::BUS_DROP)),
        net.standard.name
    ))];
    for s in starts {
        let Some(e) = net.get(s.motor) else { continue };
        let Kind::Motor { ik_in, star_delta, .. } = e.kind else { continue };
        out.push(Heading(format!("{} na {}", e.name, net.name_of(s.bus))));
        out.push(Formula(format!(
            "Ip = {}·In{} = {} A;  pri stvarnom naponu {} A",
            num(ik_in, 2),
            if star_delta { "/3" } else { "" },
            num(s.rated_start_a, 1),
            num(s.start_a, 1)
        )));
        out.push(Formula(format!(
            "U pre = {} %,  U pri polasku = {} %,  pad = {} %",
            num(s.before_pu * 100.0, 2),
            num(s.during_pu * 100.0, 2),
            num(s.drop_percent(), 2)
        )));
        out.push(Formula(format!(
            "polazni moment = (U/Un)²{} = {} % nazivnog polaznog",
            if star_delta { "/3" } else { "" },
            num(s.torque_ratio * 100.0, 1)
        )));
        if let Some((bus, v)) = s.worst_other {
            out.push(Text(format!(
                "Najniži napon na ostalim sabirnicama: {} %, {}.",
                num(v * 100.0, 2),
                net.name_of(bus)
            )));
        }
        out.push(Text(match s.trips_after_s {
            None => "Kriva zaštite nije poznata, pa zalet nije proveren.".into(),
            Some(t) if t.is_infinite() => "Zaštita ne reaguje na polaznu struju.".into(),
            Some(t) => format!(
                "Zaštita {} može da isključi već posle {} s, a zalet traje {} s: {}.",
                s.trips_at.map_or("", |id| net.name_of(id)),
                num(t, 2),
                num(s.time_s, 2),
                if s.trips() { "motor NE MOŽE da se pokrene" } else { "u redu" }
            ),
        }));
    }
    out
}

/// Kondenzatorske baterije i viši harmonici.
pub fn battery(net: &Network, e: &Element, sk_mva: Option<f64>) -> Vec<String> {
    let Some(b) = harmonics::battery(net, e, sk_mva) else { return vec![] };
    let mut out = vec![
        format!("I1 = {} A,  C (trougao) = {} µF", num(b.i1_a, 1), num(b.c_delta_uf, 1)),
        format!("Napon na kondenzatoru = {} V", volts(b.uc_kv)),
        format!("THDU = {} %", num(b.thdu_percent, 1)),
        format!(
            "Ief = {} A = {}·I1{}",
            num(b.irms_a, 1),
            num(b.irms_a / b.i1_a, 2),
            match b.overloaded() {
                true => format!(", preko dozvoljenih {}", shown(b.current_limit)),
                false => String::new(),
            }
        ),
    ];
    if let Some(h) = b.tuned {
        out.push(format!(
            "Prigušnica {} mH, podešeno na {} Hz",
            num(b.l_mh, 3),
            num(h * net.f_hz, 0)
        ));
    }
    if let Some(h) = b.resonance {
        out.push(format!("Paralelna rezonansa na {}. harmoniku", num(h, 1)));
    }
    if let Some(h) = b.resonant_with() {
        out.push(format!("Opasno blizu {h}. harmonika: dodaj prigušnicu."));
    }
    out
}

/// Komponente na putu do kvara, svedene na njegov napon i redom sabrane.
fn path_table(
    net: &Network,
    steps: &[shortcircuit::Step],
    unit: &str,
    scale: f64,
    expression: impl Fn(&Element) -> String,
) -> Block {
    let z = |v: f64| num(v * scale, 4);
    let rows = steps
        .iter()
        .map(|s| {
            let elements: Vec<_> = s.elements.iter().filter_map(|&id| net.get(id)).collect();
            let names: Vec<&str> = elements.iter().map(|e| e.name.as_str()).collect();
            let own: Vec<String> = elements.iter().map(|e| expression(e)).collect();
            let reduced = s.reduced_ohm();
            vec![
                names.join(" ∥ "),
                own.join("; "),
                complex(s.own_ohm, 5),
                num(s.reduction, 6),
                z(reduced.re),
                z(reduced.im),
                z(s.sum_ohm.re),
                z(s.sum_ohm.im),
            ]
        })
        .collect();
    Table {
        header: vec![
            "Komponenta".into(),
            "Izraz".into(),
            "Z [Ω]".into(),
            "m".into(),
            format!("R' [{unit}]"),
            format!("X' [{unit}]"),
            format!("ΣR [{unit}]"),
            format!("ΣX [{unit}]"),
        ],
        rows,
    }
}

fn all_zero_impedances(net: &Network, case: Case) -> Block {
    let rows = net
        .active()
        .filter(|e| shortcircuit::impedance_ohm(net, e, case, false).is_some())
        .map(|e| match shortcircuit::zero_sequence(net, e, case) {
            Some(zero) => {
                let (place, z) = match zero {
                    Zero::ToEarth(bus, z) => (format!("{} – zemlja", net.name_of(bus)), z),
                    Zero::Through(z) => ("kroz element".into(), z),
                };
                vec![e.name.clone(), zero_steps(net, e, case), place, complex(z, 5)]
            }
            None => vec![e.name.clone(), "–".into(), "ne propušta".into(), "∞".into()],
        })
        .collect();
    table(&["Element", "Izraz", "Put nulte struje", "Z0 [Ω]"], rows)
}

fn zero_steps(net: &Network, e: &Element, case: Case) -> String {
    match e.kind {
        Kind::Grid { x0x1, r0x0, .. } => {
            format!("X0 = {}·X1, R0 = {}·X0", num(x0x1, 2), num(r0x0, 2))
        }
        Kind::Line { length_km, r0_ohm_km, x0_ohm_km, .. } => {
            let heating = heating_text(net, case);
            format!(
                "(r0{heating} + jx0)·l = ({}{heating} + j{})·{}",
                num(r0_ohm_km, 4),
                num(x0_ohm_km, 4),
                num(length_km, 3)
            )
        }
        Kind::Transformer { group, z0z1, rn_ohm, .. } => {
            let neutral = match rn_ohm {
                0.0 => String::new(),
                r => format!(" + 3·Rn = 3·{} Ω", num(r, 2)),
            };
            format!("{}: Z0 = {}·Z1{neutral}", group.name(), num(z0z1, 2))
        }
        _ => String::new(),
    }
}

fn all_impedances(net: &Network, case: Case) -> Block {
    let rows = net
        .active()
        .filter_map(|e| {
            let z = shortcircuit::impedance_ohm(net, e, case, false)?;
            Some(vec![e.name.clone(), impedance_steps(net, e, case), complex(z, 5)])
        })
        .collect();
    table(&["Element", "Izraz", "Z [Ω]"], rows)
}

/// Činilac kojim se otpor voda svodi na krajnju temperaturu.
fn heating_text(net: &Network, case: Case) -> String {
    match case {
        Case::Min => format!("·[1 + {}(θ − 20)]", shown(net.standard.value(key::ALPHA))),
        Case::Max => String::new(),
    }
}

fn impedance_steps(net: &Network, e: &Element, case: Case) -> String {
    match e.kind {
        Kind::Grid { bus, sk_max_mva, sk_min_mva, .. } => {
            let sk = if case == Case::Max { sk_max_mva } else { sk_min_mva };
            let vn = net.vn(bus);
            format!(
                "c·Un²/Sk″ = {}·{}²/{}",
                num(net.standard.c(vn, case), 2),
                num(vn, 2),
                num(sk, 1)
            )
        }
        Kind::Line { length_km, r_ohm_km, x_ohm_km, .. } => {
            let heating = heating_text(net, case);
            format!(
                "(r{heating} + jx)·l = ({}{heating} + j{})·{}",
                num(r_ohm_km, 4),
                num(x_ohm_km, 4),
                num(length_km, 3)
            )
        }
        Kind::Transformer { sn_mva, vn_lv_kv, vk_percent, .. } => format!(
            "KT·uk/100·Unn²/Sn = {}·{}·{}²/{}",
            num(shortcircuit::transformer_factor(net, e, case), 4),
            num(vk_percent / 100.0, 4),
            num(vn_lv_kv, 2),
            num(sn_mva, 3)
        ),
        Kind::Generator { rdss_ohm, xdss_pu, vn_kv, sn_mva, .. } => format!(
            "KG·(R + j·xd″·Un²/Sn) = {}·({} + j·{}·{}²/{})",
            num(shortcircuit::generator_factor(net, e), 4),
            num(rdss_ohm, 4),
            num(xdss_pu, 3),
            num(vn_kv, 2),
            num(sn_mva, 2)
        ),
        _ => String::new(),
    }
}

pub fn to_markdown(blocks: &[Block]) -> String {
    let escape = |s: &str| {
        s.replace('\\', "\\\\").replace('|', "\\|").replace('*', "\\*").replace('_', "\\_")
    };
    let row = |cells: &[String]| {
        let cells: Vec<String> = cells.iter().map(|c| escape(c)).collect();
        format!("| {} |\n", cells.join(" | "))
    };
    let mut out = String::new();
    for block in blocks {
        match block {
            Heading(h) => write!(out, "## {}\n\n", escape(h)).unwrap(),
            Text(t) => write!(out, "{}\n\n", escape(t)).unwrap(),
            Formula(f) => write!(out, "```\n{f}\n```\n\n").unwrap(),
            Table { header, rows } => {
                out += &row(header);
                out += &format!("|{}\n", " --- |".repeat(header.len()));
                rows.iter().for_each(|r| out += &row(r));
                out.push('\n');
            }
        }
    }
    out
}

/// Samostalna HTML strana. `sections` su naslov i blokovi svakog proračuna.
pub fn to_html(net: &Network, sections: &[(&str, Vec<Block>)]) -> String {
    let mut out = format!(
        "<!doctype html>\n<html lang=\"sr-Latn\"><meta charset=\"utf-8\"><title>{0}</title>\n<style>\
body{{font:14px/1.5 system-ui,sans-serif;max-width:60rem;margin:2rem auto;padding:0 1rem;color:#1a1d21}}\
h2{{margin-top:2.5rem;border-bottom:2px solid #1a1d21}}\
table{{border-collapse:collapse;margin:.75rem 0;font-variant-numeric:tabular-nums}}\
td,th{{border:1px solid #c5cad1;padding:.25rem .6rem;text-align:right}}\
td:first-child,th:first-child{{text-align:left}}\
pre{{background:#f3f4f6;padding:.4rem .7rem}}tr{{break-inside:avoid}}\
</style>\n<h1>{0}</h1>\n<p>Standard: {1}. {2} Hz.</p>\n<p>Izvori: {3}</p>\n<p>{4}</p>\n",
        escape_html(&net.name),
        escape_html(&net.standard.name),
        shown(net.f_hz),
        escape_html(&net.standard.sources),
        escape_html(&net.standard.note)
    );
    for (title, blocks) in sections {
        writeln!(out, "<h2>{}</h2>", escape_html(title)).unwrap();
        for block in blocks {
            match block {
                Heading(h) => writeln!(out, "<h3>{}</h3>", escape_html(h)).unwrap(),
                Text(t) => writeln!(out, "<p>{}</p>", escape_html(t)).unwrap(),
                Formula(f) => writeln!(out, "<pre>{}</pre>", escape_html(f)).unwrap(),
                Table { header, rows } => {
                    let row = |tag: &str, cells: &[String]| {
                        let cells: String = cells
                            .iter()
                            .map(|c| format!("<{tag}>{}</{tag}>", escape_html(c)))
                            .collect();
                        format!("<tr>{cells}</tr>\n")
                    };
                    out += "<table>\n";
                    out += &row("th", header);
                    rows.iter().for_each(|r| out += &row("td", r));
                    out += "</table>\n";
                }
            }
        }
    }
    out += "<p><small>Izrađeno u OpenETAP-u. Alat je za učenje, nije za izradu projektne dokumentacije.</small></p>\n</html>\n";
    out
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
