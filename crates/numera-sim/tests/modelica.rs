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
    assert!(e.contains("line 4") && e.contains("not linear"), "{e}");
    let e = modelica::import("model M\n Modelica.Electrical.Analog.Basic.Ground G;\nequation\n G.p.v = 0;\nend M;").unwrap_err();
    assert!(e.contains("line 4") && e.contains("one unknown"), "{e}");
    let e = modelica::import("model M\n Real x;\nequation\n der(x) = -x;\n x = 2;\nend M;").unwrap_err();
    assert!(e.contains("`x` has 2 equations"), "{e}");
    let e = modelica::import("model M\n Real a, b;\nequation\n a = b * b + 1;\n b = a * 2;\nend M;").unwrap_err();
    assert!(e.contains("algebraic loop") && e.contains("not linear"), "{e}");
    let e = modelica::import("model M\n Real x;\nequation\n der(x) = if x > 0 then 1;\nend M;").unwrap_err();
    assert!(e.contains("line 4") && e.contains("if-expression"), "{e}");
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
    let e = modelica::import("model M\n Real x;\nequation\n der(x) = 1;\n when x > 1 and change(x) then\n reinit(x, 0);\n end when;\nend M;").unwrap_err();
    assert!(e.contains("line 5") && e.contains("a comparison"), "{e}");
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

/// Equations that are not solved for their left side: a derivative on the right
/// (`v = der(s)`), an implicit second-order equation (`m*der(v) + d*v + k*s = 0`), the
/// derivative of an expression (`der(L*i)`) and implicit algebraic equations, each solved for
/// its one unknown; against the exact solutions.
#[test]
fn implicit_equations_and_der_of_expressions() {
    let mo = r#"
model Implicit
  parameter Real m = 2, d = 0.5, k = 8, L = 0.5;
  Real s(start = 1), v(start = 0), i(start = 0), y, z;
equation
  v = der(s);
  m*der(v) + d*v + k*s = 0;
  der(L*i) = 1 - 2*i;
  0 = y - 2*s;
  z/3 + y = 1;
  annotation(experiment(StopTime = 5, Interval = 0.01));
end Implicit;
"#;
    let mut json = modelica::import(mo).unwrap();
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    let code = json["blocks"].as_array().unwrap().iter().find(|b| b["id"] == "equations").unwrap()["code"].as_str().unwrap().to_string();
    assert!(code.contains("der_i = ( 1 - 2 * i ) / L;") && code.contains("z = ( 1 - y ) * 3;"), "{code}");
    for (id, from) in [("ys", "s"), ("yi", "i"), ("yy", "equations:4"), ("yz", "equations:5")] {
        add_scope(&mut json, id, from);
    }
    let outs = json["blocks"].as_array().unwrap().iter().find(|b| b["id"] == "equations").unwrap()["outputs"].clone();
    assert_eq!(outs[3], "y", "{outs}");
    assert_eq!(outs[4], "z", "{outs}");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    // s'' + 0.25 s' + 4 s = 0, s(0) = 1, s'(0) = 0
    let (a, w) = (0.125f64, (4.0f64 - 0.125 * 0.125).sqrt());
    for (k, &t) in r.t.iter().enumerate() {
        let s = (-a * t).exp() * ((w * t).cos() + a / w * (w * t).sin());
        assert!((r.signals["ys"][k] - s).abs() < 1e-7, "s({t})");
        assert!((r.signals["yi"][k] - 0.5 * (1.0 - (-4.0 * t).exp())).abs() < 1e-8, "i({t})");
        assert!((r.signals["yy"][k] - 2.0 * s).abs() < 1e-7, "y({t})");
        assert!((r.signals["yz"][k] - 3.0 * (1.0 - 2.0 * s)).abs() < 1e-6, "z({t})");
    }
    for (eqs, says) in [
        ("der(x) + der(y) = 0;\n x = y;", "one per equation"),
        ("der(x*y) = 1;\n y = 2;", "one variable"),
        ("x*y = 1;\n x - y = 0;", "not linear"),
        ("x*y*y = 1;\n der(x) = 1;", "not linear"),
    ] {
        let e = modelica::import(&format!("model M\n Real x, y;\nequation\n {eqs}\nend M;")).unwrap_err();
        assert!(e.contains(says) && e.contains("line 4"), "{eqs}: {e}");
    }
}

