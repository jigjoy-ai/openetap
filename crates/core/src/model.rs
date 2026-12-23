use crate::catalog::catalog;
use crate::standard::{Standard, key};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};

pub type Id = u32;

/// Verzija formata fajla. Povećati kad se format promeni nekompatibilno.
/// Verzija 2 je dodala nulte impedanse, spregu trafoa i uzemljenje; 3 motor i podatke
/// za proveru kablova; 4 zaštitni uređaj, pokretanje motora i harmonici;
/// 5 izabrani standard.
pub const FORMAT_VERSION: u32 = 7;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Network {
    pub version: u32,
    pub name: String,
    pub f_hz: f64,
    /// Kopija izabranog standarda; vidi [`Standard`].
    pub standard: Standard,
    pub elements: Vec<Element>,
}

fn one() -> f64 {
    1.0
}
fn default_target() -> f64 {
    0.95
}
fn default_start_ratio() -> f64 {
    7.0
}
fn default_start_cos() -> f64 {
    0.3
}
fn default_start_time() -> f64 {
    2.0
}
fn default_trip() -> f64 {
    0.04
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub id: Id,
    pub name: String,
    /// Položaj centra simbola na šemi.
    pub x: f32,
    pub y: f32,
    pub in_service: bool,
    #[serde(flatten)]
    pub kind: Kind,
}

/// Prekidač sa svojim podešenjem.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Breaker {
    /// Id uređaja iz baze; prazno znači da prekidača nema. Za uređaj koji baza
    /// nema važe samo upisana podešenja.
    pub device: String,
    pub ir_a: f64,
    pub ii_a: f64,
    pub icu_ka: f64,
}

impl Breaker {
    /// Oznaka uređaja kom korisnik sam upisuje podešenja.
    pub const OTHER: &str = "Other";

    pub fn is_none(&self) -> bool {
        self.device.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Kind {
    /// Sabirnica.
    Bus {
        vn_kv: f64,
        width: f32,
        /// Glavni prekidač razvodnog ormara, ka napajanju. Samo na niskom naponu.
        #[serde(default, skip_serializing_if = "Breaker::is_none")]
        breaker: Breaker,
    },
    /// Kruta mreža: balansni čvor, drži napon i ugao.
    Grid {
        bus: Id,
        vm_pu: f64,
        sk_max_mva: f64,
        sk_min_mva: f64,
        rx: f64,
        /// Uzemljeno zvezdište mreže; bez njega nema puta za nultu struju.
        #[serde(default)]
        earthed: bool,
        #[serde(default)]
        x0x1: f64,
        #[serde(default)]
        r0x0: f64,
    },
    /// Sinhroni generator: PV čvor.
    Generator {
        bus: Id,
        p_mw: f64,
        vm_pu: f64,
        sn_mva: f64,
        vn_kv: f64,
        xdss_pu: f64,
        rdss_ohm: f64,
        cos_phi: f64,
    },
    /// Potrošač konstantne snage.
    Load {
        bus: Id,
        p_mw: f64,
        q_mvar: f64,
        /// Faktor snage koji se želi postići kompenzacijom.
        #[serde(default = "default_target")]
        target_cos_phi: f64,
    },
    /// Asinhroni motor sa natpisne pločice, u nominalnom radu.
    Motor {
        bus: Id,
        /// Snaga na vratilu.
        pn_mw: f64,
        eta_percent: f64,
        cos_phi: f64,
        #[serde(default = "default_target")]
        target_cos_phi: f64,
        /// Odnos polazne i nazivne struje, Ik/In iz kataloga motora.
        #[serde(default = "default_start_ratio")]
        ik_in: f64,
        #[serde(default = "default_start_cos")]
        cos_start: f64,
        #[serde(default = "default_start_time")]
        t_start_s: f64,
        /// Pokretanje preklopkom zvezda-trougao.
        #[serde(default)]
        star_delta: bool,
        /// Motorna zaštitna sklopka, neposredno ispred motora.
        #[serde(default, skip_serializing_if = "Breaker::is_none")]
        breaker: Breaker,
    },
    /// Kondenzatorska baterija: `q_mvar` je proizvedena reaktivna snaga pri Un.
    Capacitor {
        bus: Id,
        q_mvar: f64,
        /// Prigušnica: p = XL/XC, %. Nula znači da je nema.
        #[serde(default)]
        detuning_percent: f64,
        /// Harmonici napona na sabirnici, % osnovnog.
        #[serde(default)]
        u3: f64,
        #[serde(default)]
        u5: f64,
        #[serde(default)]
        u7: f64,
        #[serde(default)]
        u11: f64,
    },
    Line {
        from: Id,
        to: Id,
        length_km: f64,
        r_ohm_km: f64,
        x_ohm_km: f64,
        c_nf_km: f64,
        max_i_ka: f64,
        /// Nulta impedansa po dužini.
        #[serde(default)]
        r0_ohm_km: f64,
        #[serde(default)]
        x0_ohm_km: f64,
        /// Temperatura provodnika na kraju kratkog spoja, za minimalnu struju.
        end_temp_c: f64,
        /// Presek provodnika, mm². Nula znači nepoznat.
        #[serde(default)]
        section_mm2: f64,
        /// Materijal žile. Dok je zadat, otpor se računa iz standarda i preseka.
        #[serde(default)]
        material: String,
        /// Koeficijent k za zagrevanje pri kratkom spoju, A·√s/mm².
        #[serde(default)]
        k_sc: f64,
        /// Proizvod korekcionih faktora za način polaganja.
        #[serde(default = "one")]
        k_load: f64,
        /// Zaštita na početku voda: id uređaja iz baze. Uređaj koji baza nema je
        /// kao nepoznat: važe samo upisana podešenja.
        #[serde(default)]
        device: String,
        /// Podešenja prekidača na početku voda. Nula znači da nije zadato.
        #[serde(default)]
        ir_a: f64,
        #[serde(default)]
        ii_a: f64,
        #[serde(default)]
        icu_ka: f64,
        /// Vreme za koje zaštita prekida kratak spoj.
        #[serde(default = "default_trip")]
        t_trip_s: f64,
    },
    Transformer {
        hv: Id,
        lv: Id,
        sn_mva: f64,
        vn_hv_kv: f64,
        vn_lv_kv: f64,
        vk_percent: f64,
        vkr_percent: f64,
        pfe_kw: f64,
        i0_percent: f64,
        /// Položaj regulacione sklopke na VN strani, 0 je srednji.
        tap_pos: f64,
        tap_step_percent: f64,
        #[serde(default)]
        group: VectorGroup,
        /// Odnos nulte i direktne impedanse.
        #[serde(default)]
        z0z1: f64,
        /// Otpor između uzemljenog zvezdišta i zemlje. Kod YNyn je na
        /// sekundaru, a primar je direktno uzemljen.
        #[serde(default)]
        rn_ohm: f64,
    },
}

/// Sprega transformatora, bez satnog broja. Malo n je uzemljeno zvezdište.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VectorGroup {
    #[default]
    Dyn,
    Yzn,
    Yyn,
    YNyn,
    YNd,
    Yd,
    Dd,
}

/// Kuda nulta struja prolazi kroz transformator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZeroPath {
    /// Zatvara se kroz zemlju samo na strani primara.
    Primary,
    /// Zatvara se kroz zemlju samo na strani sekundara.
    Secondary,
    /// Prolazi sa jedne strane na drugu.
    Through,
    Blocked,
}

