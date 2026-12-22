//! Modelica import: models built from Standard Library components, read into Numera models
//! and checked against their exact solutions.

use numera_sim::physical::modelica;
use numera_sim::*;

fn run(mo: &str) -> SimResult {
    let json = modelica::import(mo).unwrap();
    simulate(&prepare_model(&json, None, None).unwrap()).unwrap()
}

/// An RC circuit as Modelica's examples write it: v_C = V (1 - exp(-t / RC)).
#[test]
fn rc_circuit_from_the_standard_library() {
    let mo = r#"
within;
model RC "RC circuit"
  import Modelica.Electrical.Analog.Basic;
  parameter Real R = 1000 "Resistance";
  parameter Real C = 1e-5;
  Modelica.Electrical.Analog.Sources.ConstantVoltage V(V = 5) annotation(Placement(transformation(origin = {-60, 0}, extent = {{-10, -10}, {10, 10}})));
  Basic.Resistor R1(R = R) annotation(Placement(transformation(extent = {{-20, 10}, {0, 30}})));
  Basic.Capacitor C1(C = C, v(start = 0, fixed = true));
  Basic.Ground G;
  Modelica.Electrical.Analog.Sensors.VoltageSensor Vm;
  Modelica.Blocks.Math.Gain twice(k = 2);
equation
  connect(V.p, R1.p) annotation(Line(points = {{-60, 10}, {-20, 20}}));
  connect(R1.n, C1.p);
  connect(C1.n, G.p);
  connect(V.n, G.p);
  connect(Vm.p, C1.p);
  connect(Vm.n, G.p);
  connect(Vm.v, twice.u);
  annotation(experiment(StopTime = 0.05, Interval = 1e-4));
end RC;
"#;
    let json = modelica::import(mo).unwrap();
    assert_eq!(json["t_end"], 0.05);
    assert_eq!(json["init"], "R = 1000;\nC = 1e-5;");
    assert_eq!(json["blocks"][0]["pos"], serde_json::json!([120.0, 300.0]));
    // a scope on the gain's output to read it
    let mut json = json;
    json["blocks"].as_array_mut().unwrap().push(serde_json::json!({"id":"y","type":"scope"}));
    json["connections"].as_array_mut().unwrap().push(serde_json::json!(["twice","y"]));
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    for (k, &t) in r.t.iter().enumerate() {
        let exact = 2.0 * 5.0 * (1.0 - (-t / 0.01f64).exp());
        assert!((r.signals["y"][k] - exact).abs() < 1e-4, "t = {t}: {} vs {exact}", r.signals["y"][k]);
    }
}

/// A mass on a spring and damper, released from a stretch: m x'' + d x' + c x = 0.
#[test]
fn mass_spring_damper_with_start_values() {
    let mo = r#"
model Oscillator
  import Modelica.Mechanics.Translational.Components.*;
  Fixed wall;
  Spring spring(c = 100);
  Damper damper(d = 2);
  Mass mass(m = 1, s(start = 0.1), v(start = 0));
  Modelica.Mechanics.Translational.Sensors.PositionSensor x;
equation
  connect(wall.flange, spring.flange_a);
  connect(wall.flange, damper.flange_a);
  connect(spring.flange_b, mass.flange_a);
  connect(damper.flange_b, mass.flange_a);
  connect(x.flange, mass.flange_b);
  annotation(experiment(StopTime = 2));
end Oscillator;
"#;
    let mut json = modelica::import(mo).unwrap();
    json["rtol"] = serde_json::json!(1e-9);
    json["atol"] = serde_json::json!(1e-11);
    json["blocks"].as_array_mut().unwrap().push(serde_json::json!({"id":"pos","type":"scope"}));
    json["connections"].as_array_mut().unwrap().push(serde_json::json!(["x","pos"]));
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    // x = e^(-t) (0.1 cos(wd t) + 0.1/wd sin(wd t)), wd = sqrt(99)
    let wd = 99f64.sqrt();
    for (k, &t) in r.t.iter().enumerate() {
        let exact = (-t).exp() * (0.1 * (wd * t).cos() + 0.1 / wd * (wd * t).sin());
        assert!((r.signals["pos"][k] - exact).abs() < 1e-6, "t = {t}");
    }
}

