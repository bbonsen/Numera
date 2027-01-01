//! `ginput` and `gtext`: the running code asks for clicks through `eval_progress`, the app
//! answers with `figure_click` on its own thread; Stop ends the wait; without a window
//! (`clicks` not set) they fail at once instead of waiting.

use numera_kernel::{eval_progress, figure_click, Kernel, LiveHandle};
use serde_json::{json, Value as Json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Run `code` with clicks on a kernel thread; returns its live handle, interrupt flag and
/// the reply of `eval` when it comes.
fn start(code: &'static str) -> (LiveHandle, Arc<AtomicBool>, std::sync::mpsc::Receiver<Json>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut k = Kernel::new();
            tx.send((k.live_output(), k.interrupt_handle())).unwrap();
            let r = k.handle("eval", &json!({ "code": code, "clicks": true })).unwrap();
            done_tx.send(r).unwrap();
        })
        .unwrap();
    let (live, flag) = rx.recv().unwrap();
    (live, flag, done_rx)
}

/// Poll as the app does until the code asks for clicks.
fn wait_for_ask(live: &LiveHandle) -> Json {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(60) {
        let p = eval_progress(live);
        if !p["click"].is_null() {
            return p["click"].clone();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the code never asked for clicks");
}

#[test]
fn ginput_waits_for_the_apps_clicks() {
    let (live, _, done) = start("plot(1:10); [x, y, b] = ginput(2); disp([x y b])");
    let ask = wait_for_ask(&live);
    assert_eq!(ask["n"], 2);
    assert!(ask["svg"].as_str().unwrap().contains("nm-axes"), "the figure to click in");
    assert!(ask["prompt"].as_str().unwrap().contains("2 points"));
    // which figure asks: the plot window of that number shows the request
    assert_eq!(ask["number"], 1);
    // an answer to another request is refused
    let seq = ask["seq"].as_u64().unwrap();
    assert!(figure_click(&live, &json!({ "seq": seq + 1, "points": [] })).is_err());
    figure_click(&live, &json!({ "seq": seq, "points": [{ "x": 2.5, "y": 4, "path": "", "button": 1 }, { "x": 7, "y": 8.25, "path": "", "button": 3 }] })).unwrap();
    let r = done.recv().unwrap();
    assert!(r["error"].is_null(), "{r}");
    let out = r["output"].as_str().unwrap();
    assert!(out.contains("2.5000") && out.contains("8.2500"), "{out}");
    // the request is gone once answered
    assert!(eval_progress(&live)["click"].is_null());
}

#[test]
fn enter_ends_ginput_early_and_gtext_places_its_text() {
    let (live, _, done) = start("plot(1:3); P = ginput; disp(size(P)); gtext(\"here\", \"Color\", \"r\")");
    let ask = wait_for_ask(&live);
    assert!(ask["n"].is_null(), "until Enter");
    figure_click(&live, &json!({ "seq": ask["seq"], "points": [{ "x": 1, "y": 2 }] })).unwrap();
    let ask = wait_for_ask(&live);
    assert_eq!(ask["n"], 1);
    figure_click(&live, &json!({ "seq": ask["seq"], "points": [{ "x": 2, "y": 2.5 }] })).unwrap();
    let r = done.recv().unwrap();
    assert!(r["error"].is_null(), "{r}");
    assert!(r["output"].as_str().unwrap().contains("1   2"), "{r}");
    let svg = r["figures"][0].as_str().unwrap();
    assert!(svg.contains(">here<"), "the text is in the figure");
}

#[test]
fn stop_ends_the_wait() {
    let (live, flag, done) = start("plot(1:3); a = 1; ginput(1); b = 2");
    wait_for_ask(&live);
    flag.store(true, Ordering::Relaxed);
    let r = done.recv_timeout(Duration::from_secs(10)).expect("Stop ends the wait");
    assert_eq!(r["error"]["interrupted"], true, "{r}");
    assert!(r["variables"].as_array().unwrap().iter().any(|v| v["name"] == "a"));
    assert!(eval_progress(&live)["click"].is_null());
}

#[test]
fn without_a_window_ginput_fails_at_once() {
    let mut k = Kernel::new();
    let r = k.handle("eval", &json!({ "code": "plot(1:3); ginput(1)" })).unwrap();
    let msg = r["error"]["message"].as_str().unwrap();
    assert!(msg.contains("no figure window"), "{msg}");
    let r = k.handle("eval", &json!({ "code": "gtext(\"a\")" })).unwrap();
    assert!(r["error"]["message"].as_str().unwrap().contains("no figure window"));
}

#[test]
fn an_animation_is_not_clicked_or_edited() {
    // with a window, ginput on an animation fails at once instead of waiting
    let (live, _, done) = start("plot(1:3); F = getframe; plot(3:-1:1); F(2) = getframe; movie(F); ginput(1)");
    let r = done.recv_timeout(Duration::from_secs(30)).expect("no wait");
    assert!(r["error"]["message"].as_str().unwrap().contains("animation"), "{r}");
    assert!(eval_progress(&live)["click"].is_null());
    let mut k = Kernel::new();
    let r = k.handle("eval", &json!({ "code": "plot(1:3); F = getframe; movie(F)" })).unwrap();
    let id = r["figure_ids"][0].as_u64().unwrap();
    for cmd in ["figure_props", "figure_edit"] {
        let e = k.handle(cmd, &json!({ "id": id, "panels": [] })).unwrap_err();
        assert!(e.contains("animation"), "{cmd}: {e}");
    }
}

/// Poll as the app does until the code asks for clicks; the figures drawnow showed meanwhile.
fn figures_until_ask(live: &LiveHandle) -> Vec<String> {
    let (t, mut seen) = (Instant::now(), Vec::new());
    while t.elapsed() < Duration::from_secs(60) {
        let p = eval_progress(live);
        if let Some(svg) = p["figure"]["svg"].as_str() {
            seen.push(svg.to_string());
        }
        if !p["click"].is_null() {
            return seen;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the code never asked for clicks");
}

#[test]
fn drawnow_shows_the_figure_while_the_code_runs() {
    // drawnow, then pause: the app gets the newest figure when it asks; ginput holds the run
    let (live, stop, done) = start("figure(1); plot(1:3); title(\"first\"); drawnow; pause(0.3); title(\"second\"); pause(0.01); ginput(1)");
    let seen = figures_until_ask(&live);
    assert!(!seen.is_empty() && seen.iter().any(|s| s.contains("first")), "{}", seen.len());
    assert!(seen.last().unwrap().contains("second"));
    assert!(eval_progress(&live)["figure"].is_null(), "each figure is sent once");
    stop.store(true, Ordering::SeqCst);
    let r = done.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(r["error"]["interrupted"].as_bool().unwrap_or(false), "{r}");
    // where nobody shows figures while the code runs, drawnow does nothing
    let mut k = Kernel::new();
    let r = k.handle("eval", &json!({ "code": "plot(1:3); drawnow; drawnow limitrate; x = 1" })).unwrap();
    assert!(r["error"].is_null(), "{r}");
    assert!(eval_progress(&k.live_output())["figure"].is_null());
    let r = k.handle("eval", &json!({ "code": "drawnow wobble" })).unwrap();
    assert!(r["error"]["message"].as_str().unwrap().contains("unknown drawnow option"));
}
