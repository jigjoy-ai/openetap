//! Baza na disku i standardi iz nje.

use openetap_core::catalog::{Catalog, catalog};
use openetap_core::checks::{self, CheckKind};
use openetap_core::shortcircuit::{self, Case};
use openetap_core::standard::{Step, key};
use openetap_core::{Network, db};
use std::path::PathBuf;

/// Putanja za bazu u sopstvenom folderu, koji se briše na kraju testa.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("openetap-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn db(&self) -> PathBuf {
        self.0.join("openetap.db")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn execute(folder: &Folder, sql: &str) {
    rusqlite::Connection::open(folder.db()).unwrap().execute_batch(sql).unwrap();
}

fn motors() -> Network {
    catalog().examples.iter().find(|e| e.title.starts_with("Razvod")).unwrap().build().unwrap()
}

fn with(id: &str) -> Network {
    let mut net = motors();
    net.use_standard(catalog().standard(id).unwrap());
    net
}

fn limit(net: &Network, kind: CheckKind) -> Option<f64> {
    Some(checks::solve(net).unwrap().lines[0].1.get(kind)?.right)
}

#[test]
fn a_new_database_equals_the_built_in_content() {
    let folder = Folder::new("nova");
    for _ in 0..2 {
        let read: Catalog = db::load(&folder.db()).unwrap();
        assert_eq!(read.standards, catalog().standards);
        assert_eq!(read.devices, catalog().devices);
        assert_eq!(read.lines.len(), catalog().lines.len());
        assert_eq!(read.default_standard, "srps");
    }
}

/// Podaci koje korisnik upiše u bazu odmah važe, bez izmene programa.
#[test]
fn rows_added_by_the_user_are_used() {
    let folder = Folder::new("redovi");
    db::load(&folder.db()).unwrap();
    execute(
        &folder,
        "INSERT INTO line_type (name, over_kv, upto_kv, r_ohm_km, x_ohm_km, c_nf_km, max_i_ka,
             r0_ohm_km, x0_ohm_km, section_mm2, k_sc)
             VALUES ('Moj kabl', 0, 1, 0.1, 0.07, 0, 0.3, 0.4, 0.28, 150, 143);
         INSERT INTO standard (id, name, region, base, sources, note, ord)
             VALUES ('firma', 'Interni', 'Srbija', 'srps', '', '', 50);
         INSERT INTO standard_value VALUES ('firma', 'drop_own', 4);",
    );
    let read = db::load(&folder.db()).unwrap();
    assert!(read.lines_for(0.4).any(|t| t.name == "Moj kabl"));
    let own = read.standard("firma").unwrap();
    assert_eq!(own.value(key::DROP_OWN), 4.0);
    assert_eq!(own.c(0.4, Case::Max), 1.1, "ostalo se nasleđuje");
}

#[test]
fn an_edited_standard_is_saved_as_a_new_one() {
    let folder = Folder::new("svoj");
    db::load(&folder.db()).unwrap();
    let mut net = motors();
    net.use_standard(catalog().standard("srps").unwrap());
    net.set_standard_value(key::T_OFF, Some(1), 0.3).unwrap();
    assert!(net.standard.id.is_empty() && net.standard.name.ends_with("(izmenjen)"));
    assert!(net.set_standard_value(key::C_MAX, Some(0), 9.0).is_err());

    let id = db::save_standard(&folder.db(), &net.standard).unwrap();
    net.standard.id = id.clone();
    let read = db::load(&folder.db()).unwrap();
    assert_eq!(read.standard(&id), Some(&net.standard));
    assert_eq!(read.standard("srps"), catalog().standard("srps"), "ugrađeni ostaje isti");

    // Ponovno čuvanje menja isti red; prazna tabela se takođe pamti.
    net.standard.steps.insert(key::T_OFF.into(), vec![]);
    assert_eq!(db::save_standard(&folder.db(), &net.standard).unwrap(), id);
    db::set_default_standard(&folder.db(), &id).unwrap();
    let again = db::load(&folder.db()).unwrap();
    assert_eq!(again.standards.len(), catalog().standards.len() + 1);
    assert_eq!(again.default_standard(), &net.standard);
}

/// Nova verzija programa menja ugrađene redove, a korisnikove čuva.
#[test]
fn upgrade_keeps_user_rows() {
    let folder = Folder::new("verzija");
    db::load(&folder.db()).unwrap();
    let mut own = catalog().standard("iec").unwrap().clone();
    own.id.clear();
    own.name = "Moj".into();
    let id = db::save_standard(&folder.db(), &own).unwrap();
    db::set_default_standard(&folder.db(), &id).unwrap();
    // Standard koji nasleđuje ugrađeni mora da preživi zamenu ugrađenog.
    execute(
        &folder,
        "INSERT INTO standard (id, name, region, base, sources, note, ord)
             VALUES ('naslednik', 'N', '', 'srps', '', '', 60);
         UPDATE line_type SET r_ohm_km = 9 WHERE name = 'Kabl NYY 4x95';
         ALTER TABLE line_type DROP COLUMN material;
         ALTER TABLE device DROP COLUMN purpose;
         PRAGMA user_version = 1;",
    );
    let read = db::load(&folder.db()).unwrap();
    assert_eq!(read.default_standard, id);
    assert!(read.standard("naslednik").is_some());
    let r = |c: &Catalog| c.lines.iter().find(|t| t.name == "Kabl NYY 4x95").unwrap().r_ohm_km;
    assert_eq!(r(&read), r(catalog()));
}

