//! Dashboard controls and live data: their simulation, and real-time runs with a fake
//! `LiveIo` (late, missing and lost data, data faster than the step, the cost of a step).

use numera_sim::live::{LiveInbox, LiveIo, LivePoint, Loopback};
use numera_sim::realtime::{simulate_realtime_live, Control, RealTime};
use numera_sim::*;
use std::collections::BTreeMap;

/// A fake live connection: values to deliver before given steps, and everything written.
#[derive(Default)]
struct Fake {
    /// Points served, by block id.
    serve: Vec<&'static str>,
    /// Before step k: (block id, values), several per step allowed.
    deliver: BTreeMap<usize, Vec<(&'static str, Vec<f64>)>>,
    points: Vec<LivePoint>,
    step: usize,
    /// (t, block id, values) of every write.
    written: Vec<(f64, String, Vec<f64>)>,
    reads: usize,
    closed: bool,
}

impl Fake {
    fn index(&self, id: &str) -> usize {
        self.points.iter().position(|p| p.block == id).unwrap_or_else(|| panic!("no live point {id}"))
    }
}

impl LiveIo for Fake {
    fn open(&mut self, points: &[LivePoint]) -> Result<Vec<bool>, String> {
        self.points = points.to_vec();
        Ok(points.iter().map(|p| self.serve.contains(&p.block.as_str())).collect())
    }
    fn read(&mut self, _t: f64, inbox: &mut LiveInbox) {
        self.reads += 1;
        if let Some(list) = self.deliver.get(&self.step).cloned() {
            for (id, v) in list {
                inbox.set(self.index(id), &v);
            }
        }
        self.step += 1;
    }
    fn write(&mut self, t: f64, point: usize, values: &[f64]) {
        self.written.push((t, self.points[point].block.clone(), values.to_vec()));
    }
    fn close(&mut self) {
        self.closed = true;
    }
}

/// As fast as the computer can: the pacing never waits.
fn fast(steps: usize, dt: f64) -> RealTime {
    RealTime { speed: 1e9, duration: Some(steps as f64 * dt), keep: 1e9 }
}

const PANEL: &str = r#"{"name":"panel","dt":0.01,"t_end":1,"solver":"euler",
 "dashboard":{"widgets":[{"block":"k","kind":"dial","x":10}]},
 "blocks":[
  {"id":"k","type":"knob","value":2,"min":0,"max":10,"step":0.5},
  {"id":"tg","type":"toggle","on":5,"off":-5},
  {"id":"pb","type":"push_button"},
  {"id":"sl","type":"slider","value":0.25},
  {"id":"g","type":"gain","k":3},
  {"id":"tx","type":"live_out","connection":"net","topic":"y"},
  {"id":"rx","type":"live_in","connection":"net","topic":"u","field":"temp","value":7,"status":true,"timeout":0.05},
  {"id":"o_k","type":"outport"},{"id":"o_tg","type":"outport"},{"id":"o_pb","type":"outport"},{"id":"o_sl","type":"outport"},
  {"id":"o_rx","type":"outport"},{"id":"o_new","type":"outport"},{"id":"o_late","type":"outport"}],
 "connections":[["k","g"],["g","tx"],["k","o_k"],["tg","o_tg"],["pb","o_pb"],["sl","o_sl"],
  ["rx","o_rx"],["rx:2","o_new"],["rx:3","o_late"]]}"#;