/// Records: parameters grouped in a record (with defaults that use each other, changed by
/// modifiers and by the record's constructor), a record of variables, and a record inside a
/// model used as a component, named through it (`s.d.tau`).
#[test]
fn records_of_parameters_and_variables() {
    let mo = r#"
record Data
  parameter Real R = 100;
  parameter Real C = 1e-3;
  parameter Real tau = R*C;
end Data;
record Point
  Real x;
  Real y;
end Point;
model Stage
  parameter Data d;
  Modelica.Electrical.Analog.Interfaces.Pin p;
  Modelica.Electrical.Analog.Basic.Resistor R1(R = d.R);
  Modelica.Electrical.Analog.Basic.Capacitor C1(C = d.C, v(start = 1));
  Modelica.Electrical.Analog.Basic.Ground G;
equation
  connect(p, R1.p);
  connect(R1.p, C1.p);
  connect(R1.n, G.p);
  connect(C1.n, G.p);
end Stage;
model Rec
  parameter Data e = Data(C = 2e-3);
  Stage s(d(R = 200));
  Point q(x(start = 1));
  Modelica.Electrical.Analog.Sensors.VoltageSensor vm;
  Modelica.Electrical.Analog.Basic.Ground G;
equation
  connect(vm.p, s.p);
  connect(vm.n, G.p);
  der(q.x) = -q.x / e.tau;
  q.y = 2*q.x + s.d.tau;
  annotation(experiment(StopTime = 1, Interval = 0.01));
end Rec;
"#;
    assert_eq!(modelica::models(mo).unwrap(), ["Stage", "Rec"]);
    let mut json = modelica::import(mo).unwrap();
    let init = json["init"].as_str().unwrap().to_string();
    assert!(init.contains("s_d_R = 200;") && init.contains("s_d_tau = s_d_R*s_d_C;") && init.contains("e_C = 2e-3;"), "{init}");
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    add_scope(&mut json, "v", "vm");
    add_scope(&mut json, "x", "q_x");
    add_scope(&mut json, "y", "equations:2");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    for (k, &t) in r.t.iter().enumerate() {
        // R C = 0.2 s in the stage; e.tau = 100 × 2e-3 = 0.2 s
        let ex = (-5.0 * t).exp();
        assert!((r.signals["v"][k] - ex).abs() < 1e-7, "v({t})");
        assert!((r.signals["x"][k] - ex).abs() < 1e-8, "x({t})");
        assert!((r.signals["y"][k] - 2.0 * ex - 0.2).abs() < 1e-8, "y({t})");
    }
    let e = modelica::import("record D\n Real a;\nequation\n a = 1;\nend D;\nmodel M\n D d;\nend M;").unwrap_err();
    assert!(e.contains("record D") && e.contains("only declarations"), "{e}");
    let e = modelica::import_model("record D\n parameter Real a = 1;\nend D;\nmodel M\nend M;", Some("D")).unwrap_err();
    assert!(e.contains("is a record"), "{e}");
}

/// `connect` of whole arrays (an array of components to another, an array of connectors to
/// components) and of ranges (`R[1:2].n` to `R[2:3].p`): the currents of the resulting
/// networks.
#[test]
fn connect_on_arrays_and_ranges() {
    let mo = r#"
model Bank
  Modelica.Electrical.Analog.Interfaces.Pin p[2];
  Modelica.Electrical.Analog.Interfaces.Pin n[2];
  Modelica.Electrical.Analog.Basic.Resistor R[2](R = {100, 100});
equation
  connect(p, R.p);
  connect(R.n, n);
end Bank;
model Arr
  Modelica.Electrical.Analog.Sources.ConstantVoltage V(V = 12);
  Modelica.Electrical.Analog.Basic.Ground G;
  Modelica.Electrical.Analog.Sensors.CurrentSensor am;
  Modelica.Electrical.Analog.Sensors.CurrentSensor bm;
  Modelica.Electrical.Analog.Basic.Resistor R[3](R = {10, 20, 30});
  Modelica.Electrical.Analog.Basic.Resistor P[2](R = {30, 30});
  Modelica.Electrical.Analog.Basic.Resistor Q[2](R = {30, 90});
  Bank b;
equation
  connect(V.p, am.p);
  connect(am.n, R[1].p);
  connect(R[1:2].n, R[2:3].p);
  connect(P.n, Q.p);
  connect(R[3].n, P[1].p);
  connect(R[3].n, P[2].p);
  connect(Q[1].n, G.p);
  connect(Q[2].n, G.p);
  connect(V.p, bm.p);
  connect(bm.n, b.p[1]);
  connect(bm.n, b.p[2]);
  connect(b.n[1], G.p);
  connect(b.n[2], G.p);
  connect(V.n, G.p);
end Arr;
"#;
    let mut json = modelica::import(mo).unwrap();
    add_scope(&mut json, "ia", "am");
    add_scope(&mut json, "ib", "bm");
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    // 10 + 20 + 30 in series, then (30 + 30) ∥ (30 + 90) = 40: 100 Ω; the bank 100 ∥ 100
    assert!((r.signals["ia"].last().unwrap() - 0.12).abs() < 1e-9, "{}", r.signals["ia"].last().unwrap());
    assert!((r.signals["ib"].last().unwrap() - 0.24).abs() < 1e-9, "{}", r.signals["ib"].last().unwrap());
    let e = modelica::import("model M\n Modelica.Electrical.Analog.Basic.Resistor R[3];\nequation\n connect(R[1:2].n, R[1:3].p);\nend M;").unwrap_err();
    assert!(e.contains("line 4") && e.contains("2 and 3 elements"), "{e}");
    let e = modelica::import("model M\n Modelica.Electrical.Analog.Basic.Resistor R[3];\n Modelica.Electrical.Analog.Basic.Resistor S[2];\nequation\n connect(R.n, S.p);\nend M;").unwrap_err();
    assert!(e.contains("line 5") && e.contains("3 elements"), "{e}");
}