#[test]
fn a_bad_database_is_refused_and_left_alone() {
    let folder = Folder::new("losa");
    let refused = || db::load(&folder.db()).err().expect("baza nije ispravna");
    execute(&folder, "CREATE TABLE tudja (x); INSERT INTO tudja VALUES (1);");
    assert!(refused().contains("nije OpenETAP"));
    std::fs::remove_file(folder.db()).unwrap();

    std::fs::write(folder.db(), "ovo nije baza, nego običan tekst od preko sto bajtova, da SQLite ne bi pomislio da je fajl prazan ili nov.").unwrap();
    refused();
    std::fs::remove_file(folder.db()).unwrap();

    db::load(&folder.db()).unwrap();
    execute(&folder, "PRAGMA user_version = 999;");
    assert!(refused().contains("novije verzije"));
    execute(
        &folder,
        "PRAGMA user_version = 3; UPDATE standard_value SET value = -5 WHERE key = 'alpha';",
    );
    assert!(refused().contains("mora biti između"));
}

#[test]
fn every_standard_solves_the_same_network() {
    for s in &catalog().standards {
        let net = with(&s.id);
        assert_eq!(net.validate(), vec![], "{}", s.name);
        checks::solve(&net).unwrap();
        let bus = s.value(key::BUS_KV);
        assert!(s.list(key::VOLTAGES).any(|v| v == bus), "{}: {bus} kV", s.name);
    }
}

#[test]
fn standards_change_the_results() {
    // Transformator je sopstveni; granica pada zavisi od propisa.
    for (id, drop) in [("srps", 8.0), ("rebt", 6.5), ("cei", 4.0), ("asnzs", 7.0), ("nec", 5.0)] {
        assert_eq!(limit(&with(id), CheckKind::VoltageDrop), Some(drop), "{id}");
    }
    assert_eq!(limit(&with("srps"), CheckKind::DisconnectionTime), Some(0.4));
    // NEC ne propisuje vreme, pa se proverava samo da li zaštita reaguje.
    assert_eq!(limit(&with("nec"), CheckKind::DisconnectionTime), None);
    assert!(limit(&with("nec"), CheckKind::Disconnection).is_some());

    let fault = |id: &str, case| {
        let net = with(id);
        let sc = shortcircuit::solve(&net, case).unwrap();
        let far = *sc.buses.keys().last().unwrap();
        (sc.buses[&far].c, sc.buses[&far].ikss_ka)
    };
    let (iec, bs) = (fault("iec", Case::Min), fault("bs", Case::Min));
    assert_eq!((iec.0, bs.0), (0.9, 0.95));
    assert!(bs.1 > iec.1);
    let (kt, textbook) = (fault("srps", Case::Max), fault("srps-skripta", Case::Max));
    assert!(textbook.1 > kt.1, "K_T je ovde veći od 1");
    assert_eq!(fault("nec", Case::Max).0, 1.0);
}

#[test]
fn disconnection_time_follows_the_voltage() {
    let s = catalog().standard("iec").unwrap();
    for (kv, t) in [(0.2, 0.8), (0.4, 0.4), (0.69, 0.2), (0.99, 0.1)] {
        assert_eq!(s.disconnection_s(kv), Some(t), "{kv} kV");
    }
}

#[test]
fn incomplete_or_disordered_tables_are_rejected() {
    let parameters = &catalog().parameters;
    let good = catalog().standard("srps").unwrap();
    good.check(parameters).unwrap();
    for steps in [
        vec![],
        vec![Step { upto: Some(1.0), value: 1.1 }],
        vec![Step { upto: Some(2.0), value: 1.1 }, Step { upto: Some(1.0), value: 1.1 }],
        vec![Step { upto: None, value: f64::NAN }],
    ] {
        let mut bad = good.clone();
        bad.steps.insert(key::C_MAX.into(), steps.clone());
        assert!(bad.check(parameters).is_err(), "{steps:?}");
    }
}

/// Fajl nosi svoj standard, a stari fajlovi dobijaju podrazumevani.
#[test]
fn files_carry_their_standard() {
    let net = with("bs");
    assert_eq!(Network::from_json(&net.to_json()).unwrap(), net);

    let mut old: serde_json::Value = serde_json::from_str(&motors().to_json()).unwrap();
    old["version"] = 4.into();
    old.as_object_mut().unwrap().remove("standard");
    let read = |old: &serde_json::Value| Network::from_json(&old.to_string()).unwrap().standard;
    assert_eq!(&read(&old), catalog().default_standard());
    old["use_kt"] = false.into();
    let without = read(&old);
    assert!(!without.use_kt() && without.id.is_empty());
}
