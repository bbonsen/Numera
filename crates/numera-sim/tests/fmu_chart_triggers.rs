//! Exact charts in an exported FMU: a trigger at a communication point shows in the outputs
//! at that point, as in the simulation (not one step later).

use numera_sim::fmu::{self, ExportOptions, Version};
use numera_sim::*;

fn model(json: &str) -> Model {
    parse_model(json).unwrap()
}

fn write(bytes: &[u8], name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("numera_fmu_chart_test_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

/// An exact chart with an input event (the rising edge of a step), a guard on a ramp and a
/// timer, exported and hosted again: every output matches the simulation at every point.
#[test]
fn exact_chart_triggers_show_at_the_communication_point() {
    if fmu::export::c_compiler().is_none() {
        eprintln!("no C compiler: skipped");
        return;
    }
    let src = r#"{"name":"trig","dt":0.01,"t_end":0.8,"solver":"rk4","blocks":[
     {"id":"u","type":"ramp","slope":1},
     {"id":"w","type":"step","time":0.3,"before":0,"after":1},
     {"id":"e","type":"chart","inputs":["u"],"outputs":["k","g","a"],"ts":0.1,"parallel":true,"exact":true,
      "events":[{"name":"up","trigger":"rising"}],
      "states":[{"name":"E"},{"name":"E0","parent":"E"},{"name":"E1","parent":"E","entry":"k = k + 1;"},
       {"name":"G"},{"name":"G0","parent":"G"},{"name":"G1","parent":"G","entry":"g = 1;"},
       {"name":"T"},{"name":"T0","parent":"T"},{"name":"T1","parent":"T","entry":"a = 1;"}],
      "transitions":[{"from":"E0","to":"E1","event":"up"},{"from":"G0","to":"G1","guard":"u > 0.237"},{"from":"T0","to":"T1","after":0.137}]},
     {"id":"k","type":"outport"},{"id":"g","type":"outport"},{"id":"a","type":"outport"}],
     "connections":[["u","e:1"],["w","e:2"],["e:1","k"],["e:2","g"],["e:3","a"]]}"#;
    let direct = simulate(&model(src)).unwrap();
    for key in ["k", "g", "a"] {
        assert_eq!(direct.signals[key].last(), Some(&1.0), "{key} switched in the simulation");
    }
    for ver in [Version::V2, Version::V3] {
        let e = fmu::export(&model(src), &ExportOptions { version: ver, ..Default::default() }).unwrap();
        let p = write(&e.bytes, &format!("trig_{ver:?}.fmu"));
        let host = format!(
            r#"{{"name":"host","dt":0.01,"t_end":0.8,"solver":"rk4",
          "blocks":[{{"id":"B","type":"fmu","file":{:?}}},{{"id":"ks","type":"scope"}},{{"id":"gs","type":"scope"}},{{"id":"as","type":"scope"}}],
          "connections":[["B:1","ks"],["B:2","gs"],["B:3","as"]]}}"#,
            p.to_string_lossy()
        );
        let r = simulate(&model(&host)).unwrap();
        assert_eq!(r.t.len(), direct.t.len());
        for (key, want) in [("ks", "k"), ("gs", "g"), ("as", "a")] {
            let bad = r.signals[key].iter().zip(&direct.signals[want]).position(|(a, b)| (a - b).abs() > 1e-12);
            assert!(bad.is_none(), "{ver:?} {want}: differs first at t = {} ({} hosted, {} simulated)", r.t[bad.unwrap()], r.signals[key][bad.unwrap()], direct.signals[want][bad.unwrap()]);
        }
    }
}
