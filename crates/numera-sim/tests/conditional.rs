//! Conditional subsystems (enabled, triggered, function call, if / switch case actions),
//! merge, buses, and the integrator reset under the adaptive solvers.

use numera_sim::*;

mod common;
use common::conditional::*;

fn sim(json: &str) -> SimResult {
    simulate(&parse_model(json).unwrap()).unwrap()
}

/// The last recorded value at or before t (the value just after an event at t).
fn at(r: &SimResult, name: &str, t: f64) -> f64 {
    let k = r.t.iter().rposition(|&x| x <= t + 1e-9).unwrap();
    r.signals[name][k]
}

const SOLVERS: [&str; 4] = ["rk4", "euler", "dopri45", "rodas4"];

#[test]
fn integrator_reset_by_a_step_works_with_every_solver() {
    for solver in SOLVERS {
        let r = sim(&format!(
            r#"{{"name":"r","dt":0.1,"t_end":2,"solver":"{solver}","blocks":[
              {{"id":"one","type":"constant","value":1}},{{"id":"st","type":"step","time":1}},
              {{"id":"z","type":"constant","value":-0.5}},{{"id":"i","type":"integrator","reset":"rising"}},
              {{"id":"y","type":"outport"}}],
             "connections":[["one","i:1"],["st","i:2"],["z","i:3"],["i","y"]]}}"#
        ));
        let y = *r.signals["y"].last().unwrap();
        assert!((y - 0.5).abs() < 1e-6, "{solver}: {y}");
        assert!((at(&r, "y", 0.9) - 0.9).abs() < 1e-6, "{solver}");
    }
}

#[test]
fn enabled_subsystems_hold_or_reset() {
    for solver in SOLVERS {
        let r = sim(&with_solver(ENABLED, solver));
        let tol = if solver == "rk4" || solver == "euler" { 0.011 } else { 1e-6 };
        let near = |n: &str, t: f64, v: f64| {
            let got = at(&r, n, t);
            assert!((got - v).abs() <= tol, "{solver}: {n}({t}) = {got}, expected {v}");
        };
        // held: integrates while enabled, keeps its state and output while disabled
        near("h", 0.5, 0.5);
        near("h", 1.5, 1.0);
        near("h", 2.5, 1.5);
        near("h", 3.4, 2.0);
        // reset: starts again from x0 = 0.5, outputs -1 while disabled
        near("r", 0.5, 1.0);
        assert_eq!(at(&r, "r", 1.5), -1.0, "{solver}");
        near("r", 2.5, 1.0);
        assert_eq!(at(&r, "r", 3.4), -1.0, "{solver}");
        // the unit delay inside samples only while enabled
        let hd = at(&r, "hd", 1.9);
        assert!((0.75..=1.0).contains(&hd), "{solver}: {hd}");
    }
}

#[test]
fn triggered_subsystems_run_at_trigger_events() {
    let first = 1.0 - 0.5 / std::f64::consts::TAU; // rising zero crossings of sin(2πt + 0.5)
    for solver in SOLVERS {
        let r = sim(&with_solver(TRIGGERED, solver));
        let fixed = solver == "rk4" || solver == "euler";
        assert_eq!(*r.signals["n"].last().unwrap(), 4.0, "{solver}");
        assert_eq!(at(&r, "n", first - 0.02), 0.0, "{solver}");
        assert_eq!(at(&r, "n", first + 0.02), 1.0, "{solver}");
        // the ramp sampled at the last rising edge (fixed step: the first step after it)
        let s = *r.signals["sample"].last().unwrap();
        let tol = if fixed { 0.0101 } else { 1e-6 };
        assert!(s >= 3.0 + first - 1e-9 && s <= 3.0 + first + tol, "{solver}: {s}");
        // both edges, but only while enabled (after t = 2): 2.42, 2.92, 3.42, 3.92
        assert_eq!(*r.signals["m"].last().unwrap(), 4.0, "{solver}");
        assert_eq!(at(&r, "m", 2.3), 0.0, "{solver}");
    }
}

