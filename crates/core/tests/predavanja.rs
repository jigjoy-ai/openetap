//! Rezultati ručno rađenih primera iz predavanja FTN-a.

use num_complex::Complex64;
use openetap_core::catalog::catalog;
use openetap_core::checks::{self, CheckKind};
use openetap_core::shortcircuit::{self, Case};
use openetap_core::{Id, Kind, Network};

fn example(title: &str) -> Network {
    catalog().examples.iter().find(|e| e.title.starts_with(title)).unwrap().build().unwrap()
}

fn id(net: &Network, name: &str) -> Id {
    net.elements.iter().find(|e| e.name.starts_with(name)).unwrap().id
}

fn close(what: &str, ours: f64, lecture: f64, relative: f64) {
    assert!((ours / lecture - 1.0).abs() < relative, "{what}: naše {ours}, predavanje {lecture}");
}

#[test]
fn three_phase_faults() {
    let net = example("Razvod sa dva motora");
    let sc = shortcircuit::solve(&net, Case::Max).unwrap();
    for (bus, z, ik, ip) in
        [("KS0", 10.51, 24.17, 52.37), ("KS1", 17.15, 14.81, 23.50), ("KS2", 49.26, 5.16, 7.46)]
    {
        let f = &sc.buses[&id(&net, bus)];
        close(bus, f.zk_ohm.norm() * 1000.0, z, 2e-3);
        close(bus, f.ikss_ka, ik, 2e-3);
        close(bus, f.ip_ka, ip, 2e-3);
    }
}

#[test]
fn fault_loop() {
    // Predavanje o kablovima za petlju koristi nešto drugačije reaktanse i trafo.
    let mut net = example("Razvod sa dva motora");
    for e in &mut net.elements {
        match &mut e.kind {
            Kind::Line { length_km, x_ohm_km, x0_ohm_km, .. } => {
                *x_ohm_km = if *length_km == 0.045 { 0.0975 } else { 0.101 };
                *x0_ohm_km = 4.0 * *x_ohm_km;
            }
            Kind::Transformer { vkr_percent, .. } => *vkr_percent = 0.8,
            _ => {}
        }
    }
    let sc = shortcircuit::solve(&net, Case::Max).unwrap();
    let f = &sc.buses[&id(&net, "KS2")];
    let loop_ohm = (2.0 * f.zk_ohm + f.z0_ohm.unwrap()).norm() / 3.0;
    close("petlja", 230.0 / loop_ohm / 1000.0, 2.057, 3e-3);
}

#[test]
fn voltage_drop() {
    let s = |p: f64, tg: f64| Complex64::new(p, p * tg);
    let main = checks::voltage_drop_percent(s(0.085, 0.602), 0.045, 0.18, 0.0975, 0.4);
    let motor = checks::voltage_drop_percent(s(0.055, 0.59), 0.1, 0.473, 0.101, 0.4);
    close("NYY 4x95", main, 0.574, 6e-3);
    close("NYY 3x50/35", motor, 1.83, 3e-3);
    // Tabela uz primer 5 o kompenzaciji: 100 m, N2XY 4x120. Uz nju piše 100 kW,
    // ali su i struje i padovi u njoj za 170 kW.
    for (cos, percent) in [(0.25f64, 4.965), (0.5, 3.372), (0.7, 2.842), (0.9, 2.443)] {
        let u = checks::voltage_drop_percent(s(0.17, cos.acos().tan()), 0.1, 0.196, 0.07, 0.4);
        close("tabela", u, percent, 2e-3);
    }
}

#[test]
fn compensation() {
    let net = example("Kompenzacija");
    let load = net.elements.iter().find(|e| matches!(e.kind, Kind::Load { .. })).unwrap();
    let c = checks::compensation(&net, load).unwrap();
    close("I pre", c.current_a, 350.5, 1e-3);
    close("I posle", c.current_after_a, 272.6, 1e-3);
    close("Qc", c.qc_mvar * 1000.0, 91.0, 1e-2);
    close("gubici", c.loss_cut_percent, 39.5, 2e-3);
}

#[test]
fn cables_of_the_example_pass() {
    let net = example("Razvod sa dva motora");
    let result = checks::solve(&net).unwrap();
    assert_eq!(result.lines.len(), 3);
    for (line, c) in &result.lines {
        for check in &c.checks {
            assert_eq!(check.ok, Some(true), "{}: {check:?}", net.name_of(*line));
        }
    }
    // Motor 55 kW po natpisnoj pločici vuče 100 A.
    close("In", result.lines[1].1.load_a, 100.0, 5e-3);
    // Dozvoljena energija kablova.
    close("k²S²", result.lines[0].1.get(CheckKind::Thermal).unwrap().right, 119.36e6, 1e-3);
    close("k²S²", result.lines[1].1.get(CheckKind::Thermal).unwrap().right, 33.06e6, 1e-3);
}

#[test]
fn undersized_cable_is_caught() {
    let mut net = example("Razvod sa dva motora");
    let line = net.elements.iter_mut().filter(|e| matches!(e.kind, Kind::Line { .. })).nth(1);
    if let Some(Kind::Line { max_i_ka, section_mm2, length_km, .. }) = line.map(|e| &mut e.kind) {
        (*max_i_ka, *section_mm2, *length_km) = (0.08, 4.0, 0.6);
    }
    let c = &checks::solve(&net).unwrap().lines[1].1;
    for kind in [
        CheckKind::Ampacity,
        CheckKind::VoltageDrop,
        CheckKind::Thermal,
        CheckKind::DisconnectionTime,
    ] {
        assert_eq!(c.get(kind).unwrap().ok, Some(false), "{kind:?}");
    }
}
