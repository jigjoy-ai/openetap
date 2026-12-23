//! SQLite baza sa svim podacima: standardi, katalozi, krive uređaja, početne
//! vrednosti i primeri. U programu su samo šema i početni sadržaj, kojim se
//! puni nova baza; posle toga se sve čita iz fajla, koji korisnik sme da menja.

use crate::catalog::{Catalog, Example, LineType, Template, TransformerType};
use crate::devices::{Curve, CurveKind, Device, Purpose, Rating};
use crate::model::{Kind, VectorGroup};
use crate::standard::{Parameter, Standard, Step, key};
use rusqlite::{Connection, Row, params};
use std::path::{Path, PathBuf};

const SCHEMA: &str = include_str!("../data/schema.sql");
const SEED: &str = include_str!("../data/seed.sql");
/// Verzija ugrađenog sadržaja. Povećati posle svake izmene `seed.sql`.
const SEED_VERSION: i64 = 3;

/// Uobičajeno mesto baze za ovog korisnika; `OPENETAP_DB` ga menja.
pub fn default_path() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(path) = var("OPENETAP_DB") {
        return Some(path);
    }
    let folder = if cfg!(target_os = "macos") {
        std::env::home_dir()?.join("Library/Application Support/OpenETAP")
    } else if cfg!(windows) {
        var("APPDATA")?.join("OpenETAP")
    } else {
        var("XDG_DATA_HOME")
            .or_else(|| Some(std::env::home_dir()?.join(".local/share")))?
            .join("openetap")
    };
    Some(folder.join("openetap.db"))
}

/// Čita bazu iz fajla. Ako je nema, pravi je i puni početnim sadržajem.
pub fn load(path: &Path) -> Result<Catalog, String> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|e| format!("Folder {} ne može da se napravi: {e}", folder.display()))?;
    }
    let mut db = connect(path)?;
    prepare(&mut db)?;
    let mut catalog = read(&db)?;
    catalog.path = Some(path.into());
    Ok(catalog)
}

/// Početni sadržaj, bez fajla na disku.
pub(crate) fn built_in() -> Catalog {
    let mut db = Connection::open_in_memory().expect("SQLite u memoriji");
    prepare(&mut db).and_then(|()| read(&db)).expect("ugrađena baza je proverena testom")
}

fn sql(e: rusqlite::Error) -> String {
    format!("Greška u bazi: {e}")
}

fn connect(path: &Path) -> Result<Connection, String> {
    let db = Connection::open(path)
        .map_err(|e| format!("Baza {} ne može da se otvori: {e}", path.display()))?;
    db.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 2000;").map_err(sql)?;
    Ok(db)
}

fn prepare(db: &mut Connection) -> Result<(), String> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(sql)?;
    if version == SEED_VERSION {
        return Ok(());
    }
    if version > SEED_VERSION {
        return Err("Baza je iz novije verzije OpenETAP-a.".into());
    }
    let tables: i64 =
        db.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0)).map_err(sql)?;
    if version == 0 && tables > 0 {
        return Err("Fajl je SQLite baza, ali nije OpenETAP-ova.".into());
    }
    let change = db.transaction().map_err(sql)?;
    if version == 0 {
        change.execute_batch(SCHEMA).map_err(sql)?;
    } else {
        if version < 2 {
            let add = "ALTER TABLE line_type ADD COLUMN material TEXT NOT NULL DEFAULT ''";
            change.execute(add, []).map_err(sql)?;
        }
        if version < 3 {
            let add = "ALTER TABLE device ADD COLUMN purpose TEXT NOT NULL DEFAULT 'general'
                       CHECK (purpose IN ('motor', 'distribution', 'general'))";
            change.execute(add, []).map_err(sql)?;
        }
        // Ugrađeni redovi se menjaju novima, a korisnikovi i podešavanja ostaju.
        change.execute_batch("PRAGMA defer_foreign_keys = ON;").map_err(sql)?;
        for table in ["example", "transformer_type", "line_type", "device", "standard"] {
            change.execute(&format!("DELETE FROM {table} WHERE builtin = 1"), []).map_err(sql)?;
        }
        change
            .execute_batch("DELETE FROM template; DELETE FROM parameter; DELETE FROM vector_group;")
            .map_err(sql)?;
    }
    change.execute_batch(SEED).map_err(sql)?;
    change.pragma_update(None, "user_version", SEED_VERSION).map_err(sql)?;
    change.commit().map_err(sql)
}

