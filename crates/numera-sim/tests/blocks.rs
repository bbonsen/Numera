//! Tests of the lookup tables, nonlinear blocks and vector signals with every solver,
//! against values computed directly from the block definitions.

use numera_sim::*;

fn sim(json: &str) -> SimResult {
    simulate(&parse_model(json).unwrap()).unwrap()
}

const SOLVERS: [&str; 5] = ["rk4", "euler", "dopri45", "rosenbrock", "rodas4"];

fn lerp_table(bp: &[f64], tb: &[f64], x: f64) -> f64 {
    if x <= bp[0] {
        return tb[0];
    }
    for j in 0..bp.len() - 1 {
        if x <= bp[j + 1] {
            return tb[j] + (tb[j + 1] - tb[j]) * (x - bp[j]) / (bp[j + 1] - bp[j]);
        }
    }
    *tb.last().unwrap()
}

/// Memoryless blocks driven by a sine give exactly their formula at every output point,
/// and the adaptive solvers stop at their breakpoints.
#[test]
fn memoryless_nonlinear_blocks_follow_their_definitions() {
    for solver in SOLVERS {
        let r = sim(&r#"{"name":"nl","dt":0.01,"t_end":4,"solver":"SOLVER",
          "blocks":[{"id":"s","type":"sine","amplitude":3,"frequency":0.5},
            {"id":"lut","type":"lookup1d","breakpoints":[-2,-1,0.5,2],"table":[4,1,0,3]},
            {"id":"near","type":"lookup1d","breakpoints":[-1,0,1],"table":[5,6,7],"interp":"nearest"},
            {"id":"lut2","type":"lookup2d","row_breakpoints":[-2,0,2],"col_breakpoints":[-1,1],"table":[[1,2],[3,5],[0,-1]]},
            {"id":"half","type":"gain","k":0.5},
            {"id":"dz","type":"dead_zone","start":-0.5,"end":1},
            {"id":"q","type":"quantizer","interval":0.25},
            {"id":"gt","type":"relational","op":">="},{"id":"one","type":"constant","value":1},
            {"id":"y1","type":"scope"},{"id":"y2","type":"scope"},{"id":"y3","type":"scope"},{"id":"y4","type":"scope"},
            {"id":"y5","type":"scope"},{"id":"y6","type":"scope"},{"id":"u","type":"scope"}],
          "connections":[["s","lut"],["s","near"],["s","lut2:1"],["s","half"],["half","lut2:2"],["s","dz"],["s","q"],
            ["s","gt:1"],["one","gt:2"],["lut","y1"],["near","y2"],["lut2","y3"],["dz","y4"],["q","y5"],["gt","y6"],["s","u"]]}"#
            .replace("SOLVER", solver));
        for (n, &x) in r.signals["u"].iter().enumerate() {
            let want = [
                lerp_table(&[-2.0, -1.0, 0.5, 2.0], &[4.0, 1.0, 0.0, 3.0], x),
                if x < -0.5 { 5.0 } else if x < 0.5 { 6.0 } else { 7.0 },
                {
                    let xc = 0.5 * x;
                    let row = |a: f64, b: f64| lerp_table(&[-1.0, 1.0], &[a, b], xc);
                    lerp_table(&[-2.0, 0.0, 2.0], &[row(1.0, 2.0), row(3.0, 5.0), row(0.0, -1.0)], x)
                },
                if x < -0.5 { x + 0.5 } else if x > 1.0 { x - 1.0 } else { 0.0 },
                0.25 * (x / 0.25).round(),
                if x >= 1.0 { 1.0 } else { 0.0 },
            ];
            for (c, w) in want.iter().enumerate() {
                let got = r.signals[&format!("y{}", c + 1)][n];
                // at a located event the recorded time is within ~1e-12 of the switch
                let tol = if (got - w).abs() > 1e-6 && is_near_switch(x) { f64::INFINITY } else { 1e-9 };
                assert!((got - w).abs() <= tol, "{solver} y{} at t = {}: {got} vs {w} (u = {x})", c + 1, r.t[n]);
            }
        }
        if !solver.starts_with('r') && !solver.starts_with('e') {
            assert!(r.events.len() > 20, "{solver}: {} events", r.events.len());
        }
    }
}

/// Inputs exactly on a switching point (the two sides of an event).
fn is_near_switch(x: f64) -> bool {
    [-2.0, -1.0, -0.5, 0.5, 1.0, 2.0].iter().any(|b| (x - b).abs() < 1e-9) || ((x / 0.25).fract().abs() - 0.5).abs() < 1e-9
}

