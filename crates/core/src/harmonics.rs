//! Kondenzatorska baterija u mreži sa višim harmonicima.

use crate::model::{Element, Kind, Network};
use crate::standard::key;

pub const ORDERS: [f64; 4] = [3.0, 5.0, 7.0, 11.0];

#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    /// Struja osnovnog harmonika i ukupna efektivna struja, A.
    pub i1_a: f64,
    pub irms_a: f64,
    /// Struja koju kondenzator mora trajno da izdrži, u umnošcima nazivne.
    pub current_limit: f64,
    /// Doprinos svakog harmonika iz `ORDERS`, prema osnovnoj struji.
    pub shares: [f64; 4],
    pub thdu_percent: f64,
    /// Napon na kondenzatoru: Un/(1 − p).
    pub uc_kv: f64,
    /// Kapacitivnost po fazi za spregu trougao, µF.
    pub c_delta_uf: f64,
    /// Induktivnost prigušnice, mH. Nula ako je nema.
    pub l_mh: f64,
    /// Red harmonika sopstvene rezonanse baterije sa prigušnicom.
    pub tuned: Option<f64>,
    /// Red paralelne rezonanse sa mrežom.
    pub resonance: Option<f64>,
}

impl Battery {
    pub fn overloaded(&self) -> bool {
        self.irms_a > self.current_limit * self.i1_a
    }

    /// Harmonik iz `ORDERS` na koji paralelna rezonansa pada bliže od 10 %.
    pub fn resonant_with(&self) -> Option<f64> {
        let r = self.resonance?;
        ORDERS.into_iter().find(|h| (r / h - 1.0).abs() < 0.1)
    }
}

/// `sk_mva` je snaga kratkog spoja na sabirnici, ako je izračunata.
pub fn battery(net: &Network, e: &Element, sk_mva: Option<f64>) -> Option<Battery> {
    let Kind::Capacitor { bus, q_mvar, detuning_percent, u3, u5, u7, u11 } = e.kind else {
        return None;
    };
    if q_mvar <= 0.0 {
        return None;
    }
    let un = net.vn(bus);
    let p = detuning_percent / 100.0;
    let w = 2.0 * std::f64::consts::PI * net.f_hz;
    // Nazivna snaga važi za ceo komplet, pa je X = Xc − XL = Xc·(1 − p).
    let xc = un * un / q_mvar / (1.0 - p);
    let i1_a = q_mvar / (3f64.sqrt() * un) * 1000.0;
    let voltages = [u3, u5, u7, u11];
    let mut shares = [0.0; 4];
    for ((share, h), u) in shares.iter_mut().zip(ORDERS).zip(voltages) {
        *share = u / 100.0 * (1.0 - p) / (h * p - 1.0 / h).abs();
    }
    // Sa mrežom Xs = Un²/Sk: h·Xs + h·p·Xc = Xc/h.
    let resonance = sk_mva.map(|sk| (xc / (un * un / sk + p * xc)).sqrt());
    Some(Battery {
        i1_a,
        irms_a: i1_a * (1.0 + shares.iter().map(|s| s * s).sum::<f64>()).sqrt(),
        current_limit: net.standard.value(key::CAP_CURRENT),
        shares,
        thdu_percent: voltages.iter().map(|u| u * u).sum::<f64>().sqrt(),
        uc_kv: un / (1.0 - p),
        c_delta_uf: 1e6 / (3.0 * w * xc),
        l_mh: 1e3 * p * xc / w,
        tuned: (p > 0.0).then(|| (1.0 / p).sqrt()),
        resonance,
    })
}
