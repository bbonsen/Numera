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
