//! Tropolni, dvopolni i jednopolni kratak spoj po IEC 60909-0:2016, metoda ekvivalentnog naponskog
//! izvora na mestu kvara. Opterećenja, kapacitivnosti vodova, magnećenje i
//! položaj regulatora se po standardu zanemaruju. Faktori su iz standarda izabranog za mrežu.

use crate::loadflow::z_base;
use crate::math::Matrix;
use crate::model::{Element, Id, Kind, Network, ZeroPath};
use crate::standard::key;
use num_complex::Complex64;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Max,
    Min,
}

#[derive(Clone, Debug)]
pub struct BusFault {
    pub vn_kv: f64,
    /// Naponski faktor c.
    pub c: f64,
    /// Ekvivalentna impedansa na mestu kvara, Ω na naponu te sabirnice.
    pub zk_ohm: Complex64,
    /// Početna simetrična struja Ik″, kA.
    pub ikss_ka: f64,
    /// Početna struja dvopolnog kvara bez zemljospoja, uz Z2 = Z1, kA.
    pub ikss2_ka: f64,
    /// Nulta impedansa na mestu kvara, Ω. `None` kad nulta struja nema put,
    /// odnosno kad je zvezdište izolovano.
    pub z0_ohm: Option<Complex64>,
    /// Početna struja jednopolnog kvara (faza–zemlja), uz Z2 = Z1, kA. Nula je
    /// za izolovano zvezdište, jer se kapacitivna struja ne računa.
    pub ikss1_ka: f64,
    pub skss_mva: f64,
    pub kappa: f64,
    /// Udarna struja ip, kA.
    pub ip_ka: f64,
}

#[derive(Clone, Debug)]
pub struct ShortCircuit {
    pub case: Case,
    /// Sabirnice bez ijednog izvora ovde ne postoje.
    pub buses: BTreeMap<Id, BusFault>,
}

/// Korekcioni faktor transformatora K_T; za minimalnu struju se ne primenjuje.
pub fn transformer_factor(net: &Network, e: &Element, case: Case) -> f64 {
    match e.kind {
        Kind::Transformer { lv, vk_percent, vkr_percent, .. }
            if case == Case::Max && net.standard.use_kt() =>
        {
            let xt = (vk_percent.powi(2) - vkr_percent.powi(2)).max(0.0).sqrt() / 100.0;
            let s = &net.standard;
            s.value(key::KT_FACTOR) * s.c(net.vn(lv), Case::Max) / (1.0 + s.value(key::KT_X) * xt)
        }
        _ => 1.0,
    }
}

/// Korekcioni faktor generatora K_G (generator direktno na mreži).
pub fn generator_factor(net: &Network, e: &Element) -> f64 {
    match e.kind {
        Kind::Generator { bus, vn_kv, xdss_pu, cos_phi, .. } => {
            let sin_phi = (1.0 - cos_phi * cos_phi).max(0.0).sqrt();
            let vn = net.vn(bus);
            vn / vn_kv * net.standard.c(vn, Case::Max) / (1.0 + xdss_pu * sin_phi)
        }
        _ => 1.0,
    }
}

/// Impedansa elementa u Ω. Za transformator je svedena na NN stranu, a `peak`
/// bira fiktivni otpor generatora koji se koristi samo za udarnu struju.
pub fn impedance_ohm(net: &Network, e: &Element, case: Case, peak: bool) -> Option<Complex64> {
    match e.kind {
        Kind::Grid { bus, sk_max_mva, sk_min_mva, rx, .. } => {
            let vn = net.vn(bus);
            let sk = if case == Case::Max { sk_max_mva } else { sk_min_mva };
            let z = net.standard.c(vn, case) * vn * vn / sk;
            let x = z / (1.0 + rx * rx).sqrt();
            Some(Complex64::new(rx * x, x))
        }
        Kind::Generator { sn_mva, vn_kv, xdss_pu, rdss_ohm, .. } => {
            let x = xdss_pu * vn_kv * vn_kv / sn_mva;
            let r = match peak {
                false => rdss_ohm,
                true if vn_kv <= 1.0 => 0.15 * x,
                true if sn_mva >= 100.0 => 0.05 * x,
                true => 0.07 * x,
            };
            Some(Complex64::new(r, x) * generator_factor(net, e))
        }
        Kind::Line { length_km, r_ohm_km, x_ohm_km, .. } => {
            Some(Complex64::new(r_ohm_km * heating_factor(net, e, case), x_ohm_km) * length_km)
        }
        Kind::Transformer { sn_mva, vn_lv_kv, vk_percent, vkr_percent, .. } => {
            let x = (vk_percent.powi(2) - vkr_percent.powi(2)).max(0.0).sqrt();
            let base = vn_lv_kv * vn_lv_kv / sn_mva / 100.0;
            Some(Complex64::new(vkr_percent, x) * base * transformer_factor(net, e, case))
        }
        _ => None,
    }
}

