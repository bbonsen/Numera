//! FMI 3 clocks: small FMUs written by hand, run through the FMU block.
//! - Co-Simulation (`tests/fmu_clocked/clocked.c`): a periodic input clock, an output clock and
//!   variables clocked by them. The FMU refuses every call out of turn (a clocked variable set
//!   or read while its clock is off, a step past a tick, a tick missed).
//! - Scheduled Execution (`tests/fmu_clocked/scheduled.c`): periodic, triggered and countdown
//!   input clocks and an output clock. The FMU refuses partitions out of time or priority
//!   order, ticks at the wrong time or missed, and clocks read without its clockUpdate.
//! - Model Exchange (`tests/fmu_clocked/clocked_me.c`): a periodic and a countdown input clock,
//!   ticked at time events located by the solver.
//!
//! So a run that passes follows the protocol. With `NUMERA_REFERENCE_FMUS` set, the Reference
//! FMU `Clocks` (Scheduled Execution) runs too.

use numera_sim::*;
use std::io::Write;

/// The FMU, its description changed by `tweak` (for the refusals).
fn clocked(tag: &str, tweak: impl Fn(String) -> String) -> std::path::PathBuf {
    let desc = tweak(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<fmiModelDescription fmiVersion="3.0" modelName="clocked" instantiationToken="{clocked-3}">
<CoSimulation modelIdentifier="clocked" canHandleVariableCommunicationStepSize="true" hasEventMode="true"/>
<ModelVariables>
<Float64 name="time" valueReference="9" causality="independent" variability="continuous"/>
<Clock name="tick" valueReference="10" causality="input" intervalVariability="constant" intervalDecimal="0.3" shiftDecimal="0.1"/>
<Clock name="big" valueReference="11" causality="output" intervalVariability="triggered" clocks="10"/>
<Clock name="vary" valueReference="12" causality="input" intervalVariability="changing" shiftDecimal="0.05"/>
<Clock name="later" valueReference="13" causality="input" intervalVariability="countdown"/>
<Float64 name="u" valueReference="0" causality="input" variability="discrete" start="0" clocks="10"/>
<Int32 name="n" valueReference="1" causality="output" variability="discrete" clocks="10"/>
<Float64 name="s" valueReference="2" causality="output" variability="discrete" clocks="10"/>
<Float64 name="x" valueReference="3" causality="output" variability="continuous"/>
<Int32 name="m" valueReference="4" causality="output" variability="discrete" clocks="11"/>
<Int32 name="v" valueReference="5" causality="output" variability="discrete" clocks="12"/>
<Float64 name="l" valueReference="6" causality="output" variability="discrete" clocks="13"/>
</ModelVariables>
<ModelStructure>
<Output valueReference="11" dependencies="10"/>
<Output valueReference="1" dependencies="10"/>
<Output valueReference="2" dependencies="0"/>
<Output valueReference="3" dependencies=""/>
<Output valueReference="4" dependencies="11"/>
<Output valueReference="5" dependencies="12"/>
<Output valueReference="6" dependencies="13"/>
</ModelStructure>
</fmiModelDescription>"#
            .to_string(),
    );
    let d = std::env::temp_dir().join(format!("numera_fmu_clocks_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(format!("clocked_{tag}.fmu"));
    let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("modelDescription.xml", o).unwrap();
    z.write_all(desc.as_bytes()).unwrap();
    z.start_file("sources/clocked.c", o).unwrap();
    z.write_all(include_str!("fmu_clocked/clocked.c").as_bytes()).unwrap();
    z.start_file("sources/buildDescription.xml", o).unwrap();
    z.write_all(br#"<fmiBuildDescription fmiVersion="3.0"><BuildConfiguration modelIdentifier="clocked"><SourceFileSet><SourceFile name="clocked.c"/></SourceFileSet></BuildConfiguration></fmiBuildDescription>"#).unwrap();
    z.finish().unwrap();
    p
}

fn run(p: &std::path::Path, solver: &str, extra: &str) -> Result<SimResult, String> {
    let json = format!(
        r#"{{"name":"host","dt":0.01,"t_end":1.5,"solver":"{solver}",
      "blocks":[{{"id":"u","type":"ramp","slope":1}},{{"id":"F","type":"fmu","file":{:?},"ts":0.1{extra}}},
        {{"id":"n","type":"outport"}},{{"id":"s","type":"outport"}},{{"id":"x","type":"outport"}},{{"id":"m","type":"outport"}},{{"id":"v","type":"outport"}},{{"id":"l","type":"outport"}}],
      "connections":[["u","F"],["F:1","n"],["F:2","s"],["F:3","x"],["F:4","m"],["F:5","v"],["F:6","l"]]}}"#,
        p.to_string_lossy()
    );
    simulate(&parse_model(&json).map_err(|e| e.to_string())?)
}

/// The FMU with its inputs wired as `inputs` (connections), its first output to `n`.
fn run_wired(p: &std::path::Path, inputs: &str) -> Result<SimResult, String> {
    let json = format!(
        r#"{{"name":"host","dt":0.01,"t_end":0.5,"solver":"rk4","blocks":[{{"id":"u","type":"ramp","slope":1}},{{"id":"F","type":"fmu","file":{:?},"ts":0.1}},{{"id":"n","type":"outport"}}],
      "connections":[{inputs},["F:1","n"]]}}"#,
        p.to_string_lossy()
    );
    simulate(&parse_model(&json).map_err(|e| e.to_string())?)
}

