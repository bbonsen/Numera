//! The pneumatic library (an ideal gas) against hand calculations: choked flow through an
//! orifice, filling a tank, the mass and energy of two tanks that share their gas, a sealed
//! tank cooling through a wall, and a cylinder as a gas spring (isentropic chambers, the energy
//! of the mass and the gas).

use numera_sim::*;

const R: f64 = 287.05;
const CP: f64 = 1004.5;
const CV: f64 = CP - R;
const G: f64 = CP / CV;

fn sim(json: &str) -> SimResult {
    simulate(&parse_model(json).unwrap_or_else(|e| panic!("{e}"))).unwrap_or_else(|e| panic!("{e}"))
}

/// The mass flow through an orifice, choked: Cd A p_up sqrt(γ/(R T_up)) (2/(γ+1))^((γ+1)/(2(γ−1))).
fn choked(cd: f64, a: f64, p_up: f64, t_up: f64) -> f64 {
    cd * a * p_up * (G / (R * t_up)).sqrt() * (2.0 / (G + 1.0)).powf((G + 1.0) / (2.0 * (G - 1.0)))
}

/// The mass flow, subsonic: Cd A p_up sqrt(2γ/((γ−1) R T_up) (r^(2/γ) − r^((γ+1)/γ))).
fn subsonic(cd: f64, a: f64, p_up: f64, p_dn: f64, t_up: f64) -> f64 {
    let r = p_dn / p_up;
    cd * a * p_up * (2.0 * G / ((G - 1.0) * R * t_up) * (r.powf(2.0 / G) - r.powf((G + 1.0) / G))).sqrt()
}

const FILL: &str = r#"{"name":"fill","dt":0.001,"t_end":TEND,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
  "blocks":[{"id":"S","type":"GasReservoir","p0":PS,"T0":293.15},
    {"id":"O","type":"GasOrifice","A":1e-6,"Cd":0.8},
    {"id":"F","type":"GasFlowSensor"},
    {"id":"V","type":"GasVolume","V":1e-3,"p0":1e5,"T0":293.15},
    {"id":"P","type":"GasPressureSensor"},
    {"id":"m","type":"scope"},{"id":"p","type":"scope"},{"id":"T","type":"scope"}],
  "connections":[["F","m"],["P:1","p"],["P:2","T"]],
  "links":[["S.port","O.port_a"],["O.port_b","F.port_a"],["F.port_b","V.port"],["P.port","V.port"]]}"#;

/// Filling a rigid tank from a supply at 6 bar through an orifice: choked (a constant mass
/// flow) while the tank is below the critical pressure 0.528 × 6 bar, so the pressure rises
/// linearly, γ R T0 ṁ / V; then subsonic. At every instant the gas's energy is the energy it
/// had plus cp T0 for each kilogram that came in (adiabatic filling), which gives the
/// temperature from the pressure.
#[test]
fn filling_a_tank_choked_then_subsonic() {
    let (ps, t0, v, pi) = (6e5, 293.15, 1e-3, 1e5);
    let r = sim(&FILL.replace("TEND", "5").replace("PS", "6e5"));
    let mch = choked(0.8, 1e-6, ps, t0);
    let pcr = (2.0 / (G + 1.0)).powf(G / (G - 1.0));
    let mi = pi * v / (R * t0);
    let mut checked = (0, 0);
    for (k, &t) in r.t.iter().enumerate() {
        let (m, p, temp) = (r.signals["m"][k], r.signals["p"][k], r.signals["T"][k]);
        // energy: cv (p V / R − p_i V / R) = cp T0 (m − m_i), so m and then T = p V / (R m)
        let mass = mi + CV * v / (R * CP * t0) * (p - pi);
        assert!((temp - p * v / (R * mass)).abs() < 1e-6, "T({t}) = {temp}, expected {}", p * v / (R * mass));
        if p < 0.99 * pcr * ps {
            // the laminar smoothing near equal pressures shifts the flow by about (F_tr/F)²/4 ≈ 5e-6
            assert!((m - mch).abs() < 1e-5 * mch, "choked ṁ({t}) = {m}, expected {mch}");
            let want = pi + G * R * t0 * mch * t / v;
            assert!((p - want).abs() < 1e-5 * want, "p({t}) = {p}, expected {want}");
            checked.0 += 1;
        } else if p > 1.01 * pcr * ps && p < 0.99 * ps {
            let want = subsonic(0.8, 1e-6, ps, p, t0);
            // the laminar smoothing: F / (F² + F_tr²)^¼ for √F, off by about (F_tr/F)²/4
            let f = |r: f64| r.powf(2.0 / G) - r.powf((G + 1.0) / G);
            let bound = 0.3 * (f(0.999) / f(p / ps)).powi(2) + 1e-6;
            assert!((m - want).abs() < bound * want, "subsonic ṁ({t}) = {m}, expected {want} (within {bound})");
            checked.1 += 1;
        }
    }
    assert!(checked.0 > 100 && checked.1 > 100, "{checked:?} points checked choked and subsonic");
    // the tank ends hotter than the supply: filling compresses the gas already in it
    assert!(*r.signals["T"].last().unwrap() > t0 + 50.0);
}

