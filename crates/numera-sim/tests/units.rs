//! Units on signals: carried along connections, checked where signals meet; a model without
//! units is not touched.

use numera_sim::units::of_model;
use numera_sim::*;

/// A room heated by a heater: W in, K/s after a gain declared so, K out of the integrator.
fn room(heater_unit: &str, extra: &str) -> String {
    format!(
        r#"{{"name":"room","dt":0.1,"t_end":10,"solver":"rk4","blocks":[
  {{"id":"heater","type":"constant","value":1000,"unit":"{heater_unit}"}},
  {{"id":"loss","type":"constant","value":-200,"unit":"W"}},
  {{"id":"net","type":"sum","signs":"++"}},
  {{"id":"cap","type":"gain","k":0.001,"unit":"K/s"}},
  {{"id":"T","type":"integrator","x0":293}},
  {{"id":"dTdt","type":"derivative"}},
  {{"id":"o_T","type":"outport"}},{{"id":"o_rate","type":"outport"}}{extra}],
 "connections":[["heater","net"],["loss","net:2"],["net","cap"],["cap","T"],["T","o_T"],["T","dTdt"],["dTdt","o_rate"]]}}"#
    )
}

fn unit(units: &std::collections::HashMap<String, Vec<Option<String>>>, id: &str) -> Option<String> {
    units.get(id).and_then(|u| u[0].clone())
}

#[test]
fn units_are_carried_along_the_connections() {
    let m = parse_model(&room("W", "")).unwrap();
    let u = of_model(&m).unwrap();
    assert_eq!(unit(&u, "net").as_deref(), Some("W"));
    assert_eq!(unit(&u, "cap").as_deref(), Some("K/s"));
    assert_eq!(unit(&u, "T").as_deref(), Some("K"));
    assert_eq!(unit(&u, "o_T").as_deref(), Some("K"));
    assert_eq!(unit(&u, "dTdt").as_deref(), Some("K/s"));
    let r = simulate(&m).unwrap();
    assert!((r.signals["o_T"].last().unwrap() - 301.0).abs() < 1e-9);
    // kept when written back
    let back = serde_json::to_value(&m).unwrap();
    assert_eq!(back["blocks"][0]["unit"], "W");
    let json: serde_json::Value = serde_json::from_str(&room("W", "")).unwrap();
    assert!(unknown_keys(&json).is_empty(), "{:?}", unknown_keys(&json));
}

