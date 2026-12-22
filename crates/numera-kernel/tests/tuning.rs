//! Live tuning end to end: the generated C runs as a program on this computer (`board.c`), and
//! the kernel talks to it through a pseudo terminal, as it would to a board.
#![cfg(unix)]

use numera_kernel::Kernel;
use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Board {
    child: Child,
    dir: PathBuf,
    port: String,
}

impl Drop for Board {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Board {
    /// `None` without a C compiler.
    fn start(model: &Json, tag: &str, damage: &str) -> Option<Board> {
        let cc = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok());
        let Some(cc) = cc else {
            assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
            eprintln!("no C compiler found; skipping");
            return None;
        };
        let dir = std::env::temp_dir().join(format!("numera_tuning_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let model = numera_sim::parse_model(&model.to_string()).unwrap();
        numera_sim::generate(&model).unwrap().write_to(&dir).unwrap();
        let name = &model.name;
        let mut c = Command::new(cc);
        c.args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O2", &format!("-DMODEL_H=\"{name}.h\""), &format!("-DMODEL(f)={name}_##f")]);
        if model.target.as_ref().unwrap().precision == numera_sim::model::Precision::Single {
            c.arg("-DREAL_T=float");
        }
        let exe = dir.join("board");
        c.arg("-I").arg(dir.join("src")).arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/board.c"));
        c.arg(dir.join(format!("src/{name}.c"))).arg(dir.join("src/tuning.c")).arg("-o").arg(&exe).arg("-lm");
        let out = c.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let mut child = Command::new(&exe).arg(damage).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut port = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut port).unwrap();
        Some(Board { child, dir, port: port.trim().to_string() })
    }

    fn restart(&mut self) {
        self.child.stdin.as_mut().unwrap().write_all(b"r").unwrap();
    }
}

fn model(gain: f64) -> Json {
    json!({
        "name": "tuned", "dt": 0.001, "t_end": 1,
        "target": { "board": "nucleo_f446re", "tuning": true },
        "blocks": [
            { "id": "level", "type": "constant", "value": [2, 3] },
            { "id": "inner", "type": "subsystem", "connections": [["u", "gain"], ["gain", "limit"], ["limit", "y"]], "blocks": [
                { "id": "u", "type": "inport" },
                { "id": "gain", "type": "gain", "k": gain },
                { "id": "limit", "type": "saturation", "lower": -100, "upper": 100 },
                { "id": "y", "type": "outport" }
            ] },
            { "id": "split", "type": "demux", "outputs": 2 },
            { "id": "led", "type": "digital_out", "pin": "PA5" },
            { "id": "out", "type": "outport" },
            { "id": "view", "type": "scope" }
        ],
        "connections": [["level", "inner"], ["inner", "split"], ["inner", "view"], ["split:1", "led"], ["split:2", "out"]]
    })
}

struct Tuner {
    kernel: Kernel,
    job: Json,
    start: Json,
}