#[test]
fn function_call_subsystem_runs_once_per_event() {
    for solver in ["rk4", "dopri45"] {
        let r = sim(&with_solver(FUNCTION_CALL, solver));
        assert_eq!(r.signals["calls"], r.signals["sent"], "{solver}");
        assert!(*r.signals["calls"].last().unwrap() >= 4.0, "{solver}");
    }
}

#[test]
fn if_and_switch_case_actions_merge() {
    for solver in SOLVERS {
        let r = sim(&with_solver(IF_MERGE, solver));
        let mut checked = 0;
        for (k, t) in r.t.iter().enumerate() {
            let u = 2.0 * (std::f64::consts::PI * t).sin();
            let y = r.signals["y"][k];
            if (u.abs() - 0.5).abs() > 0.05 {
                let want = if u > 0.5 { 2.0 * u } else if u < -0.5 { -u } else { 0.0 };
                assert!((y - want).abs() < 1e-6, "{solver} t={t}: {y} vs {want}");
                checked += 1;
            }
            let v = (1.5 * u).trunc();
            let ys = r.signals["ys"][k];
            if ((1.5 * u).fract().abs() - 0.0).abs() > 0.02 && ((1.5 * u).fract().abs() - 1.0).abs() > 0.02 {
                match v as i64 {
                    1 | 2 => assert_eq!(ys, 10.0, "{solver} t={t}"),
                    -1 => assert_eq!(ys, 20.0, "{solver} t={t}"),
                    _ => assert!((0.0..1.6).contains(&ys) || ys == -5.0, "{solver} t={t}: {ys}"),
                }
            }
        }
        assert!(checked > 100, "{solver}");
        // the default action starts with the merge's y0 (before its first sample) or counts up
        // from 0 each time it is chosen again (reset_states)
        assert!(r.signals["ys"].iter().any(|v| *v > 0.2 && *v < 1.0), "{solver}");
    }
}

#[test]
fn buses_carry_named_elements() {
    for solver in ["rk4", "dopri45"] {
        let r = sim(&with_solver(BUS, solver));
        for (k, t) in r.t.iter().enumerate() {
            assert!((r.signals["y"][k] - 6.0 * t).abs() < 1e-9);
            assert!((r.signals["sp"][k] - (std::f64::consts::TAU * t).sin()).abs() < 1e-9);
        }
        assert_eq!(r.signals["t[2]"][3], 21.0);
        assert!(r.signals.contains_key("bus.motion.speed") && r.signals.contains_key("bus.temps[2]"), "{:?}", r.signals.keys());
        assert!(r.signals.contains_key("late.motion.pos") && r.signals.contains_key("scope.motion.pos"));
        let g = r.groups.iter().find(|(id, _)| id == "bus").unwrap();
        assert_eq!(g.1, ["bus.motion.speed", "bus.motion.pos", "bus.temps[1]", "bus.temps[2]"]);
    }
}