/// Svi redovi upita.
fn rows<T>(
    db: &Connection,
    query: &str,
    row: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>, String> {
    let mut statement = db.prepare(query).map_err(sql)?;
    let out = statement.query_map([], row).map_err(sql)?.collect::<Result<_, _>>();
    out.map_err(sql)
}

fn read(db: &Connection) -> Result<Catalog, String> {
    let parameters = rows(
        db,
        "SELECT key, grp, label, unit, step_unit, min, max FROM parameter ORDER BY ord",
        |r| {
            Ok(Parameter {
                key: r.get(0)?,
                group: r.get(1)?,
                label: r.get(2)?,
                unit: r.get(3)?,
                step_unit: r.get(4)?,
                min: r.get(5)?,
                max: r.get(6)?,
            })
        },
    )?;
    if let Some(missing) = key::ALL.iter().find(|k| !parameters.iter().any(|p| p.key == **k)) {
        return Err(format!("U bazi nema parametra „{missing}“."));
    }
    let (standards, built_in_standards) = read_standards(db, &parameters)?;
    let default_standard: String = db
        .query_row("SELECT value FROM setting WHERE key = 'default_standard'", [], |r| r.get(0))
        .map_err(sql)?;
    if !standards.iter().any(|s| s.id == default_standard) {
        return Err(format!("U bazi nema podrazumevanog standarda „{default_standard}“."));
    }

    let lines = rows(
        db,
        "SELECT name, over_kv, upto_kv, r_ohm_km, x_ohm_km, c_nf_km, max_i_ka, r0_ohm_km,
                x0_ohm_km, section_mm2, k_sc, material FROM line_type ORDER BY ord, name",
        |r| {
            Ok(LineType {
                name: r.get(0)?,
                over_kv: r.get(1)?,
                upto_kv: r.get(2)?,
                r_ohm_km: r.get(3)?,
                x_ohm_km: r.get(4)?,
                c_nf_km: r.get(5)?,
                max_i_ka: r.get(6)?,
                r0_ohm_km: r.get(7)?,
                x0_ohm_km: r.get(8)?,
                section_mm2: r.get(9)?,
                k_sc: r.get(10)?,
                material: r.get(11)?,
            })
        },
    )?;
    let group = |name: String| {
        VectorGroup::ALL
            .into_iter()
            .find(|g| g.name() == name)
            .ok_or(format!("Baza sadrži nepoznatu spregu „{name}“."))
    };
    let mut groups = vec![];
    for (name, z0z1) in rows(db, "SELECT name, z0z1 FROM vector_group", |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
    })? {
        groups.push((group(name)?, z0z1));
    }
    if let Some(g) = VectorGroup::ALL.iter().find(|g| !groups.iter().any(|(k, _)| k == *g)) {
        return Err(format!("U bazi nema sprege {}.", g.name()));
    }
    let transformers = rows(
        db,
        "SELECT name, sn_mva, vn_hv_kv, vn_lv_kv, vk_percent, vkr_percent, pfe_kw, i0_percent,
                tap_step_percent, vector_group FROM transformer_type ORDER BY ord, name",
        |r| {
            Ok((
                TransformerType {
                    name: r.get(0)?,
                    sn_mva: r.get(1)?,
                    vn_hv_kv: r.get(2)?,
                    vn_lv_kv: r.get(3)?,
                    vk_percent: r.get(4)?,
                    vkr_percent: r.get(5)?,
                    pfe_kw: r.get(6)?,
                    i0_percent: r.get(7)?,
                    tap_step_percent: r.get(8)?,
                    group: VectorGroup::default(),
                },
                r.get::<_, String>(9)?,
            ))
        },
    )?
    .into_iter()
    .map(|(t, name)| Ok(TransformerType { group: group(name)?, ..t }))
    .collect::<Result<_, String>>()?;

    let mut templates = vec![];
    for (name, from_kv, hv_from_kv, data) in rows(
        db,
        "SELECT kind, from_kv, hv_from_kv, data FROM template ORDER BY kind, from_kv, hv_from_kv",
        |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?, r.get::<_, String>(3)?)),
    )? {
        let data: Kind = serde_json::from_str(&data)
            .map_err(|e| format!("Početne vrednosti za „{name}“ u bazi nisu ispravne: {e}"))?;
        templates.push(Template { name, from_kv, hv_from_kv, data });
    }
    for name in Template::REQUIRED {
        if !templates.iter().any(|t| t.name == *name && t.from_kv <= 0.0 && t.hv_from_kv <= 0.0) {
            return Err(format!("U bazi nema početnih vrednosti za „{name}“ od 0 kV."));
        }
    }

    let examples =
        rows(db, "SELECT title, standard, data FROM example ORDER BY ord, title", |r| {
            Ok(Example { title: r.get(0)?, standard: r.get(1)?, data: r.get(2)? })
        })?;
    if examples.is_empty() {
        return Err("U bazi nema nijednog primera.".into());
    }

    Ok(Catalog {
        path: None,
        parameters,
        standards,
        built_in_standards,
        default_standard,
        lines,
        transformers,
        groups,
        devices: read_devices(db)?,
        templates,
        examples,
    })
}

