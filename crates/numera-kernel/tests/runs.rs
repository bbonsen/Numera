//! The running simulations, as the app sees them before it quits or installs an update:
//! counted and stopped from another thread, and ended only once their recording is written.

use numera_kernel::Kernel;
use serde_json::json;
use std::time::Duration;

#[test]
fn running_simulations_are_stopped_and_end_with_their_recording_written() {
    let mut k = Kernel::new();
    let runs = k.runs();
    assert_eq!(runs.count(), (0, 0));
    assert!(runs.stop_and_wait(Duration::ZERO), "nothing to stop");

    let model = json!({
        "name": "forever", "dt": 0.01, "t_end": 1, "solver": "rk4",
        "blocks": [
            { "id": "knob", "type": "knob", "value": 1, "min": 0, "max": 10 },
            { "id": "x", "type": "integrator" },
            { "id": "y", "type": "outport" }
        ],
        "connections": [["knob", "x"], ["x", "y"]]
    });
    let path = std::env::temp_dir().join(format!("numera-runs-{}.nrec", std::process::id()));
    let p = path.to_str().unwrap();
    k.handle("simulate_model_start", &json!({ "model": model, "realtime": { "speed": 1, "until_stopped": true }, "record": p })).unwrap();
    // and one as fast as it can, long enough to be running still
    let long = json!({ "name": "long", "dt": 1e-4, "t_end": 2000.0, "solver": "rk4",
        "blocks": [{ "id": "s", "type": "sine" }, { "id": "x", "type": "integrator", "x0": [0, 1] }, { "id": "y", "type": "scope" }],
        "connections": [["s", "x"], ["x", "y"]] });
    k.handle("simulate_model_start", &json!({ "model": long })).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(runs.count(), (2, 1), "both still run, one in real time");

    // from another thread, as the app does while the kernel's thread may be busy; nothing polls
    let other = runs.clone();
    let stopped = std::thread::spawn(move || other.stop_and_wait(Duration::from_secs(20))).join().unwrap();
    assert!(stopped);
    assert_eq!(runs.count(), (0, 0));
    // the recording was finished before the run counted as ended
    let info = k.handle("recording_info", &json!({ "path": p })).unwrap();
    assert_eq!(info["complete"], true, "{info}");
    assert!(info["steps"].as_u64().unwrap() > 0, "{info}");
    let _ = std::fs::remove_file(&path);
}