const TWO_TANKS: &str = r#"{"name":"two_tanks","dt":0.01,"t_end":20,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
  "blocks":[{"id":"V1","type":"GasVolume","V":1e-3,"p0":5e5,"T0":350},
    {"id":"O","type":"GasOrifice","A":2e-6},
    {"id":"V2","type":"GasVolume","V":2e-3,"p0":1e5,"T0":280},
    {"id":"P1","type":"GasPressureSensor"},{"id":"P2","type":"GasPressureSensor"},
    {"id":"p1","type":"scope"},{"id":"T1","type":"scope"},{"id":"p2","type":"scope"},{"id":"T2","type":"scope"}],
  "connections":[["P1:1","p1"],["P1:2","T1"],["P2:1","p2"],["P2:2","T2"]],
  "links":[["V1.port","O.port_a"],["O.port_b","V2.port"],["P1.port","V1.port"],["P2.port","V2.port"]]}"#;

/// Two closed tanks joined by an orifice: the total mass and the total internal energy stay
/// what they were, and the pressures end equal (the hand-calculated final pressure:
/// U = cv/R (p1 V1 + p2 V2) is constant, so p = (p1 V1 + p2 V2) / (V1 + V2)).
#[test]
fn two_tanks_keep_their_mass_and_energy() {
    let r = sim(TWO_TANKS);
    let (v1, v2) = (1e-3, 2e-3);
    let mass = |k: usize| r.signals["p1"][k] * v1 / (R * r.signals["T1"][k]) + r.signals["p2"][k] * v2 / (R * r.signals["T2"][k]);
    let energy = |k: usize| CV / R * (r.signals["p1"][k] * v1 + r.signals["p2"][k] * v2);
    let (m0, e0) = (mass(0), energy(0));
    assert!((m0 - (5e5 * v1 / (R * 350.0) + 1e5 * v2 / (R * 280.0))).abs() < 1e-12);
    for (k, t) in r.t.iter().enumerate() {
        assert!((mass(k) - m0).abs() < 1e-8 * m0, "mass at {t}: {} vs {m0}", mass(k));
        assert!((energy(k) - e0).abs() < 1e-8 * e0, "energy at {t}: {} vs {e0}", energy(k));
    }
    let n = r.t.len() - 1;
    let p_end = (5e5 * v1 + 1e5 * v2) / (v1 + v2);
    assert!((r.signals["p1"][n] - p_end).abs() < 1.0 && (r.signals["p2"][n] - p_end).abs() < 1.0, "{} {} vs {p_end}", r.signals["p1"][n], r.signals["p2"][n]);
    // the tank that emptied cooled (its gas expanded), the one that filled warmed
    assert!(r.signals["T1"][n] < 350.0 && r.signals["T2"][n] > 280.0);
}

const COOLING: &str = r#"{"name":"cooling","dt":0.01,"t_end":20,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
  "blocks":[{"id":"V","type":"GasVolume","V":0.01,"p0":2e5,"T0":350},
    {"id":"W","type":"ThermalConductor","G":0.5},{"id":"A","type":"FixedTemperature","T":300},
    {"id":"P","type":"GasPressureSensor"},{"id":"p","type":"scope"},{"id":"T","type":"scope"}],
  "connections":[["P:1","p"],["P:2","T"]],
  "links":[["V.heat","W.port_a"],["W.port_b","A.port"],["P.port","V.port"]]}"#;

/// A sealed tank cooling through a wall to 300 K: cv m dT/dt = G (300 − T), an exponential
/// with τ = cv m / G, and the pressure follows the temperature (p = m R T / V).
#[test]
fn a_sealed_tank_cools_through_its_heat_port() {
    let r = sim(COOLING);
    let m = 2e5 * 0.01 / (R * 350.0);
    let tau = CV * m / 0.5;
    for (k, &t) in r.t.iter().enumerate() {
        let want = 300.0 + 50.0 * (-t / tau).exp();
        assert!((r.signals["T"][k] - want).abs() < 1e-6, "T({t}) = {}, expected {want}", r.signals["T"][k]);
        assert!((r.signals["p"][k] - m * R * want / 0.01).abs() < 1e-3);
    }
}