/// A step drives a motor through a signal voltage; the speed settles at V / k.
#[test]
fn signal_sources_drive_components() {
    let mo = r#"
model Motor
  Modelica.Blocks.Sources.Step step(height = 12, offset = 0, startTime = 0.1);
  Modelica.Electrical.Analog.Sources.SignalVoltage V;
  Modelica.Electrical.Analog.Basic.Resistor Ra(R = 1);
  Modelica.Electrical.Analog.Basic.EMF emf(k = 0.5);
  Modelica.Electrical.Analog.Basic.Ground G;
  Modelica.Mechanics.Rotational.Components.Inertia rotor(J = 0.01);
  Modelica.Mechanics.Rotational.Sensors.SpeedSensor w;
equation
  connect(step.y, V.v);
  connect(V.p, Ra.p);
  connect(Ra.n, emf.p);
  connect(emf.n, G.p);
  connect(V.n, G.p);
  connect(emf.flange, rotor.flange_a);
  connect(w.flange, rotor.flange_b);
  annotation(experiment(StopTime = 1));
end Motor;
"#;
    let json = modelica::import(mo).unwrap();
    assert_eq!(json["blocks"][0]["after"], 12.0);
    let mut json = json;
    json["blocks"].as_array_mut().unwrap().push(serde_json::json!({"id":"speed","type":"scope"}));
    json["connections"].as_array_mut().unwrap().push(serde_json::json!(["w","speed"]));
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    // tau = J R / k² = 0.04 s
    let n = r.t.len() - 1;
    assert!((r.signals["speed"][n] - 24.0).abs() < 1e-3, "{}", r.signals["speed"][n]);
    assert!(r.signals["speed"][r.t.iter().position(|&t| t >= 0.09).unwrap()].abs() < 1e-9);
}

#[test]
fn what_is_not_in_the_subset_is_named() {
    let e = modelica::import("model M Modelica.Electrical.Analog.Basic.Transformer T; end M;").unwrap_err();
    assert!(e.contains("`T`") && e.contains("Transformer") && e.contains("Resistor"), "{e}");
    let e = modelica::import("model M\n Real x;\nequation\n x * x = 1;\nend M;").unwrap_err();
    assert!(e.contains("line 4") && e.contains("one unknown"), "{e}");
    let e = modelica::import("model M\n Modelica.Electrical.Analog.Basic.Ground G;\nequation\n G.p.v = 0;\nend M;").unwrap_err();
    assert!(e.contains("line 4") && e.contains("one unknown"), "{e}");
    let e = modelica::import("model M\n Real x;\nequation\n der(x) = -x;\n x = 2;\nend M;").unwrap_err();
    assert!(e.contains("`x` has 2 equations"), "{e}");
    let e = modelica::import("model M\n Real a, b;\nequation\n a = b + 1;\n b = a * 2;\nend M;").unwrap_err();
    assert!(e.contains("algebraic loop"), "{e}");
    let e = modelica::import("model M\n Real x;\nequation\n der(x) = if x > 0 then 1 else 0;\nend M;").unwrap_err();
    assert!(e.contains("line 4") && e.contains("`if`"), "{e}");
    let e = modelica::import("model M\n extends Other;\nend M;").unwrap_err();
    assert!(e.contains("line 2") && e.contains("same file"), "{e}");
    let e = modelica::import("model M\nequation\n when time > 1 then end when;\nend M;").unwrap_err();
    assert!(e.contains("`when`"), "{e}");
    let e = modelica::import("model M Modelica.Electrical.Analog.Basic.Resistor R(R = 1, alpha = 0.1); end M;").unwrap_err();
    assert!(e.contains("alpha"), "{e}");
    let e = modelica::import("package P end P;").unwrap_err();
    assert!(e.contains("no model"), "{e}");
    let e = run_err("model M Modelica.Electrical.Analog.Basic.Ground G; equation connect(G.p, X.p); end M;");
    assert!(e.contains("no component `X`"), "{e}");
}

fn run_err(mo: &str) -> String {
    match modelica::import(mo) {
        Err(e) => e,
        Ok(_) => {
            let _ = run(mo);
            String::new()
        }
    }
}

