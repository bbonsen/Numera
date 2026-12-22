//! Real-time runs in the simulator, and the desktop target: the generated program and shared
//! library are built with this computer's C compiler and must reproduce the simulation, keep
//! time, and talk UDP, CAN over UDP and live tuning.

use numera_sim::firmware::tuning::{frame, unframe, TuningInfo};
use numera_sim::realtime::{Control, RealTime};
use numera_sim::{generate, parse_model, simulate, simulate_realtime, Model};
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn example(name: &str) -> Model {
    numera_sim::load_model(&format!("{}/../../examples/{name}.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn on_desktop(model: &Model, tuning: bool) -> Model {
    let target = serde_json::from_value(serde_json::json!({ "board": "desktop", "tuning": tuning })).unwrap();
    Model { target: Some(target), ..model.clone() }
}

const LAG: &str = r#"{"name":"lag","dt":0.01,"t_end":0.3,"solver":"rk4","blocks":[
    {"id":"u","type":"step","time":0.05,"after":2},{"id":"k","type":"gain","k":1.5},
    {"id":"g","type":"transfer_fn","num":[1],"den":[0.1,1]},{"id":"y","type":"outport"}],
    "connections":[["u","k"],["k","g"],["g","y"]]}"#;

// ------------------------------------------------------------------ real time in the simulator

#[test]
fn a_real_time_run_keeps_time_and_gives_the_simulation() {
    let m = parse_model(LAG).unwrap();
    let start = Instant::now();
    let (r, stats) = simulate_realtime(&m, &RealTime::default(), &mut |_, _| Control::Go).unwrap();
    let wall = start.elapsed().as_secs_f64();
    assert!((0.29..1.5).contains(&wall), "{wall} s for 0.3 s");
    assert_eq!(r, simulate(&m).unwrap());
    assert_eq!(stats.steps, 31);
    assert!(stats.wall >= 0.29 && stats.load >= 0.0, "{stats:?}");
    // three times as fast
    let start = Instant::now();
    simulate_realtime(&m, &RealTime { speed: 3.0, ..RealTime::default() }, &mut |_, _| Control::Go).unwrap();
    let wall = start.elapsed().as_secs_f64();
    assert!((0.09..1.0).contains(&wall), "{wall} s for 0.3 s at speed 3");
    // adaptive solvers cannot keep a clock
    let mut ode = m.clone();
    ode.solver = numera_sim::Solver::Dopri45;
    assert!(simulate_realtime(&ode, &RealTime::default(), &mut |_, _| Control::Go).unwrap_err().contains("fixed-step"));
}

#[test]
fn parameters_change_while_running() {
    let m = parse_model(LAG).unwrap();
    let mut faster = m.clone();
    faster.blocks[1].kind = numera_sim::BlockKind::Gain { k: numera_sim::model::Vals::One(3.0) };
    let mut other = m.clone();
    other.blocks[2].kind = numera_sim::BlockKind::TransferFn { num: vec![1.0], den: vec![0.01, 0.1, 1.0] };
    let opts = RealTime { speed: 20.0, ..RealTime::default() };
    let mut step = 0;
    let (r, stats) = simulate_realtime(&m, &opts, &mut |_, _| {
        step += 1;
        match step {
            10 => Control::Update(Box::new(faster.clone())),
            12 => Control::Update(Box::new(other.clone())), // two states instead of one
            _ => Control::Go,
        }
    })
    .unwrap();
    assert_eq!(stats.updates, 1);
    assert!(stats.note.as_deref().unwrap_or("").contains("structure"), "{:?}", stats.note);
    // the same states, with the gain doubled from the 11th point on
    let slow = simulate(&m).unwrap().signals["y"].clone();
    let y = &r.signals["y"];
    assert_eq!(y[..11], slow[..11]);
    assert!(y[20] > slow[20] * 1.5, "{} vs {}", y[20], slow[20]);
}

