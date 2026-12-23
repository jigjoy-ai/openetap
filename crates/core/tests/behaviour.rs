use openetap_core::catalog::{catalog, defaults};
use openetap_core::model::parse_quantity;
use openetap_core::shortcircuit::Case;
use openetap_core::{Kind, Network, loadflow, report, shortcircuit};

fn example(i: usize) -> Network {
    catalog().examples[i].build().unwrap()
}

#[test]
fn power_is_balanced() {
    let net = example(2);
    let lf = loadflow::solve(&net).unwrap();
    let generated: f64 = lf.sources.values().map(|s| s.re).sum();
    assert!((generated - (35.0 + 28.0) - lf.losses_mw()).abs() < 1e-6);
}

#[test]
fn disconnected_part_is_reported_not_solved() {
    let mut net = example(1);
    let line = net.elements.iter().find(|e| matches!(e.kind, Kind::Line { .. })).unwrap().id;
    net.get_mut(line).unwrap().in_service = false;
    let lf = loadflow::solve(&net).unwrap();
    assert_eq!(lf.unsupplied.len(), 2);
    assert_eq!(lf.buses.len(), 4);
    assert_eq!(shortcircuit::solve(&net, Case::Max).unwrap().buses.len(), 4);
}

#[test]
fn overload_reports_no_convergence() {
    let mut net = example(0);
    let load = net.elements.iter().find(|e| matches!(e.kind, Kind::Load { .. })).unwrap().id;
    let p = field(&net, load, "Aktivna snaga P").0;
    net.set_field(load, p, 50_000.0).unwrap();
    assert!(loadflow::solve(&net).unwrap_err().contains("konvergira"));
}

#[test]
fn missing_grid_and_empty_network_are_explained() {
    assert!(loadflow::solve(&Network::default()).unwrap_err().contains("krute mreže"));
    assert!(shortcircuit::solve(&Network::default(), Case::Max).is_err());
}

#[test]
fn line_between_voltage_levels_is_rejected() {
    let mut net = Network::default();
    let a = net.add(defaults::bus(10.0), 0.0, 0.0);
    let b = net.add(defaults::bus(0.4), 0.0, 100.0);
    net.add(defaults::line(a, b, 10.0), 0.0, 50.0);
    assert!(net.validate()[0].message.contains("različite napone"));
}

#[test]
fn conflicting_voltage_setpoints_are_rejected() {
    let mut net = example(0);
    let bus = net.elements[0].id;
    let generator = net.add(defaults::generator(bus, 20.0), 0.0, 0.0);
    net.set_field(generator, 1, 21_000.0).unwrap();
    assert!(loadflow::solve(&net).unwrap_err().contains("različit napon"));
}

#[test]
fn invalid_field_value_leaves_element_unchanged() {
    let mut net = example(0);
    let before = net.elements[0].clone();
    assert!(net.set_field(before.id, 0, -5.0).is_err());
    assert!(net.set_field(before.id, 0, f64::NAN).is_err());
    assert_eq!(net.elements[0], before);
}

#[test]
fn removing_bus_removes_what_hangs_on_it() {
    let mut net = example(0);
    let lv = net.elements[1].id;
    net.remove(lv);
    assert_eq!(net.elements.len(), 2);
}

#[test]
fn file_roundtrip_and_newer_version() {
    let net = example(2);
    assert_eq!(Network::from_json(&net.to_json()).unwrap(), net);
    let newer = net.to_json().replacen("\"version\": 7", "\"version\": 99", 1);
    assert!(Network::from_json(&newer).unwrap_err().contains("novije"));
}

#[test]
fn reports_render() {
    let mut net = example(2);
    net.name = "<b>A & B</b>".into();
    let lf = report::load_flow(&net, &loadflow::solve(&net).unwrap());
    let sc = report::short_circuit(&net, &shortcircuit::solve(&net, Case::Min).unwrap());
    let markdown = report::to_markdown(&lf);
    assert!(markdown.contains("| Sabirnica |") && !markdown.contains("NaN"));
    assert!(!markdown.contains("r.j."));
    let html = report::to_html(&net, &[("Tokovi snaga", lf), ("Kratak spoj", sc)]);
    assert!(html.contains("&lt;b&gt;A &amp; B") && !html.contains("NaN"));
}

#[test]
fn numbers_are_readable() {
    assert_eq!(report::num(-0.0, 3), "0,000");
    assert_eq!(report::num(-2.3e-13, 5), "0,00000");
    assert_eq!(report::num(1234.5, 1), "1234,5");
    assert_eq!(report::num(1.7e-11, 6), "1,7e-11");
}