/// `extends` of a model in the same file, with modifiers, and the icons' `extends` ignored.
#[test]
fn extends_a_model_of_the_same_file() {
    let mo = r#"
package Circuits
  partial model Base "an RC circuit"
    parameter Real R0 = 1000;
    Modelica.Electrical.Analog.Sources.ConstantVoltage V(V = 5);
    Modelica.Electrical.Analog.Basic.Resistor R1(R = R0);
    Modelica.Electrical.Analog.Basic.Capacitor C1(C = 1e-5, v(start = 0));
    Modelica.Electrical.Analog.Basic.Ground G;
  equation
    connect(V.p, R1.p);
    connect(R1.n, C1.p);
    connect(C1.n, G.p);
    connect(V.n, G.p);
  end Base;
  model Slower "the base with twice the resistance and a larger source"
    extends Modelica.Icons.Example;
    extends Base(R0 = 2000, V(V = 10));
    Modelica.Electrical.Analog.Sensors.VoltageSensor Vm;
  equation
    connect(Vm.p, C1.p);
    connect(Vm.n, G.p);
    annotation(experiment(StopTime = 0.1, Interval = 1e-4));
  end Slower;
end Circuits;
"#;
    assert_eq!(modelica::models(mo).unwrap(), vec!["Circuits.Slower"]);
    let mut json = modelica::import(mo).unwrap();
    assert_eq!(json["name"], "Slower");
    assert_eq!(json["init"], "R0 = 2000;");
    json["blocks"].as_array_mut().unwrap().push(serde_json::json!({"id":"y","type":"scope"}));
    json["connections"].as_array_mut().unwrap().push(serde_json::json!(["Vm","y"]));
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    for (k, &t) in r.t.iter().enumerate() {
        let exact = 10.0 * (1.0 - (-t / 0.02f64).exp());
        assert!((r.signals["y"][k] - exact).abs() < 1e-4, "t = {t}: {} vs {exact}", r.signals["y"][k]);
    }
    // the base can be read on its own when named, and a missing name is an error
    assert!(modelica::import_model(mo, Some("Base")).is_ok());
    assert!(modelica::import_model(mo, Some("Nope")).unwrap_err().contains("no model `Nope`"));
}