fn at(r: &SimResult, key: &str, t: f64) -> f64 {
    r.signals[key][r.t.iter().position(|&x| (x - t).abs() < 1e-9).unwrap()]
}

/// The value after everything at `t` (an adaptive solver records a point before an event too).
fn after(r: &SimResult, key: &str, t: f64) -> f64 {
    r.signals[key][r.t.iter().rposition(|&x| (x - t).abs() < 1e-9).unwrap()]
}

#[test]
fn periodic_input_clocks_tick_with_their_clocked_variables() {
    if numera_sim::fmu::export::c_compiler().is_none() {
        return;
    }
    let p = clocked("ok", |s| s);
    for solver in ["rk4", "dopri45"] {
        let r = run(&p, solver, "").unwrap_or_else(|e| panic!("{solver}: {e}"));
        for k in 0..=15 {
            let t = 0.1 * k as f64;
            // ticks at 0.1, 0.4, 0.7, …: inside the steps of 0.1 (the steps stop there)
            let n = if t < 0.1 - 1e-9 { 0.0 } else { ((t - 0.1 + 1e-9) / 0.3).floor() + 1.0 };
            assert_eq!(at(&r, "n", t), n, "{solver}: n at {t}");
            // u at a tick: the input held over that step, from the communication point before it
            let last = 0.1 + 0.3 * (n - 1.0);
            let s = if n == 0.0 { 0.0 } else { last - 0.1 };
            assert!((at(&r, "s", t) - s).abs() < 1e-9, "{solver}: s at {t} = {}, expected {s}", at(&r, "s", t));
            // the output clock ticks with every third tick
            assert_eq!(at(&r, "m", t), (n / 3.0).floor(), "{solver}: m at {t}");
            assert!((at(&r, "x", t) - t).abs() < 1e-9, "{solver}: x at {t}");
            // the changing clock: at 0.05, then 0.2, 0.4, 0.6 s after its ticks, as the FMU said
            let v = [0.05, 0.25, 0.65, 1.25].iter().filter(|&&a| a <= t + 1e-9).count() as f64;
            assert_eq!(at(&r, "v", t), v, "{solver}: v at {t}");
            // the countdown clock: 0.15 s after every second tick of `tick` (0.4 and 1.0)
            let l = [0.55, 1.15].iter().copied().rfind(|&a| a <= t + 1e-9).unwrap_or(0.0);
            assert!((at(&r, "l", t) - l).abs() < 1e-9, "{solver}: l at {t} = {}", at(&r, "l", t));
        }
    }
}