#[test]
fn a_run_until_stopped_keeps_the_recent_points() {
    let m = parse_model(LAG).unwrap();
    let opts = RealTime { speed: 200.0, duration: Some(f64::INFINITY), keep: 1.0 };
    let (r, stats) = simulate_realtime(&m, &opts, &mut |r, _| if r.t.last().copied().unwrap_or(0.0) >= 5.0 { Control::Stop } else { Control::Go }).unwrap();
    assert!((5.0..5.02).contains(r.t.last().unwrap()), "{:?}", r.t.last());
    assert!(r.t.len() <= 201 && r.t.len() >= 100 && r.t[0] > 3.0, "{} points from {}", r.t.len(), r.t[0]);
    assert_eq!(r.signals["y"].len(), r.t.len());
    assert_eq!(stats.steps, 501);
}

// ------------------------------------------------------------------ the desktop target

fn host_cc() -> Option<&'static str> {
    ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok())
}

fn run(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(out.status.success(), "{cmd:?} failed:\n{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// Generate the project and build it: with its Makefile and warnings as errors, or on Windows
/// with CMake (Visual Studio), its programs and library copied next to the sources. `None`
/// without a C compiler and make (or CMake on Windows).
fn build(model: &Model, tag: &str) -> Option<PathBuf> {
    let d = std::env::temp_dir().join(format!("numera_desktop_{tag}_{}", std::process::id()));
    if cfg!(windows) {
        if Command::new("cmake").arg("--version").output().is_err() {
            eprintln!("no CMake: skipping the desktop build");
            return None;
        }
        let _ = std::fs::remove_dir_all(&d);
        generate(model).unwrap().write_to(&d).unwrap();
        run(Command::new("cmake").arg("-S").arg(&d).arg("-B").arg(d.join("build")));
        run(Command::new("cmake").arg("--build").arg(d.join("build")).args(["--config", "Release"]));
        for f in std::fs::read_dir(d.join("build").join("Release")).unwrap() {
            let p = f.unwrap().path();
            if matches!(p.extension().and_then(|e| e.to_str()), Some("exe" | "dll")) {
                std::fs::copy(&p, d.join(p.file_name().unwrap())).unwrap();
            }
        }
        return Some(d);
    }
    if host_cc().is_none() || Command::new("make").arg("--version").output().is_err() {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler or make");
        eprintln!("no C compiler or make: skipping the desktop build");
        return None;
    }
    let _ = std::fs::remove_dir_all(&d);
    generate(model).unwrap().write_to(&d).unwrap();
    run(Command::new("make").arg("-C").arg(&d).env("CC", host_cc().unwrap()).env("CFLAGS", "-O2 -Wall -Wextra -Werror -Wshadow"));
    Some(d)
}

fn read_csv(path: &Path) -> (Vec<String>, Vec<Vec<f64>>) {
    let text = std::fs::read_to_string(path).unwrap();
    let header = text.lines().next().unwrap().split(',').skip(1).map(String::from).collect();
    (header, text.lines().skip(1).map(|l| l.split(',').map(|x| x.parse().unwrap()).collect()).collect())
}

/// Every output of every step, against the simulation.
fn same_as_simulation(model: &Model, names: &[String], rows: &[Vec<f64>], with_time: bool) {
    let sim = simulate(model).unwrap();
    assert!(!names.is_empty());
    assert_eq!(rows.len(), sim.t.len() - 1);
    let first = with_time as usize;
    for (k, row) in rows.iter().enumerate() {
        if with_time {
            assert!((row[0] - sim.t[k]).abs() < 1e-9);
        }
        for (c, name) in names.iter().enumerate() {
            let v = sim.signals[name][k];
            assert!((row[c + first] - v).abs() < 1e-9, "step {k} `{name}`: C {} vs sim {v}", row[c + first]);
        }
    }
}

#[test]
fn the_desktop_program_matches_simulation_and_keeps_time() {
    let m = on_desktop(&example("motor_speed"), true);
    let Some(d) = build(&m, "motor") else { return };
    let exe = d.join("motor_speed");
    let steps = simulate(&m).unwrap().t.len() - 1;
    // as fast as possible, logging every step
    run(Command::new(&exe).args(["--fast", "--quiet", "--log"]).arg(d.join("run.csv")).args(["--steps", &steps.to_string()]));
    let (names, rows) = read_csv(&d.join("run.csv"));
    same_as_simulation(&m, &names, &rows, true);
    // in real time: 0.25 s of 1 ms steps, and twice as fast
    for (speed, seconds) in [(1.0, 0.25), (2.0, 0.125)] {
        let start = Instant::now();
        let out = run(Command::new(&exe).args(["--duration", "0.25", "--speed", &speed.to_string()]));
        let wall = start.elapsed().as_secs_f64();
        assert!(wall >= seconds - 0.01 && wall < seconds + 1.5, "{wall} s at speed {speed}");
        let line = out.lines().last().unwrap();
        assert!(line.starts_with("motor_speed: 250 steps, ") && line.contains(" overruns (latest "), "{out}");
    }
    let usage = Command::new(&exe).arg("--nonsense").output().unwrap();
    assert_eq!(usage.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&usage.stderr).contains("--tuning PORT"));
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn the_shared_library_steps_like_the_simulation() {
    let m = on_desktop(&example("motor_speed"), true);
    let Some(d) = build(&m, "lib") else { return };
    let lib = if cfg!(windows) {
        "motor_speed_lib.dll"
    } else if cfg!(target_os = "macos") {
        "libmotor_speed_lib.dylib"
    } else {
        "libmotor_speed_lib.so"
    };
    assert!(d.join(lib).exists());
    if cfg!(windows) {
        // linking against it needs the import library and MSVC's own options: built is enough
        return;
    }
    let steps = simulate(&m).unwrap().t.len() - 1;
    std::fs::write(
        d.join("use.c"),
        format!(
            r#"#include "motor_speed_lib.h"
#include <stdio.h>
#include <string.h>
int main(void)
{{
    double out[16];
    unsigned k, i, n = motor_speed_lib_outputs(), kp = 999;
    for (k = 0; k < motor_speed_lib_parameters(); ++k)
        if (strcmp(motor_speed_lib_parameter_name(k), "controller.kp") == 0) kp = k;
    if (kp == 999 || motor_speed_lib_set_parameter(kp, -1.0 / 0.0) != -1 || motor_speed_lib_get_parameter(kp) != 0.08) return 1;
    printf("t");
    for (k = 0; k < n; ++k) printf(",%s", motor_speed_lib_output_name(k));
    printf("\n");
    for (i = 0; i < {steps}u; ++i) {{
        const double t = motor_speed_lib_step(NULL, out);
        printf("%.17g", t);
        for (k = 0; k < n; ++k) printf(",%.17g", out[k]);
        printf("\n");
    }}
    return motor_speed_lib_inputs() == 0u && motor_speed_lib_dt() == 0.001 ? 0 : 2;
}}
"#
        ),
    )
    .unwrap();
    let mut cmd = Command::new(host_cc().unwrap());
    cmd.args(["-std=c99", "-Wall", "-Wextra", "-Werror"]).arg(d.join("use.c")).arg("-I").arg(d.join("src")).arg("-L").arg(&d);
    cmd.arg("-lmotor_speed_lib").arg(format!("-Wl,-rpath,{}", d.display())).arg("-o").arg(d.join("use"));
    run(&mut cmd);
    std::fs::write(d.join("lib.csv"), run(&mut Command::new(d.join("use")))).unwrap();
    let (names, rows) = read_csv(&d.join("lib.csv"));
    same_as_simulation(&m, &names, &rows, true);
    std::fs::remove_dir_all(d).unwrap();
}

fn free_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// The datagrams that arrive within `wait`, until `done` holds for one; that one is returned.
fn receive_until(s: &UdpSocket, wait: Duration, mut done: impl FnMut(&[u8]) -> bool) -> Vec<u8> {
    let end = Instant::now() + wait;
    let mut buf = [0u8; 2048];
    while Instant::now() < end {
        s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        if let Ok(n) = s.recv(&mut buf) {
            if done(&buf[..n]) {
                return buf[..n].to_vec();
            }
        }
    }
    panic!("nothing suitable arrived");
}

fn doubles(data: &[u8]) -> Vec<f64> {
    data.chunks(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect()
}

#[test]
fn the_desktop_program_talks_udp_can_and_live_tuning() {
    let m = parse_model(
        r#"{"name":"bench","dt":0.005,"t_end":1,"target":{"board":"desktop","tuning":true},"blocks":[
        {"id":"u","type":"inport","value":1},{"id":"k","type":"gain","k":2},{"id":"y","type":"outport"},
        {"id":"rx","type":"can_receive","message":256,"signals":[{"name":"a","start":0,"length":16,"scale":0.1}]},
        {"id":"g2","type":"gain","k":3},
        {"id":"tx","type":"can_transmit","message":512,"signals":[{"name":"b","start":0,"length":16,"scale":0.1}]}],
        "connections":[["u","k"],["k","y"],["rx","g2"],["g2","tx"]]}"#,
    )
    .unwrap();
    let Some(d) = build(&m, "bench") else { return };
    let info = TuningInfo::new(&m).unwrap();
    assert_eq!(info.baud, 0);
    let gain = info.parameters.iter().position(|p| p.name() == "k.k").unwrap();
    let (p_in, p_tune, p_can) = (free_port(), free_port(), free_port());
    let outputs = UdpSocket::bind("127.0.0.1:0").unwrap();
    let can_out = UdpSocket::bind("127.0.0.1:0").unwrap();
    let me = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut child = Command::new(d.join("bench"))
        .args(["--quiet", "--duration", "30", "--in", &p_in.to_string(), "--tuning", &p_tune.to_string()])
        .arg("--out")
        .arg(outputs.local_addr().unwrap().to_string())
        .args(["--can-udp", &p_can.to_string()])
        .arg(can_out.local_addr().unwrap().to_string())
        .spawn()
        .unwrap();
    // the start value of the inport, then inputs as numbers and as text
    let y = |data: &[u8]| doubles(data)[1];
    receive_until(&outputs, Duration::from_secs(5), |data| data.len() == 24 && y(data) == 2.0);
    me.send_to(&4.0f64.to_le_bytes(), ("127.0.0.1", p_in)).unwrap();
    receive_until(&outputs, Duration::from_secs(2), |data| y(data) == 8.0);
    me.send_to(b"-1.5\n", ("127.0.0.1", p_in)).unwrap();
    receive_until(&outputs, Duration::from_secs(2), |data| y(data) == -3.0);
    // CAN frames in datagrams: raw 100 is 10.0, three times that is raw 300
    let mut f = [0u8; 16];
    f[..4].copy_from_slice(&256u32.to_le_bytes());
    f[4] = 2;
    f[8..10].copy_from_slice(&100u16.to_le_bytes());
    me.send_to(&f, ("127.0.0.1", p_can)).unwrap();
    receive_until(&can_out, Duration::from_secs(2), |data| {
        data.len() == 16 && u32::from_le_bytes(data[..4].try_into().unwrap()) == 512 && data[4] == 2 && u16::from_le_bytes([data[8], data[9]]) == 300
    });
    // live tuning: the program answers whoever spoke last
    let tune = |text: &str| me.send_to(frame(text).as_bytes(), ("127.0.0.1", p_tune)).unwrap();
    let answer = |want: char| -> String {
        let data = receive_until(&me, Duration::from_secs(2), |data| std::str::from_utf8(data).ok().and_then(unframe).is_some_and(|t| t.starts_with(want)));
        unframe(std::str::from_utf8(&data).unwrap()).unwrap().to_string()
    };
    tune("c0007");
    let hello = answer('i');
    assert_eq!(&hello[1..9], format!("{:08X}", info.version), "{hello}");
    assert!(hello.ends_with("0007"));
    tune(&format!("w{:08X}{gain:04X}{:016X}", info.version, 5.0f64.to_bits()));
    assert_eq!(answer('p'), format!("p{gain:04X}{:016X}", 5.0f64.to_bits()));
    receive_until(&outputs, Duration::from_secs(2), |data| y(data) == -7.5);
    // watching a signal
    let index = info.signals.iter().find(|s| s.name == "k").unwrap().index;
    tune(&format!("s01{:08X}{index:04X}", 2));
    assert_eq!(answer('s'), "s01");
    let d_line = answer('d');
    assert_eq!(f32::from_bits(u32::from_str_radix(&d_line[9..17], 16).unwrap()), -7.5);
    child.kill().unwrap();
    child.wait().unwrap();
    std::fs::remove_dir_all(d).unwrap();
}

/// CAN FD: a 64-byte frame in, a 20-byte frame out (the shortest CAN FD length for 19 bytes),
/// as `struct canfd_frame` in datagrams of 72 bytes.
#[test]
fn the_desktop_program_talks_can_fd() {
    let m = parse_model(
        r#"{"name":"fd","dt":0.005,"t_end":1,"target":{"board":"desktop","can_fd":true},"blocks":[
        {"id":"rx","type":"can_receive","message":256,"signals":[{"name":"a","start":320,"length":16,"scale":0.1}]},
        {"id":"g","type":"gain","k":3},
        {"id":"tx","type":"can_transmit","message":512,"signals":[{"name":"b","start":144,"length":16,"scale":0.1}]}],
        "connections":[["rx","g"],["g","tx"]]}"#,
    )
    .unwrap();
    let code = generate(&m).unwrap();
    let can_c = &code.files.iter().find(|f| f.0 == "src/can.c").unwrap().1;
    assert!(can_c.contains("#define FD 1 ") && can_c.contains("{ 0x200u, 20u },"), "{can_c}");
    let Some(d) = build(&m, "fd") else { return };
    let p_can = free_port();
    let can_out = UdpSocket::bind("127.0.0.1:0").unwrap();
    let me = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut child = Command::new(d.join("fd"))
        .args(["--quiet", "--duration", "30", "--can-udp", &p_can.to_string()])
        .arg(can_out.local_addr().unwrap().to_string())
        .spawn()
        .unwrap();
    let mut f = [0u8; 72];
    f[..4].copy_from_slice(&256u32.to_le_bytes());
    f[4] = 64;
    f[5] = 5;
    f[8 + 40..8 + 42].copy_from_slice(&100u16.to_le_bytes());
    let end = Instant::now() + Duration::from_secs(5);
    let mut got = Vec::new();
    while Instant::now() < end && got.is_empty() {
        me.send_to(&f, ("127.0.0.1", p_can)).unwrap();
        let data = receive_until(&can_out, Duration::from_secs(5), |data| u32::from_le_bytes(data[..4].try_into().unwrap()) == 512);
        if u16::from_le_bytes([data[8 + 18], data[8 + 19]]) == 300 {
            got = data;
        }
    }
    assert_eq!((got.len(), got[4], got[5]), (72, 20, 5));
    child.kill().unwrap();
    child.wait().unwrap();
    std::fs::remove_dir_all(d).unwrap();
}

