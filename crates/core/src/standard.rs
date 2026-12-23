//! Skup vrednosti koje propisuje izabrani standard. Vrednosti dolaze iz baze
//! (tabele `standard_value` i `standard_step`), a uz mrežu se čuva njihova
//! kopija, da rezultat ne zavisi od toga čija je baza.

use crate::shortcircuit::Case;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

macro_rules! keys {
    ($($name:ident $key:literal)*) => {
        /// Ključevi parametara koje proračun koristi.
        pub mod key {
            $(pub const $name: &str = $key;)*
            pub(crate) const ALL: &[&str] = &[$($key),*];
        }
    };
}
keys! {
    F_HZ "f_hz"
    BUS_KV "bus_kv"
    FREQUENCIES "frequencies"
    VOLTAGES "voltages"
    C_MAX "c_max"
    C_MIN "c_min"
    USE_KT "use_kt"
    KT_FACTOR "kt_factor"
    KT_X "kt_x"
    ALPHA "alpha"
    MAKING "making"
    DROP_GRID "drop_grid"
    DROP_OWN "drop_own"
    DROP_FROM_M "drop_from_m"
    DROP_PER_M "drop_per_m"
    DROP_EXTRA_MAX "drop_extra_max"
    T_OFF "t_off"
    I2_FACTOR "i2_factor"
    MOTOR_DROP "motor_drop"
    BUS_DROP "bus_drop"
    CAP_CURRENT "cap_current"
    V_WARN "v_warn"
    V_LIMIT "v_limit"
    LOAD_WARN "load_warn"
    LOAD_LIMIT "load_limit"
}

/// Početak ključa tabele otpora žila; iza njega je oznaka materijala.
const RESISTANCE: &str = "r20_";

/// Opis parametra, iz tabele `parameter`.
#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    pub key: String,
    pub group: String,
    pub label: String,
    pub unit: String,
    /// Jedinica granice, ako je parametar tabela „do vrednosti X važi Y“.
    pub step_unit: Option<String>,
    pub min: f64,
    pub max: f64,
}

/// Red tabele: važi do `upto`, a bez granice za sve preko prethodnih redova.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub upto: Option<f64>,
    pub value: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Standard {
    /// Prazno kad su vrednosti izmenjene, a nisu sačuvane u bazu.
    pub id: String,
    pub name: String,
    pub region: String,
    pub sources: String,
    pub note: String,
    pub values: BTreeMap<String, f64>,
    /// Prazna tabela znači da standard tu veličinu ne propisuje.
    pub steps: BTreeMap<String, Vec<Step>>,
}

/// Jedna vrednost za prikaz i izmenu.
#[derive(Clone, Debug, PartialEq)]
pub struct StandardField<'a> {
    pub key: &'a str,
    /// Red tabele; za običan broj `None`.
    pub step: Option<usize>,
    pub group: &'a str,
    pub label: String,
    pub unit: &'a str,
    pub value: f64,
}

impl Standard {
    pub fn value(&self, key: &str) -> f64 {
        *self.values.get(key).unwrap_or_else(|| panic!("standard {} nema {key}", self.name))
    }