/// The model's own equations: a state driven by a sensor of the circuit, an algebraic
/// variable of it, and a component's signal input given by an equation.
#[test]
fn plain_equations_beside_components() {
    let mo = r#"
model Filtered
  parameter Real tau2 = 0.05 "the filter's time constant";
  parameter Real amp = 5;
  Modelica.Electrical.Analog.Sources.SignalVoltage V;
  Modelica.Electrical.Analog.Basic.Resistor R1(R = 1000);
  Modelica.Electrical.Analog.Basic.Capacitor C1(C = 1e-5);
  Modelica.Electrical.Analog.Basic.Ground G;
  Modelica.Electrical.Analog.Sensors.VoltageSensor Vm;
  Real w "uses z, declared after it";
  Real z;
  Real y(start = 0);
  Real x(start = 1);
equation
  connect(V.p, R1.p);
  connect(R1.n, C1.p);
  connect(C1.n, G.p);
  connect(V.n, G.p);
  connect(Vm.p, C1.p);
  connect(Vm.n, G.p);
  V.v = amp;
  der(y) = (Vm.v - y) / tau2;
  w = z + 1;
  z = 2 * y;
  der(x) = -x / tau2 + 0 * sin(time);
  annotation(experiment(StopTime = 0.3, Interval = 1e-3));
end Filtered;
"#;
    let mut json = modelica::import(mo).unwrap();
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    for (id, port) in [("ws", "equations:4"), ("zs", "equations:5"), ("xs", "x")] {
        json["blocks"].as_array_mut().unwrap().push(serde_json::json!({"id":id,"type":"scope"}));
        json["connections"].as_array_mut().unwrap().push(serde_json::json!([port, id]));
    }
    assert_eq!(json["blocks"].as_array().unwrap().iter().find(|b| b["id"] == "equations").unwrap()["outputs"], serde_json::json!(["V_v", "der_y", "der_x", "w", "z"]));
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    let (t1, t2) = (0.01f64, 0.05f64);
    for (k, &t) in r.t.iter().enumerate() {
        let y = 5.0 * (1.0 - (t1 * (-t / t1).exp() - t2 * (-t / t2).exp()) / (t1 - t2));
        assert!((r.signals["ws"][k] - (2.0 * y + 1.0)).abs() < 1e-5, "t = {t}: w {} vs {}", r.signals["ws"][k], 2.0 * y + 1.0);
        assert!((r.signals["xs"][k] - (-t / t2).exp()).abs() < 1e-6, "t = {t}: x");
    }
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("numera_modelica_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn add_scope(json: &mut serde_json::Value, id: &str, from: &str) {
    json["blocks"].as_array_mut().unwrap().push(serde_json::json!({"id": id, "type": "scope"}));
    json["connections"].as_array_mut().unwrap().push(serde_json::json!([from, id]));
}

/// A model of another file in the folder used twice as a component: an RC ladder of two
/// stages, with a start value given by an initial equation through the hierarchy, against
/// the ladder's equations integrated finely.
#[test]
fn models_of_other_files_as_components() {
    let dir = temp_dir("ladder");
    std::fs::write(
        dir.join("Stage.mo"),
        r#"within;
model Stage "a resistor in series, a capacitor to ground"
  parameter Real R0 = 1000;
  Modelica.Electrical.Analog.Interfaces.PositivePin p;
  Modelica.Electrical.Analog.Interfaces.NegativePin n;
  Modelica.Electrical.Analog.Basic.Resistor R(R = R0);
  Modelica.Electrical.Analog.Basic.Capacitor C(C = 1e-5);
  Modelica.Electrical.Analog.Basic.Ground G;
equation
  connect(p, R.p);
  connect(R.n, n);
  connect(R.n, C.p);
  connect(C.n, G.p);
end Stage;
"#,
    )
    .unwrap();
    // a file that does not parse beside them is passed over
    std::fs::write(dir.join("Broken.mo"), "model Broken Real x end").unwrap();
    let main = dir.join("Ladder.mo");
    std::fs::write(
        &main,
        r#"model Ladder
  Stage s1(R0 = 1000);
  Stage s2(R0 = 2000, C(v(start = 0)));
  Modelica.Electrical.Analog.Sources.ConstantVoltage V(V = 1);
  Modelica.Electrical.Analog.Basic.Ground G;
  Modelica.Electrical.Analog.Sensors.VoltageSensor vm;
initial equation
  s1.C.v = 0.5;
equation
  connect(V.p, s1.p);
  connect(V.n, G.p);
  connect(s1.n, s2.p);
  connect(vm.p, s2.n);
  connect(vm.n, G.p);
  annotation(experiment(StopTime = 0.2, Interval = 1e-3));
end Ladder;
"#,
    )
    .unwrap();
    let mut json = modelica::import_file(&main, None).unwrap();
    let ids: Vec<&str> = json["blocks"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap()).collect();
    assert!(ids.contains(&"s1_R") && ids.contains(&"s2_C"), "{ids:?}");
    assert_eq!(json["init"], "s1_R0 = 1000;\ns2_R0 = 2000;");
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    add_scope(&mut json, "v2", "vm");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    // C v1' = (1 - v1)/R1 - (v1 - v2)/R2, C v2' = (v1 - v2)/R2
    let (c, r1, r2) = (1e-5, 1000.0, 2000.0);
    let f = |v: [f64; 2]| [((1.0 - v[0]) / r1 - (v[0] - v[1]) / r2) / c, (v[0] - v[1]) / (r2 * c)];
    let (mut v, mut t) = ([0.5, 0.0], 0.0);
    for (k, &tk) in r.t.iter().enumerate() {
        while t < tk - 1e-12 {
            let h = (tk - t).min(1e-5);
            let k1 = f(v);
            let k2 = f([v[0] + h / 2.0 * k1[0], v[1] + h / 2.0 * k1[1]]);
            let k3 = f([v[0] + h / 2.0 * k2[0], v[1] + h / 2.0 * k2[1]]);
            let k4 = f([v[0] + h * k3[0], v[1] + h * k3[1]]);
            for i in 0..2 {
                v[i] += h / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
            }
            t += h;
        }
        assert!((r.signals["v2"][k] - v[1]).abs() < 1e-6, "t = {tk}: {} vs {}", r.signals["v2"][k], v[1]);
    }
    // a model missing from the folder is named
    std::fs::write(&main, "model M\n  Nowhere n;\nend M;").unwrap();
    let e = modelica::import_file(&main, None).unwrap_err();
    assert!(e.contains("Nowhere") && e.contains("line 2"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Models with signal connectors (`RealInput`, `output Real`) in a package folder, chained,
/// and an equation reading a submodel's output.
#[test]
fn submodels_with_signal_connectors() {
    let dir = temp_dir("signals");
    std::fs::create_dir_all(dir.join("Blocks")).unwrap();
    std::fs::write(dir.join("Blocks").join("package.mo"), "within;\npackage Blocks\nend Blocks;\n").unwrap();
    std::fs::write(
        dir.join("Blocks").join("Twice.mo"),
        r#"within Blocks;
model Twice
  Modelica.Blocks.Interfaces.RealInput u;
  output Real y;
  Modelica.Blocks.Math.Gain g(k = 2);
equation
  connect(u, g.u);
  connect(g.y, y);
end Twice;
"#,
    )
    .unwrap();
    let main = dir.join("Chain.mo");
    std::fs::write(
        &main,
        r#"model Chain
  import Blocks.Twice;
  Modelica.Blocks.Sources.Sine src(amplitude = 1, f = 2);
  Twice a;
  Blocks.Twice b;
  Real z;
  Real x;
initial equation
  x = 2;
equation
  connect(src.y, a.u);
  connect(a.y, b.u);
  z = b.y + 1;
  der(x) = -x;
  annotation(experiment(StopTime = 1, Interval = 1e-3));
end Chain;
"#,
    )
    .unwrap();
    let mut json = modelica::import_file(&main, None).unwrap();
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    add_scope(&mut json, "zs", "equations:2");
    add_scope(&mut json, "xs", "x");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    for (k, &t) in r.t.iter().enumerate() {
        let z = 4.0 * (2.0 * std::f64::consts::PI * 2.0 * t).sin() + 1.0;
        assert!((r.signals["zs"][k] - z).abs() < 1e-9, "t = {t}: z {} vs {z}", r.signals["zs"][k]);
        assert!((r.signals["xs"][k] - 2.0 * (-t).exp()).abs() < 1e-6, "t = {t}: x");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Arrays of components: `R[2](R = {100, 200})` in series.
#[test]
fn arrays_of_components() {
    let mo = r#"
model Series
  Modelica.Electrical.Analog.Sources.ConstantVoltage V(V = 3);
  Modelica.Electrical.Analog.Basic.Resistor R[3](R = {100, 200, 300});
  Modelica.Electrical.Analog.Basic.Ground G;
  Modelica.Electrical.Analog.Sensors.CurrentSensor am;
  Modelica.Electrical.Analog.Sensors.VoltageSensor vm;
equation
  connect(V.p, am.p);
  connect(am.n, R[1].p);
  connect(R[1].n, R[2].p);
  connect(R[2].n, R[3].p);
  connect(R[3].n, G.p);
  connect(V.n, G.p);
  connect(vm.p, R[2].p);
  connect(vm.n, R[2].n);
end Series;
"#;
    let mut json = modelica::import(mo).unwrap();
    assert_eq!(json["blocks"][2]["R"], 200.0);
    add_scope(&mut json, "i", "am");
    add_scope(&mut json, "v", "vm");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    let n = r.t.len() - 1;
    assert!((r.signals["i"][n] - 3.0 / 600.0).abs() < 1e-9);
    assert!((r.signals["v"][n] - 1.0).abs() < 1e-9);
    let e = modelica::import("model M\n Real x[k];\nend M;").unwrap_err();
    assert!(e.contains("line 2") && e.contains("fixed size"), "{e}");
    let e = modelica::import("model M\n Modelica.Electrical.Analog.Basic.Resistor R[n];\nend M;").unwrap_err();
    assert!(e.contains("fixed size"), "{e}");
    let e = modelica::import("model M\n Real x;\ninitial equation\n der(x) = 0;\nequation\n der(x) = -x;\nend M;").unwrap_err();
    assert!(e.contains("line 4") && e.contains("steady start"), "{e}");
}

/// The ideal op-amp and transformer of the Standard Library: an inverting amplifier of gain
/// −R2/R1 feeding a 2:1 transformer.
#[test]
fn opamp_and_transformer_from_the_standard_library() {
    let mo = r#"
model AmpTransformer
  import Modelica.Electrical.Analog.Basic.*;
  import Modelica.Electrical.Analog.Ideal.*;
  Modelica.Electrical.Analog.Sources.ConstantVoltage V(V = 0.5);
  Resistor R1(R = 1000);
  Resistor R2(R = 4000);
  IdealOpAmp3Pin op;
  IdealTransformer T(n = 2);
  Resistor RL(R = 50);
  Ground G;
  Modelica.Electrical.Analog.Sensors.VoltageSensor vm;
equation
  connect(V.p, R1.p);
  connect(V.n, G.p);
  connect(R1.n, op.in_n);
  connect(R2.p, op.in_n);
  connect(R2.n, op.out);
  connect(op.in_p, G.p);
  connect(op.out, T.p1);
  connect(T.n1, G.p);
  connect(T.p2, RL.p);
  connect(RL.n, G.p);
  connect(T.n2, G.p);
  connect(vm.p, T.p2);
  connect(vm.n, G.p);
end AmpTransformer;
"#;
    let mut json = modelica::import(mo).unwrap();
    add_scope(&mut json, "v", "vm");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    assert!((r.signals["v"].last().unwrap() - (-2.0 / 2.0)).abs() < 1e-9, "{:?}", r.signals["v"].last());
}

/// A bouncing ball written in Modelica: `when h <= 0 then reinit(v, -e*pre(v))`, against its
/// flights; and an array of states with a `for` loop: a chain of first-order lags.
#[test]
fn when_reinit_and_arrays_of_variables() {
    let mo = r#"
model Ball
  parameter Real g = 9.81;
  parameter Real e = 0.8;
  Real h(start = 1);
  Real v(start = 0);
equation
  der(h) = v;
  der(v) = -g;
  when h <= 0 then
    reinit(v, -e*pre(v));
  end when;
  annotation(experiment(StopTime = 1.5, Interval = 1e-3));
end Ball;
"#;
    let mut json = modelica::import(mo).unwrap();
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    add_scope(&mut json, "hs", "h");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    let (g, e) = (9.81f64, 0.8);
    let t1 = (2.0 / g).sqrt();
    let v1 = e * g * t1;
    let t2 = t1 + 2.0 * v1 / g;
    for (k, &t) in r.t.iter().enumerate() {
        let h = if t < t1 {
            1.0 - g * t * t / 2.0
        } else if t < t2 {
            let s = t - t1;
            v1 * s - g * s * s / 2.0
        } else {
            continue;
        };
        if (t - t1).abs() > 1e-6 {
            assert!((r.signals["hs"][k] - h).abs() < 1e-6, "t = {t}: {} vs {h}", r.signals["hs"][k]);
        }
    }

    // x_1' = (u - x_1)/T, x_i' = (x_{i-1} - x_i)/T: x_3 = 1 - e^(-t/T)(1 + t/T + (t/T)^2/2)
    let mo = r#"
model Lags
  parameter Integer n = 3;
  parameter Real T = 0.5;
  Real x[n](each start = 0);
equation
  der(x[1]) = (1 - x[1]) / T;
  for i in 2:n loop
    der(x[i]) = (x[i - 1] - x[i]) / T;
  end for;
  annotation(experiment(StopTime = 3, Interval = 0.01));
end Lags;
"#;
    let mut json = modelica::import(mo).unwrap();
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    add_scope(&mut json, "y", "x_3");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    for (k, &t) in r.t.iter().enumerate() {
        let s = t / 0.5;
        let exact = 1.0 - (-s).exp() * (1.0 + s + s * s / 2.0);
        assert!((r.signals["y"][k] - exact).abs() < 1e-8, "t = {t}");
    }
}

/// Arrays of connectors and `for` loops in `connect`: a ladder of n resistors in series built
/// in a loop, its connectors an array.
#[test]
fn for_loops_in_connect_and_arrays_of_connectors() {
    let dir = temp_dir("chain");
    std::fs::write(
        dir.join("Chain.mo"),
        r#"model Chain
  parameter Integer n = 4;
  Modelica.Electrical.Analog.Interfaces.Pin p[2];
  Modelica.Electrical.Analog.Basic.Resistor R[n](R = {10, 20, 30, 40});
equation
  connect(p[1], R[1].p);
  for i in 1:n - 1 loop
    connect(R[i].n, R[i + 1].p);
  end for;
  connect(R[n].n, p[2]);
end Chain;
"#,
    )
    .unwrap();
    let main = dir.join("Top.mo");
    std::fs::write(
        &main,
        r#"model Top
  Modelica.Electrical.Analog.Sources.ConstantVoltage V(V = 10);
  Modelica.Electrical.Analog.Basic.Ground G;
  Chain c;
  Modelica.Electrical.Analog.Sensors.CurrentSensor am;
equation
  connect(V.p, am.p);
  connect(am.n, c.p[1]);
  connect(c.p[2], G.p);
  connect(V.n, G.p);
end Top;
"#,
    )
    .unwrap();
    let mut json = modelica::import_file(&main, None).unwrap();
    add_scope(&mut json, "i", "am");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    assert!((r.signals["i"].last().unwrap() - 0.1).abs() < 1e-9);
    let _ = std::fs::remove_dir_all(&dir);
    let e = modelica::import("model M\n Real x;\nequation\n der(x) = 1;\n when x > 1 and x < 2 then\n reinit(x, 0);\n end when;\nend M;").unwrap_err();
    assert!(e.contains("line 5") && e.contains("one comparison"), "{e}");
    let e = modelica::import("model M\n Real x;\n Real y;\nequation\n der(x) = 1;\n y = x;\n when x > 1 then\n reinit(y, 0);\n end when;\nend M;").unwrap_err();
    assert!(e.contains("not a state"), "{e}");
}

/// `initial equation der(C.v) = 0`: the circuit starts in its steady state (the capacitor at
/// the divider's voltage), so its output is constant.
#[test]
fn steady_state_initial_equations() {
    let mo = r#"
model Steady
  Modelica.Electrical.Analog.Sources.ConstantVoltage V(V = 9);
  Modelica.Electrical.Analog.Basic.Resistor R1(R = 100);
  Modelica.Electrical.Analog.Basic.Resistor R2(R = 200);
  Modelica.Electrical.Analog.Basic.Capacitor C(C = 1e-3);
  Modelica.Electrical.Analog.Basic.Ground G;
  Modelica.Electrical.Analog.Sensors.VoltageSensor vm;
initial equation
  der(C.v) = 0;
equation
  connect(V.p, R1.p);
  connect(R1.n, R2.p);
  connect(R2.n, G.p);
  connect(V.n, G.p);
  connect(C.p, R1.n);
  connect(C.n, G.p);
  connect(vm.p, C.p);
  connect(vm.n, G.p);
  annotation(experiment(StopTime = 1));
end Steady;
"#;
    let mut json = modelica::import(mo).unwrap();
    assert_eq!(json["steady_start"], true);
    add_scope(&mut json, "v", "vm");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    for &v in &r.signals["v"] {
        assert!((v - 6.0).abs() < 1e-9, "{v}");
    }
}

/// `output_times`: an adaptive run recorded at given, log-spaced times; refused for a
/// fixed-step solver and for times that do not increase.
#[test]
fn output_at_given_times() {
    let mo = "model D\n Real x(start = 1);\nequation\n der(x) = -x;\n annotation(experiment(StopTime = 10));\nend D;";
    let mut json = modelica::import(mo).unwrap();
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    let times: Vec<f64> = (0..=8).map(|k| 1e-3 * 10f64.powf(k as f64 / 2.0)).collect();
    json["output_times"] = serde_json::json!(times);
    add_scope(&mut json, "y", "x");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    assert_eq!(r.t.len(), times.len());
    for (k, &t) in times.iter().enumerate() {
        assert!((r.t[k] - t).abs() < 1e-15 * t.max(1.0));
        assert!((r.signals["y"][k] - (-t).exp()).abs() < 1e-8, "t = {t}");
    }
    json["solver"] = serde_json::json!("rk4");
    let e = simulate(&prepare_model(&json, None, None).unwrap()).unwrap_err();
    assert!(e.contains("output_times") && e.contains("variable-step"), "{e}");
    json["solver"] = serde_json::json!("dopri45");
    json["output_times"] = serde_json::json!([1.0, 0.5]);
    let e = simulate(&prepare_model(&json, None, None).unwrap()).unwrap_err();
    assert!(e.contains("increase"), "{e}");
}