impl Tuner {
    fn connect(model: &Json, port: &str) -> Tuner {
        let mut kernel = Kernel::new();
        let start = kernel.handle("tune_start", &json!({ "model": model, "port": port })).unwrap();
        Tuner { kernel, job: start["job"].clone(), start }
    }
    fn call(&mut self, cmd: &str, mut args: Json) -> Result<Json, String> {
        args["job"] = self.job.clone();
        self.kernel.handle(cmd, &args)
    }
    fn poll(&mut self) -> Json {
        self.call("tune_poll", json!({})).unwrap()
    }
    fn wait(&mut self, what: &str, f: impl Fn(&Json) -> bool) -> Json {
        let start = Instant::now();
        loop {
            let p = self.poll();
            if f(&p) {
                return p;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "no {what}: {p}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn index(&self, name: &str) -> usize {
        self.start["parameters"].as_array().unwrap().iter().position(|p| p["name"] == name).unwrap_or_else(|| panic!("no {name}: {}", self.start))
    }
    /// The newest value of a watched signal.
    fn signal(&mut self, name: &str) -> Option<f64> {
        let (_, s) = self.kernel.tuning_session().unwrap();
        let k = s.info().signals.iter().position(|x| x.name == name).unwrap();
        let st = s.state();
        let column = st.watched.iter().position(|w| *w == k)?;
        st.data.back().map(|d| d[column] as f64)
    }
    fn wait_signal(&mut self, name: &str, value: f64) {
        let start = Instant::now();
        while self.signal(name).is_none_or(|v| (v - value).abs() > 1e-6) {
            assert!(start.elapsed() < Duration::from_secs(10), "{name} is {:?}, not {value}; {}", self.signal(name), self.poll());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Tuner {
    fn wait_near(&mut self, name: &str, value: f64, tol: f64) {
        let start = Instant::now();
        while self.signal(name).is_none_or(|v| (v - value).abs() > tol) {
            assert!(start.elapsed() < Duration::from_secs(10), "{name} is {:?}, not {value}; {}", self.signal(name), self.poll());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn known(p: &Json) -> bool {
    p["status"] == "connected" && p["parameters"].as_array().unwrap().iter().all(|x| !x["board"].is_null())
}

#[test]
fn parameters_change_while_the_program_runs() {
    let Some(mut board) = Board::start(&model(1.5), "change", "0") else { return };
    let mut t = Tuner::connect(&model(1.5), &board.port);
    let p = t.wait("connection", known);
    assert!(p["parameters"].as_array().unwrap().iter().all(|x| x["same"] == true), "{p}");
    let (gain, upper, level) = (t.index("inner/gain.k"), t.index("inner/limit.upper"), t.index("level.value[2]"));
    t.wait_signal("inner/y[2]", 4.5);

    // an edit of the model arrives on the board
    let mut m = model(0.1);
    let r = t.call("tune_sync", json!({ "model": m })).unwrap();
    assert_eq!(r, json!({ "matches": true, "sent": 1 }));
    t.wait_signal("out", 0.1f64 * 3.0);
    let p = t.wait("confirmation", |p| p["parameters"][gain]["pending"] == false);
    assert_eq!(p["parameters"][gain], json!({ "model": 0.1, "board": 0.1, "same": true, "pending": false, "error": null }));
    m["blocks"][0]["value"][1] = json!(50);
    assert_eq!(t.call("tune_sync", json!({ "model": m })).unwrap()["sent"], 1);
    t.wait_signal("inner/y[2]", 5.0);
    assert_eq!(t.poll()["parameters"][level]["board"], 50.0);

    // what the model refuses is not sent
    let good = m.clone();
    m["blocks"][1]["blocks"][2]["upper"] = json!(-200);
    assert!(t.call("tune_sync", json!({ "model": m })).unwrap_err().contains("above the upper limit"));
    assert_eq!(t.poll()["parameters"][upper]["board"], 100.0);

    // a changed diagram does not belong to the program any more
    let mut other = good.clone();
    other["blocks"][3]["pin"] = json!("PA6"); // not in the model's code
    assert_eq!(t.call("tune_sync", json!({ "model": other })).unwrap()["matches"], true);
    other["connections"][3] = json!(["split:2", "led"]);
    assert_eq!(t.call("tune_sync", json!({ "model": other })).unwrap()["matches"], false);

    // after a reset the board has its own values again, and nothing is sent by itself
    board.restart();
    let p = t.wait("restart", |p| p["restarts"] == 1 && known(p));
    assert_eq!((&p["parameters"][gain]["board"], &p["parameters"][gain]["same"]), (&json!(1.5), &json!(false)));
    t.wait_signal("inner/y[2]", 4.5);
    t.call("tune_send", json!({})).unwrap();
    t.wait_signal("inner/y[2]", 5.0);

    // other signals
    let k = t.start["signals"].as_array().unwrap().iter().position(|s| s == "level[1]").unwrap();
    t.call("tune_watch", json!({ "signals": [k] })).unwrap();
    t.wait_signal("level[1]", 2.0);
    let p = t.poll();
    assert!(p["figures"].as_array().unwrap().len() == 1 && p["figures"][0].as_str().unwrap().contains("<svg"), "{p}");
    t.call("tune_watch", json!({ "signals": [] })).unwrap();
    assert!(t.call("tune_watch", json!({ "signals": [999] })).is_err());

    // the changes stay when the computer leaves and comes back
    t.call("tune_stop", json!({})).unwrap();
    assert!(t.call("tune_poll", json!({})).is_err());
    let mut t = Tuner::connect(&good, &board.port);
    let p = t.wait("second connection", known);
    assert_eq!(p["parameters"][gain]["board"], 0.1);

    // another version of the model is refused
    drop(t);
    let mut t = Tuner::connect(&other, &board.port);
    let p = t.wait("refusal", |p| p["status"] == "ended");
    assert!(p["error"].as_str().unwrap().contains("another version of this model"), "{p}");
}

#[test]
fn a_bad_line_loses_messages_but_never_changes_them() {
    let mut m = model(1.5);
    m["target"]["precision"] = json!("single");
    let Some(_board) = Board::start(&m, "bad", "173") else { return };
    let mut t = Tuner::connect(&m, &_board.port);
    t.wait("connection", known);
    for k in 1..=20 {
        let gain = 0.1 * k as f64;
        m["blocks"][1]["blocks"][1]["k"] = json!(gain);
        t.call("tune_sync", json!({ "model": m })).unwrap();
        let g = t.index("inner/gain.k");
        let p = t.wait("confirmation", |p| p["parameters"][g]["pending"] == false);
        // a 32-bit number, shown without its rounding error
        assert_eq!(p["parameters"][g]["same"], true, "{p}");
        assert!((p["parameters"][g]["board"].as_f64().unwrap() - gain).abs() < 1e-12, "{p}");
    }
    let (_, s) = t.kernel.tuning_session().unwrap();
    let st = s.state();
    assert!(st.data.iter().flatten().all(|x| (0.0..=100.0).contains(x)) && st.t.iter().zip(st.t.iter().skip(1)).all(|(a, b)| a < b));
}

#[test]
fn ports_without_a_board_are_explained() {
    let start = |port: &str, m: &Json| Kernel::new().handle("tune_start", &json!({ "model": m, "port": port })).unwrap_err();
    assert!(start("/dev/numera-no-port", &model(1.0)).contains("is the board connected"));
    assert!(start("/dev/null", &model(1.0)).contains("not a serial port"));
    assert!(start("/etc/hosts", &model(1.0)).contains("not a serial port"));
    let mut off = model(1.0);
    off["target"]["tuning"] = json!(false);
    assert!(start("/dev/null", &off).contains("live tuning is off"));
}

/// A sine on the board, 5 Hz, and its sign.
fn wave() -> Json {
    json!({
        "name": "wave", "dt": 0.001, "t_end": 1,
        "target": { "board": "nucleo_f446re", "tuning": true },
        "blocks": [
            { "id": "s", "type": "sine", "amplitude": 2, "frequency": 5 },
            { "id": "sg", "type": "sign" },
            { "id": "out", "type": "outport" },
            { "id": "out2", "type": "outport" }
        ],
        "connections": [["s", "out"], ["s", "sg"], ["sg", "out2"]]
    })
}

/// Capture: every step of a sine after it rises through 0, with samples before, complete even
/// when characters get lost on the way.
#[test]
fn a_capture_on_the_board_triggers_and_arrives_whole() {
    for damage in ["0", "97"] {
        let Some(board) = Board::start(&wave(), &format!("capture{damage}"), damage) else { return };
        let mut t = Tuner::connect(&wave(), &board.port);
        t.wait("connection", |p| p["status"] == "connected");
        let signals = t.start["signals"].as_array().unwrap().clone();
        let at = |name: &str| signals.iter().position(|s| s == name).unwrap_or_else(|| panic!("no {name} in {signals:?}"));
        let (s, sg) = (at("s"), at("sg"));
        assert_eq!(t.start["capture_values"], 4096);
        // more than the board keeps
        let err = t.call("tune_capture", json!({ "signals": [s, sg], "depth": 3000 })).unwrap_err();
        assert!(err.contains("at most 2048 samples of 2 signals"), "{err}");
        t.call("tune_capture", json!({ "signals": [s, sg], "depth": 300, "pre": 100, "every": 1, "edge": "rising", "trigger": s, "level": 0.5 })).unwrap();
        let p = t.wait("capture", |p| p["capture"]["status"] == "done");
        assert_eq!(p["capture"]["received"], 300);
        assert!(p["capture_figures"][0].as_str().unwrap().contains("<svg"));
        let (_, session) = t.kernel.tuning_session().unwrap();
        let st = session.state();
        let c = st.capture.as_ref().unwrap();
        let v: Vec<f64> = c.samples.iter().map(|x| x.as_ref().unwrap()[0] as f64).collect();
        let sign: Vec<f64> = c.samples.iter().map(|x| x.as_ref().unwrap()[1] as f64).collect();
        // the trigger: the first sample at or above 0.5 after one below
        assert!(v[99] < 0.5 && v[100] >= 0.5, "{} {}", v[99], v[100]);
        // every step: the sine as it is at the board's time
        let t0 = c.trigger_time.unwrap();
        for (k, x) in v.iter().enumerate() {
            let want = 2.0 * (std::f64::consts::TAU * 5.0 * (t0 + c.time(k, 0.001))).sin();
            assert!((x - want).abs() < 1e-4, "sample {k}: {x}, not {want}");
            assert_eq!(sign[k], x.signum());
        }
        drop(st);
        // a slower one, at once, and its end
        t.call("tune_capture", json!({ "signals": [sg], "depth": 50, "every": 10 })).unwrap();
        let p = t.wait("second capture", |p| p["capture"]["status"] == "done");
        assert_eq!(p["capture"]["depth"], 50);
        t.call("tune_capture", json!({ "depth": 0 })).unwrap();
        assert!(t.poll()["capture"].is_null());
        drop(board);
    }
}

/// The same model with its subsystem in fixed point: the parameters are integers on the board,
/// made from the values that arrive; the version stays when a value changes the formats.
#[test]
fn a_fixed_point_subsystem_is_tuned_while_the_program_runs() {
    let fixed = |gain: f64| {
        let mut m = model(gain);
        m["blocks"][1]["fixed_point"] = json!({ "word": 16 });
        m
    };
    let Some(_board) = Board::start(&fixed(1.5), "fixed", "0") else { return };
    let mut t = Tuner::connect(&fixed(1.5), &_board.port);
    let p = t.wait("connection", known);
    assert!(p["parameters"].as_array().unwrap().iter().all(|x| x["same"] == true), "{p}");
    let (gain, upper) = (t.index("inner/gain.k"), t.index("inner/limit.upper"));
    t.wait_near("inner/y[2]", 4.5, 0.01);
    // a signal inside the subsystem, from its integers
    let k = t.start["signals"].as_array().unwrap().iter().position(|s| s == "inner/gain[1]").unwrap();
    t.call("tune_watch", json!({ "signals": [k] })).unwrap();
    t.wait_near("inner/gain[1]", 3.0, 0.01);

    // a new gain: other formats in the model, the same version
    let r = t.call("tune_sync", json!({ "model": fixed(0.8) })).unwrap();
    assert_eq!(r, json!({ "matches": true, "sent": 1 }));
    t.wait_near("inner/gain[1]", 1.6, 0.01);
    let p = t.wait("confirmation", |p| p["parameters"][gain]["pending"] == false);
    assert_eq!(p["parameters"][gain]["board"], 0.8, "{p}");
    // a limit, in the format of its signal
    let mut m = fixed(0.8);
    m["blocks"][1]["blocks"][2]["upper"] = json!(1.0);
    assert_eq!(t.call("tune_sync", json!({ "model": m })).unwrap()["sent"], 1);
    t.wait_near("inner/gain[1]", 1.6, 0.01);
    let k = t.start["signals"].as_array().unwrap().iter().position(|s| s == "inner/limit[1]").unwrap();
    t.call("tune_watch", json!({ "signals": [k] })).unwrap();
    t.wait_near("inner/limit[1]", 1.0, 0.001);
    assert_eq!(t.poll()["parameters"][upper]["board"], 1.0);
    // beyond the format of its signal (Q3.12 from the simulated 2..4.5): saturated, not wrapped
    m["blocks"][1]["blocks"][2]["upper"] = json!(100);
    m["blocks"][1]["blocks"][1]["k"] = json!(4);
    assert_eq!(t.call("tune_sync", json!({ "model": m })).unwrap()["sent"], 2);
    t.wait_near("inner/limit[1]", 8.0, 0.001);
}