impl VectorGroup {
    pub const ALL: [Self; 7] =
        [Self::Dyn, Self::Yzn, Self::Yyn, Self::YNyn, Self::YNd, Self::Yd, Self::Dd];

    pub fn name(self) -> &'static str {
        match self {
            Self::Dyn => "Dyn",
            Self::Yzn => "Yzn",
            Self::Yyn => "Yyn",
            Self::YNyn => "YNyn",
            Self::YNd => "YNd",
            Self::Yd => "Yd",
            Self::Dd => "Dd",
        }
    }

    pub fn zero_path(self) -> ZeroPath {
        match self {
            Self::Dyn | Self::Yzn | Self::Yyn => ZeroPath::Secondary,
            Self::YNd => ZeroPath::Primary,
            Self::YNyn => ZeroPath::Through,
            Self::Yd | Self::Dd => ZeroPath::Blocked,
        }
    }
}

impl Kind {
    /// Prekidač na početku voda, ispred motora ili na dovodu sabirnice.
    pub fn breaker(&self) -> Option<Breaker> {
        match self {
            Kind::Line { device, ir_a, ii_a, icu_ka, .. } => {
                Some(Breaker { device: device.clone(), ir_a: *ir_a, ii_a: *ii_a, icu_ka: *icu_ka })
            }
            Kind::Bus { breaker, .. } | Kind::Motor { breaker, .. } => Some(breaker.clone()),
            _ => None,
        }
    }

    pub fn set_breaker(&mut self, new: Breaker) {
        match self {
            Kind::Line { device, ir_a, ii_a, icu_ka, .. } => {
                (*device, *ir_a, *ii_a, *icu_ka) = (new.device, new.ir_a, new.ii_a, new.icu_ka);
            }
            Kind::Bus { breaker, .. } | Kind::Motor { breaker, .. } => *breaker = new,
            _ => {}
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Kind::Bus { .. } => "Sabirnica",
            Kind::Grid { .. } => "Kruta mreža",
            Kind::Generator { .. } => "Generator",
            Kind::Load { .. } => "Potrošač",
            Kind::Motor { .. } => "Motor",
            Kind::Capacitor { .. } => "Kondenzator",
            Kind::Line { .. } => "Vod",
            Kind::Transformer { .. } => "Transformator",
        }
    }

    fn prefix(&self) -> &'static str {
        match self {
            Kind::Bus { .. } => "S",
            Kind::Grid { .. } => "M",
            Kind::Generator { .. } => "G",
            Kind::Load { .. } => "P",
            Kind::Motor { .. } => "EM",
            Kind::Capacitor { .. } => "C",
            Kind::Line { .. } => "V",
            Kind::Transformer { .. } => "T",
        }
    }

    /// Snaga koju potrošač ili motor uzima iz mreže, MW i Mvar.
    pub fn demand(&self) -> Option<(f64, f64)> {
        match *self {
            Kind::Load { p_mw, q_mvar, .. } => Some((p_mw, q_mvar)),
            Kind::Motor { pn_mw, eta_percent, cos_phi, .. } => {
                let p = pn_mw / (eta_percent / 100.0);
                Some((p, p * cos_phi.acos().tan()))
            }
            _ => None,
        }
    }

    /// Sabirnice na koje je element vezan; prazno za samu sabirnicu.
    pub fn buses(&self) -> Vec<Id> {
        match *self {
            Kind::Bus { .. } => vec![],
            Kind::Grid { bus, .. }
            | Kind::Generator { bus, .. }
            | Kind::Load { bus, .. }
            | Kind::Motor { bus, .. }
            | Kind::Capacitor { bus, .. } => vec![bus],
            Kind::Line { from, to, .. } => vec![from, to],
            Kind::Transformer { hv, lv, .. } => vec![hv, lv],
        }
    }
}