#[test]
fn controls_and_live_blocks_simulate_as_constants_and_initial_values() {
    let m = parse_model(PANEL).unwrap();
    let r = simulate(&m).unwrap();
    let last = |s: &str| *r.signals[s].last().unwrap();
    assert_eq!((last("o_k"), last("o_tg"), last("o_pb"), last("o_sl")), (2.0, -5.0, 0.0, 0.25));
    // live_in: its value, and a message in every step as can_receive in a simulation
    assert_eq!((last("o_rx"), last("o_new"), last("o_late")), (7.0, 1.0, 0.0));
    // live_out is an outport: what it would send is logged
    assert_eq!(last("tx"), 6.0);
    // the dashboard is kept, written back and not a warning
    let json: serde_json::Value = serde_json::from_str(PANEL).unwrap();
    assert!(unknown_keys(&json).is_empty(), "{:?}", unknown_keys(&json));
    let back: serde_json::Value = serde_json::to_value(&m).unwrap();
    assert_eq!(back["dashboard"]["widgets"][0]["kind"], "dial");
    // generated C: the knob is a constant, tunable as constants are on a board with tuning
    let mut tuned = m.clone();
    tuned.target = Some(serde_json::from_value(serde_json::json!({"board": "desktop", "tuning": true})).unwrap());
    let code = generate(&tuned).unwrap();
    let all: String = code.files.iter().map(|(_, b)| b.as_str()).collect();
    assert!(all.contains(".k__value = 2") || all.contains(".k__value = 2.0"), "the knob is not tunable: {}", &all[..all.len().min(3000)]);
}

#[test]
fn a_live_in_passes_its_simulated_input() {
    let m = parse_model(
        r#"{"name":"m","dt":0.1,"t_end":1,"blocks":[
        {"id":"s","type":"ramp","slope":2},
        {"id":"rx","type":"live_in","connection":"mqtt1","topic":"a/b","sim_input":true},
        {"id":"o","type":"outport"}],"connections":[["s","rx"],["rx","o"]]}"#,
    )
    .unwrap();
    let r = simulate(&m).unwrap();
    assert!((r.signals["o"].last().unwrap() - 2.0).abs() < 1e-12);
}