    pub fn list(&self, key: &str) -> impl Iterator<Item = f64> + '_ {
        self.steps.get(key).into_iter().flatten().map(|s| s.value)
    }

    /// Vrednost iz tabele za `x`, ako je standard propisuje.
    pub fn step(&self, key: &str, x: f64) -> Option<f64> {
        let steps = self.steps.get(key)?;
        steps.iter().find(|s| s.upto.is_none_or(|upto| x <= upto * (1.0 + 1e-9))).map(|s| s.value)
    }

    /// Naponski faktor c.
    pub fn c(&self, vn_kv: f64, case: Case) -> f64 {
        let key = if case == Case::Max { key::C_MAX } else { key::C_MIN };
        self.step(key, vn_kv).expect("proverava se u `check`")
    }

    pub fn use_kt(&self) -> bool {
        self.value(key::USE_KT) != 0.0
    }

    /// Dozvoljeni pad napona, %, za ukupnu dužinu `km`.
    pub fn allowed_drop_percent(&self, own_transformer: bool, km: f64) -> f64 {
        let base = self.value(if own_transformer { key::DROP_OWN } else { key::DROP_GRID });
        let extra = self.value(key::DROP_PER_M) * (km * 1000.0 - self.value(key::DROP_FROM_M));
        base + extra.clamp(0.0, self.value(key::DROP_EXTRA_MAX))
    }

    /// Najduže vreme isključenja u TN sistemu, s. Napon prema zemlji sme da
    /// pređe granicu za 1 %: 400/√3 je 230,9 V, a standard piše 230 V.
    pub fn disconnection_s(&self, vn_kv: f64) -> Option<f64> {
        self.step(key::T_OFF, vn_kv * 1000.0 / 3f64.sqrt() / 1.01)
    }

    /// Odnos otpora na temperaturi `t_c` i na 20 °C.
    pub fn heating(&self, t_c: f64) -> f64 {
        1.0 + self.value(key::ALPHA) * (t_c - 20.0)
    }

    /// Dopunjava vrednosti koje fajl nema, npr. jer je iz starije verzije.
    pub(crate) fn complete(&mut self, from: &Self) {
        for (k, v) in &from.values {
            self.values.entry(k.clone()).or_insert(*v);
        }
        for (k, v) in &from.steps {
            self.steps.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }

    /// Otpor žile na 20 °C, Ω/km, ako standard ima taj materijal i presek.
    pub fn resistance_20(&self, material: &str, section_mm2: f64) -> Option<f64> {
        let table = self.steps.get(&format!("{RESISTANCE}{material}"))?;
        table.iter().find(|s| s.upto == Some(section_mm2)).map(|s| s.value)
    }

    /// Preseci za koje standard daje otpor.
    pub fn sections(&self, material: &str) -> Vec<f64> {
        let table = self.steps.get(&format!("{RESISTANCE}{material}"));
        table.into_iter().flatten().filter_map(|s| s.upto).collect()
    }

    /// Prva greška zbog koje standard ne može da se koristi.
    pub fn check(&self, parameters: &[Parameter]) -> Result<(), String> {
        let fail = |what: String| Err(format!("Standard „{}“: {what}.", self.name));
        for p in parameters {
            if p.step_unit.is_none() {
                let Some(&v) = self.values.get(&p.key) else {
                    return fail(format!("nedostaje „{}“", p.label));
                };
                if let Err(why) = p.check(v) {
                    return fail(format!("„{}“ {why}", p.label));
                }
                continue;
            }
            let Some(steps) = self.steps.get(&p.key) else {
                return fail(format!("nedostaje „{}“", p.label));
            };
            if let Some(why) = steps.iter().find_map(|s| p.check(s.value).err()) {
                return fail(format!("„{}“ {why}", p.label));
            }
            // Granice moraju da rastu, a red bez granice može biti samo poslednji.
            let bound = |s: &Step| s.upto.unwrap_or(f64::INFINITY);
            let list = p.is_list();
            if !list && steps.windows(2).any(|w| bound(&w[0]) >= bound(&w[1])) {
                return fail(format!("granice za „{}“ ne rastu", p.label));
            }
            let covers_all = steps.last().is_some_and(|s| s.upto.is_none());
            if [key::C_MAX, key::C_MIN, key::MAKING].contains(&&*p.key) && !covers_all {
                return fail(format!("„{}“ ne pokriva sve vrednosti", p.label));
            }
            if list && steps.is_empty() {
                return fail(format!("lista „{}“ je prazna", p.label));
            }
        }
        Ok(())
    }

    pub fn fields<'a>(&self, parameters: &'a [Parameter]) -> Vec<StandardField<'a>> {
        let mut out = vec![];
        for p in parameters {
            let mut add = |step, label: String, value| {
                out.push(StandardField {
                    key: &p.key,
                    step,
                    group: &p.group,
                    label,
                    unit: &p.unit,
                    value,
                })
            };
            let Some(unit) = &p.step_unit else {
                add(None, p.label.clone(), self.value(&p.key));
                continue;
            };
            let steps = &self.steps[&p.key];
            for (i, s) in steps.iter().enumerate() {
                let label = match (s.upto, i.checked_sub(1).and_then(|i| steps[i].upto)) {
                    _ if p.is_list() => format!("{} {}", p.label, i + 1),
                    (Some(section), _) if p.material().is_some() => {
                        format!("{}, {} {unit}", p.label, shown(section))
                    }
                    (Some(upto), _) => format!("{}, do {} {unit}", p.label, shown(upto)),
                    (None, Some(over)) => format!("{}, preko {} {unit}", p.label, shown(over)),
                    (None, None) => p.label.clone(),
                };
                add(Some(i), label, s.value);
            }
        }
        out
    }

    /// Menja jednu vrednost, ako je u dozvoljenom opsegu.
    pub fn set(
        &mut self,
        parameters: &[Parameter],
        key: &str,
        step: Option<usize>,
        value: f64,
    ) -> Result<(), String> {
        let p = parameters.iter().find(|p| p.key == key).ok_or("nepoznat parametar")?;
        p.check(value)?;
        let cell = match step {
            None => self.values.get_mut(key),
            Some(i) => self.steps.get_mut(key).and_then(|s| s.get_mut(i)).map(|s| &mut s.value),
        };
        *cell.ok_or("nepoznat parametar")? = value;
        Ok(())
    }
}

impl Parameter {
    /// Oznaka i naziv materijala žile, ako je ovo tabela otpora.
    pub fn material(&self) -> Option<(&str, &str)> {
        let id = self.key.strip_prefix(RESISTANCE)?;
        Some((id, self.label.split(':').next().unwrap_or(id)))
    }

    /// Lista ponuđenih vrednosti, a ne tabela sa granicama.
    fn is_list(&self) -> bool {
        self.step_unit.as_deref() == Some("")
    }

    fn check(&self, v: f64) -> Result<(), String> {
        if (self.min..=self.max).contains(&v) {
            return Ok(());
        }
        Err(format!("mora biti između {} i {}", shown(self.min), shown(self.max)))
    }
}

/// Broj sa decimalnim zarezom, bez suvišnih nula.
pub fn shown(v: f64) -> String {
    v.to_string().replace('.', ",")
}