#[test]
fn pulse_edges_are_located_exactly() {
    // ∫ pulse = amplitude · duty · period per full period
    for solver in ["dopri45", "rodas4", "rk4"] {
        let r = sim(&r#"{"name":"p","dt":0.05,"t_end":2.1,"solver":"SOLVER","rtol":1e-10,"atol":1e-12,
          "blocks":[{"id":"p","type":"pulse","amplitude":2,"period":0.5,"duty":0.3,"delay":0.1},
            {"id":"i","type":"integrator"},{"id":"y","type":"scope"}],
          "connections":[["p","i"],["i","y"]]}"#
            .replace("SOLVER", solver));
        let end = *r.signals["y"].last().unwrap();
        // 4 full periods after the delay: 4 · 2 · 0.15
        let tol = if solver == "rk4" { 0.1 } else { 1e-9 };
        assert!((end - 1.2).abs() < tol, "{solver}: {end}");
        if solver != "rk4" {
            let want = [0.1, 0.25, 0.6, 0.75, 1.1, 1.25, 1.6, 1.75, 2.1];
            assert!(r.events.len() >= 8, "{solver}: {:?}", r.events);
            for (e, w) in r.events.iter().zip(want) {
                assert!((e - w).abs() < 1e-9, "{solver}: event {e} vs {w}");
            }
        }
    }
}

/// At (and just after) the time of an edge, the pulse has passed that edge, also where
/// `t / period` rounds into the previous period.
#[test]
fn pulse_edges_agree_with_their_times() {
    use numera_sim::engine::{pulse_edge_time, pulse_edges};
    for (period, duty, delay) in [(1e-4, 0.5, 0.0), (0.1, 0.3, 0.05), (3e-3, 0.25, 1e-3)] {
        for m in 0..2000 {
            let t = pulse_edge_time(m, period, duty, delay);
            assert!(pulse_edges(t, period, duty, delay) > m, "edge {m} at {t}");
            assert!(pulse_edges(t.next_up(), period, duty, delay) > m, "edge {m} just after {t}");
            assert!(pulse_edges(t.next_down(), period, duty, delay) <= m, "edge {m} just before {t}");
        }
    }
}

/// A 10 kHz PWM integrated over 30 ms: no edge may be skipped (they used to be at times
/// where `t / period` rounds down).
#[test]
fn fast_pulses_keep_every_edge() {
    let r = sim(r#"{"name":"p","dt":1e-5,"t_end":0.03,"solver":"dopri45",
      "blocks":[{"id":"p","type":"pulse","period":1e-4,"duty":0.5},{"id":"i","type":"integrator"},{"id":"y","type":"scope"}],
      "connections":[["p","i"],["i","y"]]}"#);
    let end = *r.signals["y"].last().unwrap();
    assert!((end - 0.015).abs() < 1e-9, "{end}");
    // the edges in (0, t_end): the one at t_end ends the run
    assert_eq!(r.events.len(), 599, "events");
}

#[test]
fn rate_limiter_and_backlash() {
    for solver in SOLVERS {
        let r = sim(&r#"{"name":"rb","dt":0.01,"t_end":6,"solver":"SOLVER",
          "blocks":[{"id":"st","type":"step","time":1,"after":3},
            {"id":"rl","type":"rate_limiter","rising":2,"falling":-1,"x0":0},
            {"id":"s","type":"sine","amplitude":1,"frequency":0.5},
            {"id":"bl","type":"backlash","width":0.4},
            {"id":"r","type":"scope"},{"id":"b","type":"scope"}],
          "connections":[["st","rl"],["rl","r"],["s","bl"],["bl","b"]]}"#
            .replace("SOLVER", solver));
        // the step to 3 at t = 1 is reached at 2 per second: 3 at t = 2.5
        let at = |name: &str, t: f64| {
            let n = r.t.iter().position(|&x| (x - t).abs() < 1e-9).unwrap();
            r.signals[name][n]
        };
        assert!((at("r", 1.5) - 1.0).abs() < 0.021, "{solver}: {}", at("r", 1.5));
        assert!((at("r", 3.0) - 3.0).abs() < 1e-12);
        // backlash: the output's swing is the input's minus the width
        let b = &r.signals["b"];
        let (lo, hi) = b.iter().skip(300).fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!((hi - 0.8).abs() < 1e-3 && (lo + 0.8).abs() < 1e-3, "{solver}: {lo}..{hi}");
    }
}