/// Dozvoljene vrednosti polja.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Range {
    Any,
    Positive,
    NonNegative,
    /// (0, 1]
    UnitInterval,
    /// (0, 100]
    Percent,
    /// [0, 50], bez vrednosti koje su tačno u rezonansi sa harmonikom.
    Detuning,
    /// Ceo broj od -50 do 50.
    Tap,
}

impl Range {
    fn check(self, v: f64) -> Result<(), &'static str> {
        let ok = match self {
            _ if !v.is_finite() => false,
            Range::Any => true,
            Range::Positive => v > 0.0,
            Range::NonNegative => v >= 0.0,
            Range::UnitInterval => v > 0.0 && v <= 1.0,
            Range::Percent => v > 0.0 && v <= 100.0,
            Range::Detuning => {
                (0.0..=50.0).contains(&v)
                    && crate::harmonics::ORDERS
                        .iter()
                        .all(|h| (v / 100.0 * h * h - 1.0).abs() > 0.02)
            }
            Range::Tap => v.fract() == 0.0 && v.abs() <= 50.0,
        };
        if ok {
            return Ok(());
        }
        Err(match self {
            Range::Any => "mora biti broj",
            Range::Positive => "mora biti veće od 0",
            Range::NonNegative => "ne sme biti negativno",
            Range::UnitInterval => "mora biti između 0 i 1",
            Range::Percent => "mora biti između 0 i 100",
            Range::Detuning => "mora biti od 0 do 50 i van rezonanse sa harmonikom",
            Range::Tap => "mora biti ceo broj od -50 do 50",
        })
    }
}

/// Numeričko polje elementa, onako kako ga vidi panel sa osobinama. Više polja
/// može da stoji iznad istih podataka, npr. struja i snaga potrošača.
pub struct Field<'a> {
    pub label: &'static str,
    /// Jedinica u kojoj se vrednost prikazuje i unosi.
    pub unit: &'static str,
    /// Podatak koji se retko menja, pa ga panel prikazuje tek na zahtev.
    pub extra: bool,
    range: Range,
    slot: Slot<'a>,
}

enum Slot<'a> {
    /// Prikazano = zapisano · faktor.
    Scaled(&'a Cell<f64>, f64),
    /// Prenosni odnos U1/U2. Upis menja sekundar, a primar ostaje.
    Ratio(&'a Cell<f64>, &'a Cell<f64>),
    /// Struja potrošača pri nazivnom naponu, A. Upis menja P i Q, a cos φ ostaje.
    Current { load: LoadCells<'a>, vn_kv: f64 },
    /// cos φ potrošača. Upis menja P i Q, a struja ostaje.
    PowerFactor(LoadCells<'a>),
}

#[derive(Clone, Copy)]
struct LoadCells<'a> {
    p_mw: &'a Cell<f64>,
    q_mvar: &'a Cell<f64>,
    target_cos_phi: &'a Cell<f64>,
}

impl LoadCells<'_> {
    fn apparent(&self) -> f64 {
        self.p_mw.get().hypot(self.q_mvar.get())
    }

    /// Dok je snaga nula cos φ nije određen, pa se uzima ciljni.
    fn cos_phi(&self) -> f64 {
        match self.apparent() {
            0.0 => self.target_cos_phi.get(),
            s => self.p_mw.get().abs() / s,
        }
    }

    /// Smer obe snage ostaje kakav je bio.
    fn set(&self, s_mva: f64, cos_phi: f64) {
        self.p_mw.set((s_mva * cos_phi).copysign(self.p_mw.get()));
        self.q_mvar.set((s_mva * (1.0 - cos_phi * cos_phi).sqrt()).copysign(self.q_mvar.get()));
    }
}

