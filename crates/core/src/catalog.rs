//! Podaci iz baze: standardi, tipski vodovi i transformatori, uređaji, početne
//! vrednosti i primeri. Čitanje je u [`crate::db`].

use crate::db;
use crate::devices::Device;
use crate::model::{Id, Kind, Network, VectorGroup};
use crate::standard::{Parameter, Standard};
use std::path::PathBuf;
use std::sync::RwLock;

pub struct Catalog {
    /// Fajl iz kog je pročitan; `None` za ugrađeni sadržaj.
    pub path: Option<PathBuf>,
    pub parameters: Vec<Parameter>,
    pub standards: Vec<Standard>,
    pub built_in_standards: Vec<String>,
    pub default_standard: String,
    pub lines: Vec<LineType>,
    pub transformers: Vec<TransformerType>,
    /// Uobičajen odnos Z0/Z1 za svaku spregu.
    pub groups: Vec<(VectorGroup, f64)>,
    pub devices: Vec<Device>,
    pub templates: Vec<Template>,
    pub examples: Vec<Example>,
}

static CURRENT: RwLock<Option<&'static Catalog>> = RwLock::new(None);

/// Trenutni katalog. Dok se baza ne otvori, to je ugrađeni sadržaj.
pub fn catalog() -> &'static Catalog {
    if let Some(current) = *CURRENT.read().unwrap() {
        return current;
    }
    CURRENT.write().unwrap().get_or_insert_with(|| Box::leak(Box::new(db::built_in())))
}

/// Postavlja katalog za ceo program. Prethodni ostaje u memoriji, jer ga
/// rezultati još koriste; to je oko 100 kB po ručnom osvežavanju baze.
pub fn install(new: Catalog) {
    *CURRENT.write().unwrap() = Some(Box::leak(Box::new(new)));
}

impl Catalog {
    pub fn standard(&self, id: &str) -> Option<&Standard> {
        self.standards.iter().find(|s| s.id == id)
    }

    pub fn default_standard(&self) -> &Standard {
        self.standard(&self.default_standard).expect("proverava se pri čitanju")
    }

    pub fn device(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    pub fn lines_for(&self, vn_kv: f64) -> impl Iterator<Item = &LineType> {
        self.lines.iter().filter(move |t| t.over_kv < vn_kv && vn_kv <= t.upto_kv)
    }

    /// Tipovi kabla sa datom žilom za taj napon.
    pub fn cables_with<'a>(
        &'a self,
        vn_kv: f64,
        material: &'a str,
        section_mm2: f64,
    ) -> impl Iterator<Item = &'a LineType> {
        self.lines_for(vn_kv).filter(move |t| {
            !material.is_empty() && t.material == material && t.section_mm2 == section_mm2
        })
    }

    pub fn transformers_for(
        &self,
        hv_kv: f64,
        lv_kv: f64,
    ) -> impl Iterator<Item = &TransformerType> {
        self.transformers.iter().filter(move |t| {
            (t.vn_hv_kv / hv_kv - 1.0).abs() < 0.1 && (t.vn_lv_kv / lv_kv - 1.0).abs() < 0.1
        })
    }

    pub fn typical_z0z1(&self, group: VectorGroup) -> f64 {
        self.groups.iter().find(|(g, _)| *g == group).expect("proverava se pri čitanju").1
    }

    fn template(&self, name: &str, vn_kv: f64, hv_kv: f64) -> Kind {
        self.templates
            .iter()
            .rfind(|t| t.name == name && t.from_kv <= vn_kv && t.hv_from_kv <= hv_kv)
            .expect("proverava se pri čitanju")
            .data
            .clone()
    }
}

/// Početne vrednosti novog elementa od napona `from_kv` naviše.
pub struct Template {
    pub name: String,
    pub from_kv: f64,
    pub hv_from_kv: f64,
    pub data: Kind,
}

impl Template {
    pub(crate) const REQUIRED: &[&str] =
        &["bus", "grid", "generator", "load", "motor", "capacitor", "line", "transformer"];
}

/// Gotova mreža za učenje. Iste mreže se u testovima porede sa pandapowerom.
pub struct Example {
    pub title: String,
    pub standard: String,
    /// Mreža kao JSON, bez standarda.
    pub data: String,
}