const SPRING: &str = r#"{"name":"gas_spring","dt":0.0005,"t_end":0.3,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
  "blocks":[{"id":"C","type":"GasCylinder","A_a":8e-4,"A_b":6e-4,"L":0.1,"V0":5e-6,"p_a0":3e5,"p_b0":1e5},
    {"id":"M","type":"Mass","m":2,"s0":0.05},
    {"id":"PA","type":"GasPressureSensor"},{"id":"PB","type":"GasPressureSensor"},{"id":"X","type":"PositionSensor"},{"id":"S","type":"SpeedSensor"},
    {"id":"pa","type":"scope"},{"id":"Ta","type":"scope"},{"id":"pb","type":"scope"},{"id":"Tb","type":"scope"},{"id":"s","type":"scope"},{"id":"v","type":"scope"}],
  "connections":[["PA:1","pa"],["PA:2","Ta"],["PB:1","pb"],["PB:2","Tb"],["X","s"],["S","v"]],
  "links":[["C.flange","M.flange_a"],["PA.port","C.port_a"],["PB.port","C.port_b"],["X.flange","M.flange_a"],["S.flange","M.flange_a"]]}"#;

/// A cylinder with both chambers sealed, pushing a mass: a gas spring. Each chamber is
/// isentropic (p V^γ and T V^(γ−1) constant), and the kinetic energy plus the gas's internal
/// energy plus the work against the ambient pressure on the rod stays constant.
#[test]
fn a_sealed_cylinder_is_an_isentropic_gas_spring() {
    let r = sim(SPRING);
    let (aa, ab, l, v0, pamb) = (8e-4, 6e-4, 0.1, 5e-6, 101325.0);
    let va = |s: f64| v0 + aa * s;
    let vb = |s: f64| v0 + ab * (l - s);
    let energy = |k: usize| {
        let (s, v) = (r.signals["s"][k], r.signals["v"][k]);
        0.5 * 2.0 * v * v + CV / R * (r.signals["pa"][k] * va(s) + r.signals["pb"][k] * vb(s)) + pamb * (aa - ab) * s
    };
    let (ka, kb) = (3e5 * va(0.05).powf(G), 1e5 * vb(0.05).powf(G));
    let e0 = energy(0);
    for (k, &t) in r.t.iter().enumerate() {
        let s = r.signals["s"][k];
        assert!((r.signals["pa"][k] * va(s).powf(G) / ka - 1.0).abs() < 1e-7, "p_a V_a^γ at {t}");
        assert!((r.signals["pb"][k] * vb(s).powf(G) / kb - 1.0).abs() < 1e-7, "p_b V_b^γ at {t}");
        assert!((r.signals["Ta"][k] * va(s).powf(G - 1.0) / (293.15 * va(0.05).powf(G - 1.0)) - 1.0).abs() < 1e-7, "T_a V_a^(γ−1) at {t}");
        assert!((energy(k) - e0).abs() < 1e-7 * e0, "energy at {t}: {} vs {e0}", energy(k));
    }
    // it moves out and back: an oscillation
    let smax = r.signals["s"].iter().cloned().fold(f64::MIN, f64::max);
    let vmin = r.signals["v"].iter().cloned().fold(f64::MAX, f64::min);
    assert!(smax > 0.06 && vmin < -0.1, "s max {smax}, v min {vmin}");
}

const CLAMPED: &str = r#"{"name":"clamped","dt":0.01,"t_end":20,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
  "blocks":[{"id":"C","type":"GasCylinder","A_a":8e-4,"A_b":6e-4,"L":0.1,"V0":5e-6,"p_a0":3e5,"p_b0":2e5,"T0":350},
    {"id":"X","type":"Fixed","s0":0.05},
    {"id":"W","type":"ThermalConductor","G":0.02},{"id":"A","type":"FixedTemperature","T":300},
    {"id":"PA","type":"GasPressureSensor"},{"id":"PB","type":"GasPressureSensor"},
    {"id":"pa","type":"scope"},{"id":"Ta","type":"scope"},{"id":"pb","type":"scope"},{"id":"Tb","type":"scope"}],
  "connections":[["PA:1","pa"],["PA:2","Ta"],["PB:1","pb"],["PB:2","Tb"]],
  "links":[["C.flange","X.flange"],["C.heat_a","W.port_a"],["W.port_b","A.port"],["PA.port","C.port_a"],["PB.port","C.port_b"]]}"#;