/// CG-7 and the fault state: live tuning refuses a saturation whose lower limit would be above
/// its upper limit, and a NaN input stops the model in its fault state, which the program
/// reports over the tuning link.
#[test]
fn live_tuning_checks_limits_together_and_reports_a_fault() {
    let m = parse_model(
        r#"{"name":"lim","dt":0.005,"t_end":1,"target":{"board":"desktop","tuning":true},"blocks":[
        {"id":"u","type":"inport","value":0.5},{"id":"sat","type":"saturation","lower":-1,"upper":1},{"id":"y","type":"outport"}],
        "connections":[["u","sat"],["sat","y"]]}"#,
    )
    .unwrap();
    let Some(d) = build(&m, "lim") else { return };
    let info = TuningInfo::new(&m).unwrap();
    let at = |name: &str| info.parameters.iter().position(|p| p.name() == name).unwrap();
    let (lower, upper) = (at("sat.lower"), at("sat.upper"));
    let (p_in, p_tune) = (free_port(), free_port());
    let outputs = UdpSocket::bind("127.0.0.1:0").unwrap();
    let me = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut child = Command::new(d.join("lim"))
        .args(["--quiet", "--duration", "30", "--in", &p_in.to_string(), "--tuning", &p_tune.to_string()])
        .arg("--out")
        .arg(outputs.local_addr().unwrap().to_string())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    receive_until(&outputs, Duration::from_secs(5), |data| data.len() == 16);
    let tune = |text: &str| me.send_to(frame(text).as_bytes(), ("127.0.0.1", p_tune)).unwrap();
    let answer = |want: char| -> String {
        let data = receive_until(&me, Duration::from_secs(2), |data| std::str::from_utf8(data).ok().and_then(unframe).is_some_and(|t| t.starts_with(want)));
        unframe(std::str::from_utf8(&data).unwrap()).unwrap().to_string()
    };
    let write = |k: usize, v: f64| tune(&format!("w{:08X}{k:04X}{:016X}", info.version, v.to_bits()));
    tune("c0003");
    answer('i');
    write(lower, 5.0); // above the upper limit 1
    assert_eq!(answer('e'), format!("e{lower:04X}"));
    write(upper, 3.0);
    answer('p');
    write(lower, 2.0); // now in order
    assert_eq!(answer('p'), format!("p{lower:04X}{:016X}", 2.0f64.to_bits()));
    // a NaN input: the outport would be NaN, so the model stops in its fault state
    me.send_to(&f64::NAN.to_le_bytes(), ("127.0.0.1", p_in)).unwrap();
    let f = answer('f');
    assert_eq!(&f[1..3], "01", "{f}");
    tune("?");
    answer('f');
    child.kill().unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("fault 1"));
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn the_desktop_has_no_pins() {
    let m = parse_model(
        r#"{"name":"m","dt":0.001,"t_end":1,"target":{"board":"desktop"},"blocks":[
        {"id":"c","type":"constant","value":0.5},{"id":"a","type":"digital_out","pin":"PA5"},
        {"id":"i","type":"i2c_write","address":32,"signals":[{"name":"x","start":0,"length":8}]}],
        "connections":[["c","a"],["c","i"]]}"#,
    )
    .unwrap();
    let e = generate(&m).unwrap_err();
    assert!(e.contains("a: a desktop computer has no pins") && e.contains("i: a desktop computer has no I²C"), "{e}");
    // nothing but outports: a program, a library and their build files
    let code = generate(&on_desktop(&parse_model(LAG).unwrap(), false)).unwrap();
    let names: Vec<&str> = code.files.iter().map(|f| f.0.as_str()).collect();
    for f in ["src/main.c", "src/platform.c", "src/lib.c", "src/lag_lib.h", "CMakeLists.txt", "Makefile", "README.md", "src/user.c"] {
        assert!(names.contains(&f), "{f} missing from {names:?}");
    }
    assert!(!names.iter().any(|n| n.contains("tuning") || n.contains("serial") || n.contains("can.")), "{names:?}");
    assert!(numera_sim::firmware::boards().iter().any(|b| b.id == "desktop" && b.pins.is_empty()));
}