impl Field<'_> {
    pub fn value(&self) -> f64 {
        match &self.slot {
            Slot::Scaled(cell, scale) => cell.get() * scale,
            Slot::Ratio(primary, secondary) => primary.get() / secondary.get(),
            Slot::Current { load, vn_kv } => load.apparent() / (3f64.sqrt() * vn_kv) * 1000.0,
            Slot::PowerFactor(load) => load.cos_phi(),
        }
    }

    fn set(&self, shown: f64) {
        match &self.slot {
            Slot::Scaled(cell, scale) => cell.set(shown / scale),
            Slot::Ratio(primary, secondary) => secondary.set(primary.get() / shown),
            Slot::Current { load, vn_kv } => {
                load.set(3f64.sqrt() * vn_kv * shown / 1000.0, load.cos_phi())
            }
            Slot::PowerFactor(load) => load.set(load.apparent(), shown),
        }
    }

    fn check(&self, shown: f64) -> Result<(), &'static str> {
        self.range.check(shown)?;
        match &self.slot {
            Slot::PowerFactor(load) if load.apparent() == 0.0 => Err("prvo upiši struju ili snagu"),
            _ => Ok(()),
        }
    }

    /// Računa se iz drugih polja, pa se ne proverava posebno.
    fn derived(&self) -> bool {
        matches!(self.slot, Slot::Current { .. } | Slot::PowerFactor(_))
    }

    /// Vrednost za polje za unos: decimalni zarez, bez šuma zaokruživanja.
    pub fn text(&self) -> String {
        let v = self.value();
        if v == 0.0 || !v.is_finite() {
            return "0".into();
        }
        let decimals = (8 - v.abs().log10().floor() as i32).clamp(0, 12) as usize;
        let text = format!("{v:.decimals$}");
        let text = if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.')
        } else {
            &text
        };
        text.replace('.', ",")
    }
}

/// Nazivni napon onako kako se izgovara: „400 V“, „10 kV“.
pub fn nominal_voltage(kv: f64) -> String {
    let (value, unit) = if kv < 1.0 { (kv * 1000.0, "V") } else { (kv, "kV") };
    let text = format!("{value:.3}");
    format!("{} {unit}", text.trim_end_matches('0').trim_end_matches('.').replace('.', ","))
}

/// Čita broj koji je korisnik uneo u polje sa jedinicom `unit`. Prihvata i
/// drugu jedinicu iste veličine („10 kV“ u polju u voltima) i razmake u broju.
pub fn parse_quantity(text: &str, unit: &str) -> Option<f64> {
    let compact: String = text.split_whitespace().collect();
    let split = compact.find(char::is_alphabetic).unwrap_or(compact.len());
    let (number, suffix) = compact.split_at(split);

    let base = |u: &str| -> (f64, String) {
        let lower = u.to_lowercase();
        for (prefix, factor) in [("k", 1e3), ("m", 1e6)] {
            if let Some(rest) = lower.strip_prefix(prefix)
                && ["v", "va", "w", "var", "a"].contains(&rest)
            {
                return (factor, rest.into());
            }
        }
        (1.0, lower)
    };
    let factor = if suffix.is_empty() {
        1.0
    } else {
        let ((from, a), (to, b)) = (base(suffix), base(unit));
        if a != b {
            return None;
        }
        from / to
    };

    // „10.000 V“ je deset hiljada. U ostalim poljima je tačka decimalna.
    let groups: Vec<&str> = number.split('.').collect();
    let thousands = groups.len() > 1
        && !groups[0].starts_with('0')
        && (1..=3).contains(&groups[0].len())
        && groups[1..].iter().all(|g| g.len() == 3);
    let grouped = number.contains(',') && number.contains('.')
        || thousands && suffix.is_empty() && ["V", "kVA"].contains(&unit);
    let number = if grouped { number.replace('.', "") } else { number.to_string() };
    number.replace(',', ".").parse::<f64>().ok().map(|v| v * factor)
}

