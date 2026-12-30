//! State charts: substates, parallel states, history, events between states and charts,
//! exactly located triggers.

use numera_sim::*;

mod common;
use common::charts::*;

fn sim(json: &str) -> SimResult {
    simulate(&parse_model(json).unwrap()).unwrap()
}

/// Value of a signal at the last output time ≤ t (after both sides of an event).
fn at(r: &SimResult, name: &str, t: f64) -> f64 {
    let k = r.t.iter().rposition(|&x| x <= t + 1e-9).unwrap();
    r.signals[name][k]
}


#[test]
fn substates_are_entered_and_exited_in_order_and_history_resumes_them() {
    let r = sim(&HIERARCHY.replace("HISTORY", "deep"));
    // state numbers: Off 1, On 2, Low 3, High 4 (the innermost active state)
    for (t, n) in [(0.0, 1.0), (0.45, 1.0), (0.5, 3.0), (0.75, 3.0), (0.8, 4.0), (1.45, 4.0), (1.5, 1.0), (2.0, 4.0), (2.95, 4.0), (3.0, 1.0), (3.5, 4.0)] {
        assert_eq!(at(&r, "n", t), n, "state at t = {t}");
    }
    // entry On(1) Low(2); exit Low(5) entry High(3); exit High(4) and On(6), innermost first;
    // back into On with history: On(1) High(3)
    assert_eq!(at(&r, "seq", 0.5), 12.0);
    assert_eq!(at(&r, "seq", 0.8), 1253.0);
    assert_eq!(at(&r, "seq", 1.5), 125346.0);
    assert_eq!(at(&r, "seq", 2.0), 12534613.0);
    // deep history resumes the whole configuration below On (Y inside Mid) …
    let y = 5.0;
    assert_eq!(at(&r, "nd", 0.3), 4.0); // X
    assert_eq!(at(&r, "nd", 0.5), y);
    assert_eq!(at(&r, "nd", 0.9), 1.0);
    assert_eq!(at(&r, "nd", 1.2), y);
    // … shallow history only On's own substate (Mid), whose default is X
    let r = sim(&HIERARCHY.replace("HISTORY", "shallow"));
    assert_eq!(at(&r, "nd", 1.2), 4.0);
    // the active states over time, for animation
    let tr = &r.charts["c"];
    assert_eq!(tr.states, ["Off", "On", "Low", "High"]);
    assert_eq!(tr.active[0], [0]);
    let k = tr.t.iter().position(|&t| (t - 0.8).abs() < 1e-9).unwrap();
    assert_eq!(tr.active[k], [1, 3]);
}


#[test]
fn parallel_states_run_together_and_local_events_reach_them_in_the_same_hit() {
    let r = sim(PARALLEL);
    assert_eq!(at(&r, "b", 0.0), 1.0);
    assert_eq!(at(&r, "b", 0.15), 1.0);
    assert_eq!(at(&r, "b", 0.2), 2.0); // A sends go at 0.2; B takes it at once
    assert_eq!(at(&r, "b", 0.4), 1.0);
    assert_eq!(at(&r, "b", 0.6), 2.0);
    assert_eq!(at(&r, "hits", 2.0), 5.0); // 0.2, 0.6, 1.0, 1.4, 1.8
    let tr = &r.charts["p"];
    let k = tr.t.iter().position(|&t| (t - 0.2).abs() < 1e-9).unwrap();
    assert_eq!(tr.active[k], [0, 2, 3, 5]); // A, A2, B, B2
}


#[test]
fn transitions_between_parallel_states_leave_and_enter_their_parallel_parent() {
    let r = sim(CROSS);
    // exits C, B1, B, A1, A, P; the action; enters P, A, A1 (default), B, B2 (target), C
    let want = [5, 3, 4, 1, 2, 6, 7, 8, 9, 10, 11, 12, 13].iter().fold(0.0, |a, &k| a * 16.0 + k as f64);
    assert_eq!(at(&r, "log", 0.2), want);
    // later B2 (no exit action) is the active substate of B
    let again = [5, 4, 1, 2, 6, 7, 8, 9, 10, 11, 12, 13].iter().fold(0.0, |a, &k| a * 16.0 + k as f64);
    assert_eq!(at(&r, "log", 1.0), again);
    // A1 → B2 fires at 0.2, 0.4, … ; C, left at those hits, executes only at the others
    assert_eq!(at(&r, "nc", 1.0), 5.0);
    let tr = &r.charts["c"];
    let k = tr.t.iter().rposition(|&t| t <= 0.4 + 1e-9).unwrap(); // the trace records changes
    assert_eq!(tr.active[k], [0, 1, 2, 4, 6, 7]); // P, A, A1, B, B2, C
    // between parallel top-level states: all are left and entered again
    assert_eq!(at(&r, "x", 1.0), 4.0); // at the start, 0.3, 0.6, 0.9
    assert_eq!(at(&r, "w", 1.0), 3.0);
    let tr = &r.charts["q"];
    let k = tr.t.iter().rposition(|&t| t <= 0.3 + 1e-9).unwrap(); // the trace records changes
    assert_eq!(tr.active[k], [0, 1, 3, 5]); // X, X1, Y, Y2
}

