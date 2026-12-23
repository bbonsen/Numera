//! FMI 3 clocks in Co-Simulation: a small FMU written by hand (`tests/fmu_clocked/clocked.c`)
//! with a periodic input clock, an output clock and variables clocked by them, run through the
//! FMU block. The FMU refuses every call out of turn (a clocked variable set or read while its
//! clock is off, a step past a tick, a tick missed), so a run that passes follows the protocol.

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
<Float64 name="u" valueReference="0" causality="input" variability="discrete" start="0" clocks="10"/>
<Int32 name="n" valueReference="1" causality="output" variability="discrete" clocks="10"/>
<Float64 name="s" valueReference="2" causality="output" variability="discrete" clocks="10"/>
<Float64 name="x" valueReference="3" causality="output" variability="continuous"/>
<Int32 name="m" valueReference="4" causality="output" variability="discrete" clocks="11"/>
</ModelVariables>
<ModelStructure>
<Output valueReference="11" dependencies="10"/>
<Output valueReference="1" dependencies="10"/>
<Output valueReference="2" dependencies="0"/>
<Output valueReference="3" dependencies=""/>
<Output valueReference="4" dependencies="11"/>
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
        {{"id":"n","type":"outport"}},{{"id":"s","type":"outport"}},{{"id":"x","type":"outport"}},{{"id":"m","type":"outport"}}],
      "connections":[["u","F"],["F:1","n"],["F:2","s"],["F:3","x"],["F:4","m"]]}}"#,
        p.to_string_lossy()
    );
    simulate(&parse_model(&json).map_err(|e| e.to_string())?)
}

fn at(r: &SimResult, key: &str, t: f64) -> f64 {
    r.signals[key][r.t.iter().position(|&x| (x - t).abs() < 1e-9).unwrap()]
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
        }
    }
}

#[test]
fn clocks_numera_cannot_tick_are_refused_by_name() {
    if numera_sim::fmu::export::c_compiler().is_none() {
        return;
    }
    let cases: [(&str, Box<dyn Fn(String) -> String>, &str, &str); 4] = [
        ("triggered", Box::new(|s: String| s.replace(r#"intervalVariability="constant" intervalDecimal="0.3" shiftDecimal="0.1""#, r#"intervalVariability="triggered""#)), "", "input clock `tick` has a triggered interval"),
        ("countdown", Box::new(|s: String| s.replace(r#"intervalVariability="constant" intervalDecimal="0.3" shiftDecimal="0.1""#, r#"intervalVariability="countdown""#)), "", "triggered, countdown and changing input clocks are not supported"),
        ("noint", Box::new(|s: String| s.replace(r#" intervalDecimal="0.3""#, "")), "", "a constant interval not given in the description"),
        ("noevent", Box::new(|s: String| s.replace(r#" hasEventMode="true""#, "")), "", "has no event mode (hasEventMode)"),
    ];
    for (tag, tweak, extra, says) in cases {
        let e = run(&clocked(tag, tweak), "rk4", extra).err().unwrap_or_else(|| panic!("{tag}: no error"));
        assert!(e.contains(says), "{tag}: {e}");
    }
    // a Model Exchange interface with clocks
    let me = clocked("me", |s| s.replace("<CoSimulation", r#"<ModelExchange modelIdentifier="clocked"/>
<CoSimulation"#));
    let e = run(&me, "rk4", r#","interface":"me""#).err().unwrap();
    assert!(e.contains("only in Co-Simulation with event mode, not with Model Exchange: use interface \"cs\""), "{e}");
}