/// Standardi redom, sa vrednostima nasleđenim preko `base`, i id-jevi ugrađenih.
fn read_standards(
    db: &Connection,
    parameters: &[Parameter],
) -> Result<(Vec<Standard>, Vec<String>), String> {
    let mut own = rows(
        db,
        "SELECT id, name, region, sources, note, base, builtin FROM standard ORDER BY ord, name",
        |r| {
            let standard = Standard {
                id: r.get(0)?,
                name: r.get(1)?,
                region: r.get(2)?,
                sources: r.get(3)?,
                note: r.get(4)?,
                ..Default::default()
            };
            Ok((standard, r.get::<_, Option<String>>(5)?, r.get::<_, bool>(6)?))
        },
    )?;
    for (id, key, value) in rows(db, "SELECT standard, key, value FROM standard_value", |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, f64>(2)?))
    })? {
        if let Some((s, ..)) = own.iter_mut().find(|(s, ..)| s.id == id) {
            s.values.insert(key, value);
        }
    }
    let steps = "SELECT standard, key, upto, value FROM standard_step
                 ORDER BY upto IS NULL, upto, value";
    for (id, key, upto, value) in rows(db, steps, |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<f64>>(2)?,
            r.get::<_, Option<f64>>(3)?,
        ))
    })? {
        if let Some((s, ..)) = own.iter_mut().find(|(s, ..)| s.id == id) {
            let table = s.steps.entry(key).or_default();
            table.extend(value.map(|value| Step { upto, value }));
        }
    }
    // Svoj standard sačuvan u starijoj verziji nema parametre dodate posle nje.
    let root = own.iter().find(|(_, base, built_in)| *built_in && base.is_none());
    let mut out = vec![];
    for (standard, base, _) in &own {
        let mut full = standard.clone();
        let mut next = base.as_deref();
        for _ in 0..own.len() {
            let Some((parent, above, _)) = next.and_then(|b| own.iter().find(|(s, ..)| s.id == b))
            else {
                break;
            };
            full.complete(parent);
            next = above.as_deref();
        }
        if let Some((root, ..)) = root {
            full.complete(root);
        }
        full.check(parameters)?;
        out.push(full);
    }
    let built_in = own.iter().filter(|o| o.2).map(|o| o.0.id.clone()).collect();
    Ok((out, built_in))
}