/// More of the Standard Library: a conductor and a heating resistor warming a heat capacitor
/// through a heat-flow sensor, cooled through a thermal resistor; body radiation between two
/// temperatures; a rack driven through `IdealGearR2T`; and the signal blocks Feedback,
/// FirstOrder, Add, Product and Limiter in a loop. Against the exact solutions.
#[test]
fn more_standard_library_counterparts() {
    let mo = r#"
model Heating
  import Modelica.Electrical.Analog.Basic;
  import Modelica.Thermal.HeatTransfer;
  Modelica.Electrical.Analog.Sources.ConstantVoltage V(V = 10);
  Basic.Conductor Gc(G = 0.1);
  Basic.HeatingResistor H(R_ref = 10, T_ref = 293.15, alpha = 0);
  Basic.Ground G;
  HeatTransfer.Sensors.HeatFlowSensor q;
  HeatTransfer.Components.HeatCapacitor C(C = 100, T(start = 293.15));
  HeatTransfer.Components.ThermalResistor Rth(R = 4);
  HeatTransfer.Sources.FixedTemperature amb(T = 293.15);
  HeatTransfer.Sources.FixedTemperature hot(T = 400);
  HeatTransfer.Sources.FixedTemperature cold(T = 300);
  HeatTransfer.Sensors.HeatFlowSensor qr;
  HeatTransfer.Components.BodyRadiation rad(Gr = 0.5);
  HeatTransfer.Sensors.TemperatureSensor T;
equation
  connect(V.p, Gc.p);
  connect(Gc.n, H.p);
  connect(H.n, G.p);
  connect(V.n, G.p);
  connect(H.heatPort, q.port_a);
  connect(q.port_b, C.port);
  connect(C.port, Rth.port_a);
  connect(Rth.port_b, amb.port);
  connect(T.port, C.port);
  connect(hot.port, qr.port_a);
  connect(qr.port_b, rad.port_a);
  connect(rad.port_b, cold.port);
  annotation(experiment(StopTime = 100, Interval = 1));
end Heating;
"#;
    let mut json = modelica::import(mo).unwrap();
    let res = json["blocks"].as_array().unwrap().iter().find(|b| b["id"] == "Gc").unwrap().clone();
    assert_eq!((res["type"].as_str(), res["R"].as_f64()), (Some("Resistor"), Some(10.0)));
    assert!(json["links"].as_array().unwrap().iter().any(|l| l.to_string().contains("H.heat")), "{}", json["links"]);
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    for (id, from) in [("yq", "q"), ("yt", "T"), ("yr", "qr")] {
        add_scope(&mut json, id, from);
    }
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    // 0.5 A through 10 Ω: 2.5 W; C T' = 2.5 − (T − T0) / 4
    let qrad = 0.5 * 5.670374419e-8 * (400f64.powi(4) - 300f64.powi(4));
    for (k, &t) in r.t.iter().enumerate() {
        assert!((r.signals["yq"][k] - 2.5).abs() < 1e-9, "q({t}) = {}", r.signals["yq"][k]);
        assert!((r.signals["yt"][k] - 293.15 - 10.0 * (1.0 - (-t / 400.0).exp())).abs() < 1e-7, "T({t})");
        assert!((r.signals["yr"][k] - qrad).abs() < 1e-9 * qrad, "radiation {}", r.signals["yr"][k]);
    }

    let mo = r#"
model Rack
  Modelica.Blocks.Sources.Constant c(k = 2);
  Modelica.Mechanics.Rotational.Sources.Torque tq;
  Modelica.Mechanics.Rotational.Components.Inertia J(J = 0.01);
  Modelica.Mechanics.Rotational.Components.IdealGearR2T gear(ratio = 50);
  Modelica.Mechanics.Translational.Components.Mass m(m = 1);
  Modelica.Mechanics.Translational.Sensors.PositionSensor s;
equation
  connect(c.y, tq.tau);
  connect(tq.flange, J.flange_a);
  connect(J.flange_b, gear.flangeR);
  connect(gear.flangeT, m.flange_a);
  connect(s.flange, m.flange_b);
end Rack;
"#;
    let mut json = modelica::import(mo).unwrap();
    add_scope(&mut json, "ys", "s");
    let r = simulate(&prepare_model(&json, None, None).unwrap());
    let r = match r {
        Ok(r) => r,
        Err(e) => panic!("{e}: {json}"),
    };
    // 2 N m × 50 /m = 100 N on m + J ratio² = 26 kg
    let n = r.t.len() - 1;
    assert!((r.signals["ys"][n] - 0.5 * 100.0 / 26.0 * r.t[n] * r.t[n]).abs() < 1e-6, "{}", r.signals["ys"][n]);

    let mo = r#"
model Loop
  Modelica.Blocks.Sources.Constant r(k = 3);
  Modelica.Blocks.Math.Feedback e;
  Modelica.Blocks.Continuous.FirstOrder p(k = 2, T = 0.5);
  Modelica.Blocks.Math.Add a;
  Modelica.Blocks.Math.Product sq;
  Modelica.Blocks.Nonlinear.Limiter lim(uMax = 1, uMin = -1);
equation
  connect(r.y, e.u1);
  connect(p.y, e.u2);
  connect(e.y, p.u);
  connect(r.y, a.u1);
  connect(p.y, a.u2);
  connect(p.y, sq.u1);
  connect(p.y, sq.u2);
  connect(sq.y, lim.u);
  annotation(experiment(StopTime = 2, Interval = 0.01));
end Loop;
"#;
    let mut json = modelica::import(mo).unwrap();
    for (id, from) in [("yp", "p"), ("ya", "a"), ("yl", "lim")] {
        add_scope(&mut json, id, from);
    }
    json["solver"] = serde_json::json!("dopri45");
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    for (k, &t) in r.t.iter().enumerate() {
        // y' = (2 (3 − y) − y) / 0.5: y = 2 (1 − e^(−6t))
        let y = 2.0 * (1.0 - (-6.0 * t).exp());
        assert!((r.signals["yp"][k] - y).abs() < 1e-8, "y({t})");
        assert!((r.signals["ya"][k] - 3.0 - y).abs() < 1e-8, "a({t})");
        assert!((r.signals["yl"][k] - (y * y).min(1.0)).abs() < 1e-7, "lim({t})");
    }
    // with a start value it is a state space (blocks_with_start_values_and_more_sources)
    let m = modelica::import("model M\n Modelica.Blocks.Continuous.FirstOrder p(k = 2, T = 1, y_start = 1);\nend M;").unwrap();
    assert_eq!(m["blocks"][0]["type"], "state_space");
    assert_eq!(m["blocks"][0]["x0"], serde_json::json!([1.0]));
}

