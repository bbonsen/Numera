//! Round 16: when a network has no consistent values, the message names the components and
//! the equations that cause it and says what to change. One test per mistake users are likely
//! to make.

use numera_sim::*;

fn err(json: &str) -> String {
    match parse_model(json).and_then(|m| simulate(&m).map(|_| ())) {
        Ok(()) => panic!("expected an error"),
        Err(e) => e,
    }
}

fn has(e: &str, parts: &[&str]) {
    for p in parts {
        assert!(e.contains(p), "missing {p:?} in: {e}");
    }
}

fn circuit(blocks: &str, links: &str) -> String {
    format!(r#"{{"name":"m","dt":0.01,"t_end":0.1,"solver":"rodas4","blocks":[{blocks}],"connections":[],"links":[{links}]}}"#)
}

/// Two voltage sources across the same two nodes (whether or not their voltages agree).
#[test]
fn two_voltage_sources_in_parallel() {
    for v2 in [3, 5] {
        let e = err(&circuit(
            &format!(r#"{{"id":"V1","type":"ConstantVoltage","V":5}},{{"id":"V2","type":"ConstantVoltage","V":{v2}}},{{"id":"R","type":"Resistor"}},{{"id":"G","type":"Ground"}}"#),
            r#"["V1.p","V2.p"],["V1.n","V2.n"],["V1.p","R.p"],["R.n","G.p"],["V1.n","G.p"]"#,
        ));
        has(&e, &["V1 and V2 fix the voltage between the same points", "V1 (ConstantVoltage): v = V", "remove one, or put a resistor between them"]);
    }
}

/// Two current sources in series.
#[test]
fn two_current_sources_in_series() {
    let e = err(&circuit(
        r#"{"id":"I1","type":"ConstantCurrent","I":1},{"id":"I2","type":"ConstantCurrent","I":2},{"id":"R","type":"Resistor"},{"id":"G","type":"Ground"}"#,
        r#"["I1.n","I2.p"],["I2.n","R.p"],["R.n","I1.p"],["I1.p","G.p"]"#,
    ));
    has(&e, &["I1 and I2 fix the current through the same branch", "the currents into it add up to 0", "put a resistor across one of them"]);
}

/// A circuit without a ground.
#[test]
fn a_circuit_without_a_ground() {
    let e = err(&circuit(r#"{"id":"V1","type":"ConstantVoltage"},{"id":"R","type":"Resistor"},{"id":"C","type":"Capacitor"}"#, r#"["V1.p","R.p"],["R.n","C.p"],["C.n","V1.n"]"#));
    has(&e, &["the circuit of V1, R, C has no Ground", "add a Ground component"]);
}

/// A loop of a voltage source and closed ideal switches with no resistance: it is found when
/// the switches close, with the switches, their modes and the parameter to change.
#[test]
fn a_loop_of_closed_ideal_switches() {
    let e = err(r#"{"name":"m","dt":0.01,"t_end":0.1,"solver":"rodas4",
      "blocks":[{"id":"V1","type":"ConstantVoltage","V":5},{"id":"S1","type":"IdealSwitch","Ron":0},{"id":"S2","type":"IdealSwitch","Ron":0},{"id":"c","type":"step","time":0.05,"before":0,"after":1},
        {"id":"G","type":"Ground"},{"id":"A","type":"CurrentSensor"},{"id":"i","type":"scope"}],
      "connections":[["c","S1"],["c","S2"],["A","i"]],
      "links":[["V1.p","A.p"],["A.n","S1.p"],["S1.n","S2.p"],["S2.n","V1.n"],["V1.n","G.p"]]}"#);
    has(&e, &["S1 (IdealSwitch)", "S2 (IdealSwitch)", "depend on each other", "S1.closed = true, S2.closed = true", "S1.Ron = 0 and S2.Ron = 0", "Ron = 1e-5"]);
}

/// A current source against an open ideal switch that conducts nothing.
#[test]
fn a_current_source_against_an_open_ideal_switch() {
    let e = err(r#"{"name":"m","dt":0.01,"t_end":0.1,"solver":"rodas4",
      "blocks":[{"id":"I1","type":"ConstantCurrent","I":1},{"id":"S1","type":"IdealSwitch","Goff":0},{"id":"c","type":"constant","value":0},{"id":"G","type":"Ground"},
        {"id":"VM","type":"VoltageSensor"},{"id":"v","type":"scope"}],
      "connections":[["c","S1"],["VM","v"]],
      "links":[["I1.p","S1.p"],["S1.n","I1.n"],["I1.n","G.p"],["VM.p","S1.p"],["VM.n","S1.n"]]}"#);
    has(&e, &["S1 (IdealSwitch)", "S1.closed = false", "S1.Goff = 0", "Goff = 1e-5 S"]);
}

/// A rigid mass fixed at both ends at different positions, and two fixed temperatures joined.
#[test]
fn two_fixed_points_on_one_rigid_part() {
    let e = err(&circuit(r#"{"id":"F1","type":"Fixed"},{"id":"F2","type":"Fixed","s0":1},{"id":"M","type":"Mass"}"#, r#"["F1.flange","M.flange_a"],["F2.flange","M.flange_b"]"#));
    has(&e, &["F1 and F2 fix the position between the same points", "put a spring between them"]);
    let e = err(&circuit(r#"{"id":"A","type":"FixedTemperature","T":300},{"id":"B","type":"FixedTemperature","T":310}"#, r#"["A.port","B.port"]"#));
    has(&e, &["A and B fix the temperature", "thermal conductor"]);
}

/// Two capacitors in parallel asked to start at different voltages.
#[test]
fn capacitors_in_parallel_with_different_start_values() {
    let e = err(&circuit(r#"{"id":"C1","type":"Capacitor","v0":1},{"id":"C2","type":"Capacitor","v0":2},{"id":"G","type":"Ground"}"#, r#"["C1.p","C2.p"],["C1.n","G.p"],["C2.n","G.p"]"#));
    has(&e, &["joined rigidly", "the parameter C1.v0", "the parameter C2.v0", "values that agree"]);
}

/// An ideal op amp with a source across its inputs and no feedback.
#[test]
fn an_op_amp_without_feedback() {
    let e = err(&circuit(
        r#"{"id":"V1","type":"ConstantVoltage","V":1},{"id":"O","type":"IdealOpAmp"},{"id":"R","type":"Resistor"},{"id":"G","type":"Ground"}"#,
        r#"["V1.p","O.in_p"],["V1.n","G.p"],["O.in_n","G.p"],["O.out","R.p"],["R.n","G.p"]"#,
    ));
    has(&e, &["O and V1 fix the voltage", "needs feedback from out to in_n"]);
}
