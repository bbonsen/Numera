//! The Modelica Association's Reference FMUs, imported and simulated, against the results the
//! release ships with them (`extra/org.fmi-standard.fmi-ls-ref/<Model>_out.csv`, the default
//! experiment run by the FMU's own co-simulation, fixed-step Euler inside).
//!
//! The FMUs are not in the repository: set `NUMERA_REFERENCE_FMUS` to the unpacked release
//! (the folder with `2.0/` and `3.0/`). Without it the test passes without checking anything.

use numera_sim::physical::modelica;
use numera_sim::*;
use std::path::{Path, PathBuf};

fn folder() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("NUMERA_REFERENCE_FMUS")?);
    d.join("3.0").is_dir().then_some(d)
}

/// The reference result in the FMU: column names and rows (booleans as 0/1; strings and
/// binaries as NaN, not compared).
fn reference(fmu: &Path, model: &str) -> Option<(Vec<String>, Vec<Vec<f64>>)> {
    let out = std::process::Command::new("unzip").arg("-p").arg(fmu).arg(format!("extra/org.fmi-standard.fmi-ls-ref/{model}_out.csv")).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let mut lines = text.lines();
    let head: Vec<String> = lines.next()?.split(',').map(str::to_string).collect();
    let rows = lines
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            l.split(',')
                .map(|c| match c {
                    "true" => 1.0,
                    "false" => 0.0,
                    c => c.parse().unwrap_or(f64::NAN),
                })
                .collect()
        })
        .collect();
    Some((head, rows))
}

/// Simulate `fmu` through `interface` and return, for each compared column, the largest
/// difference from the reference at the reference's times (an event time, listed twice in
/// the reference, matches either value).
fn compare(fmu: &Path, model: &str, me: bool) -> Result<Vec<(String, f64, f64)>, String> {
    let (head, rows) = reference(fmu, model).ok_or("no reference result")?;
    let mut json = fmu::host_model(fmu)?;
    json["blocks"][0]["interface"] = serde_json::json!(if me { "me" } else { "cs" });
    json["solver"] = serde_json::json!(if me { "dopri45" } else { "rk4" });
    json["rtol"] = serde_json::json!(1e-8);
    json["atol"] = serde_json::json!(1e-10);
    // the reference's output interval
    let times: Vec<f64> = rows.iter().map(|r| r[0]).collect();
    let step = times.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 1e-12).fold(f64::INFINITY, f64::min);
    // the experiment's step (host_model's dt) when it has one, else the reference's interval
    // (rounded: its times are sums, 0.6000000000000001)
    let has_step = std::process::Command::new("unzip").arg("-p").arg(fmu).arg("modelDescription.xml").output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("stepSize="));
    if !has_step && step.is_finite() {
        json["dt"] = serde_json::json!(format!("{step:.9e}").parse::<f64>().unwrap());
    }
    json["t_end"] = serde_json::json!(*times.last().unwrap());
    let r = simulate(&prepare_model(&json, None, None).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (c, name) in head.iter().enumerate().skip(1) {
        let id: String = name.chars().map(|ch| if ch.is_ascii_alphanumeric() || ch == '_' { ch } else { '_' }).collect();
        let Some(sig) = r.signals.get(&id) else { continue };
        if rows.iter().all(|row| row[c].is_nan()) {
            continue;
        }
        let scale = rows.iter().map(|row| row[c].abs()).filter(|v| v.is_finite()).fold(1.0, f64::max);
        // each reference row against Numera's samples at its time (an event time has two
        // of each, before and after)
        let mut worst = 0.0f64;
        for row in &rows {
            let (t, v) = (row[0], row[c]);
            if v.is_nan() {
                continue;
            }
            let near: Vec<f64> = r.t.iter().zip(sig).filter(|(tk, _)| (**tk - t).abs() < 1e-9 * t.abs().max(1.0)).map(|(_, y)| *y).collect();
            if near.is_empty() {
                continue;
            }
            let d = near.iter().map(|y| (y - v).abs()).fold(f64::INFINITY, f64::min);
            if d > worst && std::env::var_os("NUMERA_REFERENCE_DEBUG").is_some() {
                eprintln!("  {name} at t = {t}: {near:?} vs {v}");
            }
            worst = worst.max(d);
        }
        out.push((name.clone(), worst, scale));
    }
    if out.is_empty() {
        return Err(format!("no output compared (outputs: {:?})", r.signals.keys().collect::<Vec<_>>()));
    }
    Ok(out)
}