/// Kuda nulta struja prolazi kroz element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zero {
    /// Od sabirnice ka zemlji; Ω na naponu te sabirnice.
    ToEarth(Id, Complex64),
    /// Kroz element; Ω, za transformator na strani sekundara.
    Through(Complex64),
}

/// Nulta impedansa elementa, ili `None` ako nultu struju ne propušta. Otpor
/// zvezdišta ulazi trostruko, jer kroz njega teku nulte struje sve tri faze.
pub fn zero_sequence(net: &Network, e: &Element, case: Case) -> Option<Zero> {
    let z1 = impedance_ohm(net, e, case, false);
    match e.kind {
        Kind::Grid { bus, earthed: true, x0x1, r0x0, .. } => {
            let x0 = x0x1 * z1?.im;
            Some(Zero::ToEarth(bus, Complex64::new(r0x0 * x0, x0)))
        }
        Kind::Line { length_km, r0_ohm_km, x0_ohm_km, .. } => {
            let r0 = r0_ohm_km * heating_factor(net, e, case);
            Some(Zero::Through(Complex64::new(r0, x0_ohm_km) * length_km))
        }
        Kind::Transformer { hv, lv, vn_hv_kv, vn_lv_kv, group, z0z1, rn_ohm, .. } => {
            let z0 = z1? * z0z1;
            match group.zero_path() {
                ZeroPath::Secondary => Some(Zero::ToEarth(lv, z0 + 3.0 * rn_ohm)),
                ZeroPath::Through => Some(Zero::Through(z0 + 3.0 * rn_ohm)),
                ZeroPath::Primary => {
                    Some(Zero::ToEarth(hv, z0 * (vn_hv_kv / vn_lv_kv).powi(2) + 3.0 * rn_ohm))
                }
                ZeroPath::Blocked => None,
            }
        }
        _ => None,
    }
}

/// Porast otpora voda zbog zagrevanja; samo za minimalnu struju.
pub fn heating_factor(net: &Network, e: &Element, case: Case) -> f64 {
    match e.kind {
        Kind::Line { end_temp_c, .. } if case == Case::Min => net.standard.heating(end_temp_c),
        _ => 1.0,
    }
}

/// Element u zamenskoj šemi: grana, ili veza sa zemljom kad `to` ne postoji.
struct Link<'a> {
    element: &'a Element,
    from: Id,
    to: Option<Id>,
    /// Ω na strani `to`, a za vezu sa zemljom na strani `from`.
    z: Complex64,
    /// Prenosni odnos od `from` ka `to`.
    turns: f64,
}

fn turns(e: &Element) -> f64 {
    match e.kind {
        Kind::Transformer { vn_hv_kv, vn_lv_kv, .. } => vn_hv_kv / vn_lv_kv,
        _ => 1.0,
    }
}

fn positive_links(net: &Network, case: Case, peak: bool) -> Vec<Link<'_>> {
    net.active()
        .filter_map(|e| {
            let z = impedance_ohm(net, e, case, peak)?;
            let buses = e.kind.buses();
            Some(Link { element: e, from: buses[0], to: buses.get(1).copied(), z, turns: turns(e) })
        })
        .collect()
}

fn zero_links(net: &Network, case: Case) -> Vec<Link<'_>> {
    net.active()
        .filter_map(|e| {
            Some(match zero_sequence(net, e, case)? {
                Zero::ToEarth(from, z) => Link { element: e, from, to: None, z, turns: 1.0 },
                Zero::Through(z) => {
                    let buses = e.kind.buses();
                    Link { element: e, from: buses[0], to: Some(buses[1]), z, turns: turns(e) }
                }
            })
        })
        .collect()
}