/// The output of the equations block that computes the variable `x`.
fn eq_out(json: &serde_json::Value, x: &str) -> String {
    let b = json["blocks"].as_array().unwrap().iter().find(|b| b["id"] == "equations").unwrap();
    let outs = b["outputs"].as_array().unwrap();
    let k = outs.iter().position(|o| o == x).unwrap_or_else(|| panic!("no output {x}: {outs:?}"));
    if outs.len() > 1 { format!("equations:{}", k + 1) } else { "equations".into() }
}

fn sim_with(mut json: serde_json::Value, scopes: &[(&str, &str)]) -> SimResult {
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    for (id, x) in scopes {
        let from = if json["blocks"].as_array().unwrap().iter().any(|b| b["id"] == *x) { x.to_string() } else { eq_out(&json, x) };
        add_scope(&mut json, id, &from);
    }
    simulate(&prepare_model(&json, None, None).unwrap()).unwrap()
}

/// if-expressions (with `elseif`, `and`, `not`, `noEvent`), an `if` equation and an
/// `algorithm` section, against what they compute.
#[test]
fn if_expressions_if_equations_and_algorithms() {
    let mo = r#"
model Switching
  parameter Real T = 0.5;
  Real x(start = 0), u, w, a, b, y, z;
equation
  u = if time < 1 then 1 elseif time < 2 and not time < 1.5 then -1 else noEvent(if time >= 3 then 2 else 0);
  der(x) = (u - x) / T;
  if time < 1 then
    a = 1;
    b = 2 * x;
  elseif time < 2 then
    a = 2;
    b = -x;
  else
    a = 3;
    b = smooth(0, x * x);
  end if;
  w = a + b;
algorithm
  y := 0;
  if time > 0.5 then
    y := 2 * w;
  end if;
  z := y + (if x > 0.3 then 1 else 0);
  annotation(experiment(StopTime = 4, Interval = 0.005));
end Switching;
"#;
    let json = modelica::import(mo).unwrap();
    let r = sim_with(json, &[("xs", "x"), ("us", "u"), ("ws", "w"), ("ys", "y"), ("zs", "z")]);
    let u = |t: f64| if t < 1.0 { 1.0 } else if (1.5..2.0).contains(&t) { -1.0 } else if t >= 3.0 { 2.0 } else { 0.0 };
    for (k, &t) in r.t.iter().enumerate() {
        // away from the switching times, where the output points may sit on either side
        if [0.5, 1.0, 1.5, 2.0, 3.0].iter().any(|s| (t - s).abs() < 1e-6) {
            continue;
        }
        let x = r.signals["xs"][k];
        assert_eq!(r.signals["us"][k], u(t), "u({t})");
        let w = if t < 1.0 { 1.0 + 2.0 * x } else if t < 2.0 { 2.0 - x } else { 3.0 + x * x };
        assert!((r.signals["ws"][k] - w).abs() < 1e-12, "w({t})");
        let y = if t > 0.5 { 2.0 * w } else { 0.0 };
        assert!((r.signals["ys"][k] - y).abs() < 1e-12, "y({t})");
        assert!((r.signals["zs"][k] - y - if x > 0.3 { 1.0 } else { 0.0 }).abs() < 1e-12, "z({t})");
    }
    // x follows u: 1 - e^(-t/T) up to t = 1
    let k = r.t.iter().position(|&t| t >= 0.8).unwrap();
    assert!((r.signals["xs"][k] - (1.0 - (-r.t[k] / 0.5f64).exp())).abs() < 1e-7);

    for (src, says) in [
        ("if time < 1 then\n x = 1;\n else\n y = 1;\n end if;", "different equations"),
        ("if time < 1 then\n x = 1;\n end if;", "`else`"),
        ("x = 1;\nalgorithm\n y := 2 * q;\n q := 1;", "used before"),
        ("x = 1;\nalgorithm\n if time < 1 then\n y := 1;\n end if;", "without `else`"),
        ("x = 1;\nalgorithm\n y := 0;\n while y < 2 loop\n y := y + 1;\n end while;", "`while` in an algorithm"),
    ] {
        let e = modelica::import(&format!("model M\n Real x, y, q;\nequation\n {src}\nend M;")).unwrap_err();
        assert!(e.contains(says), "{src}: {e}");
    }
}