#[test]
fn reference_fmus_match_their_results() {
    let Some(dir) = folder() else {
        eprintln!("NUMERA_REFERENCE_FMUS is not set: the Reference FMUs are not checked");
        return;
    };
    let mut failures = Vec::new();
    for v in ["2.0", "3.0"] {
        for model in ["BouncingBall", "Dahlquist", "VanDerPol", "Stair", "Feedthrough", "Resource"] {
            let fmu = dir.join(v).join(format!("{model}.fmu"));
            // co-simulation runs the FMU's own steps: the same numbers; Model Exchange is
            // compared here where the model has no continuous states to integrate differently
            // (the others are checked against their equations below)
            let mut runs = vec![false];
            if matches!(model, "Stair" | "Feedthrough" | "Resource") {
                runs.push(true);
            }
            for me in runs {
                let what = format!("{v} {model} {}", if me { "ME" } else { "CS" });
                match compare(&fmu, model, me) {
                    Ok(cols) => {
                        for (name, err, scale) in cols {
                            eprintln!("{what}: {name} max difference {err:.3e}");
                            if err > 1e-9 * scale {
                                failures.push(format!("{what}: {name} differs by {err}"));
                            }
                        }
                    }
                    Err(e) => failures.push(format!("{what}: {e}")),
                }
            }
        }
    }
    // arrays (StateSpace) and scheduled execution (Clocks) are refused, by name
    for (model, says) in [("StateSpace", "array variables"), ("Clocks", "Scheduled Execution")] {
        let fmu = dir.join("3.0").join(format!("{model}.fmu"));
        match fmu::host_model(&fmu).and_then(|j| prepare_model(&j, None, None).map_err(|e| e.to_string())) {
            Ok(_) => failures.push(format!("3.0 {model}: opened")),
            Err(e) => {
                eprintln!("3.0 {model}: {e}");
                if !e.contains(says) {
                    failures.push(format!("3.0 {model}: {e}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Run a Reference FMU through Model Exchange with a tight adaptive solver; its outputs.
fn run_me(fmu: &Path, t_end: f64, dt: f64) -> SimResult {
    let mut json = fmu::host_model(fmu).unwrap();
    json["blocks"][0]["interface"] = serde_json::json!("me");
    json["solver"] = serde_json::json!("dopri45");
    json["rtol"] = serde_json::json!(1e-10);
    json["atol"] = serde_json::json!(1e-12);
    json["t_end"] = serde_json::json!(t_end);
    json["dt"] = serde_json::json!(dt);
    simulate(&prepare_model(&json, None, None).unwrap()).unwrap()
}

/// The reference results are the FMUs' own fixed-step Euler co-simulation, so Model Exchange is
/// checked against the models' equations instead: Dahlquist x' = −x exactly, Van der Pol
/// against a fine RK4 integration, the bouncing ball against its flights (g = −9.81,
/// e = 0.7, h(0) = 1).
#[test]
fn reference_fmus_model_exchange_matches_exact_solutions() {
    let Some(dir) = folder() else {
        eprintln!("NUMERA_REFERENCE_FMUS is not set: the Reference FMUs are not checked");
        return;
    };
    for v in ["2.0", "3.0"] {
        let r = run_me(&dir.join(v).join("Dahlquist.fmu"), 10.0, 0.1);
        for (k, &t) in r.t.iter().enumerate() {
            assert!((r.signals["x"][k] - (-t).exp()).abs() < 1e-8, "{v} Dahlquist t = {t}");
        }

        let r = run_me(&dir.join(v).join("VanDerPol.fmu"), 20.0, 0.01);
        let f = |x: [f64; 2]| [x[1], (1.0 - x[0] * x[0]) * x[1] - x[0]];
        let (mut x, mut t) = ([2.0, 0.0], 0.0);
        let mut worst = 0.0f64;
        for (k, &tk) in r.t.iter().enumerate() {
            while t < tk - 1e-12 {
                let h = (tk - t).min(1e-4);
                let k1 = f(x);
                let k2 = f([x[0] + h / 2.0 * k1[0], x[1] + h / 2.0 * k1[1]]);
                let k3 = f([x[0] + h / 2.0 * k2[0], x[1] + h / 2.0 * k2[1]]);
                let k4 = f([x[0] + h * k3[0], x[1] + h * k3[1]]);
                for i in 0..2 {
                    x[i] += h / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]);
                }
                t += h;
            }
            worst = worst.max((r.signals["x0"][k] - x[0]).abs()).max((r.signals["x1"][k] - x[1]).abs());
        }
        assert!(worst < 1e-6, "{v} VanDerPol: {worst}");

        // the bouncing ball's flights: bounce times and speeds after each bounce
        let (g, e) = (9.81, 0.7);
        let mut bounces = vec![(2.0f64 / g).sqrt()];
        let mut speeds = vec![e * (2.0 * g).sqrt()];
        while *speeds.last().unwrap() >= 0.1 && *bounces.last().unwrap() < 3.0 {
            let (tb, vb) = (*bounces.last().unwrap(), *speeds.last().unwrap());
            bounces.push(tb + 2.0 * vb / g);
            speeds.push(e * vb);
        }
        let exact = |t: f64| -> Option<(f64, f64)> {
            if t < bounces[0] {
                return Some((1.0 - g * t * t / 2.0, -g * t));
            }
            let j = bounces.iter().rposition(|&tb| tb <= t)?;
            if speeds[j] < 0.1 {
                return Some((0.0, 0.0));
            }
            let s = t - bounces[j];
            Some((speeds[j] * s - g * s * s / 2.0, speeds[j] - g * s))
        };
        let r = run_me(&dir.join(v).join("BouncingBall.fmu"), 3.0, 0.01);
        let mut n = 0;
        for (k, &t) in r.t.iter().enumerate() {
            // samples at a bounce hold either side of it
            if bounces.iter().any(|&tb| (t - tb).abs() < 1e-6) {
                continue;
            }
            let (h, vel) = exact(t).unwrap();
            assert!((r.signals["h"][k] - h).abs() < 1e-6, "{v} BouncingBall t = {t}: h {} vs {h}", r.signals["h"][k]);
            assert!((r.signals["v"][k] - vel).abs() < 1e-5, "{v} BouncingBall t = {t}: v {} vs {vel}", r.signals["v"][k]);
            n += 1;
        }
        assert!(n > 250);
    }
}

/// Roberts (a stiff chemical reaction over 1e-5 … 1e8, log-spaced output): Model Exchange with
/// a stiff solver, recorded at the reference's times (`output_times`), against the shipped
/// result.
#[test]
fn roberts_at_log_spaced_times() {
    let Some(dir) = folder() else {
        eprintln!("NUMERA_REFERENCE_FMUS is not set: the Reference FMUs are not checked");
        return;
    };
    let fmu = dir.join("3.0").join("Roberts.fmu");
    let (head, rows) = reference(&fmu, "Roberts").unwrap();
    // the reference starts at t0 = 1e-5, Numera at 0; the system has no time in it, so the
    // reference at t is Numera at t - t0. The times, once each (an event time is listed twice)
    let t0 = rows[0][0];
    let mut times: Vec<f64> = rows.iter().skip(1).map(|r| r[0] - t0).collect();
    times.dedup();
    let mut json = fmu::host_model(&fmu).unwrap();
    json["blocks"][0]["interface"] = serde_json::json!("me");
    json["solver"] = serde_json::json!("rodas4");
    json["rtol"] = serde_json::json!(1e-8);
    json["atol"] = serde_json::json!(1e-14);
    json["t_end"] = serde_json::json!(*times.last().unwrap());
    json["dt"] = serde_json::json!(*times.last().unwrap());
    json["output_times"] = serde_json::json!(times);
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    for t in &times {
        assert!(r.t.iter().any(|tk| (tk - t).abs() <= 1e-12 * t), "no output at {t}");
    }
    for (c, name) in head.iter().enumerate().skip(1) {
        let sig = &r.signals[name.as_str()];
        // the first row is the reference's start (its initial values at 1e-5)
        for row in &rows[1..] {
            let tr = row[0] - t0;
            let k = r.t.iter().position(|tk| (tk - tr).abs() <= 1e-12 * tr).unwrap();
            // the reference was run at the experiment's tolerance, 1e-4: during the fast start
            // (t < 0.01) its y2 and its tiny y3 are percents off (Numera agrees there with a fine
            // RK4 to 9 digits, checked below); after it, within half a percent
            if row[0] < 0.01 {
                continue;
            }
            let tol = 5e-3 * row[c].abs() + 1e-12;
            if std::env::var_os("NUMERA_REFERENCE_DEBUG").is_some() {
                eprintln!("{name} t = {}: {} vs {}", row[0], sig[k], row[c]);
            }
            assert!((sig[k] - row[c]).abs() <= tol, "{name} at t = {}: {} vs {}", row[0], sig[k], row[c]);
        }
    }
    // accurately: y2(3.1e-4) by RK4 with steps of 2e-9, and the solution at t = 40 (Hairer
    // and Wanner, Solving ODEs II)
    let k = r.t.iter().position(|t| (t - 3.1e-4).abs() < 1e-15).unwrap();
    assert!((r.signals["y2"][k] - 1.19442746e-5).abs() < 1e-13, "y2(3.1e-4) = {}", r.signals["y2"][k]);
    json["output_times"] = serde_json::json!([40.0]);
    json["t_end"] = serde_json::json!(40.0);
    json["dt"] = serde_json::json!(40.0);
    let r = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    let k = r.t.iter().position(|t| (t - 40.0).abs() < 1e-9).unwrap();
    for (name, exact) in [("y1", 0.7158270687), ("y2", 9.185535e-6), ("y3", 0.2841637457)] {
        let v = r.signals[name][k];
        assert!((v - exact).abs() <= 2e-6 * exact.max(1e-3), "{name}(40) = {v}, accurately {exact}");
    }
}

/// A Modelica model imported and simulated, its variables recorded by name (states from their
/// integrators, algebraic variables from the equations block's outputs).
fn run_modelica(mo: &str, names: &[&str], set: &dyn Fn(&mut serde_json::Value)) -> SimResult {
    let mut json = modelica::import(mo).unwrap();
    let outs = json["blocks"].as_array().unwrap().iter().find(|b| b["id"] == "equations").unwrap()["outputs"].clone();
    for n in names {
        let from = match outs.as_array().unwrap().iter().position(|o| o == n) {
            Some(k) => format!("equations:{}", k + 1),
            None => n.to_string(),
        };
        json["blocks"].as_array_mut().unwrap().push(serde_json::json!({"id": format!("m_{n}"), "type": "scope"}));
        json["connections"].as_array_mut().unwrap().push(serde_json::json!([from, format!("m_{n}")]));
    }
    set(&mut json);
    simulate(&prepare_model(&json, None, None).unwrap()).unwrap()
}

/// The largest difference between `a`'s signal `sa` and `b`'s `sb` at the times both
/// recorded (`skip`: times not compared), and how many were compared.
fn differ(a: &SimResult, sa: &str, b: &SimResult, sb: &str, rel: bool, skip: &dyn Fn(f64) -> bool) -> (f64, usize) {
    let (mut worst, mut n) = (0.0f64, 0);
    for (k, &t) in a.t.iter().enumerate() {
        if skip(t) {
            continue;
        }
        let near: Vec<f64> = b.t.iter().zip(&b.signals[sb]).filter(|(tb, _)| (**tb - t).abs() <= 1e-12 * t.max(1.0)).map(|(_, y)| *y).collect();
        let x = a.signals[sa][k];
        let Some(d) = near.iter().map(|y| (y - x).abs() / if rel { x.abs().max(1e-12) } else { 1.0 }).reduce(f64::min) else { continue };
        worst = worst.max(d);
        n += 1;
    }
    (worst, n)
}

/// The same models written in Modelica, imported by Numera and simulated, against the
/// Reference FMUs run through Model Exchange with the same solver: Dahlquist written
/// implicitly (`der(x) + k*x = 0`), Van der Pol, the bouncing ball with `when … reinit` (until
/// the FMU stops the ball, below `v_min`) and Roberts as the FMU has it, a DAE with
/// `y1 + y2 + y3 = 1` solved for `y3`.
#[test]
fn modelica_versions_match_the_reference_fmus() {
    let Some(dir) = folder() else {
        eprintln!("NUMERA_REFERENCE_FMUS is not set: the Reference FMUs are not checked");
        return;
    };
    let tight = |j: &mut serde_json::Value| {
        j["solver"] = serde_json::json!("dopri45");
        j["rtol"] = serde_json::json!(1e-10);
        j["atol"] = serde_json::json!(1e-12);
    };
    let cases: [(&str, &str, &[&str], f64, f64); 3] = [
        ("Dahlquist", "model Dahlquist\n parameter Real k = 1;\n Real x(start = 1);\nequation\n der(x) + k*x = 0;\nend Dahlquist;", &["x"], 10.0, 0.1),
        ("VanDerPol", "model VanDerPol\n parameter Real mu = 1;\n Real x0(start = 2), x1(start = 0);\nequation\n der(x0) = x1;\n der(x1) = mu*(1 - x0^2)*x1 - x0;\nend VanDerPol;", &["x0", "x1"], 20.0, 0.01),
        (
            "BouncingBall",
            "model BouncingBall\n parameter Real g = -9.81, e = 0.7;\n Real h(start = 1), v(start = 0);\nequation\n der(h) = v;\n der(v) = g;\n when h <= 0 then\n  reinit(v, -e*pre(v));\n end when;\nend BouncingBall;",
            &["h", "v"],
            2.4,
            0.01,
        ),
    ];
    for v in ["2.0", "3.0"] {
        for (model, mo, names, t_end, dt) in cases {
            let f = run_me(&dir.join(v).join(format!("{model}.fmu")), t_end, dt);
            let m = run_modelica(mo, names, &|j| {
                tight(j);
                j["t_end"] = serde_json::json!(t_end);
                j["dt"] = serde_json::json!(dt);
            });
            // the bounces: samples at an event hold either side of it
            let (g, e) = (9.81f64, 0.7);
            let mut bounces = vec![(2.0f64 / g).sqrt()];
            let mut speed = e * (2.0 * g).sqrt();
            while speed > 0.01 {
                bounces.push(bounces.last().unwrap() + 2.0 * speed / g);
                speed *= e;
            }
            let at_bounce = |t: f64| model == "BouncingBall" && bounces.iter().any(|b| (t - b).abs() < 1e-6);
            for n in names {
                let (d, count) = differ(&f, n, &m, &format!("m_{n}"), false, &at_bounce);
                assert!(count as f64 >= 0.9 * t_end / dt, "{v} {model} {n}: {count} samples compared");
                if std::env::var_os("NUMERA_REFERENCE_DEBUG").is_some() {
                    eprintln!("{v} {model} {n}: {d:e} over {count} samples");
                }
                assert!(d < 1e-10, "{v} {model} {n}: Modelica vs FMU differ by {d}");
            }
        }
    }
    // Roberts, stiff, at log-spaced times over 1e-5 … 1e8 (the FMU and its Modelica version
    // both start at 0 here)
    let fmu = dir.join("3.0").join("Roberts.fmu");
    let (_, rows) = reference(&fmu, "Roberts").unwrap();
    let mut times: Vec<f64> = rows.iter().map(|r| r[0]).collect();
    times.dedup();
    let stiff = |j: &mut serde_json::Value| {
        j["solver"] = serde_json::json!("rodas4");
        j["rtol"] = serde_json::json!(1e-8);
        j["atol"] = serde_json::json!(1e-14);
        j["t_end"] = serde_json::json!(*times.last().unwrap());
        j["dt"] = serde_json::json!(*times.last().unwrap());
        j["output_times"] = serde_json::json!(times);
    };
    let mut json = fmu::host_model(&fmu).unwrap();
    json["blocks"][0]["interface"] = serde_json::json!("me");
    stiff(&mut json);
    let f = simulate(&prepare_model(&json, None, None).unwrap()).unwrap();
    let mo = "model Roberts\n Real y1(start = 1), y2(start = 0), y3;\nequation\n der(y1) = -0.04*y1 + 1e4*y2*y3;\n der(y2) = 0.04*y1 - 1e4*y2*y3 - 3e7*y2^2;\n y1 + y2 + y3 = 1;\nend Roberts;";
    let m = run_modelica(mo, &["y1", "y2", "y3"], &stiff);
    for n in ["y1", "y2", "y3"] {
        // relative, after the first steps (y2 and y3 start at 0)
        let (d, count) = differ(&f, n, &m, &format!("m_{n}"), true, &|t| t < 1e-4);
        assert!(count >= times.len() - 10, "Roberts {n}: {count} samples compared");
        if std::env::var_os("NUMERA_REFERENCE_DEBUG").is_some() {
            eprintln!("Roberts {n}: {d:e} relative over {count} samples");
        }
        assert!(d < 1e-6, "Roberts {n}: Modelica vs FMU differ by {d} (relative)");
    }
}
