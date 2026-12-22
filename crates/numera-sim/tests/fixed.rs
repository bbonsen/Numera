//! Fixed-point C of a subsystem against the floating-point simulation of its test bench.

use numera_sim::firmware::fixed::{generate_fixed, FixedOptions};
use numera_sim::parse_model;
use std::process::Command;

/// A PI controller with limits, a comparison and a product, controlling a first-order plant
/// that follows a sine.
const LOOP: &str = r#"{"name":"loop","dt":0.001,"t_end":3,"solver":"rk4","blocks":[
    {"id":"ref","type":"sine","amplitude":1.5,"frequency":0.7,"bias":0.5},
    {"id":"ctrl","type":"subsystem","blocks":[
        {"id":"r","type":"inport"},{"id":"y","type":"inport"},
        {"id":"e","type":"sum","signs":"+-"},
        {"id":"kp","type":"gain","k":2.5},
        {"id":"i","type":"discrete_integrator","k":8},
        {"id":"pi","type":"sum","signs":"++"},
        {"id":"lim","type":"saturation","lower":-4,"upper":4},
        {"id":"pos","type":"relational","op":">"},
        {"id":"zero","type":"constant","value":0},
        {"id":"sq","type":"product"},
        {"id":"mag","type":"abs"},
        {"id":"big","type":"min_max","function":"max","inputs":2},
        {"id":"old","type":"unit_delay"},
        {"id":"pick","type":"switch","threshold":0.5},
        {"id":"u","type":"outport"},{"id":"above","type":"outport"},{"id":"energy","type":"outport"},{"id":"held","type":"outport"}],
     "connections":[["r","e:1"],["y","e:2"],["e","kp"],["e","i"],["kp","pi:1"],["i","pi:2"],["pi","lim"],["lim","u"],
        ["e","pos:1"],["zero","pos:2"],["pos","above"],["e","sq:1"],["e","sq:2"],["sq","energy"],
        ["e","mag"],["mag","big:1"],["old","big:2"],["big","old"],["e","pick:1"],["pos","pick:2"],["zero","pick:3"],["pick","held"]]},
    {"id":"plant","type":"transfer_fn","num":[1],"den":[0.2,1]},
    {"id":"view","type":"scope"}],
  "connections":[["ref","ctrl:1"],["plant","ctrl:2"],["ctrl:1","plant"],["ctrl:1","view"]]}"#;

fn host_cc() -> Option<&'static str> {
    let cc = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok());
    if cc.is_none() {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "no C compiler");
    }
    cc
}

/// Compile the code and its test, and run the test: its output, and whether it passed.
fn replay(word: u32) -> Option<(String, bool, numera_sim::firmware::fixed::FixedCode)> {
    let cc = host_cc()?;
    let code = generate_fixed(&parse_model(LOOP).unwrap(), "ctrl", &FixedOptions { word, ..Default::default() }).unwrap();
    let d = std::env::temp_dir().join(format!("numera_fixed_{word}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (f, body) in &code.files {
        std::fs::write(d.join(f), body).unwrap();
    }
    let exe = d.join("replay");
    let out = Command::new(cc)
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-Wconversion", "-O2"])
        .arg(d.join("ctrl_fx.c"))
        .arg(d.join("ctrl_fx_test.c"))
        .arg("-o")
        .arg(&exe)
        .arg("-lm")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new(&exe).output().unwrap();
    std::fs::remove_dir_all(&d).unwrap();
    Some((String::from_utf8(run.stdout).unwrap(), run.status.success(), code))
}

#[test]
fn sixteen_bit_code_follows_the_simulation() {
    let Some((out, passed, code)) = replay(16) else { return };
    assert!(passed, "{out}");
    let u = code.outputs.iter().find(|p| p.name == "u").unwrap();
    // the stated tolerance is a small part of the range
    assert!(u.tolerance < 0.02, "{}", u.tolerance);
    let e = code.signals.iter().find(|s| s.name == "e").unwrap();
    assert_eq!(e.format.word, 16);
    assert!(e.range.0 < 0.0 && e.range.1 > 0.0);
    // the header names every format; the code uses no floating point
    let h = &code.files[0].1;
    assert!(h.contains("int32_t u;") && h.contains("#define CTRL_FX_IN_R_FRAC"), "{h}");
    let c = &code.files[1].1;
    assert!(!c.contains("double") && !c.contains("float"), "{c}");
    println!("{out}");
}

#[test]
fn thirty_two_bit_code_is_closer() {
    let Some((out, passed, code)) = replay(32) else { return };
    assert!(passed, "{out}");
    let largest = |text: &str, name: &str| -> f64 {
        text.lines().find(|l| l.starts_with(&format!("{name}:"))).unwrap().split_whitespace().nth(3).unwrap().trim_end_matches(',').parse().unwrap()
    };
    assert!(largest(&out, "u") < 1e-4, "{out}");
    assert_eq!(largest(&out, "above"), 0.0, "{out}");
    let _ = code;
}

#[test]
fn what_has_no_fixed_point_code_is_refused() {
    let m = |inner: &str, conn: &str| {
        parse_model(&format!(
            r#"{{"name":"m","dt":0.01,"t_end":1,"blocks":[{{"id":"c","type":"constant","value":1}},
            {{"id":"s","type":"subsystem","blocks":[{{"id":"x","type":"inport"}},{inner},{{"id":"y","type":"outport"}}],"connections":[{conn}]}}],
            "connections":[["c","s"]]}}"#
        ))
        .unwrap()
    };
    let refused = |model, want: &str| {
        let e = generate_fixed(&model, "s", &FixedOptions::default()).err().unwrap();
        assert!(e.contains(want), "{e}");
    };
    refused(m(r#"{"id":"k","type":"integrator"}"#, r#"["x","k"],["k","y"]"#), "`integrator` block has no fixed-point code");
    refused(m(r#"{"id":"k","type":"gain","k":[1,2]}"#, r#"["x","k"],["k","y"]"#), "scalar signals only");
    refused(m(r#"{"id":"k","type":"unit_delay","ts":0.02}"#, r#"["x","k"],["k","y"]"#), "model's step dt");
    let ok = m(r#"{"id":"k","type":"gain","k":3}"#, r#"["x","k"],["k","y"]"#);
    assert!(generate_fixed(&ok, "c", &FixedOptions::default()).err().unwrap().contains("not a subsystem"));
    assert!(generate_fixed(&ok, "s", &FixedOptions { word: 40, ..Default::default() }).is_err());
    generate_fixed(&ok, "s", &FixedOptions::default()).unwrap();
}