fn field(net: &Network, id: u32, label: &str) -> (usize, String) {
    let mut e = net.get(id).unwrap().clone();
    let vn = net.vn_at(&e);
    let fields = e.fields(vn);
    let i = fields.iter().position(|f| f.label == label).unwrap();
    (i, fields[i].text())
}

#[test]
fn grid_voltage_is_entered_in_volts() {
    let mut net = example(0);
    let grid = net.elements[2].id;
    let (volts, text) = field(&net, grid, "Napon mreže");
    assert_eq!(text, "20000");
    net.set_field(grid, volts, 20_500.0).unwrap();
    let lf = loadflow::solve(&net).unwrap();
    assert!((lf.buses[&net.elements[0].id].vm_pu - 1.025).abs() < 1e-12);
}

#[test]
fn transformer_ratio_changes_secondary() {
    let mut net = example(0);
    let trafo = net.elements[3].id;
    let (ratio, text) = field(&net, trafo, "Prenosni odnos U1/U2");
    assert_eq!(text, "50");
    net.set_field(trafo, ratio, 48.0).unwrap();
    assert_eq!(field(&net, trafo, "Napon primara U1").1, "20000");
    assert_eq!(field(&net, trafo, "Napon sekundara U2").1, "416,666667");
    assert!(net.set_field(trafo, ratio, 0.0).is_err());
    let (power, text) = field(&net, trafo, "Nazivna snaga Sn");
    assert_eq!(text, "400");
    net.set_field(trafo, power, 630.0).unwrap();
    assert!(
        matches!(net.get(trafo).unwrap().kind, Kind::Transformer { sn_mva, .. } if sn_mva == 0.63)
    );
}

#[test]
fn transformer_adapts_to_its_buses() {
    let mut net = example(0);
    let (bus, trafo) = (net.elements[0].id, net.elements[3].id);
    net.set_field(bus, 0, 10_000.0).unwrap();
    assert!(net.validate()[0].message.contains("Prilagodi"));
    net.match_transformer_to_buses(trafo);
    assert_eq!(net.validate(), vec![]);
    assert_eq!(field(&net, trafo, "Prenosni odnos U1/U2").1, "25");
}

#[test]
fn quantities_accept_units_and_thousands() {
    let cases = [
        ("10000", "V", Some(10_000.0)),
        ("10 000", "V", Some(10_000.0)),
        ("10.000", "V", Some(10_000.0)),
        ("10 kV", "V", Some(10_000.0)),
        ("0,4kv", "V", Some(400.0)),
        ("400 V", "V", Some(400.0)),
        ("1.250", "kVA", Some(1250.0)),
        ("25 MVA", "kVA", Some(25_000.0)),
        ("250 kW", "MW", Some(0.25)),
        ("1.050", "MW", Some(1.05)),
        ("0.400", "V", Some(0.4)),
        ("10 MW", "V", None),
        ("abc", "V", None),
        ("", "V", None),
    ];
    for (text, unit, expected) in cases {
        let parsed = parse_quantity(text, unit);
        let same = match (parsed, expected) {
            (Some(a), Some(b)) => (a - b).abs() < 1e-9,
            (a, b) => a == b,
        };
        assert!(same, "{text} [{unit}]: {parsed:?}");
    }
}

/// Zbir impedansi komponenata mora dati isto što i matrica admitansi.
#[test]
fn impedance_method_agrees_with_matrix_on_radial_networks() {
    for (i, case) in [(0, Case::Max), (0, Case::Min), (1, Case::Max), (1, Case::Min)] {
        let net = example(i);
        let sc = shortcircuit::solve(&net, case).unwrap();
        for (&bus, f) in &sc.buses {
            let steps = shortcircuit::impedance_path(&net, &sc, bus).expect("radijalna mreža");
            assert!((steps.last().unwrap().sum_ohm - f.zk_ohm).norm() < 1e-9 * f.zk_ohm.norm());
        }
    }
}

#[test]
fn impedance_method_by_hand() {
    // Mreža 250 MVA, trafo 400 kVA 20/0,4 kV uk = 6 %, kvar na 0,4 kV.
    let net = example(0);
    let sc = shortcircuit::solve(&net, Case::Max).unwrap();
    let bus = net.elements[1].id;
    let steps = shortcircuit::impedance_path(&net, &sc, bus).unwrap();
    let grid = 1.1 * 400.0 * 400.0 / 250e6;
    assert!((steps[0].reduced_ohm().norm() - grid).abs() < 1e-12);
    let xt = (0.06f64.powi(2) - 0.01425f64.powi(2)).sqrt();
    let trafo = 0.06 * 400.0 * 400.0 / 400e3 * 0.95 * 1.1 / (1.0 + 0.6 * xt);
    assert!((steps[1].reduced_ohm().norm() - trafo).abs() < 1e-12);
}