/// `when` with `and`, `or` and `not`, `elsewhen`, and two `when`s that reset one state: a
/// point bouncing between a floor and a ceiling.
#[test]
fn compound_when_conditions_and_elsewhen() {
    let mo = r#"
model Box
  Real h(start = 0.25), v(start = 1);
equation
  der(h) = v;
  der(v) = 0;
  when h <= 0 and v < 0 then
    reinit(v, -pre(v));
  elsewhen not h < 1 or h > 2 then
    reinit(v, -pre(v));
  end when;
  annotation(experiment(StopTime = 4.5, Interval = 0.01));
end Box;
"#;
    let json = modelica::import(mo).unwrap();
    let r = sim_with(json, &[("hs", "h"), ("vs", "v")]);
    // a triangle wave between 0 and 1, speed 1, from 0.25 going up
    for (k, &t) in r.t.iter().enumerate() {
        let p = (t + 0.25) % 2.0;
        let h = if p < 1.0 { p } else { 2.0 - p };
        assert!((r.signals["hs"][k] - h).abs() < 1e-6, "h({t}) = {} vs {h}", r.signals["hs"][k]);
    }
    let n = r.t.len() - 1;
    // bounces at 0.75 (ceiling), 1.75 (floor), 2.75 (ceiling), 3.75 (floor): going up at 4.5
    assert_eq!(r.signals["vs"][n], 1.0);
    let k = r.t.iter().position(|&t| t >= 3.0).unwrap();
    assert_eq!(r.signals["vs"][k], -1.0);
    let e = modelica::import("model M\n Real h(start = 1), v;\nequation\n der(h) = v;\n der(v) = -1;\n when h <= 0 and sample(0, 1) then\n reinit(v, 0);\n end when;\nend M;").unwrap_err();
    assert!(e.contains("line 6") && e.contains("`and`"), "{e}");
}

/// Systems of equations linear in several unknowns, solved together: given as implicit
/// equations, and as explicit ones in an algebraic loop.
#[test]
fn systems_of_linear_equations() {
    let mo = r#"
model Systems
  parameter Real k = 2;
  Real x(start = 1), a, b, c, d, e;
equation
  der(x) = -a;
  a + b = x;
  a - k*b = time;
  c = d / 2 + 1;
  d = c - e;
  e = 3 * x;
  annotation(experiment(StopTime = 2, Interval = 0.01));
end Systems;
"#;
    let json = modelica::import(mo).unwrap();
    let code = json["blocks"].as_array().unwrap().iter().find(|b| b["id"] == "equations").unwrap()["code"].as_str().unwrap().to_string();
    assert!(code.contains("nm_s1_1_1") && code.contains("nm_s2_1_1"), "{code}");
    let r = sim_with(json, &[("xs", "x"), ("as", "a"), ("bs", "b"), ("cs", "c"), ("ds", "d")]);
    // a = (2x + t)/3, b = (x - t)/3; x' = -(2x + t)/3: x = A e^(-2t/3) - t/2 + 3/4, A = 1/4
    // c = d/2 + 1, d = c - 3x: c = 2 - 3x, d = 2 - 6x
    for (k, &t) in r.t.iter().enumerate() {
        let x = 0.25 * (-2.0 * t / 3.0).exp() - t / 2.0 + 0.75;
        assert!((r.signals["xs"][k] - x).abs() < 1e-8, "x({t})");
        assert!((r.signals["as"][k] - (2.0 * x + t) / 3.0).abs() < 1e-8, "a({t})");
        assert!((r.signals["bs"][k] - (x - t) / 3.0).abs() < 1e-8, "b({t})");
        assert!((r.signals["cs"][k] - (2.0 - 3.0 * x)).abs() < 1e-7, "c({t})");
        assert!((r.signals["ds"][k] - (2.0 - 6.0 * x)).abs() < 1e-7, "d({t})");
    }
    let e = modelica::import("model M\n Real a, b, c;\nequation\n a + b + c = 1;\n a - b = 0;\nend M;").unwrap_err();
    assert!(e.contains("2 equations in 3 unknowns"), "{e}");
}

