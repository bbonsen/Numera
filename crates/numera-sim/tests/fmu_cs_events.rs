//! FMI 3 Co-Simulation with event mode: a small FMU written by hand (`tests/fmu_ticker/ticker.c`)
//! with time events (every 0.25 s) and a state event, run through the FMU block. The FMU
//! refuses steps past its time events and calls in the wrong mode, so a run that passes also
//! follows the protocol.

use numera_sim::fmu;
use numera_sim::*;
use std::io::Write;

fn ticker(event_mode: bool) -> std::path::PathBuf {
    let ev = if event_mode { r#" hasEventMode="true""# } else { "" };
    let desc = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<fmiModelDescription fmiVersion="3.0" modelName="ticker" instantiationToken="{{ticker-3}}">
<CoSimulation modelIdentifier="ticker" canHandleVariableCommunicationStepSize="true"{ev}/>
<ModelVariables>
<Float64 name="time" valueReference="9" causality="independent" variability="continuous"/>
<Float64 name="u" valueReference="0" causality="input" variability="continuous" start="0"/>
<Int32 name="n" valueReference="1" causality="output" variability="discrete" initial="calculated"/>
<Float64 name="s" valueReference="2" causality="output" variability="discrete" initial="calculated"/>
<Float64 name="period" valueReference="3" causality="parameter" variability="fixed" start="0.25"/>
<Float64 name="x" valueReference="4" causality="output" variability="continuous" initial="calculated"/>
<Int32 name="r" valueReference="5" causality="output" variability="discrete" initial="calculated"/>
</ModelVariables>
<ModelStructure>
<Output valueReference="1" dependencies=""/>
<Output valueReference="2" dependencies=""/>
<Output valueReference="4" dependencies=""/>
<Output valueReference="5" dependencies=""/>
</ModelStructure>
</fmiModelDescription>"#
    );
    let d = std::env::temp_dir().join(format!("numera_fmu_cs_events_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(if event_mode { "ticker_ev.fmu" } else { "ticker.fmu" });
    let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("modelDescription.xml", o).unwrap();
    z.write_all(desc.as_bytes()).unwrap();
    z.start_file("sources/ticker.c", o).unwrap();
    z.write_all(include_str!("fmu_ticker/ticker.c").as_bytes()).unwrap();
    z.start_file("sources/buildDescription.xml", o).unwrap();
    z.write_all(br#"<fmiBuildDescription fmiVersion="3.0"><BuildConfiguration modelIdentifier="ticker"><SourceFileSet><SourceFile name="ticker.c"/></SourceFileSet></BuildConfiguration></fmiBuildDescription>"#).unwrap();
    z.finish().unwrap();
    p
}

fn run(p: &std::path::Path, solver: &str) -> Result<SimResult, String> {
    let json = format!(
        r#"{{"name":"host","dt":0.01,"t_end":1.5,"solver":"{solver}",
      "blocks":[{{"id":"u","type":"ramp","slope":1}},{{"id":"F","type":"fmu","file":{:?},"ts":0.1}},
        {{"id":"n","type":"outport"}},{{"id":"s","type":"outport"}},{{"id":"x","type":"outport"}},{{"id":"r","type":"outport"}}],
      "connections":[["u","F"],["F:1","n"],["F:2","s"],["F:3","x"],["F:4","r"]]}}"#,
        p.to_string_lossy()
    );
    simulate(&parse_model(&json).unwrap())
}

fn at(r: &SimResult, key: &str, t: f64) -> f64 {
    r.signals[key][r.t.iter().position(|&x| (x - t).abs() < 1e-9).unwrap()]
}

#[test]
fn co_simulation_event_mode_stops_at_time_events_and_handles_state_events() {
    if fmu::export::c_compiler().is_none() {
        return;
    }
    let p = ticker(true);
    assert!(fmu::get(&p).unwrap().desc.cs.as_ref().unwrap().has_event_mode);
    for solver in ["rk4", "dopri45"] {
        let r = run(&p, solver).unwrap_or_else(|e| panic!("{solver}: {e}"));
        for k in 1..=14 {
            let t = 0.1 * k as f64;
            // the ticks at 0.25, 0.5, …: the steps stop there (the FMU refuses to step past)
            let n = ((t + 1e-9) / 0.25).floor();
            assert_eq!(at(&r, "n", t), n, "{solver}: n at {t}");
            // sampled at the last tick: the input held over the step that ends there, set at
            // the communication point before it (0.2 for the tick at 0.25, 0.4 for 0.5)
            let held = if n == 0.0 { 0.0 } else { 0.1 * (((0.25 * n) / 0.1 - 1e-9).ceil() - 1.0) };
            assert!((at(&r, "s", t) - held).abs() < 1e-9, "{solver}: s at {t} = {}, expected {held}", at(&r, "s", t));
            // the state event at the end of the steps that reach 0.6: x back to 0
            let resets = ((t + 1e-9) / 0.6).floor();
            assert_eq!(at(&r, "r", t), resets, "{solver}: r at {t}");
            assert!((at(&r, "x", t) - (t - 0.6 * resets)).abs() < 1e-9, "{solver}: x at {t} = {}", at(&r, "x", t));
        }
    }
    // without event mode the FMU handles its events inside its steps: the same counts at the
    // communication points
    let r = run(&ticker(false), "rk4").unwrap();
    assert!(!fmu::get(&ticker(false)).unwrap().desc.cs.as_ref().unwrap().has_event_mode);
    assert_eq!(at(&r, "n", 1.0), 4.0);
    assert_eq!(at(&r, "r", 1.3), 2.0);
}
