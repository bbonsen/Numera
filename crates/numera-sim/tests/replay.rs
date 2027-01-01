//! A recorded live run replayed through the generated C: every step agrees with the simulator.

use numera_sim::firmware::replay;
use numera_sim::live::{LiveInbox, LiveIo, LivePoint};
use numera_sim::realtime::{simulate_realtime_with, Control, RealTime};
use numera_sim::record::Recorder;
use numera_sim::*;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A fake connection: values before given steps.
#[derive(Default)]
struct Fake {
    deliver: BTreeMap<usize, Vec<(&'static str, Vec<f64>)>>,
    points: Vec<LivePoint>,
    step: usize,
}

impl LiveIo for Fake {
    fn open(&mut self, points: &[LivePoint]) -> Result<Vec<bool>, String> {
        self.points = points.to_vec();
        Ok(points.iter().map(|p| p.block != "unserved").collect())
    }
    fn read(&mut self, _t: f64, inbox: &mut LiveInbox) {
        for (id, v) in self.deliver.get(&self.step).cloned().unwrap_or_default() {
            let i = self.points.iter().position(|p| p.block == id).unwrap();
            inbox.set(i, &v);
        }
        self.step += 1;
    }
    fn write(&mut self, _t: f64, _point: usize, _values: &[f64]) {}
}

fn have_cc() -> bool {
    let ok = ["cc", "gcc", "clang"].into_iter().any(|c| std::process::Command::new(c).arg("--version").output().is_ok());
    if !ok {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "no C compiler");
    }
    ok
}

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("numera_replay_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Record `steps` steps of a live run of `m` with these deliveries into `dir/run.nrec`.
fn record(m: &Model, deliver: &[(usize, &'static str, Vec<f64>)], steps: usize, d: &std::path::Path) -> String {
    let mut f = Fake::default();
    for (k, id, v) in deliver {
        f.deliver.entry(*k).or_default().push((id, v.clone()));
    }
    let path = d.join("run.nrec").to_string_lossy().to_string();
    let mut rec = Recorder::to_file(&path).unwrap();
    let opts = RealTime { speed: 1e9, duration: Some(steps as f64 * m.dt), keep: 1e9 };
    simulate_realtime_with(m, &opts, &mut |_, _| Control::Go, Some(&mut f), Some(&mut rec)).unwrap();
    drop(rec);
    path
}

/// A controller with every kind of live input: the dashboard, `live_in`, CAN and serial.
const CONTROLLER: &str = r#"{"name":"ctl","dt":0.01,"t_end":1,"solver":"rk4",
 "blocks":[
  {"id":"set","type":"knob","value":2,"min":0,"max":10,"step":0.5},
  {"id":"on","type":"toggle","on":1,"off":0},
  {"id":"rx","type":"live_in","connection":"c","topic":"u","value":0,"status":true,"timeout":0.05},
  {"id":"meas","type":"can_receive","message":256,"status":true,"timeout":0.1,"signals":[{"name":"y","start":0,"length":16,"signed":true,"scale":0.01}]},
  {"id":"line","type":"serial_receive","status":true,"timeout":0.2,"signals":[{"name":"a","value":1},{"name":"b"}]},
  {"id":"unserved","type":"slider","value":0.25,"min":0,"max":1},
  {"id":"err","type":"sum","signs":"+-++"},
  {"id":"pi","type":"pid","kp":1.5,"ki":4,"kd":0},
  {"id":"x","type":"integrator","x0":0.5},
  {"id":"g","type":"product"},
  {"id":"cmd","type":"can_transmit","message":257,"period":0.05,"signals":[{"name":"u","start":0,"length":16,"signed":true,"scale":0.01}]},
  {"id":"tx","type":"live_out","connection":"c","topic":"y"},
  {"id":"o_u","type":"outport"},{"id":"o_x","type":"outport"},{"id":"o_late","type":"outport"},{"id":"o_new","type":"outport"}],
 "connections":[["set","err:1"],["meas","err:2"],["rx","err:3"],["unserved","err:4"],["err","pi"],["pi","g:1"],["on","g:2"],
  ["g","x"],["g","cmd"],["x","tx"],["line:2","o_late"],["g","o_u"],["x","o_x"],["meas:3","o_new"]]}"#;

fn deliveries() -> Vec<(usize, &'static str, Vec<f64>)> {
    vec![
        (2, "set", vec![6.3]),
        (5, "on", vec![1.0]),
        (7, "meas", vec![1.25]),
        (9, "rx", vec![0.4]),
        (12, "line", vec![3.5, -2.0]),
        (30, "meas", vec![2.5]),
        (55, "set", vec![1.0]),
        (60, "on", vec![0.0]),
        (61, "on", vec![1.0]),
    ]
}

#[test]
fn a_recorded_run_replays_through_the_c_as_in_the_simulator() {
    if !have_cc() {
        return;
    }
    let m = parse_model(CONTROLLER).unwrap();
    let d = dir("double");
    let path = record(&m, &deliveries(), 100, &d);
    let r = replay::check(&m, &path, &d.join("c"), None).unwrap();
    assert!(r.passed(), "{}", r.text());
    assert_eq!(r.steps, 101, "{}", r.text());
    assert!(!r.single);
    // every live input that the model uses reached the C (the C leaves out unused ones, as the
    // firmware does), and every output was compared (live_out and CAN too)
    for i in ["set", "on", "rx", "meas__y", "meas__timed_out", "line__b", "unserved"] {
        assert!(r.inputs.iter().any(|n| n == i), "{i} not fed: {:?}", r.inputs);
    }
    let outs: Vec<&str> = r.outputs.iter().map(|o| o.name.as_str()).collect();
    for o in ["o_u", "o_x", "o_late", "o_new", "cmd__u", "tx"] {
        assert!(outs.contains(&o), "{o} not compared: {outs:?}");
    }
    // the run did something: the timeouts and the controller moved
    let late = r.outputs.iter().find(|o| o.name == "o_x").unwrap();
    assert!(late.worst <= replay::TOLERANCE_DOUBLE);
    // the recorded values reached the C at their steps
    let fed = std::fs::read_to_string(d.join("c").join("inputs.txt")).unwrap();
    let row = |k: usize| fed.lines().filter(|l| l.starts_with('s')).nth(k).unwrap().split_whitespace().skip(1).map(|w| w.parse::<f64>().unwrap()).collect::<Vec<_>>();
    let col = |n: &str| r.inputs.iter().position(|i| i == n).unwrap();
    assert_eq!((row(6)[col("meas__y")], row(7)[col("meas__y")], row(30)[col("meas__y")]), (0.0, 1.25, 2.5));
    assert_eq!((row(8)[col("rx")], row(9)[col("rx")]), (0.0, 0.4));
    assert_eq!(row(12)[col("line__b")], -2.0);
    assert_eq!((row(1)[col("set")], row(2)[col("set")]), (2.0, 6.5)); // on the knob's steps of 0.5
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    let text = std::fs::read_to_string(d.join("c").join("outputs.txt")).unwrap();
    let last: Vec<f64> = text.lines().last().unwrap().split_whitespace().skip(1).map(|w| w.parse().unwrap()).collect();
    assert!(last.iter().any(|v| *v != 0.0), "{text}");
    assert!(r.text().contains("the C agrees with the simulator"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_single_precision_board_replays_within_its_tolerance() {
    if !have_cc() {
        return;
    }
    // the same controller on the Nucleo, with a pin and PWM: the C computes in float
    let board = CONTROLLER
        .replace(r#""solver":"rk4","#, r#""solver":"rk4","target":{"board":"nucleo_f446re","precision":"single"},"#)
        .replace(r#"{"id":"o_u","type":"outport"}"#, r#"{"id":"pwm","type":"pwm_out","pin":"PA8"},{"id":"pot","type":"analog_in","pin":"PA0","sim_input":true,"adc":true},{"id":"plant","type":"sine","amplitude":1,"frequency":2,"bias":1.5},{"id":"o_pot","type":"outport"},{"id":"o_u","type":"outport"}"#)
        .replace(r#"["g","o_u"]"#, r#"["g","o_u"],["x","pwm"],["plant","pot"],["pot","o_pot"]"#)
        .replace(r#"{"id":"tx","type":"live_out","connection":"c","topic":"y"},"#, "")
        .replace(r#"["x","tx"],"#, "")
        .replace(r#"{"id":"rx","type":"live_in","connection":"c","topic":"u","value":0,"status":true,"timeout":0.05},"#, r#"{"id":"rx","type":"constant","value":0},"#)
        .replace(r#"{"id":"line","type":"serial_receive","status":true,"timeout":0.2,"signals":[{"name":"a","value":1},{"name":"b"}]},"#, r#"{"id":"line","type":"constant","value":[1,0,0,1]},{"id":"pick","type":"demux","outputs":4},"#)
        .replace(r#"["line:2","o_late"]"#, r#"["line","pick"],["pick:2","o_late"]"#);
    let m = parse_model(&board).unwrap();
    let deliver: Vec<_> = deliveries().into_iter().filter(|(_, id, _)| !matches!(*id, "rx" | "line")).collect();
    let d = dir("single");
    let path = record(&m, &deliver, 100, &d);
    let r = replay::check(&m, &path, &d.join("c"), None).unwrap();
    assert!(r.single);
    assert!(r.passed(), "{}", r.text());
    // the pin's simulated value went in, PWM's duty came out
    assert!(r.inputs.iter().any(|n| n == "pot"), "{:?}", r.inputs);
    assert!(r.outputs.iter().any(|o| o.name == "pwm"), "{}", r.text());
    // float is not double: with no tolerance at all the differences show
    let strict = replay::check(&m, &path, &d.join("c"), Some(0.0)).unwrap();
    assert!(!strict.passed() && strict.text().contains("DIFF"), "{}", strict.text());
    let _ = std::fs::remove_dir_all(&d);
}

/// Record a run of `m` that takes the models of `changes` after the given steps (as the
/// dashboard's parameter changes do).
fn record_changes(m: &Model, changes: Vec<(usize, Model)>, steps: usize, d: &std::path::Path) -> String {
    let path = d.join("run.nrec").to_string_lossy().to_string();
    let mut rec = Recorder::to_file(&path).unwrap();
    let mut changes: BTreeMap<usize, Model> = changes.into_iter().collect();
    let opts = RealTime { speed: 1e9, duration: Some(steps as f64 * m.dt), keep: 1e9 };
    let mut f = Fake::default();
    for (k, id, v) in deliveries() {
        f.deliver.entry(k).or_default().push((id, v));
    }
    simulate_realtime_with(
        m,
        &opts,
        &mut |r, _| match changes.remove(&(r.t.len() - 1)) {
            Some(t) => Control::Update(Box::new(t)),
            None => Control::Go,
        },
        Some(&mut f),
        Some(&mut rec),
    )
    .unwrap();
    drop(rec);
    path
}

/// The controller with other values of tunable parameters (the PID's gains, the integrator's
/// gain is not one: see the next test).
fn retuned(kp: f64, ki: f64) -> Model {
    parse_model(&CONTROLLER.replace(r#""kp":1.5,"ki":4"#, &format!(r#""kp":{kp:?},"ki":{ki:?}"#))).unwrap()
}

#[test]
fn parameter_changes_during_the_run_reach_the_c() {
    if !have_cc() {
        return;
    }
    let m = parse_model(CONTROLLER).unwrap();
    let d = dir("update");
    let path = record_changes(&m, vec![(20, retuned(3.0, 4.0)), (45, retuned(3.0, 0.5))], 100, &d);
    let r = replay::check(&m, &path, &d.join("c"), None).unwrap();
    // bit for bit as the simulator, which took the changes after steps 20 and 45
    assert!(r.passed(), "{}", r.text());
    assert_eq!(r.changes, vec![(21, 1), (46, 1)], "{}", r.text());
    assert!(r.outputs.iter().all(|o| o.worst == 0.0), "{}", r.text());
    assert!(r.notes.iter().any(|n| n.contains("live tuning on")), "{:?}", r.notes);
    let fed = std::fs::read_to_string(d.join("c").join("inputs.txt")).unwrap();
    assert_eq!(fed.lines().filter(|l| l.starts_with('p')).count(), 2, "{fed}");
    // without the changes the C would differ: the changes mattered
    let plain = dir("update_plain");
    let unchanged = record(&m, &deliveries(), 100, &plain);
    assert!(replay::check(&m, &unchanged, &plain.join("c"), None).unwrap().passed());
    let last = |d: &std::path::Path| std::fs::read_to_string(d.join("c").join("outputs.txt")).unwrap().lines().last().unwrap().to_string();
    assert_ne!(last(&d), last(&plain));
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&plain);
}

#[test]
fn a_change_that_live_tuning_cannot_make_is_refused() {
    let m = parse_model(CONTROLLER).unwrap();
    let d = dir("refused");
    // the integrator's initial value is not a tunable parameter
    let other = parse_model(&CONTROLLER.replace(r#""x0":0.5"#, r#""x0":0.75"#)).unwrap();
    let path = record_changes(&m, vec![(5, other)], 20, &d);
    let e = replay::check(&m, &path, &d.join("c"), None).unwrap_err();
    assert!(e.contains("after step 5") && e.contains("live tuning cannot"), "{e}");
    let _ = std::fs::remove_dir_all(&d);
}

/// Nonvirtual buses at the ports: C structs whose fields have the bus type's data types.
const TYPED_PORTS: &str = r#"{"name":"typed","dt":0.01,"t_end":0.5,"solver":"rk4",
 "bus_types":{"Cmd":[{"name":"mode","type":"int8"},{"name":"on","type":"boolean"},{"name":"gain","type":"single"},{"name":"pos","width":2}]},
 "blocks":[
 {"id":"set","type":"slider","value":0.25,"min":0,"max":1},
 {"id":"cmd","type":"inport","bus_type":"Cmd","value":[3,1,0.5,1,2]},
 {"id":"sel","type":"bus_selector","select":["mode","gain","pos"]},
 {"id":"r","type":"ramp","slope":100},
 {"id":"p","type":"product"},
 {"id":"st","type":"bus_creator","inputs":4,"bus_type":"Cmd","nonvirtual":true},
 {"id":"state","type":"outport","bus_type":"Cmd"},
 {"id":"y","type":"outport"},{"id":"pos","type":"outport"}],
 "connections":[["cmd","sel"],["sel:1","p:1"],["r","p:2"],["sel:2","y"],["sel:3","pos"],
  ["p","st:1"],["r","st:2"],["set","st:3"],["sel:3","st:4"],["st","state"]]}"#;

#[test]
fn bus_ports_replay_through_the_c() {
    if !have_cc() {
        return;
    }
    let m = parse_model(TYPED_PORTS).unwrap();
    let d = dir("bus");
    let path = record(&m, &[(10, "set", vec![0.75])], 50, &d);
    let r = replay::check(&m, &path, &d.join("c"), None).unwrap();
    assert!(r.passed(), "{}", r.text());
    for i in ["cmd.mode", "cmd.on", "cmd.gain", "cmd.pos[2]", "set"] {
        assert!(r.inputs.iter().any(|n| n == i), "{i} not fed: {:?}", r.inputs);
    }
    // the int8 field holds its range: 3 * ramp passes 127 within the run
    let mode = r.outputs.iter().find(|o| o.name == "state.mode").unwrap_or_else(|| panic!("{}", r.text()));
    assert_eq!(mode.worst, 0.0);
    let text = std::fs::read_to_string(d.join("c").join("outputs.txt")).unwrap();
    assert!(text.lines().any(|l| l.split_whitespace().nth(1) == Some("127")), "{text}");
    let _ = std::fs::remove_dir_all(&d);
}