/// More of Modelica.Blocks: SecondOrder, Derivative, TransferFunction, PI, PID, Abs, Sign,
/// DeadZone and Pulse become Numera blocks with the same responses.
#[test]
fn more_standard_library_blocks() {
    let src = r#"
model Blocks2
  Modelica.Blocks.Sources.Step st(startTime = 0.5);
  Modelica.Blocks.Continuous.SecondOrder so(k = 2, w = 10, D = 0.5);
  Modelica.Blocks.Continuous.TransferFunction tf(b = {1}, a = {0.2, 1});
  Modelica.Blocks.Continuous.Derivative de(k = 1, T = 0.1);
  Modelica.Blocks.Continuous.PI pi(k = 2, T = 0.5);
  Modelica.Blocks.Continuous.PID pid(k = 1, Ti = 0.5, Td = 0.1, Nd = 10);
  Modelica.Blocks.Sources.Sine sn(amplitude = 2, f = 1);
  Modelica.Blocks.Math.Abs ab;
  Modelica.Blocks.Math.Sign sg;
  Modelica.Blocks.Nonlinear.DeadZone dz(uMax = 1);
  Modelica.Blocks.Sources.Pulse pu(amplitude = 3, width = 25, period = 0.4, startTime = 0.1);
equation
  connect(st.y, so.u);
  connect(st.y, tf.u);
  connect(st.y, de.u);
  connect(st.y, pi.u);
  connect(st.y, pid.u);
  connect(sn.y, ab.u);
  connect(sn.y, sg.u);
  connect(sn.y, dz.u);
end Blocks2;
"#;
    let model = numera_sim::physical::modelica::import(src).unwrap();
    let b = |id: &str| model["blocks"].as_array().unwrap().iter().find(|b| b["id"] == id).unwrap().clone();
    assert_eq!(b("so")["den"], serde_json::json!([1.0, 10.0, 100.0]));
    assert_eq!(b("pid")["kd"], serde_json::json!(0.1));
    assert_eq!(b("dz")["start"], serde_json::json!(-1.0));
    assert_eq!(b("pu")["duty"], serde_json::json!(0.25));
    let mut m = model.clone();
    m["dt"] = serde_json::json!(1e-3);
    m["t_end"] = serde_json::json!(2.0);
    m["solver"] = serde_json::json!("rk4");
    let ids = ["so", "tf", "de", "pi", "pid", "ab", "sg", "dz", "pu"];
    let blocks = m["blocks"].as_array_mut().unwrap();
    for id in ids {
        blocks.push(serde_json::json!({"id": format!("s_{id}"), "type": "scope"}));
    }
    let conns = m["connections"].as_array_mut().unwrap();
    for id in ids {
        conns.push(serde_json::json!([id, format!("s_{id}")]));
    }
    let r = numera_sim::simulate(&numera_sim::parse_model(&m.to_string()).unwrap()).unwrap();
    let at = |id: &str, t: f64| r.signals[&format!("s_{id}")][r.t.iter().position(|&x| x >= t - 1e-12).unwrap()];
    let tau: f64 = 1.5 - 0.5;
    // SecondOrder, w = 10, D = 0.5: 2 (1 - e^(-5t) (cos wd t + 5/wd sin wd t))
    let wd = 75f64.sqrt();
    let so = 2.0 * (1.0 - (-5.0 * tau).exp() * ((wd * tau).cos() + 5.0 / wd * (wd * tau).sin()));
    assert!((at("so", 1.5) - so).abs() < 1e-4, "{} {so}", at("so", 1.5));
    assert!((at("tf", 1.5) - (1.0 - (-tau / 0.2).exp())).abs() < 1e-4);
    // the derivative of a step through 1/(0.1 s + 1): 10 e^(-10 t)
    assert!((at("de", 0.6) - 10.0 * (-1.0f64).exp()).abs() < 1e-2, "{}", at("de", 0.6));
    // PI: 2 (1 + t / 0.5)
    assert!((at("pi", 1.5) - 2.0 * (1.0 + tau / 0.5)).abs() < 1e-3);
    // PID: 1 + t / 0.5 + Td (Nd/Td) e^(-(Nd/Td) t) = 1 + 2 t + 10 e^(-100 t)
    assert!((at("pid", 1.5) - (1.0 + 2.0 * tau)).abs() < 1e-3, "{}", at("pid", 1.5));
    let sine = |t: f64| 2.0 * (2.0 * std::f64::consts::PI * t).sin();
    for t in [0.1, 0.3, 0.6, 0.9] {
        assert!((at("ab", t) - sine(t).abs()).abs() < 1e-9);
        assert_eq!(at("sg", t), sine(t).signum());
        let dz = if sine(t) > 1.0 { sine(t) - 1.0 } else if sine(t) < -1.0 { sine(t) + 1.0 } else { 0.0 };
        assert!((at("dz", t) - dz).abs() < 1e-9, "{t}: {} {dz}", at("dz", t));
    }
    // high for 0.1 s of every 0.4 s from 0.1 s
    for (t, y) in [(0.05, 0.0), (0.15, 3.0), (0.25, 0.0), (0.55, 3.0), (0.65, 0.0)] {
        assert_eq!(at("pu", t), y, "pulse at {t}");
    }
}

