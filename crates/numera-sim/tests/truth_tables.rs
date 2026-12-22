//! Truth table blocks: decisions taken in order, the checks for missing cases and decisions
//! that are never taken, and the example.

use numera_sim::*;

fn example() -> Model {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/truth_table.nsim")).unwrap();
    parse_model(&text).unwrap()
}

fn table(conditions: &str, decisions: &str) -> String {
    format!(
        r#"{{"name":"tt","dt":0.1,"t_end":1,"blocks":[{{"id":"a","type":"constant","value":1}},
        {{"id":"t","type":"truth_table","inputs":["a"],"outputs":["y"],"conditions":{conditions},
          "actions":["y = 1;","y = 2;","y = 3;"],"decisions":{decisions}}},{{"id":"y","type":"outport"}}],
        "connections":[["a","t"],["t","y"]]}}"#
    )
}

#[test]
fn the_first_matching_decision_runs_its_actions() {
    for solver in ["rk4", "euler", "dopri45"] {
        let mut m = example();
        m.solver = serde_json::from_value(serde_json::json!(solver)).unwrap();
        let r = simulate(&m).unwrap();
        let (mut seen, mut alarms) = (std::collections::BTreeSet::new(), 0);
        for (k, &t) in r.t.iter().enumerate() {
            let temp = 28.0 + 12.0 * (2.0 * std::f64::consts::PI * 0.1 * t).sin();
            let door = r.signals["view[3]"][k];
            let (speed, alarm) = (r.signals["view[1]"][k], r.signals["view[2]"][k]);
            // away from the switching points (the table samples every dt)
            if (temp - 30.0).abs() < 0.2 || (temp - 20.0).abs() < 0.2 || ((t - 1.0) % 1.0).abs() < 0.02 || ((t - 1.0) % 1.0 - 1.0).abs() < 0.02 {
                continue;
            }
            let want = if temp > 30.0 && door == 0.0 {
                (2.0, 0.0)
            } else if temp > 30.0 {
                (1.0, 1.0)
            } else if temp < 20.0 {
                (0.0, 1.0)
            } else {
                (0.0, 0.0)
            };
            assert_eq!((speed, alarm), want, "{solver}: t = {t}, temp = {temp}, door = {door}");
            seen.insert((speed as i64, alarm as i64));
            alarms += alarm as usize;
        }
        // every decision was taken
        assert_eq!(seen.len(), 4, "{solver}: {seen:?}");
        assert!(alarms > 0);
    }
}

#[test]
fn missing_cases_and_decisions_never_taken_are_errors() {
    // missing: a > 0 false is not covered
    let e = Compiled::new(&parse_model(&table(r#"["a > 0","a > 2"]"#, r#"[{"values":["T","-"],"actions":[1]}]"#)).unwrap()).unwrap_err();
    assert!(e.contains("misses 2 case") && e.contains("[F F]") && e.contains("[F T]"), "{e}");
    // never taken: decision 3 is covered by an earlier one
    let e = Compiled::new(&parse_model(&table(
        r#"["a > 0","a > 2"]"#,
        r#"[{"values":["T","-"],"actions":[1]},{"values":["F","-"],"actions":[2]},{"values":["T","T"],"actions":[3]}]"#,
    ))
    .unwrap())
    .unwrap_err();
    assert!(e.contains("decision 3 is never taken: decision 1 covers"), "{e}");
    let e = Compiled::new(&parse_model(&table(
        r#"["a > 0","a > 2"]"#,
        r#"[{"values":["T","F"],"actions":[1]},{"values":["F","-"],"actions":[2]},{"values":["-","F"],"actions":[3]},{"values":["T","T"],"actions":[3]}]"#,
    ))
    .unwrap())
    .unwrap_err();
    assert!(e.contains("decision 3 is never taken: decisions 1, 2 cover"), "{e}");
    // malformed
    let e = Compiled::new(&parse_model(&table(r#"["a > 0"]"#, r#"[{"values":["Y"],"actions":[1]}]"#)).unwrap()).unwrap_err();
    assert!(e.contains("`Y` is not T, F or -"), "{e}");
    let e = Compiled::new(&parse_model(&table(r#"["a > 0"]"#, r#"[{"values":["-"],"actions":[4]}]"#)).unwrap()).unwrap_err();
    assert!(e.contains("action 4"), "{e}");
    let e = Compiled::new(&parse_model(&table(r#"["a > 0"]"#, r#"[{"values":["T","F"],"actions":[1]}]"#)).unwrap()).unwrap_err();
    assert!(e.contains("decision 1 has 2 value"), "{e}");
}

#[test]
fn overlapping_decisions_are_noted_and_the_earlier_wins() {
    let conds = vec!["a > 0".to_string(), "a > 2".to_string()];
    let acts = vec!["y = 1;".to_string(), "y = 2;".to_string(), "y = 3;".to_string()];
    let d = |v: [&str; 2], a: usize| truth_table::Decision { values: v.iter().map(|s| s.to_string()).collect(), actions: vec![a] };
    let notes = truth_table::check("t", &conds, &acts, &[d(["T", "-"], 1), d(["-", "T"], 2), d(["-", "-"], 3)]).unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("decision 2 shares cases with decision 1"), "{notes:?}");
    // a = 1: decision 1 (y = 1), although decision 3 (the default) also matches
    let r = simulate(&parse_model(&table(r#"["a > 0","a > 2"]"#, r#"[{"values":["T","-"],"actions":[1]},{"values":["-","T"],"actions":[2]},{"values":["-","-"],"actions":[3]}]"#)).unwrap()).unwrap();
    assert_eq!(*r.signals["y"].last().unwrap(), 1.0);
}

#[test]
fn a_truth_table_round_trips_and_its_code_reads_as_the_grid() {
    let m = example();
    let text = serde_json::to_string(&m).unwrap();
    assert_eq!(parse_model(&text).unwrap(), m);
    let BlockKind::TruthTable { conditions, actions, decisions, .. } = &m.blocks[2].kind else { panic!() };
    let code = truth_table::code(conditions, actions, decisions);
    assert!(code.contains("if nm_c1 && ~nm_c3\n  speed = 2;\n  alarm = 0;\n"), "{code}");
    assert!(code.contains("elseif 1\n"), "{code}");
    // no unknown keys
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/truth_table.nsim")).unwrap()).unwrap();
    assert!(unknown_keys(&v).is_empty(), "{:?}", unknown_keys(&v));
}
