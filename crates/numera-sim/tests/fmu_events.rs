//! FMUs with events and with Integer and Boolean variables: a bouncing ball written by hand
//! (`tests/fmu_ball/ball.c`, FMI 2.0 and 3.0, sources only), run through the FMU block and
//! checked against the ball's exact solution.

use numera_sim::fmu;
use numera_sim::*;
use std::io::Write;

const G: f64 = 9.81;
const E: f64 = 0.8;

fn vars(v3: bool) -> String {
    // (name, vr, causality, type, start, extra)
    let list: [(&str, u32, &str, &str, &str, &str); 14] = [
        ("h", 0, "output", "Real", "1", ""),
        ("der(h)", 1, "local", "Real", "", "derivative=\"1\""),
        ("v", 2, "local", "Real", "0", ""),
        ("der(v)", 3, "local", "Real", "", "derivative=\"3\""),
        ("g", 4, "parameter", "Real", "9.81", ""),
        ("e", 5, "parameter", "Real", "0.8", ""),
        ("count", 6, "output", "Integer", "", ""),
        ("k", 7, "input", "Integer", "0", ""),
        ("total", 8, "output", "Integer", "", ""),
        ("tick", 9, "output", "Boolean", "", ""),
        ("on", 10, "input", "Boolean", "true", ""),
        ("period", 11, "parameter", "Real", "0.25", ""),
        ("hon", 12, "output", "Real", "", ""),
        ("limit", 13, "parameter", "Integer", "0", ""),
    ];
    let mut s = String::new();
    for (name, vr, caus, ty, start, extra) in list {
        let var = match caus {
            "parameter" => " variability=\"fixed\"",
            "output" | "local" if ty == "Real" => " variability=\"continuous\"",
            _ => " variability=\"discrete\"",
        };
        let initial = if caus == "parameter" || caus == "input" || (name == "h" || name == "v") { "" } else { " initial=\"calculated\"" };
        let start = if start.is_empty() { String::new() } else { format!(" start=\"{start}\"") };
        if v3 {
            let ty = match ty {
                "Real" => "Float64",
                "Integer" => "Int32",
                t => t,
            };
            // FMI 3: `derivative` holds the state's value reference
            let extra = extra.replace("derivative=\"1\"", "derivative=\"0\"").replace("derivative=\"3\"", "derivative=\"2\"");
            s += &format!("<{ty} name=\"{name}\" valueReference=\"{vr}\" causality=\"{caus}\"{var}{initial}{start} {extra}/>\n");
        } else {
            s += &format!("<ScalarVariable name=\"{name}\" valueReference=\"{vr}\" causality=\"{caus}\"{var}{initial}><{ty}{start} {extra}/></ScalarVariable>\n");
        }
    }
    if v3 {
        s += "<Float64 name=\"time\" valueReference=\"14\" causality=\"independent\" variability=\"continuous\"/>\n";
    }
    s
}

