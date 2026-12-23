//! Krive uređaja prema tabelama iz kataloga, selektivnost, polazak i harmonici.

use openetap_core::catalog::{catalog, defaults};
use openetap_core::checks::{self, CheckKind};
use openetap_core::devices::{Protection, Purpose, devices_with};
use openetap_core::model::Breaker;
use openetap_core::{Id, Kind, Network, harmonics, starting};

fn device(device: &str, ir_a: f64, ii_a: f64) -> Protection {
    Protection::new(device, ir_a, ii_a).unwrap()
}

fn close(what: &str, ours: f64, reference: f64, relative: f64) {
    assert!((ours / reference - 1.0).abs() < relative, "{what}: naše {ours}, katalog {reference}");
}

fn motors() -> Network {
    catalog()
        .examples
        .iter()
        .find(|e| e.title.starts_with("Razvod sa dva"))
        .unwrap()
        .build()
        .unwrap()
}

fn id(net: &Network, name: &str) -> Id {
    net.elements.iter().find(|e| e.name == name).unwrap().id
}

/// MN03402002Z, 5.2.7: 41 s na 3·Ir i 5,4 s na 7,2·Ir, uz ±20 %.
#[test]
fn pkzm4_matches_printed_table() {
    let p = device("Pkzm463", 63.0, 1008.0);
    for (x, t) in [(3.0, 41.0), (7.2, 5.4)] {
        let (min, max) = p.times(x * 63.0);
        close("PKZM4 najkraće", min, 0.8 * t, 0.05);
        close("PKZM4 najduže", max, 1.2 * t, 0.05);
    }
    assert!(p.times(1300.0).1 <= 0.1);
}

/// IEC 60947-2: do 1,05·Ir nema okidanja za 2 h, na 1,3·Ir mora.
#[test]
fn nzm_overload_limits() {
    let p = device("Nzmc1", 160.0, 1280.0);
    assert!(p.times(1.05 * 160.0).0 > 7200.0);
    assert!(p.times(1.0 * 160.0).0.is_infinite());
    // Granice trenutnog okidanja su ±20 %.
    assert!(p.times(0.79 * 1280.0).0 > 1.0 && p.times(0.82 * 1280.0).0 < 0.05);
    assert!(p.times(1.19 * 1280.0).1 > 1.0 && p.times(1.23 * 1280.0).1 < 0.2);
}

/// Predavanje 2: 1,13·In bez isključenja za 1 h, 1,45·In sa njim, i opsezi B, C, D.
#[test]
fn miniature_breakers_follow_the_standard() {
    for (kind, low, high) in [("McbB", 3.0, 5.0), ("McbC", 5.0, 10.0), ("McbD", 10.0, 20.0)] {
        let p = device(kind, 16.0, high * 16.0);
        assert!(p.times(1.12 * 16.0).0.is_infinite());
        assert!(p.times(1.13 * 16.0).0 >= 3599.0);
        assert!(p.times(1.46 * 16.0).1 <= 3600.0);
        assert!(p.times((low - 0.05) * 16.0).0 >= 0.1);
        assert!(p.times((high - 0.05) * 16.0).1 > 0.1);
        assert!(p.times(high * 16.0).1 <= 0.1);
    }
}

#[test]
fn curves_never_rise_and_never_cross() {
    let all = [Purpose::Motor, Purpose::Distribution, Purpose::General];
    let all = all.into_iter().flat_map(devices_with);
    for d in all {
        let p = device(&d.device.id, d.rating.in_a, d.rating.ii_a);
        let mut last = (f64::INFINITY, f64::INFINITY);
        for k in 0..600 {
            let i = d.rating.in_a * 10f64.powf(k as f64 / 200.0);
            let t = p.times(i);
            assert!(t.0 <= t.1, "{}: {i} A, {t:?}", d.name());
            assert!(t.0 <= last.0 * 1.0001 && t.1 <= last.1 * 1.0001, "{}: {i} A", d.name());
            last = t;
        }
    }
}