/// Whole-array equations and `for` loops in algorithms: `der(x) = -k .* x` with `Real x[3]`
/// is three equations (each x_i = x0_i e^(-k_i t)), `sum`, an array literal, and a running
/// sum and a product built by a `for` loop.
#[test]
fn whole_array_equations_and_for_loops_in_algorithms() {
    let mo = r#"
model Arrays
  parameter Integer n = 3;
  parameter Real k[n] = {1, 2, 4};
  Real x[n](start = {1, 2, 3});
  Real v[n], total, s, p;
equation
  der(x) = -k .* x;
  v = {10, 20, 30} + x;
  total = sum(x);
algorithm
  s := 0;
  p := 1;
  for i in 1:n loop
    s := s + i * x[i];
    p := p * v[i];
  end for;
  annotation(experiment(StopTime = 1, Interval = 0.01));
end Arrays;
"#;
    let json = modelica::import(mo).unwrap();
    let r = sim_with(json, &[("x1", "x_1"), ("x3", "x_3"), ("v2", "v_2"), ("tot", "total"), ("ss", "s"), ("pp", "p")]);
    for (j, &t) in r.t.iter().enumerate() {
        let x = [(-t).exp(), 2.0 * (-2.0 * t).exp(), 3.0 * (-4.0 * t).exp()];
        assert!((r.signals["x1"][j] - x[0]).abs() < 1e-8 && (r.signals["x3"][j] - x[2]).abs() < 1e-8, "x({t})");
        assert!((r.signals["v2"][j] - 20.0 - x[1]).abs() < 1e-8);
        assert!((r.signals["tot"][j] - x.iter().sum::<f64>()).abs() < 1e-8);
        assert!((r.signals["ss"][j] - (x[0] + 2.0 * x[1] + 3.0 * x[2])).abs() < 1e-8);
        let p = (10.0 + x[0]) * (20.0 + x[1]) * (30.0 + x[2]);
        assert!((r.signals["pp"][j] - p).abs() < 1e-6 * p, "p({t})");
    }
    // arrays of different lengths are named
    let e = modelica::import("model B\n  Real x[2](start = {1, 1}), y[3];\nequation\n  der(x) = -x;\n  y = x;\nend B;").unwrap_err();
    assert!(e.contains("the arrays `y` and `x` have 3 and 2 elements"), "{e}");
}