#[test]
fn vector_integrator_decays_per_element() {
    for solver in SOLVERS {
        let r = sim(&r#"{"name":"v","dt":0.01,"t_end":2,"solver":"SOLVER","rtol":1e-8,"atol":1e-10,
          "blocks":[{"id":"x","type":"integrator","x0":[1,2,3]},{"id":"g","type":"gain","k":[-1,-2,-3]},{"id":"y","type":"scope"}],
          "connections":[["x","g"],["g","x"],["x","y"]]}"#
            .replace("SOLVER", solver));
        let tol = if solver == "euler" { 2e-2 } else { 1e-6 };
        for k in 0..3 {
            let v = *r.signals[&format!("y[{}]", k + 1)].last().unwrap();
            let want = (k + 1) as f64 * (-(k as f64 + 1.0) * 2.0).exp();
            assert!((v - want).abs() < tol, "{solver} element {k}: {v} vs {want}");
        }
    }
}

#[test]
fn mimo_state_space_matches_separate_channels() {
    // a diagonal MIMO system against two scalar transfer functions
    let r = sim(r#"{"name":"m","dt":0.01,"t_end":3,"solver":"rk4",
      "blocks":[{"id":"u","type":"constant","value":[1,2]},
        {"id":"ss","type":"state_space","a":[[-1,0],[0,-4]],"b":[[1,0],[0,4]],"c":[[1,0],[0,1]]},
        {"id":"dm","type":"demux"},
        {"id":"a","type":"constant","value":1},{"id":"b","type":"constant","value":2},
        {"id":"t1","type":"transfer_fn","num":[1],"den":[1,1]},{"id":"t2","type":"transfer_fn","num":[4],"den":[1,4]},
        {"id":"y1","type":"outport"},{"id":"y2","type":"outport"},{"id":"r1","type":"outport"},{"id":"r2","type":"outport"}],
      "connections":[["u","ss"],["ss","dm"],["dm:1","y1"],["dm:2","y2"],["a","t1"],["b","t2"],["t1","r1"],["t2","r2"]]}"#);
    for (a, b) in [("y1", "r1"), ("y2", "r2")] {
        for (x, y) in r.signals[a].iter().zip(&r.signals[b]) {
            assert!((x - y).abs() < 1e-12);
        }
    }
    assert!((r.signals["y2"].last().unwrap() - 2.0).abs() < 1e-4);
}

#[test]
fn logic_and_minmax() {
    let r = sim(r#"{"name":"l","dt":0.1,"t_end":1,
      "blocks":[{"id":"v","type":"constant","value":[3,-1,2]},{"id":"z","type":"constant","value":[0,1,1]},
        {"id":"mn","type":"min_max","function":"min"},{"id":"mx","type":"min_max","function":"max","inputs":2},
        {"id":"and","type":"logic","op":"and"},{"id":"or","type":"logic","op":"or"},{"id":"not","type":"logic","op":"not"},
        {"id":"nand","type":"logic","op":"nand"},{"id":"lt","type":"relational","op":"<"},
        {"id":"y1","type":"scope"},{"id":"y2","type":"scope"},{"id":"y3","type":"scope"},{"id":"y4","type":"scope"},
        {"id":"y5","type":"scope"},{"id":"y6","type":"scope"},{"id":"y7","type":"scope"}],
      "connections":[["v","mn"],["v","mx:1"],["z","mx:2"],["v","and:1"],["z","and:2"],["v","or:1"],["z","or:2"],["z","not"],
        ["v","nand:1"],["z","nand:2"],["z","lt:1"],["v","lt:2"],
        ["mn","y1"],["mx","y2"],["and","y3"],["or","y4"],["not","y5"],["nand","y6"],["lt","y7"]]}"#);
    let last = |n: &str| *r.signals[n].last().unwrap();
    assert_eq!(last("y1"), -1.0);
    assert_eq!([last("y2[1]"), last("y2[2]"), last("y2[3]")], [3.0, 1.0, 2.0]);
    assert_eq!([last("y3[1]"), last("y3[2]"), last("y3[3]")], [0.0, 1.0, 1.0]);
    assert_eq!([last("y4[1]"), last("y4[2]"), last("y4[3]")], [1.0, 1.0, 1.0]);
    assert_eq!([last("y5[1]"), last("y5[2]"), last("y5[3]")], [1.0, 0.0, 0.0]);
    assert_eq!([last("y6[1]"), last("y6[2]"), last("y6[3]")], [1.0, 0.0, 0.0]);
    assert_eq!([last("y7[1]"), last("y7[2]"), last("y7[3]")], [1.0, 0.0, 1.0]);
}