#[test]
fn bad_controls_and_live_blocks_are_refused() {
    for (block, what) in [
        (r#"{"id":"k","type":"knob","value":20,"min":0,"max":10}"#, "outside min..max"),
        (r#"{"id":"k","type":"slider","value":0,"min":1,"max":0}"#, "min ≤ max"),
        (r#"{"id":"k","type":"knob","step":-1}"#, "step"),
        (r#"{"id":"k","type":"live_in","connection":" "}"#, "connection"),
        (r#"{"id":"k","type":"live_in","connection":"c","timeout":0}"#, "timeout"),
    ] {
        let m = parse_model(&format!(r#"{{"name":"m","dt":0.1,"t_end":1,"blocks":[{block},{{"id":"o","type":"outport"}}],"connections":[["k","o"]]}}"#)).unwrap();
        let e = simulate(&m).unwrap_err();
        assert!(e.contains("k:") && e.contains(what), "{block}: {e}");
    }
}

#[test]
fn live_values_go_in_between_steps_without_compiling_again() {
    let m = parse_model(PANEL).unwrap();
    let mut fake = Fake { serve: vec!["k", "tg", "pb", "tx", "rx"], ..Fake::default() };
    fake.deliver.insert(3, vec![("k", vec![7.3])]); // on its steps of 0.5: 7.5
    fake.deliver.insert(4, vec![("tg", vec![1.0]), ("pb", vec![1.0]), ("k", vec![99.0])]); // the knob stops at 10
    fake.deliver.insert(5, vec![("pb", vec![0.0])]);
    fake.deliver.insert(2, vec![("rx", vec![20.0])]);
    // faster than the step: three values before one step, the last counts
    fake.deliver.insert(6, vec![("rx", vec![21.0]), ("rx", vec![22.0]), ("rx", vec![23.0])]);
    // a wrong length is not taken
    fake.deliver.insert(7, vec![("rx", vec![1.0, 2.0])]);
    // lost data: nothing from step 7; late data at step 20
    fake.deliver.insert(20, vec![("rx", vec![30.0])]);
    let mut updates = 0;
    let (r, stats) = simulate_realtime_live(&m, &fast(30, 0.01), &mut |_, s| {
        updates = s.updates;
        Control::Go
    }, Some(&mut fake))
    .unwrap();
    assert!(fake.closed);
    assert_eq!(updates, 0, "no new compilation");
    let col = |s: &str| r.signals[s].clone();
    let k = col("o_k");
    assert_eq!(&k[..6], &[2.0, 2.0, 2.0, 7.5, 10.0, 10.0], "the knob, from the step that took it");
    assert_eq!(&col("o_tg")[3..6], &[-5.0, 5.0, 5.0]);
    assert_eq!(&col("o_pb")[3..7], &[0.0, 1.0, 0.0, 0.0], "a button only while held");
    // live_in: its initial value until the first message; new in the step that took one
    let (rx, new, late) = (col("o_rx"), col("o_new"), col("o_late"));
    assert_eq!(&rx[..4], &[7.0, 7.0, 20.0, 20.0]);
    assert_eq!(&new[..8], &[0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    assert_eq!(rx[6], 23.0);
    // timed out as the generated C: 5 steps (0.05 s) without a message after step 6, so from
    // step 11 on, until the late message at step 20
    let first_late = late.iter().position(|&v| v == 1.0).unwrap();
    assert_eq!(first_late, 11, "{late:?}");
    assert!(late[11..20].iter().all(|&v| v == 1.0) && late[20] == 0.0 && new[20] == 1.0 && rx[20] == 30.0, "{late:?}");
    // timed out twice: after step 6, and again 0.05 s after the late message
    assert_eq!((stats.live_overwritten, stats.live_rejected, stats.live_timeouts), (2, 1, 2));
    assert_eq!(stats.live_points, 5);
    // one per point and step that took a value: rx, k, (tg, pb, k), pb, rx, rx
    assert_eq!(stats.live_received, 8);
    // live_out: sent at the start and whenever its value changed (3·knob)
    let sent: Vec<(f64, f64)> = fake.written.iter().filter(|w| w.1 == "tx").map(|w| (w.0, w.2[0])).collect();
    assert_eq!(sent.iter().map(|s| s.1).collect::<Vec<_>>(), vec![6.0, 22.5, 30.0], "{sent:?}");
    assert!((sent[1].0 - 0.03).abs() < 1e-12);
    assert_eq!(fake.reads, 31, "one read before each step");
}

#[test]
fn points_a_live_io_does_not_serve_run_as_in_a_simulation() {
    let m = parse_model(PANEL).unwrap();
    let mut fake = Fake { serve: vec!["tx"], ..Fake::default() };
    let (r, stats) = simulate_realtime_live(&m, &fast(5, 0.01), &mut |_, _| Control::Go, Some(&mut fake)).unwrap();
    let last = |s: &str| *r.signals[s].last().unwrap();
    assert_eq!((last("o_k"), last("o_rx"), last("o_new"), last("o_late")), (2.0, 7.0, 1.0, 0.0));
    assert_eq!(stats.live_points, 1);
    // what open() saw: every point, with its kind, names and initial values
    let names: Vec<(&str, bool, usize)> = fake.points.iter().map(|p| (p.block.as_str(), p.input, p.width())).collect();
    assert_eq!(names, vec![("k", true, 1), ("tg", true, 1), ("pb", true, 1), ("sl", true, 1), ("tx", false, 1), ("rx", true, 1)]);
    assert_eq!(fake.points[5].connection(), Some("net"));
}

#[test]
fn can_and_serial_blocks_get_their_live_data_through_the_same_trait() {
    let m = parse_model(
        r#"{"name":"m","dt":0.01,"t_end":1,"blocks":[
        {"id":"rx","type":"can_receive","message":256,"status":true,"timeout":0.03,"sim_input":true,
         "signals":[{"name":"speed","start":0,"length":16,"value":1},{"name":"temp","start":16,"length":8,"value":2}]},
        {"id":"src","type":"constant","value":-1},
        {"id":"tx","type":"can_transmit","message":512,"period":0.02,
         "signals":[{"name":"a","start":0,"length":16},{"name":"b","start":16,"length":16}]},
        {"id":"o1","type":"outport"},{"id":"o2","type":"outport"},{"id":"o3","type":"outport"},{"id":"o4","type":"outport"}],
        "connections":[["src","rx:1"],["src","rx:2"],["rx:1","o1"],["rx:2","o2"],["rx:3","o3"],["rx:4","o4"],["rx:1","tx:1"],["rx:2","tx:2"]]}"#,
    )
    .unwrap();
    // without live data: the simulated inputs
    let r = simulate(&m).unwrap();
    assert_eq!(*r.signals["o1"].last().unwrap(), -1.0);
    let mut fake = Fake { serve: vec!["rx", "tx"], ..Fake::default() };
    fake.deliver.insert(1, vec![("rx", vec![120.0, 45.0])]);
    let (r, _) = simulate_realtime_live(&m, &fast(8, 0.01), &mut |_, _| Control::Go, Some(&mut fake)).unwrap();
    assert_eq!(&r.signals["o1"][..3], &[1.0, 120.0, 120.0], "the signals' values before the first message, then the message");
    assert_eq!(&r.signals["o2"][..3], &[2.0, 45.0, 45.0]);
    assert_eq!(&r.signals["o3"][..3], &[0.0, 1.0, 0.0]);
    // as the generated C: 3 steps without a message after the one at step 1
    assert_eq!(r.signals["o4"][3], 0.0);
    assert_eq!(r.signals["o4"][4], 1.0, "timed out 0.03 s after the message");
    // can_transmit: every 0.02 s
    let sent: Vec<(f64, Vec<f64>)> = fake.written.iter().map(|w| (w.0, w.2.clone())).collect();
    assert_eq!(sent.len(), 5, "{sent:?}");
    assert_eq!(sent[1], (0.02, vec![120.0, 45.0]));
    // before the first message the timeout counts from one step before the start, as in C:
    // timed out at step 2 (timeout 0.03 = 3 steps) when nothing ever comes
    let mut quiet = Fake { serve: vec!["rx"], ..Fake::default() };
    let (r, _) = simulate_realtime_live(&m, &fast(5, 0.01), &mut |_, _| Control::Go, Some(&mut quiet)).unwrap();
    assert_eq!(&r.signals["o4"][..4], &[0.0, 0.0, 1.0, 1.0]);
}

#[test]
fn the_loopback_connection_needs_no_network() {
    let m = parse_model(
        r#"{"name":"m","dt":0.1,"t_end":1,"solver":"euler","blocks":[
        {"id":"s","type":"ramp","slope":10},
        {"id":"tx","type":"live_out","connection":"loopback","topic":"room/temp"},
        {"id":"rx","type":"live_in","connection":"loopback","topic":"room/temp","value":-1},
        {"id":"o","type":"outport"}],"connections":[["s","tx"],["rx","o"]]}"#,
    )
    .unwrap();
    let mut lb = Loopback::default();
    let (r, stats) = simulate_realtime_live(&m, &fast(5, 0.1), &mut |_, _| Control::Go, Some(&mut lb)).unwrap();
    // one step later
    let o = &r.signals["o"];
    assert_eq!(o[0], -1.0);
    for k in 1..o.len() {
        assert!((o[k] - (k - 1) as f64).abs() < 1e-9, "{o:?}");
    }
    assert_eq!(stats.live_points, 2);
}

#[test]
fn a_change_of_parameters_keeps_the_live_values() {
    let m = parse_model(PANEL).unwrap();
    let mut faster = m.clone();
    if let Some(b) = faster.blocks.iter_mut().find(|b| b.id == "g") {
        b.kind = model::BlockKind::Gain { k: model::Vals::One(4.0) };
    }
    let mut fake = Fake { serve: vec!["k", "tx"], ..Fake::default() };
    fake.deliver.insert(2, vec![("k", vec![5.0])]);
    let mut n = 0;
    let (r, stats) = simulate_realtime_live(&m, &fast(10, 0.01), &mut |_, _| {
        n += 1;
        if n == 5 {
            return Control::Update(Box::new(faster.clone()));
        }
        Control::Go
    }, Some(&mut fake))
    .unwrap();
    assert_eq!(stats.updates, 1, "{:?}", stats.note);
    let tx = &r.signals["tx"];
    assert_eq!((tx[3], tx[8], r.signals["o_k"][8]), (15.0, 20.0, 5.0), "{tx:?}");
}

#[test]
fn the_cost_of_live_data_per_step() {
    // twenty live inputs and outputs: what a step costs more than without them
    let mut blocks = Vec::new();
    let mut conns = Vec::new();
    for i in 0..20 {
        blocks.push(format!(r#"{{"id":"k{i}","type":"knob","max":100}}"#));
        blocks.push(format!(r#"{{"id":"g{i}","type":"gain","k":2}}"#));
        blocks.push(format!(r#"{{"id":"o{i}","type":"live_out","connection":"c","period":0.001}}"#));
        conns.push(format!(r#"["k{i}","g{i}"],["g{i}","o{i}"]"#));
    }
    let src = format!(r#"{{"name":"m","dt":0.001,"t_end":1,"solver":"euler","blocks":[{}],"connections":[{}]}}"#, blocks.join(","), conns.join(","));
    let m = parse_model(&src).unwrap();
    let steps = 5000;
    let mut deliver = BTreeMap::new();
    let ids: Vec<&'static str> = (0..20).map(|i| &*Box::leak(format!("k{i}").into_boxed_str())).collect();
    for k in 0..steps {
        deliver.insert(k, ids.iter().map(|id| (*id, vec![(k % 100) as f64])).collect());
    }
    let mut serve = ids.clone();
    serve.extend((0..20).map(|i| &*Box::leak(format!("o{i}").into_boxed_str())));
    let time = |io: Option<&mut dyn LiveIo>| {
        let t0 = std::time::Instant::now();
        let (_, s) = simulate_realtime_live(&m, &fast(steps, 0.001), &mut |_, _| Control::Go, io).unwrap();
        (t0.elapsed().as_secs_f64(), s)
    };
    let (plain, _) = time(None);
    let mut fake = Fake { serve, deliver, ..Fake::default() };
    let (live, s) = time(Some(&mut fake));
    assert_eq!(s.live_received, 20 * steps as u64);
    assert_eq!(s.live_sent, 20 * (steps as u64 + 1));
    let per_step = (live - plain) / steps as f64;
    println!("live data: {:.2} µs more per step for 40 points ({:.2} µs a step without)", per_step * 1e6, plain / steps as f64 * 1e6);
    // generous: a debug build on a busy computer; the point is that nothing is compiled again
    assert!(per_step < 200e-6, "{:.1} µs per step", per_step * 1e6);
}

#[test]
fn the_live_dashboard_example_runs_without_hardware_or_network() {
    let path = format!("{}/../../examples/live_dashboard.nsim", env!("CARGO_MANIFEST_DIR"));
    let m = load_model(&path).unwrap();
    // a simulation: the reading is the room's temperature (its simulated input), held at 21
    let r = simulate(&m).unwrap();
    let room = &r.signals["temperature"];
    assert!(room[3000..].iter().all(|v| (v - 21.0).abs() < 0.6), "{:?}", &room[3000..3010]);
    // live, with the loopback connection and a dashboard that turns the setpoint down to 16
    // after 60 s and holds the window open between 200 and 230 s
    struct Panel {
        lb: Loopback,
        points: Vec<LivePoint>,
    }
    impl LiveIo for Panel {
        fn open(&mut self, points: &[LivePoint]) -> Result<Vec<bool>, String> {
            self.points = points.to_vec();
            let mut on = self.lb.open(points)?;
            for (i, p) in points.iter().enumerate() {
                on[i] |= numera_sim::live::is_control(&p.kind);
            }
            Ok(on)
        }
        fn read(&mut self, t: f64, inbox: &mut LiveInbox) {
            self.lb.read(t, inbox);
            let at = |id: &str| self.points.iter().position(|p| p.block == id).unwrap();
            if (t - 60.0).abs() < 1e-6 {
                inbox.set(at("setpoint"), &[16.0]);
            }
            if (t - 200.0).abs() < 1e-6 {
                inbox.set(at("window"), &[1.0]);
            }
            if (t - 230.0).abs() < 1e-6 {
                inbox.set(at("window"), &[0.0]);
            }
        }
        fn write(&mut self, t: f64, point: usize, values: &[f64]) {
            self.lb.write(t, point, values);
        }
    }
    let mut io = Panel { lb: Loopback::default(), points: Vec::new() };
    let (r, s) = simulate_realtime_live(&m, &fast(3000, 0.1), &mut |_, _| Control::Go, Some(&mut io)).unwrap();
    assert_eq!(s.live_points, 5);
    let room = &r.signals["temperature"];
    let at = |t: f64| room[(t / 0.1).round() as usize];
    // warms to about 21, then to about 16 after the setpoint went down; the window cools it
    assert!((at(55.0) - 21.0).abs() < 1.0, "{}", at(55.0));
    assert!((at(195.0) - 16.0).abs() < 1.0, "{}", at(195.0));
    assert!(at(229.0) < at(199.0) - 1.0, "{} {}", at(199.0), at(229.0));
    assert!(s.live_received > 300, "the sensor's messages: {}", s.live_received);
}

#[test]
fn simulate_in_real_time_from_the_language_takes_the_loopback_connection() {
    // forward slashes: in double quotes, a backslash of a Windows path starts an escape such as \n
    let path = format!("{}/../../examples/live_dashboard.nsim", env!("CARGO_MANIFEST_DIR")).replace('\\', "/");
    let mut it = numera_core::Interpreter::new();
    numera_sim::register(&mut it);
    // 20 model seconds at 400 times real time: about 0.05 s
    let out = it.eval(&format!(r#"[t, y, names, info] = simulate("{path}", "RealTime", 400, "Duration", 20); disp([info.live_points, info.live_received > 30, info.live_sent > 30])"#)).unwrap();
    assert!(out.split_whitespace().collect::<Vec<_>>().ends_with(&["2", "1", "1"]), "{out}");
    // without live connections the reading is the room itself (its simulated input)
    let out = it.eval(&format!(r#"[t, y, names, info] = simulate("{path}", "RealTime", 400, "Duration", 2, "Live", false); disp(info.live_points)"#)).unwrap();
    assert!(out.trim().ends_with('0'), "{out}");
    let e = it.eval(&format!(r#"simulate("{path}", "Live", false)"#)).unwrap_err().to_string();
    assert!(e.contains("real-time"), "{e}");
}

#[test]
fn the_live_plan_of_a_model_lists_its_links_without_running() {
    let m = parse_model(&PANEL.replace(r#""connection":"net","topic":"y"}"#, r#""connection":"net","topic":"y","qos":1,"retain":true,"safe":0}"#)).unwrap();
    let p = numera_sim::live::plan(&m).unwrap();
    let links: Vec<(&str, Option<&str>, bool)> = p.iter().filter(|p| p.connection().is_some()).map(|p| (p.block.as_str(), p.connection(), p.input)).collect();
    assert_eq!(links, vec![("tx", Some("net"), false), ("rx", Some("net"), true)]);
    assert!(matches!(&p[4].kind, model::BlockKind::LiveOut { qos: 1, retain: true, safe: Some(_), .. }));
    let bad = parse_model(&PANEL.replace(r#""topic":"y"}"#, r#""topic":"y","method":"GET"}"#)).unwrap();
    assert!(simulate(&bad).unwrap_err().contains("POST or PUT"));
}

#[test]
fn a_connection_that_fails_stops_the_run_with_its_error_and_is_closed() {
    struct Broken(usize, bool);
    impl LiveIo for Broken {
        fn open(&mut self, points: &[LivePoint]) -> Result<Vec<bool>, String> {
            Ok(vec![true; points.len()])
        }
        fn read(&mut self, _t: f64, _inbox: &mut LiveInbox) {
            self.0 += 1;
        }
        fn write(&mut self, _t: f64, _point: usize, _values: &[f64]) {}
        fn error(&mut self) -> Option<String> {
            (self.0 > 3).then(|| "net: the broker closed the connection".to_string())
        }
        fn close(&mut self) {
            self.1 = true;
        }
    }
    let m = parse_model(PANEL).unwrap();
    let mut io = Broken(0, false);
    let e = simulate_realtime_live(&m, &fast(10, 0.01), &mut |_, _| Control::Go, Some(&mut io)).unwrap_err();
    assert!(e.contains("broker closed"), "{e}");
    assert!(io.1, "closed after the error");
}
