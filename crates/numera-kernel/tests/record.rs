//! Recording a real-time run in the kernel, and replaying it: the same signals, no connection.

use numera_kernel::Kernel;
use serde_json::{json, Value as Json};
use std::time::{Duration, Instant};

fn model() -> Json {
    json!({
        "name": "knobbed", "dt": 0.01, "t_end": 1, "solver": "rk4",
        "blocks": [
            { "id": "knob", "type": "knob", "value": 1, "min": 0, "max": 10 },
            { "id": "x", "type": "integrator" },
            { "id": "y", "type": "outport" }
        ],
        "connections": [["knob", "x"], ["x", "y"]]
    })
}

fn until_done(k: &mut Kernel, job: &Json, mut during: impl FnMut(&mut Kernel, &Json)) -> Json {
    let start = Instant::now();
    loop {
        let p = k.handle("simulate_model_poll", &json!({ "job": job })).unwrap();
        if p["done"] == true {
            return p;
        }
        during(k, &p);
        assert!(start.elapsed() < Duration::from_secs(30), "{p}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_recorded_real_time_run_replays_with_the_same_signals() {
    let mut k = Kernel::new();
    let path = std::env::temp_dir().join(format!("numera-kernel-{}.nrec", std::process::id()));
    let p = path.to_str().unwrap();
    let job = k.handle("simulate_model_start", &json!({ "model": model(), "realtime": 4, "record": p })).unwrap()["job"].clone();
    let mut set = false;
    let live = until_done(&mut k, &job, |k, poll| {
        if !set && poll["time"].as_f64().unwrap_or(0.0) > 0.2 {
            k.handle("live_set", &json!({ "job": job, "block": "knob", "value": 5 })).unwrap();
            set = true;
        }
    });
    let rec = &live["realtime"]["recording"];
    assert_eq!(rec["events"], 1, "{rec}");
    assert_eq!(rec["path"], p);

    let info = k.handle("recording_info", &json!({ "path": p })).unwrap();
    assert_eq!((info["model"].as_str(), info["steps"].as_u64(), info["events"].as_u64(), info["complete"].as_bool()), (Some("knobbed"), Some(100), Some(1), Some(true)), "{info}");
    assert_eq!(info["points"][0]["block"], "knob");

    let job = k.handle("simulate_model_start", &json!({ "model": model(), "replay": p })).unwrap()["job"].clone();
    let again = until_done(&mut k, &job, |_, _| {});
    assert_eq!(live["signals"], again["signals"]);
    assert_eq!(again["replay"]["events"], 1, "{}", again["replay"]);
    assert!(again["realtime"].is_null());

    // a changed model (the integrator starts at 2), compared with the recorded run
    let mut changed = model();
    changed["blocks"][1]["x0"] = json!(2);
    let job = k.handle("simulate_model_start", &json!({ "model": changed, "replay": p, "compare": true })).unwrap()["job"].clone();
    let cmp = until_done(&mut k, &job, |_, _| {});
    assert!(cmp["replay"]["note"].as_str().unwrap().contains("not the one recorded"), "{}", cmp["replay"]);
    assert_eq!(cmp["compare"]["signals"]["y"], live["signals"]["y"], "{}", cmp["compare"]);
    assert!((cmp["compare"]["difference"]["y"].as_f64().unwrap() - 2.0).abs() < 1e-12, "{}", cmp["compare"]["difference"]);

    assert!(k.handle("simulate_model_start", &json!({ "model": model(), "record": p })).unwrap_err().contains("real-time"));
    assert!(k.handle("simulate_model_start", &json!({ "model": model(), "replay": p, "realtime": 1 })).unwrap_err().contains("as fast as possible"));
    std::fs::remove_file(&path).ok();
}

#[test]
fn check_model_gives_the_units_of_the_signals() {
    let mut k = Kernel::new();
    let mut m = model();
    m["blocks"][0]["unit"] = json!("m/s");
    let c = k.handle("check_model", &json!({ "model": m })).unwrap();
    assert_eq!(c["units"]["x"], json!(["m"]), "{c}");
    assert_eq!(c["units"]["knob"], json!(["m/s"]));
    m["blocks"][2]["unit"] = json!("s");
    let e = k.handle("check_model", &json!({ "model": m })).unwrap_err();
    assert!(e.contains("does not fit"), "{e}");
    // without units: none
    assert_eq!(k.handle("check_model", &json!({ "model": model() })).unwrap()["units"], json!({}));
}