#[test]
fn impedance_method_handles_parallel_and_refuses_ring() {
    let mut net = example(1);
    let line = net.elements.iter().find(|e| matches!(e.kind, Kind::Line { .. })).unwrap().clone();
    net.add(line.kind, 0.0, 0.0);
    let sc = shortcircuit::solve(&net, Case::Max).unwrap();
    let end = net.elements[4].id;
    let steps = shortcircuit::impedance_path(&net, &sc, end).unwrap();
    assert!(steps.iter().any(|s| s.elements.len() == 2));

    let ring = example(2);
    let sc = shortcircuit::solve(&ring, Case::Max).unwrap();
    for &bus in sc.buses.keys() {
        assert!(shortcircuit::impedance_path(&ring, &sc, bus).is_none());
        assert!(
            report::to_markdown(&report::impedance_method(&ring, &sc, bus)).contains("više puteva")
        );
    }
}

#[test]
fn volts_are_grouped() {
    assert_eq!(report::volts(107.649), "107\u{a0}649");
    assert_eq!(report::volts(0.39348), "393,5");
}

#[test]
fn single_phase_fault_by_hand() {
    // Sprega Dyn sa Z0 = Z1: nulta struja vidi samo trafo, a ne i mrežu ispred.
    let net = example(0);
    let sc = shortcircuit::solve(&net, Case::Max).unwrap();
    let (mv, lv) = (&sc.buses[&net.elements[0].id], &sc.buses[&net.elements[1].id]);
    let trafo = shortcircuit::impedance_ohm(&net, &net.elements[3], Case::Max, false).unwrap();
    assert!((lv.z0_ohm.unwrap() - trafo).norm() < 1e-12);
    let expected = 3f64.sqrt() * 1.1 * 0.4 / (2.0 * lv.zk_ohm + trafo).norm();
    assert!((lv.ikss1_ka - expected).abs() < 1e-9);
    // Mreža 20 kV je izolovana.
    assert_eq!((mv.z0_ohm, mv.ikss1_ka), (None, 0.0));
}

#[test]
fn neutral_resistor_limits_single_phase_current() {
    let mut net = example(0);
    let trafo = net.elements[3].id;
    let lv = net.elements[1].id;
    let (rn, _) = field(&net, trafo, "Otpor uzemljenja zvezdišta Rn");
    net.set_field(trafo, rn, 10.0).unwrap();
    let sc = shortcircuit::solve(&net, Case::Max).unwrap();
    let limit = 1.1 * 0.4 / 3f64.sqrt() / 10.0;
    assert!((sc.buses[&lv].ikss1_ka / limit - 1.0).abs() < 1e-3);
}

#[test]
fn zero_path_adds_up_to_matrix_result() {
    let net = example(1);
    for case in [Case::Max, Case::Min] {
        let sc = shortcircuit::solve(&net, case).unwrap();
        let mut earthed = 0;
        for (&bus, f) in &sc.buses {
            let steps = shortcircuit::zero_path(&net, &sc, bus);
            assert_eq!(steps.is_some(), f.z0_ohm.is_some());
            earthed += steps.is_some() as usize;
        }
        assert_eq!(earthed, 3);
    }
}

#[test]
fn version_1_files_get_zero_sequence_data() {
    let net = example(1);
    let mut json: serde_json::Value = serde_json::from_str(&net.to_json()).unwrap();
    json["version"] = 1.into();
    for e in json["elements"].as_array_mut().unwrap() {
        for key in ["earthed", "x0x1", "r0x0", "r0_ohm_km", "x0_ohm_km", "group", "z0z1", "rn_ohm"]
        {
            e.as_object_mut().unwrap().remove(key);
        }
    }
    assert_eq!(Network::from_json(&json.to_string()).unwrap(), net);
}