fn read_devices(db: &Connection) -> Result<Vec<Device>, String> {
    let mut devices = rows(
        db,
        "SELECT id, name, label, class, current_tolerance, magnetic_tolerance,
                conventional_ratio, source, purpose FROM device ORDER BY ord, name",
        |r| {
            Ok(Device {
                id: r.get(0)?,
                name: r.get(1)?,
                label: r.get(2)?,
                fuse: r.get::<_, String>(3)? == "fuse",
                current_tolerance: r.get(4)?,
                magnetic_tolerance: r.get(5)?,
                conventional_ratio: r.get(6)?,
                source: r.get(7)?,
                purpose: Purpose::parse(&r.get::<_, String>(8)?),
                ratings: vec![],
                curves: vec![],
            })
        },
    )?;
    let ratings = "SELECT device, in_a, ir_min_a, ir_max_a, ii_a, icu_ka, melting_i2t, total_i2t
                   FROM device_rating ORDER BY device, in_a";
    for (id, rating) in rows(db, ratings, |r| {
        let rating = Rating {
            in_a: r.get(1)?,
            ir_min_a: r.get(2)?,
            ir_max_a: r.get(3)?,
            ii_a: r.get(4)?,
            icu_ka: r.get(5)?,
            melting_i2t: r.get(6)?,
            total_i2t: r.get(7)?,
        };
        Ok((r.get::<_, String>(0)?, rating))
    })? {
        if let Some(d) = devices.iter_mut().find(|d| d.id == id) {
            d.ratings.push(rating);
        }
    }
    let points = "SELECT device, curve, in_min, in_max, x, y FROM device_curve
                  ORDER BY device, curve, in_min, ord";
    for (id, kind, in_min, in_max, point) in rows(db, points, |r| {
        let point: (f64, f64) = (r.get(4)?, r.get(5)?);
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?, r.get(3)?, point))
    })? {
        let Some(d) = devices.iter_mut().find(|d| d.id == id) else { continue };
        let kind = CurveKind::parse(&kind).ok_or(format!("Nepoznata kriva „{kind}“ u bazi."))?;
        match d.curves.last_mut() {
            Some(c) if c.kind == kind && c.in_min == in_min => c.points.push(point),
            _ => d.curves.push(Curve { kind, in_min, in_max, points: vec![point] }),
        }
    }
    devices.iter().try_for_each(Device::check)?;
    Ok(devices)
}

/// Upisuje standard u bazu i vraća njegov id. Ugrađeni standard se nikad ne
/// menja: izmenjen dobija svoj id.
pub fn save_standard(path: &Path, standard: &Standard) -> Result<String, String> {
    let current = load(path)?;
    standard.check(&current.parameters)?;
    let taken = |id: &str| {
        current.built_in_standards.iter().any(|b| b == id)
            || current.standards.iter().any(|s| s.id == id && s.name != standard.name)
    };
    let known = !standard.id.is_empty() && !current.built_in_standards.contains(&standard.id);
    let id = if known {
        standard.id.clone()
    } else {
        let slug: Vec<String> = standard
            .name
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(Into::into)
            .collect();
        let slug = format!("moj-{}", slug.join("-"));
        std::iter::once(slug.clone())
            .chain((2..).map(|n| format!("{slug}-{n}")))
            .find(|id| !taken(id))
            .unwrap()
    };

    let mut db = connect(path)?;
    let change = db.transaction().map_err(sql)?;
    change
        .execute(
            "INSERT INTO standard (id, name, region, sources, note, ord) VALUES (?, ?, ?, ?, ?, 1000)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, region = excluded.region,
                 sources = excluded.sources, note = excluded.note, base = NULL",
            params![id, standard.name, standard.region, standard.sources, standard.note],
        )
        .map_err(sql)?;
    change.execute("DELETE FROM standard_value WHERE standard = ?", [&id]).map_err(sql)?;
    change.execute("DELETE FROM standard_step WHERE standard = ?", [&id]).map_err(sql)?;
    for (key, value) in &standard.values {
        change
            .execute("INSERT INTO standard_value VALUES (?, ?, ?)", params![id, key, value])
            .map_err(sql)?;
    }
    for (key, steps) in &standard.steps {
        let insert = |upto: Option<f64>, value: Option<f64>| {
            let row = params![id, key, upto, value];
            change.execute("INSERT INTO standard_step VALUES (?, ?, ?, ?)", row).map_err(sql)
        };
        if steps.is_empty() {
            insert(None, None)?;
        }
        for s in steps {
            insert(s.upto, Some(s.value))?;
        }
    }
    change.commit().map_err(sql)?;
    Ok(id)
}

/// Standard sa kojim počinju nove mreže.
pub fn set_default_standard(path: &Path, id: &str) -> Result<(), String> {
    connect(path)?
        .execute("UPDATE setting SET value = ? WHERE key = 'default_standard'", [id])
        .map_err(sql)?;
    Ok(())
}