/// A cylinder clamped at mid-stroke, both chambers sealed, chamber A cooling through its heat
/// port to 300 K: cv m dT/dt = G (300 − T) with τ = cv m_a / G, its pressure following; chamber
/// B, whose heat port is open, stays as it was (adiabatic).
#[test]
fn a_cylinder_chamber_exchanges_heat_through_its_port() {
    let r = sim(CLAMPED);
    let va = 5e-6 + 8e-4 * 0.05;
    let m = 3e5 * va / (R * 350.0);
    let tau = CV * m / 0.02;
    for (k, &t) in r.t.iter().enumerate() {
        let want = 300.0 + 50.0 * (-t / tau).exp();
        assert!((r.signals["Ta"][k] - want).abs() < 1e-6, "T_a({t}) = {}, expected {want}", r.signals["Ta"][k]);
        assert!((r.signals["pa"][k] - m * R * want / va).abs() < 1e-3);
        assert!((r.signals["Tb"][k] - 350.0).abs() < 1e-9 && (r.signals["pb"][k] - 2e5).abs() < 1e-6);
    }
}

const VALVE43: &str = r#"{"name":"valve43","dt":0.001,"t_end":0.6,"solver":"rodas4","rtol":1e-10,"atol":1e-12,
  "blocks":[{"id":"u","type":"constant","value":U},
    {"id":"V","type":"GasValve43","A_max":1e-6,"A_leak":LEAK},
    {"id":"S","type":"GasReservoir","p0":6e5},{"id":"E","type":"GasReservoir","p0":101325},
    {"id":"F","type":"GasFlowSensor"},
    {"id":"VA","type":"GasVolume","V":1e-3,"p0":1.5e5},{"id":"VB","type":"GasVolume","V":1e-3,"p0":3e5},
    {"id":"PA","type":"GasPressureSensor"},{"id":"PB","type":"GasPressureSensor"},
    {"id":"m","type":"scope"},{"id":"pa","type":"scope"},{"id":"pb","type":"scope"},{"id":"Tb","type":"scope"}],
  "connections":[["u","V"],["F","m"],["PA:1","pa"],["PB:1","pb"],["PB:2","Tb"]],
  "links":[["S.port","V.P"],["V.E","E.port"],["V.A","F.port_a"],["F.port_b","VA.port"],["V.B","VB.port"],["PA.port","VA.port"],["PB.port","VB.port"]]}"#;

/// The 4/3 valve at u = 1 fills chamber A from the 6 bar supply (choked: the mass flow of the
/// textbook formula) and lets chamber B out through E to the atmosphere: the gas left in B expands
/// isentropically, p/p0 = (T/T0)^(γ/(γ−1)). At u = −1 the paths swap; at u = 0 (closed
/// centre) only the leaks flow.
#[test]
fn a_four_three_valve_fills_one_chamber_and_vents_the_other() {
    // without leaks (a closed path would otherwise take its leak flow, here 2e-5 of the flow)
    let r = sim(&VALVE43.replace("U", "1").replace("LEAK", "0"));
    let mch = choked(0.8, 1e-6, 6e5, 293.15);
    let pcr = (2.0 / (G + 1.0)).powf(G / (G - 1.0));
    let mut n = 0;
    for (k, &t) in r.t.iter().enumerate() {
        let (m, pa, pb, tb) = (r.signals["m"][k], r.signals["pa"][k], r.signals["pb"][k], r.signals["Tb"][k]);
        if pa < 0.99 * pcr * 6e5 {
            assert!((m - mch).abs() < 1e-5 * mch, "ṁ_A({t}) = {m}, expected {mch}");
            n += 1;
        }
        let want = 3e5 * (tb / 293.15).powf(G / (G - 1.0));
        assert!((pb - want).abs() < 1e-6 * 3e5, "p_B({t}) = {pb}, isentropic {want}");
    }
    assert!(n > 100, "{n} choked points");
    assert!(*r.signals["pb"].last().unwrap() < 2.8e5, "B vents");
    // u = −1: A vents, B fills
    let r = sim(&VALVE43.replace("U", "-1").replace("LEAK", "0"));
    assert!(r.signals["m"][1] < 0.0 && *r.signals["pb"].last().unwrap() > 3e5);
    // the closed centre: only the leak areas, 1e-10 m²
    let r = sim(&VALVE43.replace("U", "0").replace("LEAK", "1e-10"));
    let leak = choked(0.8, 1e-10, 6e5, 293.15);
    assert!(r.signals["m"].iter().all(|m| m.abs() <= 1.0001 * leak), "closed centre");
    assert!((r.signals["pb"].last().unwrap() - 3e5).abs() < 50.0);
}