#[test]
fn a_desktop_project_with_a_serial_port_builds() {
    let m = parse_model(
        r#"{"name":"talk","dt":0.01,"t_end":1,"target":{"board":"desktop","serial_baud":921600},"blocks":[
        {"id":"rx","type":"serial_receive","signals":[{"name":"a"},{"name":"b"}],"status":true},
        {"id":"s","type":"sum","signs":"++"},{"id":"tx","type":"serial_transmit","signals":[{"name":"sum"}]},{"id":"o","type":"outport"}],
        "connections":[["rx:1","s:1"],["rx:2","s:2"],["s","tx"],["rx:3","o"]]}"#,
    )
    .unwrap();
    let Some(d) = build(&m, "serial") else { return };
    let out = Command::new(d.join("talk")).args(["--serial", "/dev/numera-no-such-port"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("serial port /dev/numera-no-such-port"), "{out:?}");
    std::fs::remove_dir_all(d).unwrap();
}

/// A physical model on the desktop: the program reproduces the simulation step by step.
#[test]
fn a_physical_model_runs_on_the_desktop() {
    let text = std::fs::read_to_string(format!("{}/../../examples/dc_motor.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    for b in v["blocks"].as_array_mut().unwrap() {
        if b["type"] == "scope" {
            b["type"] = "outport".into();
        }
    }
    v["solver"] = "rk4".into();
    v["t_end"] = 0.3.into();
    // without live tuning: the other tests' programs listen on its port
    let m = on_desktop(&parse_model(&v.to_string()).unwrap(), false);
    let Some(d) = build(&m, "physical") else { return };
    let steps = simulate(&m).unwrap().t.len() - 1;
    run(Command::new(d.join("dc_motor")).args(["--fast", "--quiet", "--log"]).arg(d.join("run.csv")).args(["--steps", &steps.to_string()]));
    let (names, rows) = read_csv(&d.join("run.csv"));
    same_as_simulation(&m, &names, &rows, true);
    std::fs::remove_dir_all(d).unwrap();
}

/// Nonvirtual buses at the ports: C structs of the bus type behind the program's and the
/// library's tables of numbers.
const TYPED_PORTS: &str = r#"{"name":"typed","dt":0.01,"t_end":0.5,"solver":"rk4",
 "bus_types":{"Cmd":[{"name":"mode","type":"int8"},{"name":"on","type":"boolean"},{"name":"gain","type":"single"},{"name":"pos","width":2}]},
 "blocks":[
 {"id":"cmd","type":"inport","bus_type":"Cmd","value":[3,1,0.5,1,2]},
 {"id":"sel","type":"bus_selector","select":["mode","gain","pos"]},
 {"id":"r","type":"ramp","slope":100},
 {"id":"p","type":"product"},
 {"id":"st","type":"bus_creator","inputs":4,"bus_type":"Cmd","nonvirtual":true},
 {"id":"state","type":"outport","bus_type":"Cmd"},
 {"id":"y","type":"outport"},{"id":"pos","type":"outport"}],
 "connections":[["cmd","sel"],["sel:1","p:1"],["r","p:2"],["sel:2","y"],["sel:3","pos"],
  ["p","st:1"],["r","st:2"],["r","st:3"],["sel:3","st:4"],["st","state"]]}"#;