#[test]
fn bus_errors_are_clear() {
    let base = |sel: &str| {
        format!(
            r#"{{"name":"b","t_end":0.1,"blocks":[{{"id":"a","type":"constant","value":1}},{{"id":"b","type":"constant","value":2}},
            {{"id":"bc","type":"bus_creator","inputs":2}},{{"id":"s","type":"bus_selector","select":["{sel}"]}},{{"id":"y","type":"outport"}}],
            "connections":[["a","bc:1"],["b","bc:2"],["bc","s"],["s","y"]]}}"#
        )
    };
    assert!(Compiled::new(&parse_model(&base("b")).unwrap()).is_ok());
    let e = Compiled::new(&parse_model(&base("c")).unwrap()).unwrap_err();
    assert!(e.contains("no element `c`") && e.contains("a, b"), "{e}");
    let e = Compiled::new(&parse_model(&base("a.x")).unwrap()).unwrap_err();
    assert!(e.contains("not a bus"), "{e}");
    let e = Compiled::new(&parse_model(&base("b").replace(r#"["bc","s"]"#, r#"["a","s"]"#)).unwrap()).unwrap_err();
    assert!(e.contains("not a bus"), "{e}");
}

#[test]
fn continuous_states_in_triggered_subsystems_integrate_between_events() {
    for solver in SOLVERS {
        let r = sim(&with_solver(TRIGGERED_CONTINUOUS, solver));
        let fixed = solver == "rk4" || solver == "euler";
        // the input held from the previous event (0 before the first): at the k-th event
        // (t = 0.5 k) the integral is 0.5 · Σ_{j<k} 0.5 j
        for (t, v) in [(0.49, 0.0), (0.51, 0.0), (1.01, 0.25), (1.51, 0.75), (2.01, 1.5), (2.19, 1.5)] {
            let got = at(&r, "y", t);
            assert!((got - v).abs() < 1e-9, "{solver}: y({t}) = {got}, expected {v}");
        }
        // the lag: exact zero-order-hold steps of 1/(0.5 s + 1) with the held input
        let a = (-1.0f64).exp(); // e^{-0.5/0.5}
        let mut x = 0.0;
        let mut want = Vec::new();
        for k in 1..=4 {
            want.push(x);
            x = a * x + (1.0 - a) * 0.5 * k as f64;
        }
        let tol = if solver == "euler" { 0.02 } else if fixed { 1e-6 } else { 1e-5 };
        for (k, w) in want.iter().enumerate() {
            let t = 0.5 * (k + 1) as f64 + 0.01;
            let got = at(&r, "l", t);
            assert!((got - w).abs() < tol, "{solver}: l({t}) = {got}, expected {w}");
        }
        // enabled after 1.2: events at 1.5 (the state still 1: the held input was 0) and
        // 2.0 (1 + 0.5 · 1.5)
        assert!((at(&r, "ye", 1.21) - 0.0).abs() < 1e-12, "{solver}: no event yet");
        assert!((at(&r, "ye", 1.51) - 1.0).abs() < 1e-9, "{solver}");
        let ye = at(&r, "ye", 2.01);
        assert!((ye - 1.75).abs() < 1e-9, "{solver}: ye = {ye}");
    }
}

#[test]
fn a_triggered_subsystem_with_continuous_states_linearizes_as_held() {
    // between events its outputs are held: no path from the input, and no error
    let c = Compiled::new(&parse_model(&with_solver(TRIGGERED_CONTINUOUS, "rk4")).unwrap()).unwrap();
    let op = linearize::initial_op(&c);
    let pts = vec![
        model::LinPoint { signal: "r".into(), kind: model::LinKind::Input },
        model::LinPoint { signal: "y".into(), kind: model::LinKind::Output },
    ];
    let l = linearize::linearize(&c, &pts, &op, &linearize::LinOptions::default()).unwrap();
    let (_, _, _, d) = l.sys.ss_data().unwrap();
    assert_eq!(d.get(0, 0), 0.0);
}

#[test]
fn transport_delays_in_conditional_subsystems() {
    for solver in SOLVERS {
        let r = sim(&with_solver(DELAYS_IN_CONDITIONAL, solver));
        let fixed = solver == "rk4" || solver == "euler";
        let tol = if fixed { 0.0101 } else { 0.02 };
        let near = |n: &str, t: f64, v: f64| {
            let got = at(&r, n, t);
            assert!((got - v).abs() <= tol, "{solver}: {n}({t}) = {got}, expected {v}");
        };
        // enabled: u(t − 0.3) while enabled, held while disabled; the input held at 1 while
        // disabled is what the delay sees
        near("h", 0.8, 0.5);
        near("h", 1.5, 0.7);
        near("h", 2.2, 1.0);
        near("h", 2.6, 2.3);
        // started again at t = 2: the initial value for 0.3 s
        near("f", 0.8, 0.5);
        near("f", 2.2, -1.0);
        near("f", 2.6, 2.3);
        // triggered every 0.25 s: its input is held between events, so at t = 1 the delay
        // gives the input held at 0.7, the ramp sampled at 0.5; held until the next event
        near("tr", 1.01, 0.5);
        near("tr", 1.2, 0.5);
        near("tr", 1.26, 0.75);
    }
}

#[test]
fn charts_scripts_and_derivatives_in_conditional_subsystems() {
    for solver in SOLVERS {
        let r = sim(&with_solver(&user_in_conditional(), solver));
        let tol = if solver == "rk4" || solver == "euler" { 1e-9 } else { 0.02 };
        let near = |n: &str, t: f64, v: f64| {
            let got = at(&r, n, t);
            assert!((got - v).abs() <= tol, "{solver}: {n}({t}) = {got}, expected {v}");
        };
        // enabled on [0, 1) and [2, 3), its states reset at t = 2: the chart is entered at
        // t = 0 and counts every 0.1 s, held while disabled, entered again at t = 2
        near("ne", 0.95, 9.0);
        near("ne", 1.5, 9.0);
        near("ne", 2.0, 0.0);
        near("ne", 2.55, 5.0);
        // the script sums the ramp at 0, 0.1, …: 4.5 at 0.9; from 2.0 again: 13.5 at 2.5
        near("se", 0.95, 4.5);
        near("se", 1.5, 4.5);
        near("se", 2.55, 13.5);
        // the derivative: 0 at the first point, then 1; held; 0 again at the reset
        near("de", 0.5, 1.0);
        near("de", 1.5, 1.0);
        near("de", 2.5, 1.0);
        // triggered at 0.25, 0.5, …: the chart runs once per event (entered at the first)
        near("nt", 0.3, 0.0);
        near("nt", 1.1, 3.0);
        // the script sums the ramp at the events: 0.25 + 0.5 + 0.75 + 1
        near("st", 1.1, 2.5);
        // the derivative between events: (u − u_prev) / (t − t_prev)
        near("dt", 0.3, 0.0);
        near("dt", 1.1, 1.0);
    }
    assert_eq!(at(&sim(&with_solver(&user_in_conditional(), "rk4")), "de", 2.0), 0.0);
}

#[test]
fn exact_charts_in_enabled_subsystems() {
    for solver in SOLVERS {
        let r = sim(&with_solver(EXACT_IN_ENABLED, solver));
        let is = |n: &str, t: f64, v: f64| {
            let got = at(&r, n, t);
            assert!((got - v).abs() <= 1e-12, "{solver}: {n}({t}) = {got}, expected {v}");
        };
        // the trigger at 0.437 runs it before its sample at 0.5
        is("s", 0.43, 0.0);
        is("s", 0.46, 1.0);
        is("k", 0.95, 1.0);
        // 1.5 is passed while it is off: held, and it goes back only when it runs again
        is("s", 1.7, 1.0);
        is("s", 2.05, 0.0);
        is("k", 2.5, 1.0);
    }
}

#[test]
fn typed_buses_through_delays_switches_and_merges() {
    let r = sim(&with_solver(BUS_THROUGH, "rk4"));
    for (k, &t) in r.t.iter().enumerate() {
        let s = 3.0 * (std::f64::consts::TAU * 0.5 * t).sin();
        let n = (60.0 * t).trunc().min(127.0);
        // the merge: |s| and the int8 of ±7.6
        assert!((r.signals["ma"][k] - s.abs()).abs() < 1e-12, "t = {t}");
        assert_eq!(r.signals["mn"][k], if s > 0.0 { 7.0 } else { -7.0 }, "t = {t}");
        // the delay holds the ramp's int8 from the sample before (every 0.05 s)
        let held = ((t / 0.05 + 1e-9).floor() - 1.0) * 0.05;
        let want = if held < 0.0 { 0.0 } else { (60.0 * held).round().min(127.0) };
        assert!(r.signals["dn"][k] == want || r.signals["dn"][k] == want - 1.0, "t = {t}: {}", r.signals["dn"][k]);
        if r.signals["sa"][k] == s {
            assert_eq!(r.signals["sn"][k], n);
        }
    }
}

#[test]
fn typed_buses_convert_their_elements_and_check_their_ports() {
    let r = sim(&with_solver(TYPED_BUS, "rk4"));
    for (k, &t) in r.t.iter().enumerate() {
        let mode = (200.0 * (std::f64::consts::TAU * 0.7 * t).sin()).trunc().clamp(-128.0, 127.0);
        assert_eq!(r.signals["out.mode"][k], mode, "t = {t}");
        assert_eq!(r.signals["md"][k], mode);
        let on = (std::f64::consts::TAU * 0.5 * t).sin() != 0.0;
        assert_eq!(r.signals["out.on"][k], on as u8 as f64, "t = {t}");
        assert_eq!(r.signals["out.level"][k], (0.123456789 * t) as f32 as f64);
        assert!((r.signals["y"][k] - 6.0 * (std::f64::consts::TAU * t).sin()).abs() < 1e-12);
        assert_eq!(r.signals["out.motion.pos[1]"][k], r.signals["out.motion.pos[1]"][k]);
    }
    // the typed inport: one value per element
    assert_eq!(r.signals["cpos[1]"][0], 2.0);
    assert_eq!(r.signals["cpos[2]"][0], 3.0);
    let c = Compiled::new(&parse_model(&with_solver(TYPED_BUS, "rk4")).unwrap()).unwrap();
    let st = c.model.blocks.iter().position(|b| b.id == "st").unwrap();
    let b = c.bus[c.outs[st][0]].as_ref().unwrap();
    assert!(b.nonvirtual && b.type_name.as_deref() == Some("Status") && b.width() == 6);
}

#[test]
fn bus_type_errors_are_clear() {
    let m = |from: &str, to: &str| {
        let text = with_solver(TYPED_BUS, "rk4");
        assert!(text.contains(from), "{from}");
        Compiled::new(&parse_model(&text.replace(from, to)).unwrap()).unwrap_err()
    };
    // a bus creator input of the wrong width
    let e = m(r#"["pos","m:2"]"#, r#"["r","m:2"]"#);
    assert!(e.contains("m: input 2 (element `pos` of bus type Motion) has width 2, not 1"), "{e}");
    // an untyped bus into a typed subsystem port
    let e = m(r#""bus_type":"Status","nonvirtual":true"#, r#""names":["motion","mode","on","level"]"#);
    assert!(e.contains("sub/b") && e.contains("expects a bus of type Status, but gets an untyped bus") && e.contains("give its bus creator"), "{e}");
    // nonvirtual without a type
    let e = m(r#""bus_type":"Status","nonvirtual":true"#, r#""nonvirtual":true"#);
    assert!(e.contains("st: a nonvirtual bus needs a bus_type"), "{e}");
    // unknown types, recursive types, names that do not match
    let e = m(r#""bus_type":"Motion"}"#, r#""bus_type":"Motoin"}"#);
    assert!(e.contains("no bus type `Motoin`") && e.contains("Motion, Status"), "{e}");
    let e = m(r#"{"name":"speed","unit":"m/s"}"#, r#"{"name":"speed","bus":"Status"}"#);
    assert!(e.contains("contains itself"), "{e}");
    let e = m(r#""inputs":2,"bus_type":"Motion""#, r#""inputs":2,"bus_type":"Motion","names":["v","pos"]"#);
    assert!(e.contains("input 1 is named `v`, but element 1 of bus type Motion is `speed`"), "{e}");
    let e = m(r#"{"id":"r","type":"ramp","slope":0.5}"#, r#"{"id":"r","type":"ramp","slope":0.5,"bus_type":"Motion"}"#);
    assert!(e.contains("a bus_type is for bus creators, inports and outports, not a ramp block"), "{e}");
    let e = m(r#"["st","out"]"#, r#"["m","out"]"#);
    assert!(e.contains("out: the outport expects a bus of type Status, but gets a bus of type Motion"), "{e}");
    // unknown keys in a bus type
    let text = with_solver(TYPED_BUS, "rk4").replace(r#""unit":"m/s""#, r#""units":"m/s""#);
    assert!(parse_model(&text).is_err());
}

#[test]
fn conditional_subsystem_errors_are_clear() {
    let m = user_in_conditional().replace(r#""ts":0.1,"states""#, r#""exact":true,"ts":0.1,"states""#);
    let e = Compiled::new(&parse_model(&with_solver(&m, "rk4")).unwrap()).unwrap_err();
    assert!(e.contains("tg/c") && e.contains("exact triggers cannot be inside a triggered subsystem"), "{e}");
    let e = Compiled::new(&parse_model(&with_solver(&IF_MERGE.replace("u1 < -0.5", "u2 < -0.5"), "rk4")).unwrap()).unwrap_err();
    assert!(e.contains("condition 2") && e.contains("u1"), "{e}");
    // the enable input is a port after the data inputs
    let e = Compiled::new(&parse_model(&with_solver(&ENABLED.replace(r#"["p","held:2"]"#, r#"["p","held:3"]"#), "rk4")).unwrap()).unwrap_err();
    assert!(e.contains("held") && e.contains("2 input"), "{e}");
}

#[test]
fn models_with_new_blocks_round_trip_through_json() {
    for m in [ENABLED, TRIGGERED, FUNCTION_CALL, IF_MERGE, BUS, TYPED_BUS, TRIGGERED_CONTINUOUS, DELAYS_IN_CONDITIONAL, EXACT_IN_ENABLED, BUS_THROUGH, &user_in_conditional()] {
        let a = parse_model(&with_solver(m, "rk4")).unwrap();
        let text = serde_json::to_string(&a).unwrap();
        let b = parse_model(&text).unwrap();
        assert_eq!(a, b);
    }
}

#[test]
fn linearization_follows_the_active_actions() {
    // u → if (u > 0) → gain 2 / gain -3 → merge → y: the slope at the operating point
    let m = |u: f64| {
        parse_model(&format!(
            r#"{{"name":"l","t_end":1,"blocks":[{{"id":"u","type":"inport","value":{u}}},
            {{"id":"c","type":"if","conditions":["u1 > 0"]}},
            {{"id":"p","type":"subsystem","control":"action","blocks":[{{"id":"x","type":"inport"}},{{"id":"g","type":"gain","k":2}},{{"id":"y","type":"outport"}}],"connections":[["x","g"],["g","y"]]}},
            {{"id":"n","type":"subsystem","control":"action","blocks":[{{"id":"x","type":"inport"}},{{"id":"g","type":"gain","k":-3}},{{"id":"y","type":"outport"}}],"connections":[["x","g"],["g","y"]]}},
            {{"id":"bc","type":"bus_creator","inputs":2,"names":["a","b"]}},{{"id":"bs","type":"bus_selector","select":["b"]}},
            {{"id":"m","type":"merge"}},{{"id":"y","type":"outport"}}],
            "connections":[["u","c"],["c:1","p:2"],["c:2","n:2"],["u","p:1"],["u","n:1"],["p","m:1"],["n","m:2"],["u","bc:1"],["m","bc:2"],["bc","bs"],["bs","y"]]}}"#
        ))
        .unwrap()
    };
    for (u, slope) in [(1.0, 2.0), (-1.0, -3.0)] {
        let c = Compiled::new(&m(u)).unwrap();
        let op = linearize::initial_op(&c);
        let pts = vec![
            model::LinPoint { signal: "u".into(), kind: model::LinKind::Input },
            model::LinPoint { signal: "y".into(), kind: model::LinKind::Output },
        ];
        let l = linearize::linearize(&c, &pts, &op, &linearize::LinOptions::default()).unwrap();
        let (_, _, _, d) = l.sys.ss_data().unwrap();
        assert!((d.get(0, 0) - slope).abs() < 1e-9, "u={u}: {}", d.get(0, 0));
    }
}

#[test]
fn a_logged_bus_is_a_struct() {
    let m = parse_model(&with_solver(&BUS.replace(r#"{"id":"scope","type":"scope"}"#, r#"{"id":"scope","type":"to_workspace","name":"log"}"#), "rk4")).unwrap();
    let r = simulate(&m).unwrap();
    let mut it = numera_core::Interpreter::new();
    save_logged(&m, &r, Some(&mut it)).unwrap();
    let v = it.eval("[size(log.time, 1), log.motion.pos(end), size(log.temps, 2), log.temps(1, 2)]").unwrap();
    let s = v.to_string();
    assert!(s.split_whitespace().collect::<Vec<_>>().ends_with(&["101", "2", "2", "21"]), "{s}");
}
