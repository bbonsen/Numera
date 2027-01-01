//! Recordings of live runs and their replay: the same signals without any connection.

use numera_sim::live::{LiveInbox, LiveIo, LivePoint};
use numera_sim::realtime::{simulate_realtime_with, Control, RealTime};
use numera_sim::record::{self, Recorder, Recording};
use numera_sim::*;
use std::collections::BTreeMap;

/// A fake connection: values before given steps; counts what it is asked to send.
#[derive(Default)]
struct Fake {
    serve: Vec<&'static str>,
    deliver: BTreeMap<usize, Vec<(&'static str, Vec<f64>)>>,
    points: Vec<LivePoint>,
    step: usize,
    written: usize,
}

impl LiveIo for Fake {
    fn open(&mut self, points: &[LivePoint]) -> Result<Vec<bool>, String> {
        self.points = points.to_vec();
        Ok(points.iter().map(|p| self.serve.contains(&p.block.as_str())).collect())
    }
    fn read(&mut self, _t: f64, inbox: &mut LiveInbox) {
        for (id, v) in self.deliver.get(&self.step).cloned().unwrap_or_default() {
            let i = self.points.iter().position(|p| p.block == id).unwrap();
            inbox.set(i, &v);
        }
        self.step += 1;
    }
    fn write(&mut self, _t: f64, _point: usize, _values: &[f64]) {
        self.written += 1;
    }
}

const PLANT: &str = r#"{"name":"plant","dt":0.01,"t_end":1,"solver":"rk4",
 "blocks":[
  {"id":"k","type":"knob","value":2,"min":0,"max":10,"step":0.5},
  {"id":"tg","type":"toggle","on":1,"off":0},
  {"id":"rx","type":"live_in","connection":"secret-broker","topic":"site/u","value":0,"status":true,"timeout":0.05},
  {"id":"sum","type":"sum","signs":"+++"},
  {"id":"g","type":"gain","k":0.5},
  {"id":"x","type":"integrator","x0":1},
  {"id":"tx","type":"live_out","connection":"secret-broker","topic":"site/y"},
  {"id":"o_x","type":"outport"},{"id":"o_new","type":"outport"},{"id":"o_late","type":"outport"}],
 "connections":[["k","sum"],["tg","sum:2"],["rx","sum:3"],["sum","g"],["g","x"],["x","tx"],["x","o_x"],
  ["rx:2","o_new"],["rx:3","o_late"]]}"#;

fn fake() -> Fake {
    let mut f = Fake { serve: vec!["k", "tg", "rx", "tx"], ..Fake::default() };
    f.deliver.insert(3, vec![("k", vec![7.3])]);
    f.deliver.insert(10, vec![("tg", vec![1.0]), ("rx", vec![2.5])]);
    f.deliver.insert(11, vec![("rx", vec![-1.0]), ("k", vec![4.0]), ("k", vec![f64::NAN])]); // the newest counts, also NaN (the knob's min)
    f.deliver.insert(40, vec![("rx", vec![3.0])]);
    f.deliver.insert(70, vec![("k", vec![99.0]), ("tg", vec![0.0])]);
    f
}

fn opts(steps: usize) -> RealTime {
    RealTime { speed: 1e9, duration: Some(steps as f64 * 0.01), keep: 1e9 }
}

/// A live run with a parameter change at step 50, recorded with `rec`.
fn live_run(m: &Model, rec: &mut Recorder) -> (SimResult, RtStats) {
    let mut tuned = m.clone();
    for b in &mut tuned.blocks {
        if let BlockKind::Gain { k } = &mut b.kind {
            *k = 2.0.into();
        }
    }
    let mut f = fake();
    let mut tuned = Some(tuned);
    simulate_realtime_with(
        m,
        &opts(100),
        &mut |r, _| {
            if r.t.len() == 51 {
                if let Some(t) = tuned.take() {
                    return Control::Update(Box::new(t));
                }
            }
            Control::Go
        },
        Some(&mut f),
        Some(rec),
    )
    .unwrap()
}

fn same_signals(a: &SimResult, b: &SimResult) {
    assert_eq!(a.t.len(), b.t.len());
    assert_eq!(a.t, b.t);
    for (name, v) in &a.signals {
        let w = &b.signals[name];
        assert!(v.iter().zip(w).all(|(x, y)| x.to_bits() == y.to_bits()), "signal {name} differs");
    }
}