impl Example {
    pub fn build(&self) -> Result<Network, String> {
        let mut net = Network::from_json(&self.data)?;
        net.standard = catalog()
            .standard(&self.standard)
            .ok_or(format!("U bazi nema standarda „{}“.", self.standard))?
            .clone();
        Ok(net)
    }
}

pub struct LineType {
    pub name: String,
    /// Tip se nudi za napone preko `over_kv`, do `upto_kv`.
    pub over_kv: f64,
    pub upto_kv: f64,
    pub r_ohm_km: f64,
    pub x_ohm_km: f64,
    pub c_nf_km: f64,
    pub max_i_ka: f64,
    /// Orijentaciona nulta impedansa; stvarna zavisi od polaganja i zemljišta.
    pub r0_ohm_km: f64,
    pub x0_ohm_km: f64,
    /// Presek, mm², i koeficijent k za zagrevanje pri kratkom spoju; nula ako nije kabl.
    pub section_mm2: f64,
    pub k_sc: f64,
    /// Materijal žile, prazan za nadzemne vodove; vidi [`Standard::resistance_20`].
    pub material: String,
}

pub struct TransformerType {
    pub name: String,
    pub sn_mva: f64,
    pub vn_hv_kv: f64,
    pub vn_lv_kv: f64,
    pub vk_percent: f64,
    pub vkr_percent: f64,
    pub pfe_kw: f64,
    pub i0_percent: f64,
    pub tap_step_percent: f64,
    pub group: VectorGroup,
}

impl LineType {
    /// Menja tip voda; krajevi, dužina i temperatura ostaju.
    pub fn apply(&self, kind: &mut Kind) {
        if let Kind::Line {
            r_ohm_km,
            x_ohm_km,
            c_nf_km,
            max_i_ka,
            r0_ohm_km,
            x0_ohm_km,
            section_mm2,
            k_sc,
            material,
            ..
        } = kind
        {
            material.clone_from(&self.material);
            (*section_mm2, *k_sc) = (self.section_mm2, self.k_sc);
            (*r0_ohm_km, *x0_ohm_km) = (self.r0_ohm_km, self.x0_ohm_km);
            (*r_ohm_km, *x_ohm_km, *c_nf_km, *max_i_ka) =
                (self.r_ohm_km, self.x_ohm_km, self.c_nf_km, self.max_i_ka);
        }
    }
}

/// Nadzemni vod sa povratkom kroz zemlju: otpor zemlje je oko 0,05 Ω/km po
/// fazi (puta tri), a X0 oko tri puta veće od X1.
fn overhead_zero_sequence(r: f64, x: f64) -> (f64, f64) {
    (r + 0.15, 3.0 * x)
}

/// Dopunjava mrežu sačuvanu pre nego što su postojali nulti podaci.
pub(crate) fn fill_zero_sequence(kind: &mut Kind, vn_kv: f64) {
    match kind {
        Kind::Grid { earthed, x0x1, r0x0, .. } => {
            if let Kind::Grid { earthed: e, x0x1: x, r0x0: r, .. } = defaults::grid(0, vn_kv) {
                (*earthed, *x0x1, *r0x0) = (e, x, r);
            }
        }
        Kind::Line { r_ohm_km, x_ohm_km, r0_ohm_km, x0_ohm_km, .. } => {
            let known =
                catalog().lines.iter().find(|t| t.r_ohm_km == *r_ohm_km && t.x_ohm_km == *x_ohm_km);
            (*r0_ohm_km, *x0_ohm_km) = known.map_or_else(
                || overhead_zero_sequence(*r_ohm_km, *x_ohm_km),
                |t| (t.r0_ohm_km, t.x0_ohm_km),
            );
        }
        Kind::Transformer { vn_hv_kv, vn_lv_kv, group, z0z1, .. } => {
            if let Kind::Transformer { group: g, .. } =
                catalog().template("transformer", *vn_lv_kv, *vn_hv_kv)
            {
                (*group, *z0z1) = (g, catalog().typical_z0z1(g));
            }
        }
        _ => {}
    }
}

