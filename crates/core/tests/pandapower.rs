//! Poredi naše rezultate sa pandapowerom. Reference pravi
//! `tools/validation/generate.py`.

use openetap_core::model::VectorGroup;
use openetap_core::shortcircuit::Case;
use openetap_core::{Id, Kind, Network, loadflow, shortcircuit, starting};
use std::collections::HashMap;
use std::path::PathBuf;

type Table = HashMap<Id, Vec<f64>>;

fn data(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn table(json: &serde_json::Value) -> Table {
    serde_json::from_value(json.clone()).unwrap()
}

fn close(what: &str, id: Id, ours: &[f64], reference: &[f64], relative: f64, absolute: f64) {
    assert_eq!(ours.len(), reference.len());
    for (k, (a, b)) in ours.iter().zip(reference).enumerate() {
        assert!(
            (a - b).abs() <= absolute + relative * b.abs(),
            "{what}, element {id}, vrednost {k}: naše {a}, pandapower {b}"
        );
    }
}

fn check(name: &str) {
    let net = Network::from_json(&data(&format!("{name}.json"))).unwrap();
    let expected: serde_json::Value =
        serde_json::from_str(&data(&format!("{name}.expected.json"))).unwrap();

    let yzn = net
        .elements
        .iter()
        .any(|e| matches!(e.kind, Kind::Transformer { group: VectorGroup::Yzn, .. }));
    let lf = loadflow::solve(&net).unwrap();
    let buses = table(&expected["load_flow"]["bus"]);
    assert_eq!(buses.len(), lf.buses.len());
    for (id, r) in buses {
        let b = &lf.buses[&id];
        close("napon", id, &[b.vm_pu, b.va_deg], &r, 0.0, 1e-6);
    }
    for (id, r) in table(&expected["load_flow"]["branch"]) {
        let b = &lf.branches[&id];
        let ours = [b.p_from_mw, b.q_from_mvar, b.p_to_mw, b.q_to_mvar, b.loading_percent];
        close("grana", id, &ours, &r, 1e-6, 1e-5);
    }
    for (id, r) in table(&expected["load_flow"]["source"]) {
        let s = lf.sources[&id];
        close("izvor", id, &[s.re, s.im], &r, 1e-6, 1e-5);
    }

    let starting = table(&expected["starting"]);
    if !starting.is_empty() {
        let starts = starting::solve(&net).unwrap();
        assert_eq!(starts.len(), starting.len());
        for s in starts {
            let Kind::Motor { cos_start, .. } = net.get(s.motor).unwrap().kind else { panic!() };
            let un = net.vn(s.bus);
            let p = 3f64.sqrt() * un * s.during_pu * s.start_a / 1000.0 * cos_start;
            close("polazak", s.motor, &[s.during_pu, p], &starting[&s.motor], 1e-6, 1e-8);
        }
    }

    for (case, key) in [(Case::Max, "short_circuit_max"), (Case::Min, "short_circuit_min")] {
        if expected[key].is_null() {
            continue;
        }
        let sc = shortcircuit::solve(&net, case).unwrap();
        let reference = table(&expected[key]);
        assert_eq!(reference.len(), sc.buses.len());
        for (id, r) in reference {
            let f = &sc.buses[&id];
            // Bez puta za nultu struju pandapower umesto nule vraća šum.
            // Yzn modeluje samo sa magnećenjem u nizu, što se sa našim Z0 ne može porediti.
            let skip = yzn || f.z0_ohm.is_none() && r[6] < 1e-6;
            let single = if skip { r[6] } else { f.ikss1_ka };
            let ours =
                [f.ikss_ka, f.skss_mva, f.ip_ka, f.zk_ohm.re, f.zk_ohm.im, f.ikss2_ka, single];
            close(key, id, &ours, &r, 1e-6, 1e-9);
        }
    }
}

#[test]
fn first_example() {
    check("primer1");
}
#[test]
fn radial_example() {
    check("primer2");
}
#[test]
fn ring_example() {
    check("primer3");
}
#[test]
fn motors_example() {
    check("primer4");
}
#[test]
fn compensation_example() {
    check("primer5");
}
#[test]
fn ieee9() {
    check("ieee9");
}
#[test]
fn ieee14() {
    check("ieee14");
}

#[test]
fn earthing_and_vector_groups() {
    check("uzemljenje");
}

/// Reference važe samo dok su ugrađeni primeri isti kao fajlovi iz kojih su nastale.
#[test]
fn builtin_examples_match_reference_files() {
    for (i, example) in openetap_core::catalog::catalog().examples.iter().enumerate() {
        let file = Network::from_json(&data(&format!("primer{}.json", i + 1))).unwrap();
        assert_eq!(example.build().unwrap(), file, "{}: pokreni export_examples", example.title);
    }
}