#[test]
fn a_model_without_units_is_not_checked_and_written_as_before() {
    let text = room("W", "").replace(r#","unit":"W""#, "").replace(r#","unit":"K/s""#, "");
    assert!(!text.contains("unit"));
    let m = parse_model(&text).unwrap();
    assert!(of_model(&m).unwrap().is_empty());
    assert!(!serde_json::to_string(&m).unwrap().contains("unit"));
    simulate(&m).unwrap();
}

#[test]
fn units_that_do_not_fit_are_clear_errors() {
    let e = simulate(&parse_model(&room("K", "")).unwrap()).unwrap_err();
    assert!(e.contains("inputs of `net`") && e.contains("a temperature") && e.contains("a power") && e.contains("`heater`"), "{e}");
    let e = simulate(&parse_model(&room("kW", "")).unwrap()).unwrap_err();
    assert!(e.contains("another scale") && e.contains("gain of 1000"), "{e}");
    // a declared unit that the inputs contradict
    let e = simulate(&parse_model(&room("W", "").replace(r#""x0":293}"#, r#""x0":293,"unit":"J"}"#)).unwrap()).unwrap_err();
    assert!(e.contains("`T` is declared") && e.contains("K"), "{e}");
    // into a block declared with another unit
    let e = simulate(&parse_model(&room("W", "").replace(r#"{"id":"o_T","type":"outport"}"#, r#"{"id":"o_T","type":"outport","unit":"°C"}"#)).unwrap()).unwrap_err();
    assert!(e.contains("connection from `T`") && e.contains("offset"), "{e}");
    let e = simulate(&parse_model(&room("Watt-ish", "")).unwrap()).unwrap_err();
    assert!(e.contains("heater: unit"), "{e}");
}

#[test]
fn units_pass_through_subsystems_and_per_port() {
    let m = parse_model(
        r#"{"name":"m","dt":0.1,"t_end":1,"blocks":[
        {"id":"v","type":"constant","value":2,"unit":"m/s"},
        {"id":"sub","type":"subsystem","unit":"m","blocks":[
            {"id":"in","type":"inport"},{"id":"x","type":"integrator"},{"id":"out","type":"outport"}],
         "connections":[["in","x"],["x","out"]]},
        {"id":"mx","type":"mux","inputs":2},
        {"id":"o","type":"outport"},{"id":"o2","type":"outport"}],
        "connections":[["v","sub"],["sub","o"],["v","mx"],["sub","mx:2"],["mx","o2"]]}"#,
    )
    .unwrap();
    let u = of_model(&m).unwrap();
    assert_eq!(unit(&u, "sub__x").as_deref(), Some("m"));
    assert_eq!(unit(&u, "o").as_deref(), Some("m"));
    // a mux of different units has none, and is no error
    assert_eq!(unit(&u, "mx"), None);
    simulate(&m).unwrap();
    // a subsystem declared in another unit than what it makes
    let bad = serde_json::to_string(&m).unwrap().replace(r#""unit":"m""#, r#""unit":"s""#);
    assert!(bad.contains(r#""unit":"s""#));
    let e = simulate(&parse_model(&bad).unwrap()).unwrap_err();
    assert!(e.contains("does not fit") || e.contains("declared"), "{e}");
}

#[test]
fn simulate_in_the_language_gives_the_units_of_its_signals() {
    let path = std::env::temp_dir().join(format!("numera-units-{}.nsim", std::process::id()));
    std::fs::write(&path, room("W", "")).unwrap();
    let p = path.to_str().unwrap().replace('\\', "/");
    let mut it = numera_core::Interpreter::new();
    numera_sim::register(&mut it);
    let out = it.eval(&format!(r#"[t, y, names, info] = simulate("{p}"); disp(info.units.o_T); disp(info.units.o_rate)"#)).unwrap();
    assert_eq!(out.split_whitespace().collect::<Vec<_>>(), vec!["K", "K/s"], "{out}");
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_state_space_block_too_stiff_for_its_fixed_step_is_refused_with_the_step_that_works() {
    // modes at -1 and -500 1/s (a reduced PDE's fastest mode); rk4 is stable to dt ≈ 2.785/500
    let m = |solver: &str, dt: f64| {
        parse_model(&format!(
            r#"{{"name":"m","dt":{dt},"t_end":0.1,"solver":"{solver}","blocks":[
            {{"id":"u","type":"constant","value":1}},
            {{"id":"p","type":"state_space","a":[[-1,0],[0,-500]],"b":[[1],[1]],"c":[[1,1]]}},
            {{"id":"o","type":"outport"}}],"connections":[["u","p"],["p","o"]]}}"#
        ))
        .unwrap()
    };
    let e = simulate(&m("rk4", 0.01)).unwrap_err();
    assert!(e.contains("p:") && e.contains("-500") && e.contains("dt = 0.0056"), "{e}");
    let e = simulate(&m("euler", 0.005)).unwrap_err();
    assert!(e.contains("dt = 0.0040"), "{e}");
    simulate(&m("rk4", 0.005)).unwrap();
    simulate(&m("ros2", 0.01)).unwrap();
    // an undamped oscillator is the model's own (not decaying): not refused
    let osc = serde_json::to_string(&m("euler", 0.01)).unwrap().replace("[[-1.0,0.0],[0.0,-500.0]]", "[[0.0,1.0],[-1.0,0.0]]");
    assert!(osc.contains("[[0.0,1.0]"), "{osc}");
    simulate(&parse_model(&osc).unwrap()).unwrap();
}