impl TransformerType {
    /// Menja tip transformatora; krajevi i položaj regulatora ostaju.
    pub fn apply(&self, kind: &mut Kind) {
        if let Kind::Transformer { hv, lv, tap_pos, .. } = *kind {
            *kind = self.build(hv, lv);
            if let Kind::Transformer { tap_pos: tap, .. } = kind {
                *tap = tap_pos;
            }
        }
    }

    pub fn build(&self, hv: u32, lv: u32) -> Kind {
        Kind::Transformer {
            hv,
            lv,
            sn_mva: self.sn_mva,
            vn_hv_kv: self.vn_hv_kv,
            vn_lv_kv: self.vn_lv_kv,
            vk_percent: self.vk_percent,
            vkr_percent: self.vkr_percent,
            pfe_kw: self.pfe_kw,
            i0_percent: self.i0_percent,
            tap_pos: 0.0,
            tap_step_percent: self.tap_step_percent,
            group: self.group,
            z0z1: catalog().typical_z0z1(self.group),
            rn_ohm: 0.0,
        }
    }
}

/// Početne vrednosti za novopostavljene elemente, prema naponu sabirnice.
pub mod defaults {
    use super::*;

    fn on_bus(name: &str, on: Id, vn_kv: f64) -> Kind {
        let mut kind = catalog().template(name, vn_kv, 0.0);
        if let Kind::Grid { bus, .. }
        | Kind::Generator { bus, .. }
        | Kind::Load { bus, .. }
        | Kind::Motor { bus, .. }
        | Kind::Capacitor { bus, .. } = &mut kind
        {
            *bus = on;
        }
        kind
    }

    pub fn bus(vn_kv: f64) -> Kind {
        let mut kind = catalog().template("bus", vn_kv, 0.0);
        if let Kind::Bus { vn_kv: vn, .. } = &mut kind {
            *vn = vn_kv;
        }
        kind
    }

    pub fn grid(bus: Id, vn_kv: f64) -> Kind {
        on_bus("grid", bus, vn_kv)
    }

    pub fn generator(bus: Id, bus_kv: f64) -> Kind {
        let mut kind = on_bus("generator", bus, bus_kv);
        if let Kind::Generator { vn_kv, rdss_ohm, .. } = &mut kind {
            // Otpor je u istom odnosu prema baznoj impedansi.
            *rdss_ohm = round(*rdss_ohm * (bus_kv / *vn_kv).powi(2));
            *vn_kv = bus_kv;
        }
        kind
    }

    pub fn load(bus: Id, vn_kv: f64) -> Kind {
        on_bus("load", bus, vn_kv)
    }

    pub fn motor(bus: Id, vn_kv: f64) -> Kind {
        on_bus("motor", bus, vn_kv)
    }

    pub fn capacitor(bus: Id, vn_kv: f64) -> Kind {
        on_bus("capacitor", bus, vn_kv)
    }

    pub fn capacitor_of(bus: Id, vn_kv: f64, power_mvar: f64) -> Kind {
        let mut kind = capacitor(bus, vn_kv);
        if let Kind::Capacitor { q_mvar, .. } = &mut kind {
            *q_mvar = power_mvar;
        }
        kind
    }

    pub fn line(start: Id, end: Id, vn_kv: f64) -> Kind {
        let mut kind = catalog().template("line", vn_kv, 0.0);
        if let Kind::Line { from, to, .. } = &mut kind {
            (*from, *to) = (start, end);
        }
        if let Some(t) = catalog().lines_for(vn_kv).next() {
            t.apply(&mut kind);
        }
        kind
    }

    /// Prvi tipski transformator za te napone, ili opšti ako ga katalog nema.
    pub fn transformer(primary: Id, secondary: Id, hv_kv: f64, lv_kv: f64) -> Kind {
        if let Some(t) = catalog().transformers_for(hv_kv, lv_kv).next() {
            return t.build(primary, secondary);
        }
        let mut kind = catalog().template("transformer", lv_kv, hv_kv);
        if let Kind::Transformer { hv, lv, vn_hv_kv, vn_lv_kv, group, z0z1, .. } = &mut kind {
            (*hv, *lv, *vn_hv_kv, *vn_lv_kv) = (primary, secondary, hv_kv, lv_kv);
            *z0z1 = catalog().typical_z0z1(*group);
        }
        kind
    }

    fn round(v: f64) -> f64 {
        (v * 1e4).round() / 1e4
    }
}