#[test]
fn output_events_reach_other_charts_at_once_one_execution_per_event() {
    let r = sim(BETWEEN);
    assert_eq!(at(&r, "ticks", 0.25), 0.0);
    assert_eq!(at(&r, "ticks", 0.3), 2.0);
    // the receiver samples every second, but executes when events arrive: two per send
    assert_eq!(at(&r, "k", 0.25), 0.0);
    assert_eq!(at(&r, "k", 0.3), 2.0);
    assert_eq!(at(&r, "m", 0.3), 0.0);
    assert_eq!(at(&r, "k", 0.6), 4.0);
    assert_eq!(at(&r, "k", 1.5), 10.0);
    assert_eq!(at(&r, "k", 1.5), at(&r, "sent", 1.5));
}


#[test]
fn exact_charts_execute_at_the_located_trigger_times() {
    let t_down = (std::f64::consts::PI - 0.3) / (2.0 * std::f64::consts::PI);
    let last = |r: &SimResult, n: &str| *r.signals[n].last().unwrap();
    // sampled: at the next sample hit
    let r = sim(&EXACT.replace("SOLVER", "dopri45").replace("EXACT", "false"));
    assert!((last(&r, "t_on") - 0.3).abs() < 1e-9);
    assert!((last(&r, "t_ev") - 0.5).abs() < 1e-9);
    assert!((last(&r, "t_tm") - 0.2).abs() < 1e-9);
    // exact with an adaptive solver: at the crossing
    for solver in ["dopri45", "rodas4"] {
        let r = sim(&EXACT.replace("SOLVER", solver).replace("EXACT", "true"));
        assert!((last(&r, "t_on") - 0.237).abs() < 1e-9, "{solver}: {}", last(&r, "t_on"));
        assert!((last(&r, "t_ev") - t_down).abs() < 1e-9, "{solver}: {}", last(&r, "t_ev"));
        assert!((last(&r, "t_tm") - 0.137).abs() < 1e-9, "{solver}: {}", last(&r, "t_tm"));
        // 9 sample hits after the first plus the three trigger instants
        assert_eq!(last(&r, "runs"), 8.0 + 3.0, "{solver}");
        assert!(r.events.iter().any(|t| (t - 0.237).abs() < 1e-9));
    }
    // exact with a fixed-step solver: at the step after the crossing
    let r = sim(&EXACT.replace("SOLVER", "rk4").replace("EXACT", "true"));
    assert!((last(&r, "t_on") - 0.24).abs() < 1e-9);
    assert!((last(&r, "t_ev") - 0.46).abs() < 1e-9);
    assert!((last(&r, "t_tm") - 0.14).abs() < 1e-9);
}