/// IEC 60269: osigurači u odnosu 1,6 : 1 su selektivni, susedni nisu.
#[test]
fn fuse_selectivity() {
    let fuse = |a| device("FuseGg", a, 0.0);
    let limit = |up, down| fuse(up).selective_up_to(&fuse(down), 50_000.0);
    assert_eq!(limit(250.0, 63.0), 50_000.0);
    assert_eq!(limit(160.0, 80.0), 50_000.0);
    assert!(limit(63.0, 50.0) < 50_000.0);
    assert_eq!(fuse(125.0).let_through(20.0), Some(125_000.0));
    assert!(Protection::new("FuseGg", 70.0, 0.0).is_none());
}

#[test]
fn breakers_in_the_example_are_partly_selective() {
    let net = motors();
    let result = checks::solve(&net).unwrap();
    assert_eq!(result.selectivity.len(), 2);
    for s in &result.selectivity {
        assert_eq!(s.upstream, id(&net, "V1"));
        // Uzvodni prekidač sme trenutno da okine već na 0,8·1280 A.
        assert!(s.limit_a > 0.0 && s.limit_a <= 1024.0 && !s.full(), "{s:?}");
    }
    let v2 = &result.lines.iter().find(|(l, _)| *l == id(&net, "V2")).unwrap().1;
    let time = v2.get(CheckKind::DisconnectionTime).unwrap();
    assert!(time.left <= 0.2 && time.ok == Some(true));
    // Katalog NZMB1 pri 14,8 kA: oko 0,48·10⁶ A²s, daleko ispod kabla.
    close("I²t", v2.let_through.unwrap(), 0.48e6, 0.03);
}

#[test]
fn star_delta_start_is_gentler() {
    let mut net = motors();
    let direct = starting::solve(&net).unwrap();
    // Predavanje 9: motor 55 kW, In = 100 A, Ik/In = 7,3.
    close("In", direct[0].in_a, 100.0, 5e-3);
    close("Ip", direct[0].rated_start_a, 730.0, 5e-3);
    assert!(direct[0].start_a < direct[0].rated_start_a);
    assert!(!direct[0].trips());
    for e in &mut net.elements {
        if let Kind::Motor { star_delta, t_start_s, .. } = &mut e.kind {
            (*star_delta, *t_start_s) = (true, 8.0);
        }
    }
    let star = starting::solve(&net).unwrap();
    close("Ip/3", star[0].rated_start_a * 3.0, direct[0].rated_start_a, 1e-9);
    assert!(star[0].during_pu > direct[0].during_pu);
    assert!(star[0].torque_ratio < direct[0].torque_ratio);
}

#[test]
fn slow_direct_start_trips_the_breaker() {
    let mut net = motors();
    for e in &mut net.elements {
        if let Kind::Motor { t_start_s, .. } = &mut e.kind {
            *t_start_s = 15.0;
        }
    }
    assert!(starting::solve(&net).unwrap()[0].trips());
}

fn battery(p: f64, voltages: [f64; 4], sk: Option<f64>) -> harmonics::Battery {
    let mut net = Network::default();
    let bus = net.add(defaults::bus(0.4), 0.0, 0.0);
    let mut kind = defaults::capacitor_of(bus, 0.4, 0.1);
    if let Kind::Capacitor { detuning_percent, u3, u5, u7, u11, .. } = &mut kind {
        *detuning_percent = p;
        [*u3, *u5, *u7, *u11] = voltages;
    }
    let c = net.add(kind, 0.0, 0.0);
    harmonics::battery(&net, net.get(c).unwrap(), sk).unwrap()
}

/// Formule iz predavanja 7.
#[test]
fn capacitor_harmonics() {
    let plain = battery(0.0, [0.0, 5.0, 0.0, 0.0], Some(10.0));
    // Ih/I1 = h·Uh/U1.
    close("I5", plain.shares[1], 0.25, 1e-9);
    // Red rezonanse √(Sk/Qc).
    close("rezonansa", plain.resonance.unwrap(), 10.0, 1e-9);
    close("THDU", battery(0.0, [23.0, 11.0, 0.0, 0.0], None).thdu_percent, 25.5, 1e-3);
    // 7 % je 189 Hz, 14 % je 134 Hz, 5,67 % je 210 Hz.
    for (p, hz) in [(7.0, 189.0), (14.0, 134.0), (5.67, 210.0)] {
        close("podešenost", battery(p, [0.0; 4], None).tuned.unwrap() * 50.0, hz, 3e-3);
    }
    let choked = battery(7.0, [0.0, 5.0, 0.0, 0.0], Some(10.0));
    close("Uc", choked.uc_kv, 0.4 / 0.93, 1e-9);
    assert!(choked.resonance.unwrap() < 3.8 && choked.resonant_with().is_none());
}