impl Element {
    /// Sva numerička polja. Jedino mesto gde su nazivi, jedinice i granice.
    /// `vn_kv` je nazivni napon sabirnice na kojoj je element.
    pub fn fields(&mut self, vn_kv: f64) -> Vec<Field<'_>> {
        use Range::*;
        fn scaled<'a>(
            label: &'static str,
            unit: &'static str,
            range: Range,
            cell: &'a Cell<f64>,
            scale: f64,
        ) -> Field<'a> {
            Field { label, unit, extra: false, range, slot: Slot::Scaled(cell, scale) }
        }
        fn f<'a>(
            label: &'static str,
            unit: &'static str,
            range: Range,
            value: &'a mut f64,
        ) -> Field<'a> {
            scaled(label, unit, range, Cell::from_mut(value), 1.0)
        }
        /// Podatak u kV ili MVA koji se unosi u V ili kVA.
        fn thousand<'a>(label: &'static str, unit: &'static str, value: &'a mut f64) -> Field<'a> {
            scaled(label, unit, Positive, Cell::from_mut(value), 1000.0)
        }
        fn extra(field: Field<'_>) -> Field<'_> {
            Field { extra: true, ..field }
        }
        /// Podešenja postoje tek kad je prekidač izabran.
        fn breaker_fields(breaker: &mut Breaker, vn_kv: f64) -> Vec<Field<'_>> {
            if breaker.is_none() || vn_kv >= 1.0 {
                return vec![];
            }
            let Breaker { ir_a, ii_a, icu_ka, .. } = breaker;
            vec![
                f("Prekidač: podešena struja Ir", "A", NonNegative, ir_a),
                f("Prekidač: trenutno okidanje Ii", "A", NonNegative, ii_a),
                f("Prekidač: prekidna moć Icu", "kA", NonNegative, icu_ka),
            ]
        }
        let bus_volts = vn_kv * 1000.0;
        match &mut self.kind {
            Kind::Bus { vn_kv: vn, breaker, .. } => {
                let mut fields = vec![thousand("Nazivni napon Un", "V", vn)];
                fields.extend(breaker_fields(breaker, vn_kv));
                fields
            }
            Kind::Grid { vm_pu, sk_max_mva, sk_min_mva, rx, earthed, x0x1, r0x0, .. } => {
                let vm = Cell::from_mut(vm_pu);
                let mut fields = vec![
                    scaled("Napon mreže", "V", Positive, vm, bus_volts),
                    f("Snaga KS Sk″ max", "MVA", Positive, sk_max_mva),
                    f("Snaga KS Sk″ min", "MVA", Positive, sk_min_mva),
                    f("Odnos R/X", "", NonNegative, rx),
                ];
                if *earthed {
                    fields.push(f("Nulti odnos X0/X1", "", Positive, x0x1));
                    fields.push(f("Nulti odnos R0/X0", "", NonNegative, r0x0));
                }
                fields
            }
            Kind::Generator { p_mw, vm_pu, sn_mva, vn_kv, xdss_pu, rdss_ohm, cos_phi, .. } => {
                let vm = Cell::from_mut(vm_pu);
                vec![
                    f("Aktivna snaga P", "MW", Any, p_mw),
                    scaled("Zadati napon", "V", Positive, vm, bus_volts),
                    f("Nazivna snaga Sn", "MVA", Positive, sn_mva),
                    thousand("Nazivni napon Un", "V", vn_kv),
                    scaled("Reaktansa xd″", "%", Positive, Cell::from_mut(xdss_pu), 100.0),
                    f("Otpor R", "Ω", NonNegative, rdss_ohm),
                    f("Nazivni cos φ", "", UnitInterval, cos_phi),
                ]
            }
            Kind::Load { p_mw, q_mvar, target_cos_phi, .. } => {
                let load = LoadCells {
                    p_mw: Cell::from_mut(p_mw),
                    q_mvar: Cell::from_mut(q_mvar),
                    target_cos_phi: Cell::from_mut(target_cos_phi),
                };
                let derived =
                    |label, unit, range, slot| Field { label, unit, extra: false, range, slot };
                let (watt, var, scale) =
                    if vn_kv < 1.0 { ("kW", "kvar", 1000.0) } else { ("MW", "Mvar", 1.0) };
                vec![
                    derived("Struja I pri Un", "A", Positive, Slot::Current { load, vn_kv }),
                    derived("Faktor snage cos φ", "", UnitInterval, Slot::PowerFactor(load)),
                    scaled("Aktivna snaga P", watt, Any, load.p_mw, scale),
                    scaled("Reaktivna snaga Q", var, Any, load.q_mvar, scale),
                    scaled(
                        "Ciljni cos φ za kompenzaciju",
                        "",
                        UnitInterval,
                        load.target_cos_phi,
                        1.0,
                    ),
                ]
            }
            Kind::Motor {
                pn_mw,
                eta_percent,
                cos_phi,
                target_cos_phi,
                ik_in,
                cos_start,
                t_start_s,
                breaker,
                ..
            } => {
                let mut fields = vec![
                    thousand("Snaga na vratilu Pn", "kW", pn_mw),
                    f("Stepen iskorišćenja η", "%", Percent, eta_percent),
                    f("Nazivni cos φ", "", UnitInterval, cos_phi),
                    f("Ciljni cos φ za kompenzaciju", "", UnitInterval, target_cos_phi),
                    f("Polazna struja Ik/In", "", Positive, ik_in),
                    f("cos φ pri polasku", "", UnitInterval, cos_start),
                    f("Vreme zaleta", "s", Positive, t_start_s),
                ];
                fields.extend(breaker_fields(breaker, vn_kv));
                fields
            }
            Kind::Capacitor { q_mvar, detuning_percent, u3, u5, u7, u11, .. } => vec![
                f("Snaga Q pri Un", "Mvar", NonNegative, q_mvar),
                f("Prigušnica p (5,67; 7; 14)", "%", Detuning, detuning_percent),
                f("3. harmonik napona", "%", NonNegative, u3),
                f("5. harmonik napona", "%", NonNegative, u5),
                f("7. harmonik napona", "%", NonNegative, u7),
                f("11. harmonik napona", "%", NonNegative, u11),
            ],
            Kind::Line {
                length_km,
                r_ohm_km,
                x_ohm_km,
                c_nf_km,
                max_i_ka,
                r0_ohm_km,
                x0_ohm_km,
                end_temp_c,
                section_mm2,
                k_sc,
                k_load,
                ir_a,
                ii_a,
                icu_ka,
                t_trip_s,
                ..
            } => {
                let mut fields = vec![
                    f("Dužina", "km", Positive, length_km),
                    f("Podužni otpor r na 20 °C", "Ω/km", NonNegative, r_ohm_km),
                    f("Podužna reaktansa x", "Ω/km", Positive, x_ohm_km),
                    extra(f("Podužna kapacitivnost c", "nF/km", NonNegative, c_nf_km)),
                    f("Dozvoljena struja", "kA", Positive, max_i_ka),
                    extra(f("Nulti otpor r0", "Ω/km", NonNegative, r0_ohm_km)),
                    extra(f("Nulta reaktansa x0", "Ω/km", Positive, x0_ohm_km)),
                    f("Radna temperatura provodnika", "°C", NonNegative, end_temp_c),
                    f("Presek", "mm²", NonNegative, section_mm2),
                    f("Koeficijent k (Cu PVC 115, Cu XLPE 143)", "", NonNegative, k_sc),
                    f("Korekcija struje k1·k2·k3", "", Positive, k_load),
                    f("Vreme isključenja KS", "s", Positive, t_trip_s),
                ];
                if vn_kv < 1.0 {
                    fields.push(f("Zaštita: podešena struja Ir", "A", NonNegative, ir_a));
                    fields.push(f("Zaštita: trenutno okidanje Ii", "A", NonNegative, ii_a));
                    fields.push(f("Zaštita: prekidna moć Icu", "kA", NonNegative, icu_ka));
                }
                fields
            }
            Kind::Transformer {
                sn_mva,
                vn_hv_kv,
                vn_lv_kv,
                vk_percent,
                vkr_percent,
                pfe_kw,
                i0_percent,
                tap_pos,
                tap_step_percent,
                group,
                z0z1,
                rn_ohm,
                ..
            } => {
                let (primary, secondary) = (Cell::from_mut(vn_hv_kv), Cell::from_mut(vn_lv_kv));
                let mut fields = vec![
                    thousand("Nazivna snaga Sn", "kVA", sn_mva),
                    scaled("Napon primara U1", "V", Positive, primary, 1000.0),
                    scaled("Napon sekundara U2", "V", Positive, secondary, 1000.0),
                    Field {
                        label: "Prenosni odnos U1/U2",
                        unit: "",
                        extra: false,
                        range: Positive,
                        slot: Slot::Ratio(primary, secondary),
                    },
                    f("Napon KS uk", "%", Positive, vk_percent),
                    f("Aktivni deo ukr", "%", NonNegative, vkr_percent),
                    f("Gubici u gvožđu", "kW", NonNegative, pfe_kw),
                    f("Struja praznog hoda", "%", NonNegative, i0_percent),
                    f("Položaj regulatora", "", Tap, tap_pos),
                    f("Korak regulatora", "%", NonNegative, tap_step_percent),
                ];
                if group.zero_path() != ZeroPath::Blocked {
                    fields.push(f("Nulti odnos Z0/Z1", "", Positive, z0z1));
                    fields.push(f("Otpor uzemljenja zvezdišta Rn", "Ω", NonNegative, rn_ohm));
                }
                fields
            }
        }
    }

    pub fn bus_vn(&self) -> Option<f64> {
        match self.kind {
            Kind::Bus { vn_kv, .. } => Some(vn_kv),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub element: Option<Id>,
    pub message: String,
}

impl Default for Network {
    fn default() -> Self {
        let standard = catalog().default_standard().clone();
        Self {
            version: FORMAT_VERSION,
            name: "Nova mreža".into(),
            f_hz: standard.value(key::F_HZ),
            standard,
            elements: vec![],
        }
    }
}

impl Network {
    pub fn get(&self, id: Id) -> Option<&Element> {
        self.elements.iter().find(|e| e.id == id)
    }

    pub fn get_mut(&mut self, id: Id) -> Option<&mut Element> {
        self.elements.iter_mut().find(|e| e.id == id)
    }

    pub fn name_of(&self, id: Id) -> &str {
        self.get(id).map_or("?", |e| &e.name)
    }

    pub fn vn(&self, bus: Id) -> f64 {
        self.get(bus).and_then(Element::bus_vn).unwrap_or(f64::NAN)
    }

    /// Menja standard, a sa njim i učestanost mreže.
    pub fn use_standard(&mut self, standard: &Standard) {
        self.f_hz = standard.value(key::F_HZ);
        self.standard = standard.clone();
        self.update_resistances();
    }

    /// Otpor vodova poznatog materijala i preseka uzima iz izabranog standarda.
    /// Nulti otpor NN kabla prati otpor žile srazmerno, jer se struja vraća
    /// istom žilom; kod ostalih povratni put ne zavisi od nje.
    pub fn update_resistances(&mut self) {
        let voltages: Vec<f64> = self.elements.iter().map(|e| self.vn_at(e)).collect();
        for (e, vn) in self.elements.iter_mut().zip(voltages) {
            let Kind::Line { material, section_mm2, r_ohm_km, r0_ohm_km, .. } = &mut e.kind else {
                continue;
            };
            let Some(r) = self.standard.resistance_20(material, *section_mm2) else { continue };
            if r == *r_ohm_km {
                continue;
            }
            *r0_ohm_km = match vn < 1.0 && *r_ohm_km > 0.0 {
                true => *r0_ohm_km * r / *r_ohm_km,
                false => *r0_ohm_km + r - *r_ohm_km,
            };
            *r_ohm_km = r;
        }
    }

    /// Vodovima iz starijih fajlova upisuje materijal žile, ali samo ako im je
    /// otpor tačno onaj iz standarda, pa se nijedna vrednost ne menja.
    fn recognize_conductors(&mut self) {
        for e in &mut self.elements {
            if let Kind::Line { material, section_mm2, r_ohm_km, .. } = &mut e.kind
                && let Some((id, _)) =
                    catalog().parameters.iter().filter_map(|p| p.material()).find(|(id, _)| {
                        self.standard.resistance_20(id, *section_mm2) == Some(*r_ohm_km)
                    })
            {
                *material = id.into();
            }
        }
    }

    /// Menja žilu kabla. Ako katalog ima takav kabl iste izolacije, preuzima i
    /// reaktansu i dozvoljenu struju; inače se menjaju samo otpor i presek.
    pub fn set_conductor(&mut self, id: Id, new_material: &str, new_section: f64) {
        let Some(vn) = self.get(id).map(|e| self.vn_at(e)) else { return };
        let Some(e) = self.get_mut(id) else { return };
        let Kind::Line { material, k_sc, .. } = &e.kind else { return };
        // Koeficijent k zavisi od materijala, pa izolaciju pokazuje samo za isti.
        let same = |k: f64| material != new_material || k == *k_sc;
        let found = catalog().cables_with(vn, new_material, new_section).find(|t| same(t.k_sc));
        if let Some(cable) = found {
            cable.apply(&mut e.kind);
        } else if let Kind::Line { material, section_mm2, k_sc, .. } = &mut e.kind {
            if material != new_material {
                let similar = catalog().lines_for(vn).find(|t| t.material == new_material);
                *k_sc = similar.map_or(0.0, |t| t.k_sc);
            }
            (*material, *section_mm2) = (new_material.into(), new_section);
        }
        self.update_resistances();
    }

    /// Menja jednu vrednost standarda. Ugrađeni standard tako postaje svoj, još
    /// nesačuvan u bazi.
    pub fn set_standard_value(
        &mut self,
        key: &str,
        step: Option<usize>,
        value: f64,
    ) -> Result<(), String> {
        let before = self.standard.clone();
        self.standard.set(&catalog().parameters, key, step, value)?;
        if before != self.standard && catalog().built_in_standards.contains(&before.id) {
            self.standard.id.clear();
            self.standard.name += " (izmenjen)";
        }
        self.update_resistances();
        Ok(())
    }

    /// Napon sabirnice na kojoj je element (ili same sabirnice), kV.
    pub fn vn_at(&self, element: &Element) -> f64 {
        let bus = element.kind.buses().first().copied().unwrap_or(element.id);
        self.vn(bus)
    }

    /// Upisuje polje, u jedinici u kojoj se prikazuje, ako je vrednost
    /// dozvoljena; inače mreža ostaje ista.
    pub fn set_field(&mut self, id: Id, index: usize, shown: f64) -> Result<(), &'static str> {
        let vn = self.get(id).map(|e| self.vn_at(e)).ok_or("element ne postoji")?;
        let element = self.get_mut(id).ok_or("element ne postoji")?;
        let before = match element.kind {
            Kind::Line { r_ohm_km, section_mm2, .. } => Some((r_ohm_km, section_mm2)),
            _ => None,
        };
        let fields = element.fields(vn);
        let field = fields.get(index).ok_or("nepoznato polje")?;
        field.check(shown)?;
        field.set(shown);
        if let Some((r, x)) = before
            && let Kind::Line { r_ohm_km, section_mm2, material, .. } = &mut element.kind
            && *section_mm2 == x
            && *r_ohm_km != r
        {
            // Ručno upisan otpor važi umesto onog iz standarda.
            material.clear();
        }
        self.update_resistances();
        Ok(())
    }

    /// Naponi sabirnica primara i sekundara, ako je element transformator.
    pub fn transformer_bus_voltages(&self, id: Id) -> Option<(f64, f64)> {
        match self.get(id)?.kind {
            Kind::Transformer { hv, lv, .. } => Some((self.vn(hv), self.vn(lv))),
            _ => None,
        }
    }

    /// Nazivne napone transformatora izjednačava sa naponima njegovih sabirnica.
    pub fn match_transformer_to_buses(&mut self, id: Id) {
        let Some((primary, secondary)) = self.transformer_bus_voltages(id) else { return };
        if let Some(Kind::Transformer { vn_hv_kv, vn_lv_kv, .. }) =
            self.get_mut(id).map(|e| &mut e.kind)
        {
            (*vn_hv_kv, *vn_lv_kv) = (primary, secondary);
        }
    }

    /// Dodaje element sa novim id-jem i prvim slobodnim imenom, npr. „S3“.
    pub fn add(&mut self, kind: Kind, x: f32, y: f32) -> Id {
        let id = self.elements.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        let taken: HashSet<&str> = self.elements.iter().map(|e| e.name.as_str()).collect();
        let name = (1..)
            .map(|n| format!("{}{n}", kind.prefix()))
            .find(|name| !taken.contains(name.as_str()))
            .unwrap();
        self.elements.push(Element { id, name, x, y, in_service: true, kind });
        self.update_resistances();
        id
    }

    /// Briše element; uz sabirnicu idu i svi elementi vezani na nju.
    pub fn remove(&mut self, id: Id) {
        self.elements.retain(|e| e.id != id && !e.kind.buses().contains(&id));
    }

    /// Sabirnice u pogonu.
    pub fn active_buses(&self) -> Vec<&Element> {
        self.elements
            .iter()
            .filter(|e| e.in_service && matches!(e.kind, Kind::Bus { .. }))
            .collect()
    }

    /// Element učestvuje u proračunu: uključen je, kao i sve njegove sabirnice.
    pub fn is_active(&self, element: &Element) -> bool {
        element.in_service
            && element.kind.buses().iter().all(|&b| self.get(b).is_some_and(|b| b.in_service))
    }

    pub fn active(&self) -> impl Iterator<Item = &Element> {
        self.elements.iter().filter(|e| self.is_active(e))
    }

    /// Sabirnice do kojih se stiže od `seeds` preko uključenih vodova i trafoa.
    pub fn reachable(&self, seeds: impl IntoIterator<Item = Id>) -> HashSet<Id> {
        let mut neighbours: HashMap<Id, Vec<Id>> = HashMap::new();
        for e in self.active() {
            if let [a, b] = e.kind.buses()[..] {
                neighbours.entry(a).or_default().push(b);
                neighbours.entry(b).or_default().push(a);
            }
        }
        let mut seen = HashSet::new();
        let mut queue: Vec<Id> = seeds.into_iter().collect();
        while let Some(bus) = queue.pop() {
            if seen.insert(bus) {
                queue.extend(neighbours.get(&bus).into_iter().flatten());
            }
        }
        seen
    }

    /// Greške zbog kojih proračun nema smisla. Prazno znači da može da se računa.
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = vec![];
        let mut report = |element: Option<Id>, message: String| {
            issues.push(Issue { element, message });
        };
        if let Err(why) = self.standard.check(&catalog().parameters) {
            report(None, why);
        } else if !self.standard.list(key::FREQUENCIES).any(|f| f == self.f_hz) {
            report(None, format!("Izabrani standard ne predviđa {} Hz.", self.f_hz));
        }
        let mut ids = HashSet::new();
        for e in &self.elements {
            let at = Some(e.id);
            if !ids.insert(e.id) {
                report(at, format!("{}: dupliran id {}.", e.name, e.id));
            }
            // Bez sabirnice napon nije poznat; ta greška se prijavljuje niže.
            let vn = Some(self.vn_at(e)).filter(|vn| vn.is_finite()).unwrap_or(1.0);
            for f in e.clone().fields(vn).iter().filter(|f| !f.derived()) {
                if let Err(why) = f.range.check(f.value()) {
                    report(at, format!("{}: polje „{}“ {why}.", e.name, f.label));
                }
            }
            let buses = e.kind.buses();
            if buses.iter().any(|&b| self.vn(b).is_nan()) {
                report(at, format!("{}: nije povezan na sabirnicu.", e.name));
                continue;
            }
            if let [a, b] = buses[..]
                && a == b
            {
                report(at, format!("{}: oba kraja su na istoj sabirnici.", e.name));
            }
            match e.kind {
                Kind::Line { from, to, .. } if self.vn(from) != self.vn(to) => report(
                    at,
                    format!(
                        "{}: vod spaja različite napone ({} i {}). Između njih ide transformator.",
                        e.name,
                        nominal_voltage(self.vn(from)),
                        nominal_voltage(self.vn(to))
                    ),
                ),
                Kind::Transformer {
                    hv, lv, vn_hv_kv, vn_lv_kv, vk_percent, vkr_percent, ..
                } => {
                    for (side, bus, vn) in [("primar", hv, vn_hv_kv), ("sekundar", lv, vn_lv_kv)] {
                        if (vn / self.vn(bus) - 1.0).abs() > 0.25 {
                            report(
                                at,
                                format!(
                                    "{}: {side} je {}, a sabirnica {} je {}. Izaberi transformator pa „Prilagodi mreži“.",
                                    e.name,
                                    nominal_voltage(vn),
                                    self.name_of(bus),
                                    nominal_voltage(self.vn(bus))
                                ),
                            );
                        }
                    }
                    if vkr_percent >= vk_percent {
                        report(at, format!("{}: ukr mora biti manje od uk.", e.name));
                    }
                }
                Kind::Generator { bus, vn_kv, .. } if (vn_kv / self.vn(bus) - 1.0).abs() > 0.25 => {
                    report(
                        at,
                        format!(
                            "{}: generator je {}, a sabirnica {}.",
                            e.name,
                            nominal_voltage(vn_kv),
                            nominal_voltage(self.vn(bus))
                        ),
                    )
                }
                _ => {}
            }
        }
        issues
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("model se uvek serijalizuje")
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let bad = |e| format!("Fajl nije OpenETAP mreža: {e}");
        let mut json: serde_json::Value = serde_json::from_str(text).map_err(bad)?;
        if json["version"].as_u64().is_some_and(|v| v > FORMAT_VERSION.into()) {
            return Err("Fajl je iz novije verzije OpenETAP-a.".into());
        }
        let default = catalog().default_standard();
        if json.is_object() && json["standard"].is_null() {
            let mut standard = default.clone();
            // Do verzije 5 je od svega ovoga moglo da se bira samo K_T.
            if json["use_kt"] == false {
                standard.values.insert(key::USE_KT.into(), 0.0);
                standard.id.clear();
                standard.name += " bez K_T";
            }
            json["standard"] = serde_json::to_value(standard).map_err(bad)?;
        }
        let mut net: Self = serde_json::from_value(json).map_err(bad)?;
        net.standard.complete(default);
        if net.version < 2 {
            let voltages: Vec<f64> = net.elements.iter().map(|e| net.vn_at(e)).collect();
            for (e, vn) in net.elements.iter_mut().zip(voltages) {
                crate::catalog::fill_zero_sequence(&mut e.kind, vn);
            }
        }
        if net.version < 6 {
            net.recognize_conductors();
        }
        net.version = FORMAT_VERSION;
        Ok(net)
    }
}