/// Sabirnice sa kojih se kroz grane stiže do zemlje.
fn earthed_buses(links: &[Link]) -> HashSet<Id> {
    let mut seen: HashSet<Id> = links.iter().filter(|l| l.to.is_none()).map(|l| l.from).collect();
    loop {
        let before = seen.len();
        for link in links {
            if let Some(to) = link.to
                && (seen.contains(&link.from) || seen.contains(&to))
            {
                seen.extend([link.from, to]);
            }
        }
        if seen.len() == before {
            return seen;
        }
    }
}

pub fn solve(net: &Network, case: Case) -> Result<ShortCircuit, String> {
    if let Some(issue) = net.validate().first() {
        return Err(issue.message.clone());
    }
    let sources: Vec<Id> = net
        .active()
        .filter_map(|e| match e.kind {
            Kind::Grid { bus, .. } | Kind::Generator { bus, .. } => Some(bus),
            _ => None,
        })
        .collect();
    if sources.is_empty() {
        return Err("Nema izvora u pogonu, pa nema ni struje kratkog spoja.".into());
    }
    let supplied = net.reachable(sources);
    let order: Vec<Id> =
        net.active_buses().iter().map(|b| b.id).filter(|id| supplied.contains(id)).collect();

    let zk = driving_point_impedances(net, &order, &positive_links(net, case, false), 1.0)?;
    // Metoda C (ekvivalentna učestanost) za odnos R/X: 20 Hz pri 50, 24 Hz pri 60 Hz.
    let fc_ratio = 0.4;
    let zc = driving_point_impedances(net, &order, &positive_links(net, case, true), fc_ratio)?;
    let zero = zero_links(net, case);
    let earthed = earthed_buses(&zero);
    let earthed: Vec<Id> = order.iter().copied().filter(|id| earthed.contains(id)).collect();
    let z0: HashMap<Id, Complex64> =
        earthed.iter().copied().zip(driving_point_impedances(net, &earthed, &zero, 1.0)?).collect();

    let buses = order
        .iter()
        .enumerate()
        .map(|(i, &id)| {
            let vn_kv = net.vn(id);
            let c = net.standard.c(vn_kv, case);
            let zk_ohm = zk[i] * z_base(vn_kv);
            let ikss_ka = c * vn_kv / (3f64.sqrt() * zk_ohm.norm());
            let z0_ohm = z0.get(&id).map(|z| z * z_base(vn_kv));
            let rx = zc[i].re / zc[i].im * fc_ratio;
            let kappa = 1.02 + 0.98 * (-3.0 * rx).exp();
            let fault = BusFault {
                vn_kv,
                c,
                zk_ohm,
                ikss_ka,
                ikss2_ka: 3f64.sqrt() / 2.0 * ikss_ka,
                z0_ohm,
                ikss1_ka: z0_ohm
                    .map_or(0.0, |z0| 3f64.sqrt() * c * vn_kv / (2.0 * zk_ohm + z0).norm()),
                skss_mva: 3f64.sqrt() * vn_kv * ikss_ka,
                kappa,
                ip_ka: kappa * 2f64.sqrt() * ikss_ka,
            };
            (id, fault)
        })
        .collect();
    Ok(ShortCircuit { case, buses })
}

/// Dijagonala inverzne matrice admitansi, r.j. `x_scale` množi reaktanse.
fn driving_point_impedances(
    net: &Network,
    order: &[Id],
    links: &[Link],
    x_scale: f64,
) -> Result<Vec<Complex64>, String> {
    let index: HashMap<Id, usize> = order.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    let n = order.len();
    let mut ybus = Matrix::<Complex64>::zeros(n);
    for link in links {
        let Some(&i) = index.get(&link.from) else { continue };
        let mut z = link.z;
        z.im *= x_scale;
        match link.to {
            Some(to) => {
                let k = index[&to];
                let y = z_base(net.vn(to)) / z;
                let ratio = link.turns * net.vn(to) / net.vn(link.from);
                ybus[(i, i)] += y / (ratio * ratio);
                ybus[(k, k)] += y;
                ybus[(i, k)] -= y / ratio;
                ybus[(k, i)] -= y / ratio;
            }
            None => ybus[(i, i)] += z_base(net.vn(link.from)) / z,
        }
    }
    let identity = (0..n)
        .map(|i| {
            let mut unit = vec![Complex64::default(); n];
            unit[i] = Complex64::new(1.0, 0.0);
            unit
        })
        .collect();
    let inverse = ybus.solve_all(identity).ok_or("Matrica admitansi je singularna.")?;
    Ok(inverse.iter().enumerate().map(|(i, column)| column[i]).collect())
}