/// The ball as an FMU file: FMI 2 or 3, Model Exchange and Co-Simulation, C sources only; one
/// file per test (`tag`), written whole before it appears, as the tests run in parallel.
fn ball(v3: bool, tag: &str) -> std::path::PathBuf {
    let src = include_str!("fmu_ball/ball.c");
    let (desc, source) = if v3 {
        let d = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<fmiModelDescription fmiVersion="3.0" modelName="ball" instantiationToken="{{ball-3}}">
<ModelExchange modelIdentifier="ball"/>
<CoSimulation modelIdentifier="ball" canHandleVariableCommunicationStepSize="true"/>
<ModelVariables>
{}</ModelVariables>
<ModelStructure>
<Output valueReference="0" dependencies=""/>
<Output valueReference="6" dependencies=""/>
<Output valueReference="8" dependencies="7"/>
<Output valueReference="9" dependencies=""/>
<Output valueReference="12" dependencies="10"/>
<ContinuousStateDerivative valueReference="1"/>
<ContinuousStateDerivative valueReference="3"/>
<EventIndicator valueReference="0"/>
</ModelStructure>
</fmiModelDescription>"#,
            vars(true)
        );
        (d, format!("#define FMI3 1\n{src}"))
    } else {
        let d = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<fmiModelDescription fmiVersion="2.0" modelName="ball" guid="{{ball-2}}" numberOfEventIndicators="1">
<ModelExchange modelIdentifier="ball"><SourceFiles><File name="ball.c"/></SourceFiles></ModelExchange>
<CoSimulation modelIdentifier="ball" canHandleVariableCommunicationStepSize="true"><SourceFiles><File name="ball.c"/></SourceFiles></CoSimulation>
<ModelVariables>
{}</ModelVariables>
<ModelStructure>
<Outputs><Unknown index="1" dependencies=""/><Unknown index="7" dependencies=""/><Unknown index="9" dependencies="8"/><Unknown index="10" dependencies=""/><Unknown index="13" dependencies="11"/></Outputs>
<Derivatives><Unknown index="2"/><Unknown index="4"/></Derivatives>
</ModelStructure>
</fmiModelDescription>"#,
            vars(false)
        );
        (d, src.to_string())
    };
    let d = std::env::temp_dir().join(format!("numera_fmu_events_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(format!("{tag}_{}.fmu", if v3 { "ball3" } else { "ball2" }));
    let part = d.join(format!("{tag}_{}.fmu.part", if v3 { "ball3" } else { "ball2" }));
    let mut z = zip::ZipWriter::new(std::fs::File::create(&part).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("modelDescription.xml", o).unwrap();
    z.write_all(desc.as_bytes()).unwrap();
    z.start_file("sources/ball.c", o).unwrap();
    z.write_all(source.as_bytes()).unwrap();
    if v3 {
        z.start_file("sources/buildDescription.xml", o).unwrap();
        z.write_all(br#"<fmiBuildDescription fmiVersion="3.0"><BuildConfiguration modelIdentifier="ball"><SourceFileSet><SourceFile name="ball.c"/></SourceFileSet></BuildConfiguration></fmiBuildDescription>"#).unwrap();
    }
    z.finish().unwrap();
    std::fs::rename(&part, &p).unwrap();
    p
}

/// The exact ball: the times of its bounces from h = 1 at rest.
fn bounces(n: usize) -> Vec<f64> {
    let mut t = (2.0 / G).sqrt();
    let mut v = (2.0 * G).sqrt();
    let mut out = vec![t];
    while out.len() < n {
        v *= E;
        t += 2.0 * v / G;
        out.push(t);
    }
    out
}

/// The exact height at t.
fn height(t: f64) -> f64 {
    if t < (2.0 / G).sqrt() {
        return 1.0 - 0.5 * G * t * t;
    }
    let b = bounces(20);
    let n = b.iter().filter(|&&x| x <= t).count();
    let (t0, v0) = (b[n - 1], E.powi(n as i32) * (2.0 * G).sqrt());
    v0 * (t - t0) - 0.5 * G * (t - t0).powi(2)
}

fn host(fmu: &std::path::Path, k: &str, on: &str, extra: &str, solver: &str) -> SimResult {
    let json = format!(
        r#"{{"name":"host","dt":0.01,"t_end":1.6,"solver":"{solver}","rtol":1e-9,"atol":1e-10,
      "blocks":[{k},{on},{{"id":"P","type":"fmu","file":{:?}{extra}}},
        {{"id":"h","type":"scope"}},{{"id":"count","type":"scope"}},{{"id":"total","type":"scope"}},{{"id":"tick","type":"scope"}},{{"id":"hon","type":"scope"}}],
      "connections":[["k","P:1"],["on","P:2"],["P:1","h"],["P:2","count"],["P:3","total"],["P:4","tick"],["P:5","hon"]]}}"#,
        fmu.to_string_lossy()
    );
    simulate(&parse_model(&json).unwrap()).unwrap()
}

fn at(r: &SimResult, key: &str, t: f64) -> f64 {
    // the last point at or before t (just after an event, when one is at t)
    let i = r.t.iter().rposition(|&x| x <= t + 1e-12).unwrap();
    r.signals[key][i]
}

const K3: &str = r#"{"id":"k","type":"constant","value":3}"#;
const ON: &str = r#"{"id":"on","type":"constant","value":1}"#;

#[test]
fn model_exchange_events_match_the_exact_ball() {
    if fmu::export::c_compiler().is_none() {
        return;
    }
    for v3 in [false, true] {
        let p = ball(v3, "model_exchange_events_match_the_exact_ball");
        let f = fmu::get(&p).unwrap();
        assert_eq!(f.desc.n_event_indicators, 1);
        assert_eq!((f.inputs.len(), f.outputs.len()), (2, 5), "Integer and Boolean ports count");
        let r = host(&p, K3, ON, r#","interface":"me""#, "dopri45");
        // the bounces: state events, located to the solver's precision
        let exact = bounces(3);
        for b in &exact[..2] {
            assert!(r.events.iter().any(|e| (e - b).abs() < 1e-7), "v3={v3}: no event at the bounce {b}: {:?}", r.events);
        }
        // the ticks: time events every 0.25 s, exactly on time
        for k in 1..=6 {
            let tt = 0.25 * k as f64;
            assert!(r.events.iter().any(|e| (e - tt).abs() < 1e-12), "v3={v3}: no time event at {tt}: {:?}", r.events);
        }
        for t in [0.2, 0.43, 0.6, 0.9, 1.1, 1.3] {
            let n = exact.iter().filter(|&&b| b <= t).count() as f64;
            assert_eq!(at(&r, "count", t), n, "v3={v3} count at {t}");
            assert_eq!(at(&r, "total", t), n + 3.0, "v3={v3} total at {t}");
            assert_eq!(at(&r, "tick", t), ((t / 0.25).floor() as i64 % 2) as f64, "v3={v3} tick at {t}");
            assert!((at(&r, "h", t) - height(t)).abs() < 1e-6, "v3={v3} h at {t}: {} vs {}", at(&r, "h", t), height(t));
        }
        assert!(r.signals["h"].iter().all(|&h| h > -1e-6), "v3={v3}: the ball went through the floor");
    }
}

#[test]
fn integer_and_boolean_inputs_and_parameters() {
    if fmu::export::c_compiler().is_none() {
        return;
    }
    let p = ball(false, "integer_and_boolean_inputs_and_parameters");
    // Boolean input off: `hon` is 0; an Integer parameter stops the ball at its first bounce
    let off = r#"{"id":"on","type":"constant","value":0}"#;
    let r = host(&p, K3, off, r#","interface":"me","params":{"limit":1,"e":0.5}"#, "dopri45");
    assert!(r.signals["hon"].iter().all(|&x| x == 0.0));
    assert_eq!(at(&r, "count", 1.5), 1.0);
    assert!(at(&r, "h", 1.5).abs() < 1e-9, "the stopped ball stays on the floor");
    // an Integer input that changes (a step at 0.3): Model Exchange takes it at an event
    let step = r#"{"id":"k","type":"step","time":0.3,"before":0,"after":2}"#;
    let r = host(&p, step, ON, r#","interface":"me""#, "dopri45");
    assert_eq!(at(&r, "total", 0.29), 0.0);
    assert_eq!(at(&r, "total", 0.31), 2.0);
    assert_eq!(at(&r, "total", 0.5), 3.0);
    // Co-Simulation: Integer and Boolean values each step, bounces inside the FMU's own steps
    for v3 in [false, true] {
        let r = host(&ball(v3, "integer_and_boolean_inputs_and_parameters"), K3, ON, r#","interface":"cs","ts":0.01"#, "rk4");
        assert_eq!(at(&r, "total", 1.0), 4.0, "v3={v3}");
        assert_eq!(at(&r, "tick", 0.6), 0.0, "v3={v3}");
        assert_eq!(at(&r, "tick", 0.8), 1.0, "v3={v3}");
        assert!((at(&r, "h", 1.0) - height(1.0)).abs() < 0.02, "v3={v3}: {}", at(&r, "h", 1.0));
    }
    // a Boolean parameter given a number is refused only if it is not a parameter at all
    let e = simulate(&parse_model(&format!(r#"{{"name":"x","dt":0.01,"t_end":0.1,"blocks":[{{"id":"P","type":"fmu","file":{:?},"params":{{"nope":1}}}}],"connections":[]}}"#, p.to_string_lossy())).unwrap()).err().unwrap();
    assert!(e.contains("no variable `nope`") && e.contains("limit"), "{e}");
}

/// The ball in a triggered subsystem (rising edges every 0.2 s): it keeps falling and bouncing
/// between the triggers (its state events are located as usual) and its outputs are taken at
/// the triggers and held in between.
#[test]
fn model_exchange_events_between_the_triggers_of_a_triggered_subsystem() {
    if fmu::export::c_compiler().is_none() {
        return;
    }
    for v3 in [false, true] {
        let p = ball(v3, "model_exchange_events_between_the_triggers_of_a_triggered_subsystem");
        for solver in ["dopri45", "rk4"] {
            let json = format!(
                r#"{{"name":"trig","dt":0.001,"t_end":1.5,"solver":"{solver}","rtol":1e-9,"atol":1e-10,
              "blocks":[{K3},{ON},{{"id":"p","type":"pulse","period":0.2,"duty":0.5}},
                {{"id":"S","type":"subsystem","control":"triggered","blocks":[
                  {{"id":"k","type":"inport"}},{{"id":"on","type":"inport"}},
                  {{"id":"P","type":"fmu","file":{:?},"interface":"me"}},
                  {{"id":"h","type":"outport"}},{{"id":"count","type":"outport"}}],
                 "connections":[["k","P:1"],["on","P:2"],["P:1","h"],["P:2","count"]]}},
                {{"id":"h","type":"outport"}},{{"id":"count","type":"outport"}}],
              "connections":[["k","S:1"],["on","S:2"],["p","S:3"],["S:1","h"],["S:2","count"]]}}"#,
                p.to_string_lossy()
            );
            let r = simulate(&parse_model(&json).unwrap()).unwrap();
            // a fixed step catches a bounce at the step after it: up to speed × dt off
            let tol = if solver == "rk4" { 4e-3 } else { 1e-6 };
            let exact = bounces(3);
            // just after the triggers at 0.4 (before the first bounce, 0.4516), 0.6 and 1.2
            // (after the second, 1.174)
            for (tt, n) in [(0.4, 0.0), (0.6, 1.0), (1.2, 2.0)] {
                assert!(exact.iter().filter(|&&b| b <= tt).count() as f64 == n);
                let t = tt + 0.05;
                assert!((at(&r, "h", t) - height(tt)).abs() < tol, "v3={v3} {solver}: h at {t} = {} vs {}", at(&r, "h", t), height(tt));
                assert_eq!(at(&r, "count", t), n, "v3={v3} {solver}: count at {t}");
            }
        }
    }
}