/// 100 A pri 400 V i cos φ 0,8: S = √3·400·100 = 69,28 kVA.
#[test]
fn load_is_entered_as_current_and_power_factor() {
    let mut net = example(0);
    let load = net.elements.iter().find(|e| matches!(e.kind, Kind::Load { .. })).unwrap().id;
    let set = |net: &mut Network, label: &str, v: f64| {
        let index = field(net, load, label).0;
        net.set_field(load, index, v)
    };
    let power = |net: &Network| net.get(load).unwrap().kind.demand().unwrap();
    let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} {b}");
    set(&mut net, "Struja I pri Un", 100.0).unwrap();
    set(&mut net, "Faktor snage cos φ", 0.8).unwrap();
    let s = 3f64.sqrt() * 0.4 * 0.1;
    close(power(&net).0, 0.8 * s);
    close(power(&net).1, 0.6 * s);
    // Promena struje čuva cos φ, a promena cos φ čuva struju.
    set(&mut net, "Struja I pri Un", 50.0).unwrap();
    close(power(&net).0, 0.4 * s);
    set(&mut net, "Faktor snage cos φ", 1.0).unwrap();
    close(power(&net).0, 0.5 * s);
    close(power(&net).1, 0.0);
    assert_eq!(field(&net, load, "Struja I pri Un").1, "50");
    assert!(set(&mut net, "Struja I pri Un", 0.0).is_err());
    assert!(set(&mut net, "Faktor snage cos φ", 1.1).is_err());

    // Potrošač bez snage je ispravan, i može da se zada strujom.
    set(&mut net, "Aktivna snaga P", 0.0).unwrap();
    set(&mut net, "Reaktivna snaga Q", 0.0).unwrap();
    assert_eq!(net.validate(), vec![]);
    assert!(set(&mut net, "Faktor snage cos φ", 0.9).is_err());
    set(&mut net, "Struja I pri Un", 100.0).unwrap();
    close(power(&net).0, 0.95 * s);
}

#[test]
fn line_resistance_follows_the_standard() {
    let mut net = Network::default();
    let a = net.add(defaults::bus(0.4), 0.0, 0.0);
    let b = net.add(defaults::bus(0.4), 0.0, 100.0);
    let id = net.add(defaults::line(a, b, 0.4), 0.0, 50.0);
    let line = |net: &Network| match net.get(id).unwrap().kind.clone() {
        Kind::Line { r_ohm_km, x_ohm_km, r0_ohm_km, max_i_ka, k_sc, material, .. } => {
            (r_ohm_km, x_ohm_km, r0_ohm_km, max_i_ka, k_sc, material)
        }
        _ => unreachable!(),
    };
    // IEC 60228: bakar 95 mm² 0,193 Ω/km; katalog daje i reaktansu i struju.
    net.set_conductor(id, "cu", 95.0);
    let (r, x, r0, i, k, _) = line(&net);
    assert_eq!((r, x, r0, i, k), (0.193, 0.0762, 0.772, 0.238, 115.0));
    // Aluminijum 300 mm² nije u katalogu: menjaju se otpor i koeficijent k.
    net.set_conductor(id, "al", 300.0);
    let (r, x, r0, i, k, _) = line(&net);
    assert_eq!((r, x, i, k), (0.1, 0.0762, 0.238, 76.0));
    assert!((r0 - 0.4).abs() < 1e-12);

    // Izmenjen standard menja i vod.
    let table = &catalog().parameters;
    let fields = net.standard.fields(table);
    let f = fields.iter().find(|f| f.key == "r20_al" && f.label.ends_with(" 300 mm²")).unwrap();
    net.set_standard_value(f.key, f.step, 0.11).unwrap();
    assert_eq!(line(&net).0, 0.11);

    // Upisan presek menja otpor, a upisan otpor važi umesto standarda.
    let index = field(&net, id, "Presek").0;
    net.set_field(id, index, 240.0).unwrap();
    assert_eq!(line(&net).0, 0.125);
    let index = field(&net, id, "Podužni otpor r na 20 °C").0;
    net.set_field(id, index, 0.2).unwrap();
    net.use_standard(catalog().standard("iec").unwrap());
    assert_eq!((line(&net).0, line(&net).5), (0.2, String::new()));
}

#[test]
fn older_files_get_the_conductor_without_changing_values() {
    let mut net = Network::default();
    let a = net.add(defaults::bus(0.4), 0.0, 0.0);
    let b = net.add(defaults::bus(0.4), 0.0, 100.0);
    let id = net.add(defaults::line(a, b, 0.4), 0.0, 50.0);
    net.set_conductor(id, "cu", 95.0);
    let expected = net.clone();
    let old = |r: f64| {
        let mut json: serde_json::Value = serde_json::from_str(&expected.to_json()).unwrap();
        json["version"] = 5.into();
        let line = json["elements"].as_array_mut().unwrap().last_mut().unwrap();
        line.as_object_mut().unwrap().remove("material");
        line["r_ohm_km"] = r.into();
        Network::from_json(&json.to_string()).unwrap()
    };
    assert_eq!(old(0.193), expected);
    let kept = old(0.2);
    assert!(matches!(&kept.get(id).unwrap().kind,
        Kind::Line { r_ohm_km, material, .. } if *r_ohm_km == 0.2 && material.is_empty()));
}

#[test]
fn every_cable_in_the_catalog_has_the_standard_resistance() {
    let standard = catalog().default_standard();
    for t in catalog().lines.iter().filter(|t| !t.material.is_empty()) {
        let r = standard.resistance_20(&t.material, t.section_mm2);
        assert_eq!(r, Some(t.r_ohm_km), "{}", t.name);
    }
}
