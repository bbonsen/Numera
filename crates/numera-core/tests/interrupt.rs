//! Stopping running code from another thread (the Stop button, Ctrl+C).

use numera_core::{interrupt, Interpreter};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Run `code`, which prints something once it is where the test wants to stop it, and set the
/// interrupt flag from another thread `after` that. Waiting for the print, not for a fixed time
/// from the start, keeps a busy machine from stopping the code before it gets there. Gives the
/// error and how long the code took to stop.
fn run_stopped(it: &mut Interpreter, code: &str, after: Duration) -> (Option<numera_core::Error>, Duration) {
    let flag = it.interrupt_flag();
    let (started, running) = mpsc::channel();
    it.set_output_sink(move |_| {
        let _ = started.send(());
    });
    let stopper = std::thread::spawn(move || {
        let seen = running.recv_timeout(Duration::from_secs(60)).is_ok();
        std::thread::sleep(after);
        flag.store(true, Ordering::Relaxed);
        (seen, Instant::now())
    });
    let (_, err) = it.run(code);
    let end = Instant::now();
    it.clear_output_sink();
    let (seen, stopped) = stopper.join().unwrap();
    assert!(seen, "the code never printed that it runs: {err:?}");
    (err, end.saturating_duration_since(stopped))
}

fn scalar(it: &Interpreter, name: &str) -> f64 {
    it.get_var(name).unwrap_or_else(|| panic!("{name} is gone")).as_scalar().unwrap()
}

#[test]
fn an_endless_loop_stops_and_keeps_the_workspace() {
    let mut it = Interpreter::new();
    it.eval("before = 42;").unwrap();
    let (err, took) = run_stopped(&mut it, "x = 5; disp(1); while true, end", Duration::from_millis(100));
    let err = err.expect("the loop must end with an error");
    assert!(interrupt::is_interrupt(&err), "{err}");
    assert_eq!(err.message, "Interrupted");
    assert!(took < Duration::from_secs(5), "stopped after {took:?}");
    assert_eq!(scalar(&it, "before"), 42.0);
    assert_eq!(scalar(&it, "x"), 5.0);
    // the next run starts afresh
    assert_eq!(it.eval("y = x + 1;").map(|_| scalar(&it, "y")).unwrap(), 6.0);
}

#[test]
fn loops_with_bodies_recursion_and_counters_stop() {
    let mut it = Interpreter::new();
    let (err, _) = run_stopped(&mut it, "k = 0; while true, k = k + 1; if k == 1, disp(k); end, end", Duration::from_millis(50));
    assert!(interrupt::is_interrupt(&err.unwrap()));
    assert!(scalar(&it, "k") > 0.0, "the counter is kept");
    let (err, _) = run_stopped(&mut it, "disp(1); for i = 1:1e8\nend", Duration::from_millis(50));
    let err = err.unwrap();
    assert!(interrupt::is_interrupt(&err), "{err}");
    let (err, _) = run_stopped(&mut it, "disp(1);\ndo\nuntil false", Duration::from_millis(50));
    assert!(interrupt::is_interrupt(&err.unwrap()));
    // a function called again and again
    let (err, _) = run_stopped(&mut it, "f = @(x) x + 1; z = 0; disp(1); while 1, z = f(z); end", Duration::from_millis(50));
    assert!(interrupt::is_interrupt(&err.unwrap()));
}

#[test]
fn try_does_not_catch_a_stop_but_unwind_protect_cleans_up() {
    let mut it = Interpreter::new();
    let (err, _) = run_stopped(&mut it, "caught = 0; while true\n try\n disp(1); while true, end\n catch\n caught = caught + 1;\n end\nend", Duration::from_millis(50));
    assert!(interrupt::is_interrupt(&err.unwrap()));
    assert_eq!(scalar(&it, "caught"), 0.0);
    let (err, _) = run_stopped(&mut it, "cleaned = 0;\nunwind_protect\n disp(1); while true, end\nunwind_protect_cleanup\n cleaned = 1;\nend_unwind_protect", Duration::from_millis(50));
    assert!(interrupt::is_interrupt(&err.unwrap()));
    assert_eq!(scalar(&it, "cleaned"), 1.0);
}

#[test]
fn an_ode_solver_stops() {
    let mut it = Interpreter::new();
    it.eval("y0 = 1;").unwrap();
    // a stiff problem over a very long span: millions of steps
    let (err, took) = run_stopped(&mut it, "disp(1); [t, y] = ode45(@(t, y) -1e4 * (y - cos(t)), [0 1e7], y0);", Duration::from_millis(150));
    assert!(interrupt::is_interrupt(&err.expect("ode45 must stop")));
    assert!(took < Duration::from_secs(5), "stopped after {took:?}");
    assert_eq!(scalar(&it, "y0"), 1.0);
    assert!(it.get_var("t").is_none());
}

#[test]
fn a_stop_before_the_run_is_forgotten() {
    let mut it = Interpreter::new();
    it.interrupt_flag().store(true, Ordering::Relaxed);
    assert!(it.eval("s = 0; for i = 1:10, s = s + i; end").is_ok());
    assert_eq!(scalar(&it, "s"), 55.0);
}