#[test]
fn a_replay_gives_the_signals_of_the_live_run() {
    let m = parse_model(PLANT).unwrap();
    let mut rec = Recorder::in_memory();
    let (live, stats) = live_run(&m, &mut rec);
    assert_eq!(stats.updates, 1);
    let st = stats.recording.clone().unwrap();
    assert_eq!((st.events, st.updates, st.note.clone()), (8, 1, None));
    let text = rec.text().unwrap();
    // the header and the values hold no connection names or topics (a parameter change holds
    // the model, which names connections, never their addresses or passwords)
    let plain: String = text.lines().filter(|l| !l.contains("\"update\"")).collect();
    assert!(!plain.contains("secret-broker") && !plain.contains("site/"), "{text}");
    assert!(text.contains("\"NaN\""));
    assert!(text.lines().last().unwrap().contains("\"end\":100"));
    // the live run saw the tuned gain and the knob on its range
    assert!(live.signals["o_late"].contains(&1.0));

    let (again, rs) = record::replay(&m, Recording::from_text(text.clone()).unwrap(), &RealTime::default(), &mut |_, _| Control::Go).unwrap();
    same_signals(&live, &again);
    assert_eq!((rs.replay_events, rs.replay_updates, rs.live_sent), (8, 1, 0));
    assert_eq!(rs.note, None);
    assert_eq!(rs.overruns, 0);

    // to a file (in the system's temporary folder) and back, line by line
    let path = std::env::temp_dir().join(format!("numera-record-{}.nrec", std::process::id()));
    let p = path.to_str().unwrap();
    let mut frec = Recorder::to_file(p).unwrap();
    let (live2, _) = live_run(&m, &mut frec);
    same_signals(&live, &live2);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    let info = record::info(p).unwrap();
    assert_eq!((info["model"].as_str(), info["steps"].as_u64(), info["events"].as_u64(), info["updates"].as_u64()), (Some("plant"), Some(100), Some(8), Some(1)));
    assert_eq!(info["points"].as_array().unwrap().len(), 4);
    assert_eq!(info["points"][3]["type"], "live_out");
    let (fromfile, _) = record::replay(&m, Recording::open(p).unwrap(), &RealTime::default(), &mut |_, _| Control::Go).unwrap();
    same_signals(&live, &fromfile);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_replay_refuses_another_model_and_notes_changed_parameters() {
    let m = parse_model(PLANT).unwrap();
    let mut rec = Recorder::in_memory();
    live_run(&m, &mut rec);
    let text = rec.text().unwrap();
    // the inputs do not fit: an input the recording has nothing for, or of another kind
    let other = parse_model(&PLANT.replace(r#"{"id":"sum""#, r#"{"id":"rx2","type":"live_in","connection":"c","topic":"v","value":0},{"id":"o_rx2","type":"outport"},{"id":"sum""#).replace(r#"["x","o_x"]"#, r#"["x","o_x"],["rx2","o_rx2"]"#)).unwrap();
    let e = record::replay(&other, Recording::from_text(text.clone()).unwrap(), &RealTime::default(), &mut |_, _| Control::Go).unwrap_err();
    assert!(e.contains("another model") && e.contains("nothing for the input `rx2`"), "{e}");
    let other = parse_model(&PLANT.replace(r#"{"id":"k","type":"knob","value":2,"min":0,"max":10,"step":0.5}"#, r#"{"id":"k","type":"slider","value":2,"min":0,"max":10}"#)).unwrap();
    let e = record::replay(&other, Recording::from_text(text.clone()).unwrap(), &RealTime::default(), &mut |_, _| Control::Go).unwrap_err();
    assert!(e.contains("`k` is a slider in the model and a knob in the recording"), "{e}");
    let mut dt = m.clone();
    dt.dt = 0.02;
    let e = record::replay(&dt, Recording::from_text(text.clone()).unwrap(), &RealTime::default(), &mut |_, _| Control::Go).unwrap_err();
    assert!(e.contains("step"), "{e}");
    let changed = parse_model(&PLANT.replace(r#""x0":1"#, r#""x0":2"#)).unwrap();
    let (_, s) = record::replay(&changed, Recording::from_text(text).unwrap(), &RealTime::default(), &mut |_, _| Control::Go).unwrap();
    assert!(s.note.unwrap().contains("not the one recorded"));
    assert!(Recording::from_text("hello\n".into()).err().unwrap().contains("not a Numera recording"));
}

#[test]
fn a_recording_in_memory_stops_at_its_limit_and_replays_up_to_there() {
    let m = parse_model(PLANT).unwrap();
    let mut rec = Recorder::in_memory();
    live_run(&m, &mut rec);
    let header = rec.text().unwrap().lines().next().unwrap().len() as u64 + 1;
    // room for the header and two events
    let mut small = Recorder::in_memory().with_limit(header + 2 * 22 + 5);
    let (live, stats) = live_run(&m, &mut small);
    let st = stats.recording.unwrap();
    assert!(st.note.as_deref().unwrap().contains("stopped after step"), "{st:?}");
    let text = small.text().unwrap();
    let end: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    let k = end["end"].as_u64().unwrap();
    assert!(k > 0 && k < 100, "{text}");
    let (r, _) = record::replay(&m, Recording::from_text(text).unwrap(), &RealTime::default(), &mut |_, _| Control::Go).unwrap();
    assert_eq!(r.t.len() as u64, k + 1);
    let n = r.t.len();
    // up to where it stopped, the same as the live run
    let lx = &live.signals["o_x"][..n - 1];
    assert!(lx.iter().zip(&r.signals["o_x"]).all(|(a, b)| a.to_bits() == b.to_bits()));
}

#[test]
fn a_run_without_live_connections_records_its_parameter_changes() {
    let m = parse_model(PLANT).unwrap();
    let mut rec = Recorder::in_memory();
    let mut tuned = m.clone();
    tuned.blocks[0].kind = BlockKind::Knob { value: 4.0, min: 0.0, max: 10.0, step: 0.5 };
    let mut once = Some(tuned);
    let (live, _) = simulate_realtime_with(&m, &opts(30), &mut |r, _| if r.t.len() == 10 { once.take().map(|t| Control::Update(Box::new(t))).unwrap_or(Control::Go) } else { Control::Go }, None, Some(&mut rec)).unwrap();
    let text = rec.text().unwrap();
    assert!(text.contains("\"served\":false") && text.contains("\"update\""));
    let (again, s) = record::replay(&m, Recording::from_text(text).unwrap(), &RealTime::default(), &mut |_, _| Control::Go).unwrap();
    assert_eq!(s.replay_updates, 1);
    same_signals(&live, &again);
}

#[test]
fn record_and_replay_from_the_language() {
    // forward slashes: in double quotes, a backslash of a Windows path starts an escape such as \n
    let path = format!("{}/../../examples/live_dashboard.nsim", env!("CARGO_MANIFEST_DIR")).replace('\\', "/");
    let file = std::env::temp_dir().join(format!("numera-lang-{}.nrec", std::process::id()));
    let file_s = file.to_str().unwrap().replace('\\', "/");
    let mut it = numera_core::Interpreter::new();
    numera_sim::register(&mut it);
    let out = it
        .eval(&format!(
            r#"[t, y, names, info] = simulate("{path}", "RealTime", 400, "Duration", 5, "Record", true);
[t2, y2, n2, i2] = simulate("{path}", "Replay", info.recording);
disp([isequal(t, t2), isequal(y, y2), info.recorded_events > 5, i2.replay_events == info.recorded_events])
[t3, y3, n3, i3] = simulate("{path}", "RealTime", 400, "Duration", 2, "Record", "{file_s}");
[t4, y4] = simulate("{path}", "Replay", "{file_s}");
disp([isequal(y3, y4), i3.recorded_bytes > 100])"#
        ))
        .unwrap();
    let ones: Vec<&str> = out.split_whitespace().collect();
    assert_eq!(ones, vec!["1"; 6], "{out}");
    assert!(it.eval(&format!(r#"simulate("{path}", "Record", true)"#)).unwrap_err().to_string().contains("real-time"));
    assert!(it.eval(&format!(r#"simulate("{path}", "Replay", "{file_s}", "RealTime", 1)"#)).unwrap_err().to_string().contains("without RealTime"));
    std::fs::remove_file(&file).ok();
}

#[test]
fn a_long_recording_goes_to_its_file_and_its_replay_keeps_only_recent_results() {
    let m = parse_model(PLANT).unwrap();
    let path = std::env::temp_dir().join(format!("numera-long-{}.nrec", std::process::id()));
    let p = path.to_str().unwrap();
    let mut rec = Recorder::to_file(p).unwrap();
    // a value in every step for 20 000 steps
    struct Every(usize, usize);
    impl LiveIo for Every {
        fn open(&mut self, points: &[LivePoint]) -> Result<Vec<bool>, String> {
            self.0 = points.iter().position(|p| p.block == "rx").unwrap();
            Ok(points.iter().map(|p| p.block == "rx").collect())
        }
        fn read(&mut self, _t: f64, inbox: &mut LiveInbox) {
            self.1 += 1;
            inbox.set(self.0, &[((self.1 % 7) as f64) - 3.0]);
        }
        fn write(&mut self, _: f64, _: usize, _: &[f64]) {}
    }
    let keep = RealTime { speed: 1e9, duration: Some(200.0), keep: 1.0 };
    let (live, s) = simulate_realtime_with(&m, &keep, &mut |_, _| Control::Go, Some(&mut Every(0, 0)), Some(&mut rec)).unwrap();
    assert_eq!(s.recording.unwrap().events, 20_001);
    assert!(live.t.len() <= 201, "{}", live.t.len());
    let (again, _) = record::replay(&m, Recording::open(p).unwrap(), &keep, &mut |_, _| Control::Go).unwrap();
    same_signals(&live, &again);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_replay_starts_the_controls_where_the_recorded_run_started_them() {
    let m = parse_model(PLANT).unwrap();
    let mut rec = Recorder::in_memory();
    let (live, _) = live_run(&m, &mut rec);
    let text = rec.text().unwrap();
    assert!(text.lines().next().unwrap().contains(r#""setting":2.0"#));
    // the editor kept the knob's last setting and moved the toggle, and added a dashboard
    let mut kept = m.clone();
    kept.blocks[0].kind = BlockKind::Knob { value: 10.0, min: 0.0, max: 10.0, step: 0.5 };
    kept.blocks[1].kind = BlockKind::Toggle { value: true, on: 1.0, off: 0.0 };
    kept.dashboard = Some(serde_json::json!({"widgets": []}));
    assert_eq!(record::model_hash(&kept), record::model_hash(&m));
    let (again, s) = record::replay(&kept, Recording::from_text(text).unwrap(), &RealTime::default(), &mut |_, _| Control::Go).unwrap();
    assert_eq!(s.note, None);
    same_signals(&live, &again);
}

#[test]
fn a_recording_reads_as_data_for_simfit_and_iddata() {
    let m = parse_model(PLANT).unwrap();
    let mut rec = Recorder::in_memory();
    live_run(&m, &mut rec);
    let text = rec.text().unwrap();
    let d = record::read_data(Recording::from_text(text.clone()).unwrap()).unwrap();
    assert_eq!(d.t.len(), 101);
    assert!((d.t[100] - 1.0).abs() < 1e-12);
    let col = |n: &str| &d.columns.iter().find(|c| c.0 == n).unwrap_or_else(|| panic!("no column {n}")).1;
    // the knob: its starting setting, 7.3 from step 3, NaN at 11 (as the dashboard gave it), 99 at 70
    let k = col("k");
    assert_eq!((k[0], k[2], k[3], k[10]), (2.0, 2.0, 7.3, 7.3));
    assert!(k[11].is_nan() && k[69].is_nan());
    assert_eq!(k[70], 99.0);
    // the live input: nothing measured before step 10
    let rx = col("rx");
    assert!(rx[9].is_nan());
    assert_eq!((rx[10], rx[11], rx[39], rx[40], rx[100]), (2.5, -1.0, -1.0, 3.0, 3.0));
    assert_eq!(d.columns.len(), 3); // k, tg, rx; not the live_out
    assert_eq!((d.events, d.updates, d.complete), (8, 1, true));

    // from the language
    let mut it = numera_core::Interpreter::new();
    numera_sim::register(&mut it);
    it.set_var("txt", numera_core::Value::Str(text));
    let out = it.eval("[r, info] = nrecread(txt); disp([numel(r.t), r.rx(41), r.tg(11), info.events, info.complete])").unwrap();
    assert_eq!(out.split_whitespace().collect::<Vec<_>>(), vec!["101", "3", "1", "8", "1"], "{out}");
}

/// Replay of `m` on a recording, with its note.
fn replay_of(m: &Model, text: &str) -> (SimResult, String) {
    let (r, s) = record::replay(m, Recording::from_text(text.to_string()).unwrap(), &RealTime::default(), &mut |_, _| Control::Go).unwrap();
    (r, s.note.unwrap_or_default())
}

#[test]
fn a_changed_model_replays_on_the_recorded_inputs() {
    let m = parse_model(PLANT).unwrap();
    let mut rec = Recorder::in_memory();
    let (live, _) = live_run(&m, &mut rec);
    let text = rec.text().unwrap();
    assert!(text.lines().next().unwrap().contains("\"recorded_model\""));

    // another start, the toggle gone (a constant 0 instead), an output more, the points in
    // another order: the inputs still fit; the recorded gain change still applies
    let changed = PLANT
        .replace(r#""x0":1"#, r#""x0":2"#)
        .replace(r#"{"id":"tg","type":"toggle","on":1,"off":0},"#, "")
        .replace(r#"{"id":"k","type":"knob""#, r#"{"id":"tg","type":"constant","value":0},{"id":"o_more","type":"outport"},{"id":"k","type":"knob""#)
        .replace(r#"["x","o_x"]"#, r#"["x","o_x"],["g","o_more"]"#);
    let changed = parse_model(&changed).unwrap();
    let (r, note) = replay_of(&changed, &text);
    assert!(note.contains("not the one recorded") && note.contains("the recording's `tg` is not in the model") && note.contains("1 recorded parameter change was applied"), "{note}");
    assert_eq!(r.t, live.t);
    // x' = g·(k + tg + rx): one more at the start; the toggle's 1 from step 10 to 70 missing
    assert_eq!(r.signals["o_x"][0], 2.0);
    let d: Vec<f64> = r.signals["o_x"].iter().zip(&live.signals["o_x"]).map(|(a, b)| a - b).collect();
    assert!((d[5] - 1.0).abs() < 1e-12 && d[60] < 1.0 - 0.1, "{} {}", d[5], d[60]);
    // the gain after the recorded change: o_more is g's output, 2·(k + rx) at step 80
    let (k, rx) = (99.0_f64.min(10.0), 3.0);
    assert!((r.signals["o_more"][80] - 2.0 * (k + rx)).abs() < 1e-12, "{}", r.signals["o_more"][80]);

    // a gain the model changed itself keeps its value: the recorded change is left out
    let own = parse_model(&PLANT.replace(r#""k":0.5"#, r#""k":0.7"#)).unwrap();
    let (_, note) = replay_of(&own, &text);
    assert!(note.contains("0 recorded parameter changes were applied and 1 left out"), "{note}");

    // a recording made before the model was kept in it: changes of a changed model are left out
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let mut h: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
    h.as_object_mut().unwrap().remove("recorded_model");
    lines[0] = h.to_string();
    let old = lines.join("\n") + "\n";
    let (_, note) = replay_of(&changed, &old);
    assert!(note.contains("left out (their blocks changed in the model, or the recording holds no model)"), "{note}");
}

#[test]
fn a_replay_compares_with_the_recorded_run_from_the_language() {
    let m = parse_model(PLANT).unwrap();
    let mut rec = Recorder::in_memory();
    live_run(&m, &mut rec);
    let text = rec.text().unwrap();
    let dir = std::env::temp_dir().join(format!("numera-compare-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = |name: &str| dir.join(name).to_str().unwrap().replace('\\', "/");
    std::fs::write(f("run.nrec"), &text).unwrap();
    std::fs::write(f("plant.nsim"), PLANT).unwrap();
    std::fs::write(f("changed.nsim"), PLANT.replace(r#""x0":1"#, r#""x0":1.5"#)).unwrap();
    let mut it = numera_core::Interpreter::new();
    numera_sim::register(&mut it);
    let out = it
        .eval(&format!(
            r#"[t0, y0, n0] = simulate("{}", "Replay", "{}");
[t, y, n, i] = simulate("{}", "Replay", "{}", "Compare", true);
r = i.recorded;
disp([isequal(r.t, t0), isequal(r.y, y0), isequal(r.names, n0), isequal(n, n0), numel(i.difference) == size(y, 2)])
% signals o_late, o_new, o_x, tx: the start moved x (and what tx sends) by 0.5
disp(isequal(n, "o_late,o_new,o_x,tx") && all(i.difference(1:2) == 0) && all(abs(i.difference(3:4) - 0.5) < 1e-12))
[~, ~, ~, j] = simulate("{}", "Replay", "{}");
disp(isempty(j.recorded))"#,
            f("plant.nsim"),
            f("run.nrec"),
            f("changed.nsim"),
            f("run.nrec"),
            f("changed.nsim"),
            f("run.nrec")
        ))
        .unwrap();
    // (the changed model's replays print their note)
    let ones: Vec<&str> = out.lines().filter(|l| !l.starts_with("simulate:")).flat_map(str::split_whitespace).collect();
    assert_eq!(ones, vec!["1"; 7], "{out}");
    let e = it.eval(&format!(r#"simulate("{}", "Compare", true)"#, f("plant.nsim"))).unwrap_err().to_string();
    assert!(e.contains("give \"Replay\""), "{e}");
    std::fs::remove_dir_all(&dir).ok();
}