/// Jedan korak metode impedansi: element ili više paralelnih elemenata.
#[derive(Clone, Debug)]
pub struct Step {
    pub elements: Vec<Id>,
    /// Impedansa na sopstvenom naponu elementa (za trafo na strani sekundara), Ω.
    pub own_ohm: Complex64,
    /// Kvadrat prenosnog odnosa kojim se svodi na napon mesta kvara.
    pub reduction: f64,
    /// Zbir svedenih impedansi zaključno sa ovim korakom, Ω.
    pub sum_ohm: Complex64,
}

impl Step {
    pub fn reduced_ohm(&self) -> Complex64 {
        self.own_ohm * self.reduction
    }
}

/// Metoda impedansi: redni put od izvora do mesta kvara, sa svim komponentama
/// svedenim na napon kvara. `None` ako put nije jedinstven (prsten ili više
/// izvora), jer se tada impedanse ne mogu prosto sabrati.
pub fn impedance_path(net: &Network, sc: &ShortCircuit, fault: Id) -> Option<Vec<Step>> {
    path(&positive_links(net, sc.case, false), fault, sc.buses.get(&fault)?.zk_ohm)
}

/// Isto za nulti sistem: od mesta kvara do uzemljenog zvezdišta.
pub fn zero_path(net: &Network, sc: &ShortCircuit, fault: Id) -> Option<Vec<Step>> {
    path(&zero_links(net, sc.case), fault, sc.buses.get(&fault)?.z0_ohm?)
}

fn path(links: &[Link], fault: Id, expected: Complex64) -> Option<Vec<Step>> {
    let mut sources: HashMap<Id, Vec<&Link>> = HashMap::new();
    let mut branches: HashMap<Id, Vec<(Id, &Link)>> = HashMap::new();
    for link in links {
        match link.to {
            Some(to) => {
                branches.entry(link.from).or_default().push((to, link));
                branches.entry(to).or_default().push((link.from, link));
            }
            None => sources.entry(link.from).or_default().push(link),
        }
    }

    // Najkraći put od mesta kvara do sabirnice sa izvorom.
    let mut previous: HashMap<Id, Id> = HashMap::from([(fault, fault)]);
    let mut queue = std::collections::VecDeque::from([fault]);
    let start = loop {
        let bus = queue.pop_front()?;
        if sources.contains_key(&bus) {
            break bus;
        }
        for &(next, _) in branches.get(&bus).into_iter().flatten() {
            previous.entry(next).or_insert_with(|| {
                queue.push_back(next);
                bus
            });
        }
    };

    let parallel = |links: &[&Link]| -> (Vec<Id>, Complex64) {
        let y: Complex64 = links.iter().map(|l| l.z.inv()).sum();
        (links.iter().map(|l| l.element.id).collect(), y.inv())
    };
    // Koraci sa faktorom kojim ceo prethodni put prelazi na sledeći napon.
    let mut hops = vec![(parallel(&sources[&start]), 1.0, 1.0)];
    let mut bus = start;
    while bus != fault {
        let next = previous[&bus];
        let between: Vec<&Link> =
            branches[&bus].iter().filter(|(other, _)| *other == next).map(|(_, l)| *l).collect();
        // Koliko se množe impedanse pre trafoa, i sopstvena ako kvar gleda primar.
        let first = between.first()?;
        let ratio2 = first.turns.powi(2);
        let (before, own) = if first.from == bus { (1.0 / ratio2, 1.0) } else { (ratio2, ratio2) };
        hops.push((parallel(&between), before, own));
        bus = next;
    }

    let mut steps = vec![];
    let mut downstream = 1.0;
    for ((elements, own_ohm), before, own) in hops.into_iter().rev() {
        steps.push(Step {
            elements,
            own_ohm,
            reduction: downstream * own,
            sum_ohm: Complex64::default(),
        });
        downstream *= before;
    }
    steps.reverse();
    let mut sum = Complex64::default();
    for step in &mut steps {
        sum += step.reduced_ohm();
        step.sum_ohm = sum;
    }
    // Ako mreža van ovog puta utiče na kvar, zbir se razlikuje od tačne vrednosti.
    ((sum - expected).norm() <= 1e-9 * expected.norm()).then_some(steps)
}