#[test]
fn clocks_numera_cannot_tick_are_refused_by_name() {
    if numera_sim::fmu::export::c_compiler().is_none() {
        return;
    }
    let tick = r#"intervalVariability="constant" intervalDecimal="0.3" shiftDecimal="0.1""#;
    let cases = [
        ("triggered", tick, r#"intervalVariability="triggered""#, "input clock `tick` has a triggered interval"),
        ("fixed", r#""constant" intervalDecimal="0.3""#, r#""fixed""#, "input clock `tick` has a fixed interval not given in the description: give it as a parameter of the block (`tick = seconds`)"),
        ("noint", r#" intervalDecimal="0.3""#, "", "a constant interval not given in the description"),
        ("noevent", r#" hasEventMode="true""#, "", "has no event mode (hasEventMode)"),
    ];
    for (tag, from, to, says) in cases {
        let p = clocked(tag, |s| s.replace(from, to));
        // a triggered input clock is a port of the block (its first: it comes before `u`)
        let r = if tag == "triggered" { run_wired(&p, r#"["u","F:1"],["u","F:2"]"#) } else { run(&p, "rk4", "") };
        let e = r.err().unwrap_or_else(|| panic!("{tag}: no error"));
        assert!(e.contains(says), "{tag}: {e}");
    }
}

/// The Scheduled Execution FMU, its description changed by `tweak`.
fn scheduled(tag: &str, tweak: impl Fn(String) -> String) -> std::path::PathBuf {
    let desc = tweak(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<fmiModelDescription fmiVersion="3.0" modelName="scheduled" instantiationToken="{scheduled-3}">
<ScheduledExecution modelIdentifier="scheduled"/>
<DefaultExperiment stepSize="0.1"/>
<ModelVariables>
<Float64 name="time" valueReference="9" causality="independent" variability="continuous"/>
<Clock name="tick" valueReference="10" causality="input" intervalVariability="constant" intervalDecimal="0.5" priority="1"/>
<Clock name="go" valueReference="11" causality="input" intervalVariability="triggered" priority="0"/>
<Clock name="later" valueReference="12" causality="input" intervalVariability="countdown" priority="2"/>
<Clock name="out" valueReference="13" causality="output" intervalVariability="triggered" clocks="10"/>
<Clock name="fast" valueReference="14" causality="input" intervalVariability="constant" intervalDecimal="0.3" shiftDecimal="0.05" priority="3"/>
<Clock name="vary" valueReference="15" causality="input" intervalVariability="changing" priority="4"/>
<Clock name="set" valueReference="16" causality="input" intervalVariability="fixed" priority="5"/>
<Float64 name="u" valueReference="0" causality="input" variability="discrete" start="0" clocks="10"/>
<Int32 name="n" valueReference="1" causality="output" variability="discrete" clocks="10"/>
<Float64 name="s" valueReference="2" causality="output" variability="discrete" clocks="10"/>
<Int32 name="g" valueReference="3" causality="output" variability="discrete" clocks="11"/>
<Float64 name="l" valueReference="4" causality="output" variability="discrete" clocks="12"/>
<Int32 name="m" valueReference="5" causality="output" variability="discrete" clocks="13"/>
<Int32 name="f" valueReference="6" causality="output" variability="discrete" clocks="14"/>
<Int32 name="v" valueReference="7" causality="output" variability="discrete" clocks="15"/>
<Int32 name="w" valueReference="8" causality="output" variability="discrete" clocks="16"/>
</ModelVariables>
<ModelStructure>
<Output valueReference="13" dependencies="10"/>
<Output valueReference="1" dependencies="10"/>
<Output valueReference="2" dependencies="0"/>
<Output valueReference="3" dependencies="11"/>
<Output valueReference="4" dependencies="12"/>
<Output valueReference="5" dependencies="13"/>
<Output valueReference="6" dependencies="14"/>
<Output valueReference="7" dependencies="15"/>
<Output valueReference="8" dependencies="16"/>
</ModelStructure>
</fmiModelDescription>"#
            .to_string(),
    );
    let d = std::env::temp_dir().join(format!("numera_fmu_clocks_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(format!("scheduled_{tag}.fmu"));
    let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("modelDescription.xml", o).unwrap();
    z.write_all(desc.as_bytes()).unwrap();
    z.start_file("sources/scheduled.c", o).unwrap();
    z.write_all(include_str!("fmu_clocked/scheduled.c").as_bytes()).unwrap();
    z.start_file("sources/buildDescription.xml", o).unwrap();
    z.write_all(br#"<fmiBuildDescription fmiVersion="3.0"><BuildConfiguration modelIdentifier="scheduled"><SourceFileSet><SourceFile name="scheduled.c"/></SourceFileSet></BuildConfiguration></fmiBuildDescription>"#).unwrap();
    z.finish().unwrap();
    p
}

/// `go` rises at 0.5 and 1.5 (with a tick of `tick`), `u` is the time. `extra`: more of the FMU
/// block (`"params"` defaults to the interval of `set`, 0.4 s).
fn run_scheduled(p: &std::path::Path, solver: &str, extra: &str) -> Result<SimResult, String> {
    let json = format!(
        r#"{{"name":"host","dt":0.1,"t_end":2,"solver":"{solver}",
      "blocks":[{{"id":"go","type":"signal_builder","time":[0,0.5,0.6,1.5,1.6],"values":[0,1,0,1,0],"interp":"previous"}},
        {{"id":"u","type":"ramp","slope":1}},{{"id":"F","type":"fmu","file":{:?}{}}},
        {{"id":"n","type":"outport"}},{{"id":"s","type":"outport"}},{{"id":"g","type":"outport"}},{{"id":"l","type":"outport"}},{{"id":"m","type":"outport"}},{{"id":"f","type":"outport"}},{{"id":"v","type":"outport"}},{{"id":"w","type":"outport"}}],
      "connections":[["go","F:1"],["u","F:2"],["F:1","n"],["F:2","s"],["F:3","g"],["F:4","l"],["F:5","m"],["F:6","f"],["F:7","v"],["F:8","w"]]}}"#,
        p.to_string_lossy(),
        if extra.contains("params") { extra.to_string() } else { format!(r#"{extra},"params":{{"set":0.4}}"#) }
    );
    simulate(&parse_model(&json).map_err(|e| e.to_string())?)
}

#[test]
fn scheduled_execution_activates_the_partitions_of_every_kind_of_input_clock() {
    if numera_sim::fmu::export::c_compiler().is_none() {
        return;
    }
    let p = scheduled("ok", |s| s);
    for solver in ["rk4", "dopri45"] {
        let r = run_scheduled(&p, solver, "").unwrap_or_else(|e| panic!("{solver}: {e}"));
        for k in 0..=20 {
            let t = 0.1 * k as f64;
            // a sample shows the ticks before it: those at its own time run with its inputs,
            // after its outputs (as a co-simulation's step)
            let before = |at: f64| at < t - 1e-9;
            let ticks: Vec<f64> = (0..5).map(|j| 0.5 * j as f64).filter(|&a| before(a)).collect();
            let n = ticks.len() as f64;
            assert_eq!(after(&r, "n", t), n, "{solver}: n at {t}");
            // u at the tick: the time of the last one
            let s = ticks.last().copied().unwrap_or(0.0);
            assert!((after(&r, "s", t) - s).abs() < 1e-9, "{solver}: s at {t} = {}", after(&r, "s", t));
            assert_eq!(after(&r, "m", t), (n / 2.0).floor(), "{solver}: m at {t}");
            let g = [0.5, 1.5].iter().filter(|&&a| before(a)).count() as f64;
            assert_eq!(after(&r, "g", t), g, "{solver}: g at {t}");
            // `later`, 0.25 s after each `go`
            let l = [0.75, 1.75].iter().copied().rfind(|&a| before(a)).unwrap_or(0.0);
            assert!((after(&r, "l", t) - l).abs() < 1e-9, "{solver}: l at {t} = {}", after(&r, "l", t));
            let f = (0..7).map(|j| 0.05 + 0.3 * j as f64).filter(|&a| before(a)).count() as f64;
            assert_eq!(after(&r, "f", t), f, "{solver}: f at {t}");
            // `vary` (changing): at 0, then 0.1, 0.2, 0.3 ... s apart, as the FMU said after each tick
            let v = [0.0, 0.1, 0.3, 0.6, 1.0, 1.5].iter().filter(|&&a| before(a)).count() as f64;
            assert_eq!(after(&r, "v", t), v, "{solver}: v at {t}");
            // `set` (fixed): every 0.4 s, as the block set it
            let w = (0..6).map(|j| 0.4 * j as f64).filter(|&a| before(a)).count() as f64;
            assert_eq!(after(&r, "w", t), w, "{solver}: w at {t}");
        }
    }
    // a Scheduled Execution FMU runs only that way
    let e = run_scheduled(&p, "rk4", r#","interface":"cs""#).err().unwrap();
    assert!(e.contains("the FMU has no Co-Simulation interface (use interface \"se\")"), "{e}");
    // a fixed clock without an interval needs one from the block; only fixed and tunable input
    // clocks take one
    let e = run_scheduled(&p, "rk4", r#","params":{}"#).err().unwrap();
    assert!(e.contains("input clock `set` has a fixed interval not given in the description: give it as a parameter of the block (`set = seconds`)"), "{e}");
    let e = run_scheduled(&p, "rk4", r#","params":{"set":0.4,"tick":0.2}"#).err().unwrap();
    assert!(e.contains("the interval of clock `tick` cannot be set") && e.contains("constant"), "{e}");
    let e = run_scheduled(&p, "rk4", r#","params":{"set":-1}"#).err().unwrap();
    assert!(e.contains("must be a positive number of seconds"), "{e}");
}

#[test]
fn the_reference_fmu_clocks_runs_its_partitions() {
    let Some(dir) = std::env::var_os("NUMERA_REFERENCE_FMUS").map(std::path::PathBuf::from) else {
        eprintln!("NUMERA_REFERENCE_FMUS is not set: the Reference FMU Clocks is not checked");
        return;
    };
    let fmu = dir.join("3.0").join("Clocks.fmu");
    // inClock1 ticks every second, inClock2 is triggered at 0, 1, 8 and 9 (port 1), inClock3
    // is set by inClock1's partition at 4; input2 (port 2) is added at each tick of inClock2
    let json = format!(
        r#"{{"name":"clocks","dt":0.5,"t_end":9.5,"solver":"rk4","blocks":[
 {{"id":"trig","type":"signal_builder","time":[0,0.5,1,1.5,8,8.5,9,9.5],"values":[1,0,1,0,1,0,1,0],"interp":"previous"}},
 {{"id":"two","type":"constant","value":2}},{{"id":"F","type":"fmu","file":{:?},"ts":0.5}},
 {{"id":"c1","type":"outport"}},{{"id":"c2","type":"outport"}},{{"id":"c3","type":"outport"}},{{"id":"total","type":"outport"}},{{"id":"r2","type":"outport"}},{{"id":"o3","type":"outport"}}],
 "connections":[["trig","F:1"],["two","F:2"],["F:1","c1"],["F:2","c2"],["F:3","c3"],["F:4","total"],["F:5","r2"],["F:6","o3"]]}}"#,
        fmu.to_string_lossy()
    );
    let r = simulate(&parse_model(&json).unwrap()).unwrap();
    // at 9.5: the ticks up to 9
    let last = |k: &str| *r.signals[k].last().unwrap();
    assert_eq!([last("c1"), last("c2"), last("c3"), last("total"), last("r2"), last("o3")], [10.0, 4.0, 1.0, 15.0, 8.0, 1000.0]);
    // inClock3 ticked at 4 (shown from the next sample)
    assert_eq!(at(&r, "c3", 4.0), 0.0);
    assert_eq!(at(&r, "c3", 4.5), 1.0);
}

/// The Model Exchange FMU with clocks.
fn clocked_me() -> std::path::PathBuf {
    let desc = r#"<?xml version="1.0" encoding="UTF-8"?>
<fmiModelDescription fmiVersion="3.0" modelName="clocked_me" instantiationToken="{clocked-me-3}">
<ModelExchange modelIdentifier="clocked_me"/>
<ModelVariables>
<Float64 name="time" valueReference="9" causality="independent" variability="continuous"/>
<Clock name="tick" valueReference="10" causality="input" intervalVariability="constant" intervalDecimal="0.25"/>
<Clock name="later" valueReference="11" causality="input" intervalVariability="countdown"/>
<Float64 name="u" valueReference="0" causality="input" variability="discrete" start="0" clocks="10"/>
<Int32 name="n" valueReference="1" causality="output" variability="discrete" clocks="10"/>
<Float64 name="s" valueReference="2" causality="output" variability="discrete" clocks="10"/>
<Float64 name="y" valueReference="3" causality="output" variability="continuous"/>
<Float64 name="l" valueReference="4" causality="output" variability="discrete" clocks="11"/>
<Float64 name="x" valueReference="20" causality="local" variability="continuous" initial="exact" start="0"/>
<Float64 name="der_x" valueReference="21" causality="local" variability="continuous" derivative="20"/>
</ModelVariables>
<ModelStructure>
<Output valueReference="1" dependencies="10"/>
<Output valueReference="2" dependencies="0"/>
<Output valueReference="3" dependencies="20"/>
<Output valueReference="4" dependencies="11"/>
<ContinuousStateDerivative valueReference="21"/>
</ModelStructure>
</fmiModelDescription>"#;
    let d = std::env::temp_dir().join(format!("numera_fmu_clocks_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("clocked_me.fmu");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("modelDescription.xml", o).unwrap();
    z.write_all(desc.as_bytes()).unwrap();
    z.start_file("sources/clocked_me.c", o).unwrap();
    z.write_all(include_str!("fmu_clocked/clocked_me.c").as_bytes()).unwrap();
    z.start_file("sources/buildDescription.xml", o).unwrap();
    z.write_all(br#"<fmiBuildDescription fmiVersion="3.0"><BuildConfiguration modelIdentifier="clocked_me"><SourceFileSet><SourceFile name="clocked_me.c"/></SourceFileSet></BuildConfiguration></fmiBuildDescription>"#).unwrap();
    z.finish().unwrap();
    p
}

#[test]
fn model_exchange_ticks_input_clocks_at_time_events() {
    if numera_sim::fmu::export::c_compiler().is_none() {
        return;
    }
    let p = clocked_me();
    let run_me = |solver: &str, dt: f64| {
        let json = format!(
            r#"{{"name":"host","dt":{dt},"t_end":1.5,"solver":"{solver}",
      "blocks":[{{"id":"u","type":"ramp","slope":1}},{{"id":"F","type":"fmu","file":{:?}}},
        {{"id":"n","type":"outport"}},{{"id":"s","type":"outport"}},{{"id":"y","type":"outport"}},{{"id":"l","type":"outport"}}],
      "connections":[["u","F"],["F:1","n"],["F:2","s"],["F:3","y"],["F:4","l"]]}}"#,
            p.to_string_lossy()
        );
        simulate(&parse_model(&json).unwrap())
    };
    for (solver, dt) in [("rk4", 0.01), ("dopri45", 0.01), ("dopri45", 0.03)] {
        let r = run_me(solver, dt).unwrap_or_else(|e| panic!("{solver} {dt}: {e}"));
        for (k, &t) in r.t.iter().enumerate() {
            // the last point at a time is after its events
            if r.t.get(k + 1).is_some_and(|&t2| (t2 - t).abs() < 1e-12) {
                continue;
            }
            // an event shows at its own time (an adaptive solver records a point before it too)
            let seen = |a: f64| a <= t + 1e-9;
            let ticks: Vec<f64> = (0..7).map(|j| 0.25 * j as f64).filter(|&a| seen(a)).collect();
            assert_eq!(r.signals["n"][k], ticks.len() as f64, "{solver} {dt}: n at {t}");
            // u (the time) at the last tick
            let s = ticks.last().copied().unwrap_or(0.0);
            assert!((r.signals["s"][k] - s).abs() < 1e-9, "{solver} {dt}: s at {t} = {}", r.signals["s"][k]);
            // `later`: 0.1 s after the odd ticks (0, 0.5, 1.0)
            let l = [0.1, 0.6, 1.1].iter().copied().rfind(|&a| seen(a)).unwrap_or(0.0);
            assert!((r.signals["l"][k] - l).abs() < 1e-9, "{solver} {dt}: l at {t} = {}", r.signals["l"][k]);
            assert!((r.signals["y"][k] - t).abs() < 1e-6, "{solver} {dt}: y at {t}");
        }
    }
    // a fixed-step solver whose steps do not stop at the ticks says so
    let e = run_me("rk4", 0.03).err().unwrap();
    assert!(e.contains("input clock `later` ticks at 0.1, inside a step of the solver (to 0.12)") && e.contains("an adaptive solver stops at"), "{e}");
}