#[test]
fn chart_structure_errors_are_reported() {
    let chart = |states: &str, trans: &str, extra: &str| {
        format!(
            r#"{{"name":"c","t_end":1,"blocks":[{{"id":"sm","type":"chart","outputs":["y"],{extra}"states":{states},"transitions":{trans}}},{{"id":"o","type":"outport"}}],"connections":[["sm","o"]]}}"#
        )
    };
    let err = |json: String| Compiled::new(&parse_model(&json).unwrap()).unwrap_err();
    let par = r#"[{"name":"A"},{"name":"B"}]"#;
    let e = err(chart(r#"[{"name":"A","parent":"B"},{"name":"B","parent":"A"}]"#, "[]", ""));
    assert!(e.contains("inside itself"), "{e}");
    let e = err(chart(r#"[{"name":"A","initial":"B"},{"name":"B"}]"#, "[]", ""));
    assert!(e.contains("not a substate of `A`"), "{e}");
    let e = err(chart(par, r#"[{"from":"A","to":"B","action":"send(nope);"}]"#, ""));
    assert!(e.contains("no local or output event named `nope`"), "{e}");
    let e = err(chart(par, r#"[{"from":"A","to":"B","event":"o"}]"#, r#""events":[{"name":"o","scope":"output"}],"#));
    assert!(e.contains("output event"), "{e}");
    // an endless loop of local events
    let json = chart(
        r#"[{"name":"A","entry":"send(e);"},{"name":"B"}]"#,
        r#"[{"from":"A","to":"A","event":"e"}]"#,
        r#""events":[{"name":"e","scope":"local"}],"#,
    );
    let e = simulate(&parse_model(&json).unwrap()).unwrap_err();
    assert!(e.contains("more than 64 events"), "{e}");
}

#[test]
fn the_traffic_light_example_cycles_flashes_at_night_and_resumes() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/traffic_light.nsim")).unwrap();
    let r = sim(&text);
    let lights = |t: f64| [at(&r, "red", t), at(&r, "yellow", t), at(&r, "green", t), at(&r, "walk", t)];
    assert_eq!(lights(1.0), [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(lights(4.5), [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(lights(6.0), [1.0, 0.0, 0.0, 1.0]); // red: the walkers cross (a local event)
    assert_eq!(lights(7.6), [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(lights(9.0), [0.0, 0.0, 1.0, 0.0]);
    // night from t = 12 (exact: at once, not at the next sample): yellow flashing
    assert_eq!(lights(12.0), [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(lights(12.6), [0.0, 0.0, 0.0, 0.0]);
    // morning at 17: deep history resumes green, whose timer starts again
    assert_eq!(lights(17.0), [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(lights(20.9), [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(lights(21.0), [0.0, 1.0, 0.0, 0.0]);
}

#[test]
fn junction_paths_branch_on_guards_backtrack_and_run_their_actions_once() {
    for (solver, exact) in [("rk4", "false"), ("dopri45", "true")] {
        let r = sim(&JUNCTIONS.replace("SOLVER", solver).replace("EXACT", exact));
        let (s, k, n, u) = (&r.signals["s"], &r.signals["k"], &r.signals["n"], &r.signals["uo"]);
        let mut left = 0;
        for j in 1..r.t.len() {
            if s[j - 1] == 1.0 && s[j] != 1.0 {
                left += 1;
                // the state and k follow the input when Idle was left
                let (want_s, want_k) = if u[j] > 0.5 {
                    (2.0, 1.0)
                } else if u[j] < -0.5 {
                    (3.0, -1.0)
                } else {
                    (4.0, 0.0)
                };
                assert_eq!((s[j], k[j]), (want_s, want_k), "{solver} t = {}: u = {}", r.t[j], u[j]);
                // the action of the first segment ran once per path taken, not per path tried
                assert_eq!(n[j], left as f64, "{solver} t = {}", r.t[j]);
            }
        }
        assert!(left >= 5, "{solver}: Idle left {left} times");
        // all three branches were taken
        for st in [2.0, 3.0, 4.0] {
            assert!(s.contains(&st), "{solver}: state {st} never active");
        }
    }
}

#[test]
fn graphical_functions_branch_loop_return_two_outputs_and_call_each_other() {
    let json = FUNCTIONS.replace("SOLVER", "rk4");
    assert_eq!(unknown_keys(&serde_json::from_str(&json).unwrap()), Vec::<String>::new());
    let r = sim(&json);
    let sat = |x: f64, lo: f64, hi: f64| if x > hi { hi } else if x < lo { lo } else { x };
    let fact = |n: f64| (1..=n as u64).product::<u64>() as f64;
    let mut seen_b = false;
    for j in 1..r.t.len() {
        let t = r.t[j];
        // outputs are held from the last hit: check right after the hits
        if ((t * 10.0).round() - t * 10.0).abs() > 1e-9 || r.signals["s"][j] != 1.0 {
            seen_b |= r.signals["s"][j] == 2.0;
            continue;
        }
        let u = (std::f64::consts::PI * t).sin();
        let m = (t * 10.0).round() + 1.0; // during runs at every hit after the first
        if seen_b {
            continue; // m no longer follows the time once B has run
        }
        assert!((r.signals["y1"][j] - sat(3.0 * u, -1.0, 1.0)).abs() < 1e-12, "t = {t}");
        assert_eq!(r.signals["y2"][j], fact((m - 1.0) % 6.0), "t = {t}");
        assert_eq!((r.signals["q"][j], r.signals["r"][j]), (((m - 1.0 + 7.0) / 3.0).floor(), (m - 1.0 + 7.0) % 3.0), "t = {t}");
        assert!((r.signals["y3"][j] - 2.0 * sat(3.0 * u, -0.5, 0.5)).abs() < 1e-12, "t = {t}");
    }
    // the guard calling sat moved the chart to B
    assert!(seen_b);
}

#[test]
fn graphical_functions_read_the_charts_inputs_and_variables() {
    // (the editor's `"grid": "ports"` mark is a known key the simulator ignores)
    let mut v: serde_json::Value = serde_json::from_str(&reads("rk4")).unwrap();
    v["grid"] = "ports".into();
    assert_eq!(unknown_keys(&v), Vec::<String>::new());
    let r = sim(&v.to_string());
    let a = |t: f64| (std::f64::consts::PI * t).sin();
    // at t = 0.3 (Fill; during ran at 0.1, 0.2, 0.3): buf(1) = a(0.3), seen = 3, u(2) = 0.15
    let j = r.t.iter().position(|&t| (t - 0.3).abs() < 1e-9).unwrap();
    assert_eq!(r.signals["st"][j], 1.0);
    let want = 2.0 * (a(0.3) + 3.0) + 0.15;
    assert!((r.signals["z"][j] - want).abs() < 1e-12, "z = {} (want {want})", r.signals["z"][j]);
    // a function still cannot change the chart's data
    let bad = reads("rk4").replace("v = buf(1) + seen;", "v = buf(1); seen = 0;");
    let err = parse_model(&bad).and_then(|m| numera_sim::simulate(&m)).unwrap_err();
    assert!(err.contains("assigns to `seen`") && err.contains("only reads the chart's"), "{err}");
}

#[test]
fn graphical_functions_take_and_return_vectors_and_read_the_time() {
    let r = sim(&fnvec("rk4"));
    let a = |t: f64| (std::f64::consts::PI * t).sin();
    // at t = 0.3 (Fill): q = u * 2 + t, r = sum(u) + t, u = [a(t), t / 2, -0.25]
    let j = r.t.iter().position(|&t| (t - 0.3).abs() < 1e-9).unwrap();
    assert_eq!(r.signals["st"][j], 1.0);
    let u = [a(0.3), 0.15, -0.25];
    for k in 0..3 {
        let want = u[k] * 2.0 + 0.3;
        assert!((r.signals[&format!("q[{}]", k + 1)][j] - want).abs() < 1e-12, "q[{}]", k + 1);
    }
    assert!((r.signals["r"][j] - (u.iter().sum::<f64>() + 0.3)).abs() < 1e-12);
    // in Hold, called in place in an expression: q = 0.5 * (-q + t) + 1 at each execution
    let h = r.signals["st"].iter().position(|&s| s == 2.0).expect("Hold is reached");
    // (at the hit Hold is entered, q keeps its value; at the next hit, 0.1 later, it flips)
    let next = r.t.iter().position(|&t| (t - (r.t[h] + 0.1)).abs() < 1e-9).unwrap();
    assert_eq!(r.signals["st"][next], 2.0);
    let (q0, q1) = (r.signals["q[1]"][h], r.signals["q[1]"][next]);
    let want = 0.5 * (-q0 + r.t[next]) + 1.0;
    assert!((q1 - want).abs() < 1e-12, "q = {q1}, want {want}");
    // a scalar where the function wants a vector is refused, naming the input
    let bad = fnvec("rk4").replace("[q, r] = mix(u, 2);", "[q, r] = mix(s, 2);");
    let err = parse_model(&bad).and_then(|m| numera_sim::simulate(&m)).unwrap_err();
    assert!(err.contains("input `x`") && err.contains("3 element"), "{err}");
    let err = numera_sim::generate_c(&parse_model(&bad).unwrap()).map(|_| ()).unwrap_err();
    assert!(err.contains("vector of 3"), "{err}");
}

#[test]
fn vector_chart_data_keeps_its_elements() {
    let r = sim(&VECTORS.replace("SOLVER", "rk4"));
    for name in ["y[1]", "y[2]", "y[3]", "s", "hi", "st"] {
        assert_eq!(r.signals[name].len(), r.t.len(), "{name}");
    }
    // at t = 0.3 (still Fill; during ran at 0.1, 0.2, 0.3): buf holds a at 0.3, 0.2, 0.1 and 0
    let a = |t: f64| (std::f64::consts::PI * t).sin();
    let j = r.t.iter().position(|&t| (t - 0.3).abs() < 1e-9).unwrap();
    assert_eq!(r.signals["st"][j], 1.0);
    let s: f64 = [0.3, 0.2, 0.1].iter().map(|&t| a(t)).sum();
    assert!((r.signals["s"][j] - s).abs() < 1e-12, "s = {} (want {s})", r.signals["s"][j]);
    assert!((r.signals["y[1]"][j] - a(0.3)).abs() < 1e-12);
    assert!((r.signals["y[2]"][j] - 2.0 * 0.15).abs() < 1e-12);
    assert!((r.signals["y[3]"][j] + 0.75).abs() < 1e-12);
    assert!((r.signals["hi"][j] - a(0.3)).abs() < 1e-12);
    // before the first during: the entry filled y with -1
    assert_eq!((r.signals["y[1]"][0], r.signals["y[3]"][0]), (-1.0, -1.0));
    // Hold is reached once sum(u) > 0.8
    assert!(r.signals["st"].contains(&2.0));
}

#[test]
fn junction_function_and_vector_errors_are_reported() {
    let check = |extra: &str, trans: &str, want: &str| {
        let json = format!(
            r#"{{"name":"c","t_end":1,"blocks":[{{"id":"u","type":"constant","value":1}},{{"id":"sm","type":"chart","inputs":["u"],"outputs":["y"],
            "states":[{{"name":"A"}},{{"name":"B"}}],"transitions":{trans}{extra}}}],"connections":[["u","sm"]]}}"#
        );
        let e = parse_model(&json).and_then(|m| Compiled::new(&m).map(|_| ())).expect_err(want);
        assert!(e.contains(want), "{e} (wanted {want})");
    };
    let js = r#","junctions":[{"name":"j"},{"name":"k"}]"#;
    check(js, r#"[{"from":"A","to":"j"}]"#, "no transition leaves the junction `j`");
    check(js, r#"[{"from":"A","to":"j"},{"from":"j","to":"k"},{"from":"k","to":"j"}]"#, "loop through the junction");
    check(js, r#"[{"from":"A","to":"j"},{"from":"j","to":"B","after":1}]"#, "a segment leaving a junction has only a guard and an action");
    check(js, r#"[{"from":"A","to":"x"}]"#, "no state or junction named `x`");
    check(r#","junctions":[{"name":"A"}]"#, "[]", "junction names must be unique");
    check(r#","sizes":{"q":2}"#, "[]", "not an input or an output");
    // a scalar applies to every element; another width is an error
    let wide = |w: &str| format!(r#"{{"name":"c","t_end":1,"blocks":[{{"id":"u","type":"constant","value":[1,2]}},{{"id":"sm","type":"chart","inputs":["u"],"outputs":["y"],"sizes":{{"u":{w}}},
        "states":[{{"name":"A","during":"y = sum(u);"}}]}},{{"id":"y","type":"outport"}}],"connections":[["u","sm"],["sm","y"]]}}"#);
    let e = parse_model(&wide("3")).and_then(|m| Compiled::new(&m).map(|_| ())).unwrap_err();
    assert!(e.contains("input `u` has 2 element(s), but the chart takes 3"), "{e}");
    assert_eq!(*simulate(&parse_model(&wide("2")).unwrap()).unwrap().signals["y"].last().unwrap(), 3.0);
    let f = |name: &str, body: &str| format!(r#","functions":[{{"name":"{name}","inputs":["x"],"outputs":["z"],"junctions":[{{"name":"a"}},{{"name":"b"}}],"transitions":[{{"from":"a","to":"b","action":"{body}"}}]}},{{"name":"g2","inputs":[],"outputs":["w"],"junctions":[{{"name":"a"}}]}}]"#);
    check(&f("g", "z = g2();"), "[]", "calls only the functions listed before it");
    check(&f("g", "x = 1;"), "[]", "assigns to `x`, which is an input of the function");
    check(&f("g", "y = 1;"), "[]", "only reads the chart's inputs, outputs and variables");
    check(&f("u", "z = 1;"), "[]", "is used twice");
    // a function that loops forever stops the simulation
    let json = r#"{"name":"c","t_end":1,"blocks":[{"id":"sm","type":"chart","outputs":["y"],
        "functions":[{"name":"spin","inputs":[],"outputs":["z"],"junctions":[{"name":"a"}],"transitions":[{"from":"a","to":"a"}]}],
        "states":[{"name":"A","entry":"y = spin();"}]}],"connections":[]}"#;
    let e = simulate(&parse_model(json).unwrap()).unwrap_err();
    assert!(e.contains("more than 100000 junctions"), "{e}");
}

#[test]
fn before_limits_a_transition_to_the_first_seconds_in_its_state() {
    for solver in ["rk4", "dopri45"] {
        for (slope, end) in [("1", 1.0), ("0.4", 1.0), ("0.25", 2.0)] {
            let m = parse_model(&BEFORE.replace("SOLVER", solver).replace("SLOPE", slope)).unwrap();
            let r = simulate(&m).unwrap();
            // slope 1 passes 0.5 at 0.5 s (within 1 s: Fast), 0.4 at 1.25 s and 0.25 at 2 s (Slow)
            let want = if slope == "1" { 1.0 } else { 2.0 };
            assert_eq!(*r.signals["y"].last().unwrap(), want, "{solver} slope {slope}");
            let _ = end;
        }
    }
    // a zero `before` is refused, and it is not on a junction's segment
    let e = Compiled::new(&parse_model(&BEFORE.replace("SOLVER", "rk4").replace("SLOPE", "1").replace(r#""before":1"#, r#""before":0"#)).unwrap()).err().unwrap();
    assert!(e.contains("`before` must be a positive time"), "{e}");
}

#[test]
fn count_starts_again_when_the_state_is_entered_again() {
    for solver in ["rk4", "dopri45"] {
        let r = simulate(&parse_model(&COUNT_RESET.replace("SOLVER", solver)).unwrap()).unwrap();
        let changes: Vec<f64> = (1..r.t.len()).filter(|&k| r.signals["y"][k] != r.signals["y"][k - 1]).map(|k| (r.t[k] * 100.0).round() / 100.0).collect();
        // edges at 0.25, 0.5, …: B at the third (0.75); in B the edge at 1.0 is counted by
        // both, the self-transition takes it and B starts counting again, so back to A at the
        // second after it (1.5); then three in A (2.25) and two in B (2.75)
        assert_eq!(changes, [0.75, 1.5, 2.25, 2.75], "{solver}");
        assert_eq!(*r.signals["k"].last().unwrap(), 1.0, "{solver}");
    }
}

#[test]
fn count_takes_a_transition_at_the_nth_event_in_its_state() {
    for solver in ["rk4", "dopri45"] {
        let r = sim(&COUNT.replace("SOLVER", solver));
        // presses at 1, 2, 3: On at 3; at 4 back to Idle; at 5, 6, 7 again: Late (u ≥ 5)
        for (t, want) in [(0.5, 0.0), (2.5, 0.0), (3.5, 1.0), (4.5, 0.0), (6.5, 0.0), (7.5, 2.0)] {
            assert_eq!(at(&r, "y", t), want, "{solver} at {t}");
        }
    }
    let bad = |from: &str, to: &str| Compiled::new(&parse_model(&COUNT.replace("SOLVER", "rk4").replace(from, to)).unwrap()).err().unwrap();
    let e = bad(r#""count":3"#, r#""count":0"#);
    assert!(e.contains("`count` must be at least 1"), "{e}");
    let e = bad(r#""event":"press","count":3"#, r#""count":3"#);
    assert!(e.contains("needs an `event`"), "{e}");
    let e = bad(r#""count":3"#, r#""count":3,"every":1"#);
    assert!(e.contains("not both"), "{e}");
}

#[test]
fn duration_measures_how_long_a_condition_has_held_in_the_state() {
    for solver in ["rk4", "dopri45"] {
        let r = sim(&DURATION.replace("SOLVER", solver));
        // Hot at 1.5 (w high since the start), Wait at 3 (low since 2), Hot at 5.5, Wait at 7
        for (t, want) in [(1.0, 0.0), (1.7, 1.0), (2.8, 1.0), (3.2, 0.0), (5.3, 0.0), (5.7, 1.0), (6.8, 1.0), (7.2, 0.0)] {
            assert_eq!(at(&r, "y", t), want, "{solver} at {t}");
        }
    }
    let bad = |from: &str, to: &str| Compiled::new(&parse_model(&DURATION.replace("SOLVER", "rk4").replace(from, to)).unwrap()).err().unwrap();
    let e = bad("duration(w > 0.5) > 1.45", "duration(w > 0.5 > 1.45");
    assert!(e.contains("no closing parenthesis"), "{e}");
    let e = bad("duration(w > 0.5)", "duration(duration(w > 0.5) > 1)");
    assert!(e.contains("inside a `duration`"), "{e}");
    // on a segment leaving a junction: it measures in the state the path leaves (Wait), so
    // the same as on Wait's own segment
    let via = |segs: &str| DURATION.replace("SOLVER", "rk4").replace(r#"{"from":"Wait","to":"Hot","guard":"duration(w > 0.5) > 1.45"}"#, segs).replace(r#""states":"#, r#""junctions":[{"name":"j1"}],"states":"#);
    let direct = sim(&DURATION.replace("SOLVER", "rk4"));
    let r = sim(&via(r#"{"from":"Wait","to":"j1"},{"from":"j1","to":"Hot","guard":"duration(w > 0.5) > 1.45"}"#));
    assert_eq!(r.signals["y"], direct.signals["y"]);
    // paths from two top-level states: no state to measure in
    let e = Compiled::new(&parse_model(&via(r#"{"from":"Wait","to":"j1"},{"from":"Hot","to":"j1","guard":"w < 0.5"},{"from":"j1","to":"Hot","guard":"duration(w > 0.5) > 1.45"}"#)).unwrap()).err().unwrap();
    assert!(e.contains("paths through `j1` leave `Wait` and `Hot`, which no state contains"), "{e}");
}

/// A `duration` on a segment leaving a junction that paths from two substates reach measures
/// in their parent; on a default path it is refused.
#[test]
fn duration_on_junction_segments_measures_in_the_common_parent() {
    // Run holds A and B, switching every 0.5 s; both go through j1, which leaves Run for Done
    // once w (high from 1) has held more than 0.7 s in Run, though A and B kept switching: at
    // 1.7 exactly, at the sample 1.75 in a sampled chart
    let src = JUNCTION_DURATION;
    for (solver, exact, want) in [("rk4", "false", 1.75), ("dopri45", "true", 1.7)] {
        let r = sim(&src.replace("SOLVER", solver).replace("EXACT", exact));
        assert!((r.signals["t_done"].last().unwrap() - want).abs() < 1e-9, "{solver}: {}", r.signals["t_done"].last().unwrap());
        assert_eq!(at(&r, "y", 1.6), 2.0, "{solver}: B at 1.6");
    }
    // on a default path: refused
    let def = src.replace("SOLVER", "rk4").replace("EXACT", "false").replace(r#"{"name":"Run"}"#, r#"{"name":"Run","initial":"j1"}"#);
    let def = def.replace(r#"{"from":"A","to":"j1","guard":"w > 0.5"},{"from":"B","to":"j1","guard":"w > 0.5"},"#, "").replace(
        r#"{"from":"j1","to":"Done","guard":"duration(w > 0.5) > 0.7"}"#,
        r#"{"from":"j1","to":"B","guard":"duration(w > 0.5) > 0.7"},{"from":"j1","to":"A"}"#,
    );
    let e = Compiled::new(&parse_model(&def).unwrap()).err().unwrap();
    assert!(e.contains("`duration` on a default path"), "{e}");
}

#[test]
fn duration_in_exact_charts_and_in_state_actions() {
    let last = |r: &SimResult, n: &str| *r.signals[n].last().unwrap();
    // exact: the clock starts at the crossing (0.237), Hot at 0.387; in Hot, u > 0.55 from 0.55
    for solver in ["dopri45", "rodas4"] {
        let r = sim(&DURATION_EXACT.replace("SOLVER", solver).replace("EXACT", "true"));
        assert!((last(&r, "t_hot") - 0.387).abs() < 1e-9, "{solver}: {}", last(&r, "t_hot"));
        assert!((last(&r, "d") - 0.25).abs() < 1e-9, "{solver}: {}", last(&r, "d"));
    }
    // sampled: the clock starts at the sample 0.3, Hot at 0.5; u > 0.55 at the next sample,
    // so the clock of `d` starts when Hot was entered
    let r = sim(&DURATION_EXACT.replace("SOLVER", "dopri45").replace("EXACT", "false"));
    assert!((last(&r, "t_hot") - 0.5).abs() < 1e-9, "{}", last(&r, "t_hot"));
    assert!((last(&r, "d") - 0.3).abs() < 1e-9, "{}", last(&r, "d"));
    // errors in an action name the action
    let e = Compiled::new(&parse_model(&DURATION_EXACT.replace("SOLVER", "rk4").replace("EXACT", "false").replace("duration(u > 0.55)", "duration(u > 0.55")).unwrap()).err().unwrap();
    assert!(e.contains("the during action of state `Hot`") && e.contains("no closing parenthesis"), "{e}");
}

/// A flow can run after the entry or the exit action instead of `during`: the same results
/// as that logic written in the actions.
#[test]
fn flows_on_entry_and_exit() {
    for solver in ["rk4", "dopri45"] {
        let r = sim(&flow_when(solver, false));
        let want = sim(&flow_when(solver, true));
        for key in ["y", "n", "z", "w"] {
            assert_eq!(r.signals[key], want.signals[key], "{solver}: {key}");
        }
        let last = |k: &str| *r.signals[k].last().unwrap();
        // A entered at 0, 0.5, 1.0 and 1.5 (the last with u > 0.5); three exits of B, the flow
        // after the exit action (w is z before it)
        assert_eq!([last("y"), last("n"), last("z"), last("w")], [10.0, 4.0, 3.0, 2.0], "{solver}");
    }
    // a flow on entry that loops forever is reported, naming its state
    let looping = flow_when("rk4", false).replace(r#"{"from":"j0","to":"j1","action":"y = 1;"}"#, r#"{"from":"j0","to":"j1","action":"y = 1;"},{"from":"j1","to":"j0"}"#);
    let e = simulate(&parse_model(&looping).unwrap()).err().unwrap();
    assert!(e.contains("the flow of state `A`"), "{e}");
}

#[test]
fn flows_in_states_run_after_during_and_change_the_chart_data() {
    for solver in ["rk4", "dopri45"] {
        let r = sim(&FLOW.replace("SOLVER", solver));
        // not at entry (t = 0); then each sample: y by the first segment that holds, k
        // counted to 3 by the loop, m adds up y (the flow runs before the substate's during)
        for (t, y, k, n, m) in [(0.05, 0.0, 0.0, 0.0, 0.0), (0.15, 1.0, 3.0, 1.0, 1.0), (0.25, 1.0, 3.0, 2.0, 2.0), (0.45, 2.0, 3.0, 4.0, 6.0), (0.75, 3.0, 3.0, 7.0, 14.0), (0.85, 3.0, 3.0, 8.0, 17.0), (1.15, 4.0, 3.0, 11.0, 27.0)] {
            assert_eq!([at(&r, "y", t), at(&r, "k", t), at(&r, "n", t), at(&r, "m", t)], [y, k, n, m], "{solver} at {t}");
        }
    }
    let model = |from: &str, to: &str| parse_model(&FLOW.replace("SOLVER", "rk4").replace(from, to)).unwrap();
    let bad = |from: &str, to: &str| Compiled::new(&model(from, to)).err().unwrap();
    let e = bad(r#"{"from":"j2","to":"j3","action":"k = 0;"}"#, r#"{"from":"j2","to":"Count"}"#);
    assert!(e.contains("the flow of state `Run`") && e.contains("no junction named `Count`"), "{e}");
    let e = bad(r#"{"from":"j2","to":"j3","action":"k = 0;"}"#, r#"{"from":"j2","to":"j3","after":1}"#);
    assert!(e.contains("only a guard and an action"), "{e}");
    let e = bad(r#""guard":"u < 0.6""#, r#""guard":"u < 0.6 +""#);
    assert!(e.contains("segment 3 (j1 → j2)"), "{e}");
    let e = bad(r#"{"name":"j0"},"#, r#"{"name":"j1"},"#);
    assert!(e.contains("junction names must be unique"), "{e}");
    let e = bad(r#""action":"y = 2;""#, r#""action":"u = 2;""#);
    assert!(e.contains("assigns to `u`"), "{e}");
    // a flow that never ends is stopped and reported
    let e = simulate(&model(r#""guard":"k < 3","#, "")).err().unwrap();
    assert!(e.contains("the flow of state `Run`") && e.contains("loop forever"), "{e}");
}

#[test]
fn default_transitions_into_junctions_pick_the_substate_by_their_guards() {
    for solver in ["rk4", "dopri45"] {
        let r = sim(&DEFAULT_JUNCTIONS.replace("SOLVER", solver));
        for (t, y, k) in [(0.2, 0.0, 1.0), (1.0, 1.0, 11.0), (1.8, 0.0, 11.0), (2.5, 2.0, 11.0)] {
            assert_eq!((at(&r, "y", t), at(&r, "k", t)), (y, k), "{solver} at {t}");
        }
    }
    let bad = |from: &str, to: &str| Compiled::new(&parse_model(&DEFAULT_JUNCTIONS.replace("SOLVER", "rk4").replace(from, to)).unwrap()).err().unwrap();
    let e = bad(r#"{"from":"j1","to":"Slow","action":"k = k + 10;"}"#, r#"{"from":"j1","to":"Slow","guard":"u < 1"}"#);
    assert!(e.contains("needs a path without guards"), "{e}");
    let e = bad(r#"{"from":"j1","to":"Fast","guard":"u > 1"}"#, r#"{"from":"j1","to":"Wait","guard":"u > 1"}"#);
    assert!(e.contains("not a substate of `Run`"), "{e}");
    let e = bad(r#"{"name":"Run","initial":"j1"}"#, r#"{"name":"Run","initial":"j1","parallel":true}"#);
    assert!(e.contains("parallel states have no default substate"), "{e}");
}