/// Eaton MN03402003Z i MN03402002Z: štampana vremena okidanja, tropolno, ±20 %,
/// za donje i gornje podešenje skale: naziv, na 3·Ir i na 7,2·Ir.
#[test]
fn motor_breakers_match_the_printed_times() {
    type Printed = (&'static str, f64, f64, [f64; 2], [f64; 2]);
    let table: [Printed; 8] = [
        ("Pkzm0_0_16", 0.1, 0.16, [19.0, 18.0], [4.4, 4.3]),
        ("Pkzm0_1", 0.63, 1.0, [26.5, 25.0], [6.3, 6.0]),
        ("Pkzm0_4", 2.5, 4.0, [31.0, 29.5], [7.8, 7.3]),
        ("Pkzm0_10", 6.3, 10.0, [31.5, 28.0], [5.4, 5.0]),
        ("Pkzm0_16", 10.0, 16.0, [34.0, 31.0], [7.1, 6.5]),
        ("Pkzm0_32", 26.0, 32.0, [43.0, 39.0], [6.0, 5.6]),
        ("Pkzm416", 10.0, 16.0, [37.1, 31.5], [8.4, 7.4]),
        ("Pkzm440", 32.0, 40.0, [38.9, 38.9], [6.8, 6.8]),
    ];
    for (id, low, high, slow, fast) in table {
        for ir in [low, high] {
            let p = device(id, ir, 15.5 * high);
            for (x, t) in [(3.0, slow), (7.2, fast)] {
                let (min, max) = p.times(x * ir);
                close(id, min, 0.8 * t[0].min(t[1]), 0.08);
                close(id, max, 1.2 * t[0].max(t[1]), 0.08);
            }
        }
        // Van skale kriva nije poznata.
        assert!(Protection::new(id, high * 1.5, 100.0).is_none());
    }
}

/// Ispod donje granice okidanja (15,5·Iu − 20 %) sme da okine samo bimetal.
#[test]
fn magnetic_release_is_fifteen_times_the_rating() {
    for d in devices_with(Purpose::Motor).filter(|d| d.device.id.starts_with("Pkzm")) {
        let top = if d.rating.ir_max_a == 65.0 { 65.0 } else { d.rating.in_a };
        close(&d.name(), d.rating.ii_a, 15.5 * top, 2e-3);
        let p = device(&d.device.id, d.rating.in_a, d.rating.ii_a);
        assert!(p.times(0.79 * d.rating.ii_a).0 > 0.5, "{}", d.name());
        assert!(p.times(1.21 * d.rating.ii_a).1 <= 0.1, "{}", d.name());
    }
}

fn set(net: &mut Network, name: &str, breaker: Breaker) {
    let id = id(net, name);
    net.get_mut(id).unwrap().kind.set_breaker(breaker);
}

#[test]
fn motor_and_cabinet_breakers_are_checked() {
    let mut net = motors();
    let plain = checks::solve(&net).unwrap();
    assert!(plain.breakers.is_empty());
    let motor = net.elements.iter().find(|e| matches!(e.kind, Kind::Motor { .. })).unwrap();
    let (name, motor_id, bus) = (motor.name.clone(), motor.id, motor.kind.buses()[0]);
    let (in_a, _) = starting::rated(&net, &motor.kind).unwrap();
    let find = |id: &str, a: f64| {
        devices_with(Purpose::Motor)
            .find(|d| d.device.id == id && d.rating.ir_min_a <= a && a <= d.rating.ir_max_a)
            .unwrap()
    };

    // In je 100,3 A, pa je prva veličina koja odgovara NZMN2-M125.
    let fits = find("Nzmn2m", in_a);
    assert_eq!(fits.rating.in_a, 125.0);
    set(&mut net, &name, fits.set_to(in_a));
    let result = checks::solve(&net).unwrap();
    let (id, c) = &result.breakers[0];
    assert_eq!((*id, c.bus), (motor_id, bus));
    close("In", c.load_a, in_a, 1e-9);
    assert!(!c.failed(), "{:?}", c.checks);
    assert!(result.selectivity.iter().any(|s| s.downstream == motor_id));
    let start = &starting::solve(&net).unwrap()[0];
    assert!(start.trips_after_s.is_some() && !start.trips());

    // Preduga polazna struja obara i proveru sklopke.
    if let Kind::Motor { t_start_s, .. } = &mut net.get_mut(motor_id).unwrap().kind {
        *t_start_s = 60.0;
    }
    let slow = checks::solve(&net).unwrap();
    assert_eq!(slow.breakers[0].1.get(CheckKind::StartTrip).unwrap().ok, Some(false));
    assert!(starting::solve(&net).unwrap()[0].trips_at.is_some());

    // Premala sklopka: ni opterećenje ni opseg ne odgovaraju.
    let small = Breaker { ir_a: 90.0, ..find("Pkzm463", 60.0).set_to(60.0) };
    set(&mut net, &name, small);
    let bad = &checks::solve(&net).unwrap().breakers[0].1;
    let ok = |kind| bad.get(kind).unwrap().ok;
    assert_eq!(ok(CheckKind::ProtectionAboveLoad), Some(false));
    assert_eq!(ok(CheckKind::Setting), Some(false));
    assert_eq!(bad.get(CheckKind::Setting).unwrap().right, 65.0);
    assert_eq!(ok(CheckKind::StartTrip), None);
    assert!(bad.failed());
}

/// Glavni prekidač se poredi sa trafoom, i on je prvi ispred odvoda.
#[test]
fn main_breaker_guards_the_transformer() {
    let mut net = motors();
    let trafo = net.active().find_map(|e| match e.kind {
        Kind::Transformer { lv, .. } => Some(lv),
        _ => None,
    });
    let bus = trafo.unwrap();
    let rated = checks::transformer_a(&net, bus).unwrap();
    let main = Breaker { device: "Nzmn3".into(), ir_a: 500.0, ii_a: 4000.0, icu_ka: 50.0 };
    net.get_mut(bus).unwrap().kind.set_breaker(main);
    let result = checks::solve(&net).unwrap();
    let c = &result.breakers.iter().find(|(id, _)| *id == bus).unwrap().1;
    let overload = c.get(CheckKind::TransformerOverload).unwrap();
    assert_eq!((overload.left, overload.right), (500.0, rated));
    assert_eq!(overload.ok, Some(500.0 <= rated));
    // Kroz dovod ide isto što i kroz sekundar, samo svedeno na nazivni napon.
    let lf = openetap_core::loadflow::solve(&net).unwrap();
    let secondary = lf.branches.values().find(|b| b.to == bus && net.vn(b.from) > 1.0).unwrap();
    close("Ib", c.load_a, secondary.i_to_ka * 1000.0 * lf.buses[&bus].vm_pu, 1e-6);
    let first = result.lines.iter().find(|(_, l)| l.start == bus && l.protection.is_some());
    if let Some((line, _)) = first {
        assert!(result.selectivity.iter().any(|s| s.upstream == bus && s.downstream == *line));
    }
}

/// Fajl bez prekidača ostaje bez tog polja, a sa njim se vraća isti.
#[test]
fn breakers_survive_a_round_trip() {
    let mut net = motors();
    assert!(!net.to_json().contains("breaker"));
    let motor = net.elements.iter().find(|e| matches!(e.kind, Kind::Motor { .. })).unwrap().id;
    let b = Breaker { device: "Pkzm0_10".into(), ir_a: 8.5, ii_a: 155.0, icu_ka: 150.0 };
    net.get_mut(motor).unwrap().kind.set_breaker(b);
    assert_eq!(Network::from_json(&net.to_json()).unwrap(), net);
}
