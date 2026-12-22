//! State transition tables: checked, and the same as the chart they stand for in simulation
//! and generated C.

use numera_sim::*;

mod common;
use common::charts::STATE_TABLE_EVENTS;

fn example() -> String {
    std::fs::read_to_string(format!("{}/../../examples/state_table.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn errors(text: &str) -> String {
    Compiled::new(&parse_model(text).unwrap()).map(|_| ()).unwrap_err()
}

#[test]
fn the_example_runs_as_its_chart_does() {
    let text = example();
    let r = simulate(&parse_model(&text).unwrap()).unwrap();
    // the same model with the table written as a chart
    let chart = text.replace(r#""type": "state_table""#, r#""type": "chart""#).replace(r#""ts": 0.1,"#, r#""ts": 0.1, "initial": "Idle","#);
    let c = simulate(&parse_model(&chart).unwrap()).unwrap();
    assert_eq!(r.signals["view[1]"], c.signals["view[1]"]);
    assert_eq!(r.signals["view[2]"], c.signals["view[2]"]);
    // by hand, at the table's steps of 0.1 s: level = 5 + 4 sin(0.2 pi t)
    let (mut state, mut since, mut on, mut fills) = (0, 0.0, 0.0, 0.0);
    let mut want = Vec::new();
    for k in 0..300 {
        let t = k as f64 * 0.1;
        let level = 5.0 + 4.0 * (0.2 * std::f64::consts::PI * t).sin();
        if k > 0 {
            let next = match state {
                0 if level < 3.0 => Some(1),
                1 if level > 8.0 => Some(2),
                1 if t - since >= 4.0 - 1e-9 => Some(2),
                2 if t - since >= 2.0 - 1e-9 => Some(0),
                _ => None,
            };
            if let Some(n) = next {
                state = n;
                since = t;
                on = (n == 1) as u8 as f64;
                fills += (n == 1) as u8 as f64;
            }
        }
        want.push((t, on, fills));
    }
    for (t, on, fills) in want {
        let k = r.t.iter().position(|&x| (x - t).abs() < 1e-9).unwrap();
        assert_eq!((r.signals["view[1]"][k], r.signals["view[2]"][k]), (on, fills), "t = {t}");
    }
    assert!(*r.signals["view[2]"].last().unwrap() >= 2.0);
}

#[test]
fn the_first_matching_transition_is_taken() {
    let m = r#"{"name":"prio","dt":0.1,"t_end":1,"blocks":[{"id":"u","type":"constant","value":5},
      {"id":"s","type":"state_table","inputs":["u"],"outputs":["y"],
       "states":[{"name":"A","entry":"y = 0;"},{"name":"B","entry":"y = 1;"},{"name":"C","entry":"y = 2;"}],
       "transitions":[{"from":"A","guard":"u > 3","to":"C"},{"from":"A","guard":"u > 1","to":"B"}]},
      {"id":"y","type":"outport"}],"connections":[["u","s"],["s","y"]]}"#;
    let r = simulate(&parse_model(m).unwrap()).unwrap();
    assert_eq!(*r.signals["y"].last().unwrap(), 2.0);
}

#[test]
fn tables_are_checked() {
    let base = example();
    let e = errors(&base.replace(r#""to": "Cooldown" },"#, r#""to": "Coldown" },"#));
    assert!(e.contains("pump: transition 2 (from Filling to Coldown): there is no state Coldown"), "{e}");
    let e = errors(&base.replace(r#""guard": "level > high", "#, ""));
    assert!(e.contains("transition 2 (from Filling to Cooldown) has no condition") && e.contains("transition 3 after it never is"), "{e}");
    let e = errors(&base.replace(r#"{ "name": "Cooldown", "entry": "on = 0;" }"#, r#"{ "name": "Idle", "entry": "on = 0;" }"#));
    assert!(e.contains("two states named Idle"), "{e}");
    let e = errors(&base.replace(r#""after": 2, "to": "Idle""#, r#""event": "go", "to": "Idle""#));
    assert!(e.contains("transition 4 (from Cooldown to Idle): there is no event go"), "{e}");
    let ev = STATE_TABLE_EVENTS.replace("SOLVER", "rk4");
    let e = errors(&ev.replace(r#""event":"stop""#, r#""event":"done""#));
    assert!(e.contains("done is an output event"), "{e}");
    let e = errors(&ev.replace(r#"{"name":"done","scope":"output"}"#, r#"{"name":"stop","scope":"output"}"#));
    assert!(e.contains("two events named stop"), "{e}");
    let e = errors(&base.replace(r#"{ "name": "Cooldown", "entry": "on = 0;" }"#, r#"{ "name": "Cooldown", "entry": "on = 0;", "parent": "Idle" }"#));
    assert!(e.contains("no substates"), "{e}");
    // states never reached are notes
    let m = parse_model(&base).unwrap();
    let BlockKind::StateTable { states, transitions, .. } = &m.blocks[1].kind else { panic!() };
    assert!(state_table::check("pump", states, transitions, &[]).unwrap().is_empty());
    let notes = state_table::check("pump", states, &transitions[..1], &[]).unwrap();
    assert_eq!(notes, vec!["state Cooldown is never reached: no transition leads to it from Idle".to_string()]);
}

#[test]
fn tables_take_and_send_events() {
    for solver in ["rk4", "euler", "dopri45"] {
        let text = STATE_TABLE_EVENTS.replace("SOLVER", solver);
        let r = simulate(&parse_model(&text).unwrap()).unwrap();
        let at = |n: &str, t: f64| r.signals[n][r.t.iter().position(|&x| (x - t).abs() < 1e-9).unwrap()];
        for (t, y, done) in [(0.95, 1.0, 0.0), (1.15, 0.0, 1.0), (1.65, 1.0, 1.0), (2.15, 0.0, 2.0), (2.65, 1.0, 2.0), (3.15, 0.0, 3.0), (3.45, 1.0, 3.0)] {
            assert_eq!((at("y", t), at("done", t)), (y, done), "{solver}: t = {t}");
        }
        // the same as the chart it stands for
        let chart = text.replace(r#""type":"state_table""#, r#""type":"chart""#).replace(r#""ts":0.1,"#, r#""ts":0.1,"initial":"Run","#);
        let c = simulate(&parse_model(&chart).unwrap()).unwrap();
        assert_eq!(r.signals["y"], c.signals["y"]);
        assert_eq!(r.signals["done"], c.signals["done"]);
    }
}
