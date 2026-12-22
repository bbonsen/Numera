//! GP-3: what an `eval` prints can be read with `eval_progress` while the code runs, from
//! another thread (as the front ends do); the reply of `eval` still has all of it.

use numera_kernel::{eval_progress, Kernel};
use serde_json::json;
use std::time::{Duration, Instant};

#[test]
fn eval_output_is_readable_while_the_code_runs() {
    let (tx, rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let kernel = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut k = Kernel::new();
            tx.send(k.live_output()).unwrap();
            let r = k.handle("eval", &json!({ "code": "disp(1); fprintf('two\\n'); pause(1); disp(3)" })).unwrap();
            let after = eval_progress(&k.live_output());
            done_tx.send((r, after)).unwrap();
        })
        .unwrap();
    let live = rx.recv().unwrap();
    // poll as a front end does, until the first lines are there
    let start = Instant::now();
    let mut seen = String::new();
    let mut running = false;
    while !seen.contains("two") && start.elapsed() < Duration::from_secs(30) {
        let p = eval_progress(&live);
        seen.push_str(p["output"].as_str().unwrap());
        running = p["running"] == true;
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(seen, "1\ntwo\n");
    assert!(running, "the code was still running (it pauses for a second)");
    let (r, after) = done_rx.recv().unwrap();
    kernel.join().unwrap();
    assert_eq!(r["output"], "1\ntwo\n3\n");
    assert!(r["error"].is_null());
    // once the run is over there is nothing more to read, and it is not running
    assert_eq!(after["output"], "");
    assert_eq!(after["running"], false);
}
