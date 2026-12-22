//! The editor's side of the desktop target and of real-time runs: live tuning of a generated
//! desktop program over UDP, and simulations paced to the clock that take edits while running.

use numera_kernel::Kernel;
use serde_json::{json, Value as Json};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

fn bench(gain: f64) -> Json {
    json!({
        "name": "bench", "dt": 0.002, "t_end": 1,
        "target": { "board": "desktop", "tuning": true },
        "blocks": [
            { "id": "u", "type": "inport", "value": 2 },
            { "id": "gain", "type": "gain", "k": gain },
            { "id": "y", "type": "outport" }
        ],
        "connections": [["u", "gain"], ["gain", "y"]]
    })
}

struct Program {
    child: Child,
    dir: std::path::PathBuf,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Build the desktop program with its Makefile and start it; `None` without a C compiler or make.
fn start(model: &Json, port: u16) -> Option<Program> {
    if cfg!(windows) || Command::new("cc").arg("--version").output().is_err() || Command::new("make").arg("--version").output().is_err() {
        assert!(cfg!(windows) || std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler or make");
        eprintln!("no C compiler or make: skipping");
        return None;
    }
    let dir = std::env::temp_dir().join(format!("numera_kernel_desktop_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    numera_sim::generate(&numera_sim::parse_model(&model.to_string()).unwrap()).unwrap().write_to(&dir).unwrap();
    let out = Command::new("make").arg("-C").arg(&dir).arg("bench").env("CFLAGS", "-O2 -Wall -Wextra -Werror").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let child = Command::new(dir.join("bench")).args(["--quiet", "--duration", "60", "--tuning", &port.to_string()]).spawn().unwrap();
    Some(Program { child, dir })
}

fn wait(k: &mut Kernel, job: &Json, what: &str, f: impl Fn(&Json) -> bool) -> Json {
    let start = Instant::now();
    loop {
        let p = k.handle("tune_poll", &json!({ "job": job })).unwrap();
        if f(&p) {
            return p;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no {what}: {p}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_editor_tunes_a_desktop_program_over_udp() {
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let Some(_program) = start(&bench(1.5), port) else { return };
    let mut k = Kernel::new();
    let address = format!("udp://127.0.0.1:{port}");
    let s = k.handle("tune_start", &json!({ "model": bench(1.5), "port": address })).unwrap();
    let job = s["job"].clone();
    let p = wait(&mut k, &job, "connection", |p| p["status"] == "connected" && p["parameters"][0]["board"] == 1.5);
    assert_eq!(p["parameters"][0]["same"], true);
    // the signals arrive, and an edit of the model reaches the program
    let (_, session) = k.tuning_session().unwrap();
    let y = session.info().signals.iter().position(|s| s.name == "y" || s.name == "gain").unwrap();
    k.handle("tune_watch", &json!({ "job": job, "signals": [y] })).unwrap();
    assert_eq!(k.handle("tune_sync", &json!({ "job": job, "model": bench(4.0) })).unwrap(), json!({ "matches": true, "sent": 1 }));
    wait(&mut k, &job, "the new gain", |p| p["parameters"][0]["board"] == 4.0 && p["parameters"][0]["pending"] == false);
    let start = Instant::now();
    loop {
        let last = k.tuning_session().unwrap().1.state().data.back().map(|d| d[0]);
        if last == Some(8.0) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "y is {last:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
    k.handle("tune_stop", &json!({ "job": job })).unwrap();
    // nobody there
    let mut k = Kernel::new();
    let quiet = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let s = k.handle("tune_start", &json!({ "model": bench(1.5), "port": format!("udp://127.0.0.1:{quiet}") })).unwrap();
    let p = wait(&mut k, &s["job"], "the end", |p| p["status"] == "ended");
    assert!(p["error"].as_str().unwrap().contains("No answer from the program"), "{p}");
}

fn poll_until(k: &mut Kernel, job: &Json, f: impl Fn(&Json) -> bool) -> Json {
    let start = Instant::now();
    loop {
        let p = k.handle("simulate_model_poll", &json!({ "job": job })).unwrap();
        if f(&p) {
            return p;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{p}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_real_time_run_takes_edits_until_it_is_stopped() {
    let mut k = Kernel::new();
    let mut m = bench(1.5);
    m.as_object_mut().unwrap().remove("target");
    let job = k.handle("simulate_model_start", &json!({ "model": m, "realtime": { "speed": 1, "until_stopped": true } })).unwrap()["job"].clone();
    let p = poll_until(&mut k, &job, |p| p["time"].as_f64().unwrap_or(0.0) > 0.2);
    assert!(p["t_end"].is_null() && p["realtime"]["speed"] == 1.0, "{p}");
    let rt = &p["realtime"];
    assert!(rt["steps"].as_u64().unwrap() > 50 && rt["wall"].as_f64().unwrap() > 0.15, "{rt}");
    // an edit while running
    k.handle("simulate_model_update", &json!({ "job": job, "model": bench(3.0) })).unwrap();
    poll_until(&mut k, &job, |p| p["realtime"]["updates"] == 1);
    // a change of structure needs a new run
    let mut other = bench(3.0);
    other["blocks"].as_array_mut().unwrap().push(json!({ "id": "late", "type": "unit_delay" }));
    other["connections"].as_array_mut().unwrap().push(json!(["gain", "late"]));
    k.handle("simulate_model_update", &json!({ "job": job, "model": other })).unwrap();
    let p = poll_until(&mut k, &job, |p| !p["realtime"]["note"].is_null());
    assert!(p["realtime"]["note"].as_str().unwrap().contains("simulate again"), "{p}");
    k.handle("simulate_model_stop", &json!({ "job": job })).unwrap();
    let done = poll_until(&mut k, &job, |p| p["done"] == true);
    let y = done["signals"]["y"].as_array().unwrap();
    assert_eq!(y.first().unwrap(), 3.0);
    assert_eq!(y.last().unwrap(), 6.0);
    assert_eq!(done["realtime"]["updates"], 1);
    // only fixed steps keep a clock
    m["solver"] = json!("dopri45");
    let e = k.handle("simulate_model_start", &json!({ "model": m, "realtime": 1 })).unwrap_err();
    assert!(e.contains("fixed-step"), "{e}");
    assert!(k.handle("simulate_model_start", &json!({ "model": bench(1.0), "realtime": -1 })).unwrap_err().contains("speed"));
}