/// Modelica.Blocks with start values (they become state spaces with MSL's equations), and
/// Ramp, TimeTable, Add3, Max, Min, SlewRateLimiter, LimIntegrator and FixedDelay, against
/// their exact responses.
#[test]
fn blocks_with_start_values_and_more_sources() {
    let src = r#"
model Blocks3
  Modelica.Blocks.Sources.Constant one(k = 1);
  Modelica.Blocks.Sources.Constant zero(k = 0);
  Modelica.Blocks.Continuous.FirstOrder fo(k = 2, T = 0.5, y_start = 1, initType = Modelica.Blocks.Types.Init.InitialOutput);
  Modelica.Blocks.Continuous.SecondOrder so(k = 1, w = 2, D = 0.5, y_start = 1, yd_start = 0);
  Modelica.Blocks.Continuous.PI pi(k = 2, T = 0.5, x_start = 1);
  Modelica.Blocks.Continuous.PID pid(k = 1, Ti = 0.5, Td = 0.1, Nd = 10, xi_start = 0.5, xd_start = 1);
  Modelica.Blocks.Continuous.Derivative de(k = 1, T = 0.1, x_start = 0.5);
  Modelica.Blocks.Sources.Ramp ra(height = 2, duration = 1, offset = 0.5, startTime = 0.2);
  Modelica.Blocks.Sources.TimeTable tt(table = [0, 0; 1, 2; 2, 1], offset = 1);
  Modelica.Blocks.Sources.Sine sn(amplitude = 2, f = 1);
  Modelica.Blocks.Math.Add3 a3;
  Modelica.Blocks.Math.Max mx;
  Modelica.Blocks.Math.Min mn;
  Modelica.Blocks.Sources.Step st(startTime = 0.5);
  Modelica.Blocks.Nonlinear.SlewRateLimiter sr(Rising = 1);
  Modelica.Blocks.Sources.Constant two(k = 2);
  Modelica.Blocks.Continuous.LimIntegrator li(outMax = 1);
  Modelica.Blocks.Nonlinear.FixedDelay fd(delayTime = 0.3);
equation
  connect(one.y, fo.u);
  connect(zero.y, so.u);
  connect(one.y, pi.u);
  connect(one.y, pid.u);
  connect(one.y, de.u);
  connect(one.y, a3.u1);
  connect(sn.y, a3.u2);
  connect(ra.y, a3.u3);
  connect(sn.y, mx.u1);
  connect(one.y, mx.u2);
  connect(sn.y, mn.u1);
  connect(one.y, mn.u2);
  connect(st.y, sr.u);
  connect(two.y, li.u);
  connect(sn.y, fd.u);
end Blocks3;
"#;
    let mut m = modelica::import(src).unwrap();
    m["dt"] = serde_json::json!(1e-3);
    m["t_end"] = serde_json::json!(3.0);
    m["solver"] = serde_json::json!("rk4");
    let ids = ["fo", "so", "pi", "pid", "de", "ra", "tt", "a3", "mx", "mn", "sr", "li", "fd"];
    for id in ids {
        add_scope(&mut m, &format!("s_{id}"), id);
    }
    let r = simulate(&parse_model(&m.to_string()).unwrap()).unwrap();
    let at = |id: &str, t: f64| r.signals[&format!("s_{id}")][r.t.iter().position(|&x| x >= t - 1e-12).unwrap()];
    let sine = |t: f64| 2.0 * (2.0 * std::f64::consts::PI * t).sin();
    let ramp = |t: f64| 0.5 + 2.0 * ((t - 0.2) / 1.0).clamp(0.0, 1.0);
    let s3 = 3f64.sqrt();
    for t in [0.0, 0.1, 0.35, 0.8, 1.3, 2.0, 2.7] {
        let close = |id: &str, want: f64, tol: f64| assert!((at(id, t) - want).abs() < tol, "{id}({t}) = {}, expected {want}", at(id, t));
        close("fo", 2.0 - (-t / 0.5f64).exp(), 1e-9);
        close("so", (-t).exp() * ((s3 * t).cos() + (s3 * t).sin() / s3), 1e-9);
        close("pi", 2.0 * (2.0 + 2.0 * t), 1e-9);
        close("pid", 1.5 + 2.0 * t, 1e-9);
        close("de", 5.0 * (-10.0 * t).exp(), 1e-7);
        close("ra", ramp(t), 1e-12);
        let tt = if t <= 1.0 { 2.0 * t } else { 2.0 - (t - 1.0) };
        close("tt", 1.0 + tt, 1e-12);
        close("a3", 1.0 + sine(t) + ramp(t), 1e-12);
        close("mx", sine(t).max(1.0), 1e-12);
        close("mn", sine(t).min(1.0), 1e-12);
        close("sr", (t - 0.5).clamp(0.0, 1.0), 2e-3);
        close("li", (2.0 * t).min(1.0), 1e-9);
        close("fd", if t < 0.3 { 0.0 } else { sine(t - 0.3) }, 2e-2);
    }
    // the table extrapolates through its last two points: 1 + (1 - (3 - 2)) = 1 at 3 s
    assert!((r.signals["s_tt"].last().unwrap() - 1.0).abs() < 1e-9);
    for (decl, says) in [
        ("Modelica.Blocks.Continuous.FirstOrder f(initType = Modelica.Blocks.Types.Init.SteadyState);", "SteadyState depends on the input"),
        ("Modelica.Blocks.Continuous.PI f(initType = Modelica.Blocks.Types.Init.InitialOutput, y_start = 1);", "InitialOutput depends on the input"),
        ("Modelica.Blocks.Continuous.TransferFunction f(b = {1}, a = {1, 1}, x_start = {1});", "transfer function is imported starting from rest"),
        ("Modelica.Blocks.Sources.Ramp f(duration = 0);", "duration > 0"),
        ("Modelica.Blocks.Sources.TimeTable f(table = [0, 1; 0, 2]);", "times must increase"),
    ] {
        let e = modelica::import(&format!("model E\n  {decl}\nend E;")).unwrap_err();
        assert!(e.contains(says), "{decl}: {e}");
    }
}