#[test]
fn nonvirtual_bus_ports_on_the_desktop() {
    let m = on_desktop(&parse_model(TYPED_PORTS).unwrap(), false);
    let Some(d) = build(&m, "typed") else { return };
    // the program, with the inport's initial value
    let steps = simulate(&m).unwrap().t.len() - 1;
    run(Command::new(d.join("typed")).args(["--fast", "--quiet", "--log"]).arg(d.join("run.csv")).args(["--steps", &steps.to_string()]));
    let (names, rows) = read_csv(&d.join("run.csv"));
    assert!(names.contains(&"state.mode".to_string()) && names.contains(&"state.pos[2]".to_string()), "{names:?}");
    same_as_simulation(&m, &names, &rows, true);
    if cfg!(windows) {
        return;
    }
    // the library, with inputs converted to the bus type's data types
    let lib = if cfg!(target_os = "macos") { "libtyped_lib.dylib" } else { "libtyped_lib.so" };
    assert!(d.join(lib).exists());
    std::fs::write(
        d.join("use.c"),
        r#"#include "typed_lib.h"
#include <stdio.h>
int main(void)
{
    const double in[5] = { 300.7, 0.25, 0.1, -1.0, 7.0 };
    double out[16];
    unsigned k;
    if (typed_lib_inputs() != 5u) return 1;
    for (k = 0; k < typed_lib_inputs(); ++k) printf("%s%s", k ? "," : "", typed_lib_input_name(k));
    printf("\n");
    typed_lib_step(in, out);
    typed_lib_step(in, out);
    for (k = 0; k < typed_lib_outputs(); ++k) printf("%s=%.17g\n", typed_lib_output_name(k), out[k]);
    return 0;
}
"#,
    )
    .unwrap();
    let mut cmd = Command::new(host_cc().unwrap());
    cmd.args(["-std=c99", "-Wall", "-Wextra", "-Werror"]).arg(d.join("use.c")).arg("-I").arg(d.join("src")).arg("-L").arg(&d);
    cmd.arg("-ltyped_lib").arg(format!("-Wl,-rpath,{}", d.display())).arg("-o").arg(d.join("use"));
    run(&mut cmd);
    let out = run(&mut Command::new(d.join("use")));
    let mut lines = out.lines();
    assert_eq!(lines.next().unwrap(), "cmd.mode,cmd.on,cmd.gain,cmd.pos[1],cmd.pos[2]");
    let val = |n: &str| -> f64 { out.lines().find_map(|l| l.strip_prefix(&format!("{n}="))).unwrap_or_else(|| panic!("{n} in {out}")).parse().unwrap() };
    // 300.7 held at 127; 0.1 as a float; at t = 0.01 the ramp is 1: mode 127 * 1
    assert_eq!(val("y"), 0.1f32 as f64);
    assert_eq!(val("pos[1]"), -1.0);
    assert_eq!(val("state.mode"), 127.0);
    assert_eq!(val("state.on"), 1.0);
    assert_eq!(val("state.gain"), 1.0);
    assert_eq!(val("state.pos[2]"), 7.0);
    std::fs::remove_dir_all(d).unwrap();
}