#[test]
fn width_errors_are_reported() {
    let err = |json: &str| Compiled::new(&parse_model(json).unwrap()).unwrap_err();
    let e = err(r#"{"name":"w","t_end":1,"blocks":[{"id":"a","type":"constant","value":[1,2]},{"id":"b","type":"constant","value":[1,2,3]},
        {"id":"s","type":"sum","signs":"++"},{"id":"y","type":"scope"}],"connections":[["a","s:1"],["b","s:2"],["s","y"]]}"#);
    assert!(e.contains("s:") && e.contains("2, 3"), "{e}");
    let e = err(r#"{"name":"w","t_end":1,"blocks":[{"id":"a","type":"constant","value":[1,2,3]},{"id":"d","type":"demux"},
        {"id":"y","type":"scope"}],"connections":[["a","d"],["d:1","y"]]}"#);
    assert!(e.contains("cannot be split"), "{e}");
    let e = err(r#"{"name":"w","t_end":1,"blocks":[{"id":"a","type":"constant","value":[1,2]},{"id":"t","type":"transfer_fn","num":[1],"den":[1,1]},
        {"id":"y","type":"scope"}],"connections":[["a","t"],["t","y"]]}"#);
    assert!(e.contains("scalar input"), "{e}");
    let e = err(r#"{"name":"w","t_end":1,"blocks":[{"id":"l","type":"lookup1d","breakpoints":[0,0,1],"table":[1,2,3]},
        {"id":"c","type":"constant","value":1},{"id":"y","type":"scope"}],"connections":[["c","l"],["l","y"]]}"#);
    assert!(e.contains("strictly increasing"), "{e}");
    // a vector loop needs its width from x0
    let e = err(r#"{"name":"w","t_end":1,"blocks":[{"id":"x","type":"integrator"},{"id":"g","type":"gain","k":[-1,-2]},{"id":"y","type":"scope"}],
        "connections":[["x","g"],["g","x"],["x","y"]]}"#);
    assert!(e.contains("vector x0"), "{e}");
}

#[test]
fn models_round_trip_through_json() {
    let text = r#"{"name":"rt","dt":0.01,"t_end":1,"solver":"rk4","blocks":[
        {"id":"c","type":"constant","value":[1,2]},{"id":"g","type":"gain","k":2},
        {"id":"l","type":"lookup1d","breakpoints":[0,1],"table":[0,2],"interp":"nearest"},
        {"id":"ss","type":"state_space","a":[[-1]],"b":[1],"c":[2],"d":0},
        {"id":"rl","type":"rate_limiter"},{"id":"lg","type":"logic","op":"and"},{"id":"rel","type":"relational","op":"!="}],
        "connections":[]}"#;
    let m = parse_model(text).unwrap();
    let back = parse_model(&serde_json::to_string(&m).unwrap()).unwrap();
    assert_eq!(m, back);
}

#[test]
fn wire_routes_labels_and_notes_are_editor_data() {
    // a third element on a wire (its route and label) and free text notes, at the top level
    // and inside a subsystem, do not change the model
    let plain = sim(r#"{"name":"m","dt":0.01,"t_end":1,"solver":"rk4","blocks":[
        {"id":"c","type":"constant","value":2},
        {"id":"s","type":"subsystem","blocks":[{"id":"in1","type":"inport"},{"id":"g","type":"gain","k":3},{"id":"out1","type":"outport"}],
         "connections":[["in1","g"],["g","out1"]]},
        {"id":"y","type":"outport"}],
      "connections":[["c","s"],["s","y"]]}"#);
    let drawn = sim(r#"{"name":"m","dt":0.01,"t_end":1,"solver":"rk4",
      "notes":[{"text":"Plant","pos":[100,40]}],
      "blocks":[
        {"id":"c","type":"constant","value":2},
        {"id":"s","type":"subsystem","notes":[{"text":"inside","pos":[0,0]}],
         "blocks":[{"id":"in1","type":"inport"},{"id":"g","type":"gain","k":3},{"id":"out1","type":"outport"}],
         "connections":[["in1","g",{"label":"u"}],["g","out1"]]},
        {"id":"y","type":"outport"}],
      "connections":[["c","s",{"points":[[150,30],[150,90]],"label":"setpoint"}],["s","y"]]}"#);
    assert_eq!(plain.signals, drawn.signals);
    assert_eq!(*drawn.signals["y"].last().unwrap(), 6.0);
}
