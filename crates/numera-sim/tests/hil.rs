//! Test benches (`numera hil`): a model split at its device under test into board firmware and a
//! desktop program that talk over the serial port. Without a board, both halves run here as
//! desktop programs, joined by a null modem made of two pseudo-terminals.

use numera_sim::firmware::hil::{generate_rig, split, split_with, HilOptions, Link};
use numera_sim::model::BlockKind;
use numera_sim::{simulate, Model};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

fn motor(board: &str) -> Model {
    let mut m = numera_sim::load_model(&format!("{}/../../examples/tutorial/motor_pi.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    // 10 ms steps: two numbers a step fit through 115200 bit/s
    m.dt = 0.01;
    m.target = Some(serde_json::from_value(serde_json::json!({ "board": board, "tuning": true })).unwrap());
    m
}

fn host_cc() -> Option<&'static str> {
    let cc = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok());
    if cc.is_none() {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "no C compiler");
    }
    cc
}

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("numera_hil_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn run(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{cmd:?}\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn a_model_splits_into_board_bench_and_expectation() {
    let m = motor("nucleo_f446re");
    let rig = split(&m, "control").unwrap();
    assert_eq!(rig.inputs, ["sp", "speed"]);
    assert_eq!(rig.outputs, ["duty"]);
    assert_eq!(rig.notes.len(), 1, "live tuning is off on the board");
    let ids = |m: &Model| m.blocks.iter().map(|b| b.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&rig.board), ["from_bench", "control", "to_bench"]);
    assert_eq!(rig.board.target.as_ref().unwrap().board, "nucleo_f446re");
    assert!(!rig.board.target.as_ref().unwrap().tuning);
    assert_eq!(ids(&rig.bench), ["setpoint", "duty", "motor", "both", "view", "to_control", "from_control"]);
    assert_eq!(rig.bench.target.as_ref().unwrap().board, "desktop");
    assert!(rig.bench.connections.contains(&("motor".into(), "to_control:2".into())));
    assert!(rig.bench.connections.contains(&("from_control:1".into(), "motor".into())));
    // the expectation is the model with a step of delay each way: close to it, not the same
    let (a, b) = (simulate(&m).unwrap(), simulate(&rig.expected).unwrap());
    let mean = a.signals["duty"].iter().zip(&b.signals["duty"]).map(|(x, y)| (x - y).abs()).sum::<f64>() / a.t.len() as f64;
    assert!(mean > 1e-4 && mean < 0.05, "{mean}");
    // both projects, the models and the steps
    let code = generate_rig(&rig).unwrap();
    let has = |f: &str| code.files.iter().any(|(n, _)| n == f);
    for f in ["board/src/board.c", "board/src/serial.c", "bench/src/main.c", "bench/src/serial.c", "board.nsim", "bench.nsim", "expected.nsim", "README.md"] {
        assert!(has(f), "{f}");
    }
    let readme = &code.files.iter().find(|(n, _)| n == "README.md").unwrap().1;
    assert!(readme.contains("To the board, in this order: sp, speed.") && readme.contains("bench/motor_pi_bench --serial"), "{readme}");
    // the models read back
    let back: Model = serde_json::from_str(&code.files.iter().find(|(n, _)| n == "expected.nsim").unwrap().1).unwrap();
    assert_eq!(simulate(&back).unwrap().signals["duty"], b.signals["duty"]);
}

#[test]
fn the_board_half_builds_for_the_boards() {
    let Some(cc) = host_cc() else { return };
    let can = HilOptions { link: Link::can(), lockstep: false };
    for (board, options) in [
        ("nucleo_f446re", HilOptions::default()),
        ("stm32f4discovery", HilOptions::default()),
        ("raspberry_pi_pico", HilOptions::default()),
        ("nucleo_f446re", can.clone()),
        ("stm32f4discovery", can.clone()),
    ] {
        let d = temp(&format!("{board}_{}", matches!(options.link, Link::Can { .. })));
        let rig = split_with(&motor(board), "control", &options).unwrap();
        generate_rig(&rig).unwrap().write_to(&d).unwrap();
        let src = d.join("board/src");
        // the registers on fake memory, as the firmware tests build it for this computer
        std::fs::write(d.join("fake.h"), "#include <stdint.h>\nvolatile uint32_t *fake_reg(uint32_t address);\n#define REG(address) (*fake_reg(address))\n").unwrap();
        let mut cmd = Command::new(cc);
        cmd.args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-fsyntax-only", "-include"]).arg(d.join("fake.h")).arg("-I").arg(&src);
        for f in std::fs::read_dir(&src).unwrap() {
            let f = f.unwrap().path();
            // the vector table's ELF section does not exist on every computer
            if f.extension().is_some_and(|e| e == "c") && !f.ends_with("startup.c") {
                cmd.arg(f);
            }
        }
        run(&mut cmd);
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[test]
fn what_cannot_be_a_device_under_test() {
    let m = motor("nucleo_f446re");
    let err = |dut: &str, m: &Model| split(m, dut).unwrap_err();
    assert!(err("motor", &m).contains("not a subsystem"));
    assert!(err("nothing", &m).contains("no block `nothing`"));
    let mut serial = m.clone();
    if let BlockKind::Subsystem { blocks, .. } = &mut serial.blocks[1].kind {
        blocks.push(numera_sim::model::Block::new("tx", BlockKind::SerialTransmit { signals: vec![], period: None, safe: None }));
    }
    assert!(err("control", &serial).contains("uses the serial port (tx)"));
    let pins = numera_sim::load_model(&format!("{}/../../examples/tutorial/motor_pi_board.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    assert!(err("control", &pins).contains("is outside `control`, but the bench is a computer without pins"), "{}", err("control", &pins));
    // a CAN link
    let can = |scales: Vec<(String, f64)>, to_board: u32, from_board: u32| HilOptions { link: Link::Can { to_board, from_board, scales }, lockstep: false };
    let e = split_with(&m, "control", &can(vec![("nothing".into(), 1.0)], 0x600, 0x680)).unwrap_err();
    assert!(e.contains("a scale for `nothing`"), "{e}");
    assert!(split_with(&m, "control", &can(vec![("duty".into(), 0.0)], 0x600, 0x680)).unwrap_err().contains("must be above 0"));
    assert!(split_with(&m, "control", &can(vec![], 0x600, 0x600)).unwrap_err().contains("overlap"));
    assert!(split_with(&m, "control", &can(vec![], 0x7FF, 0x680)).is_ok(), "two inputs fit one message");
    assert!(split_with(&m, "control", &can(vec![], 0x800, 0x680)).unwrap_err().contains("past 0x7FF"));
    let mut taken = m.clone();
    taken.blocks.push(numera_sim::model::Block::new("other", BlockKind::CanTransmit { message: 0x680, extended: false, signals: vec![], period: None, bytes: None, safe: None }));
    assert!(split_with(&taken, "control", &can(vec![], 0x600, 0x680)).unwrap_err().contains("other uses CAN message 0x680"));
    // the Pico has no CAN
    assert!(generate_rig(&split_with(&motor("raspberry_pi_pico"), "control", &HilOptions { link: Link::can(), lockstep: false }).unwrap()).is_err());
    let mut fast = m.clone();
    fast.dt = 0.001;
    let rig = split(&fast, "control").unwrap();
    let e = generate_rig(&rig).unwrap_err();
    assert!(e.contains("too much for 115200 bit/s") && e.contains("raise the target's `serial_baud`"), "{e}");
}

/// Two pseudo-terminals whose bytes cross over, like a null-modem cable.
const NULL_MODEM: &str = r#"
/* posix_openpt and friends are XSI; cfmakeraw is BSD: glibc hides it unless _DEFAULT_SOURCE
   (_BSD_SOURCE before 2.19), macOS unless _DARWIN_C_SOURCE */
#define _XOPEN_SOURCE 600
#define _DEFAULT_SOURCE
#define _BSD_SOURCE
#define _DARWIN_C_SOURCE
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <termios.h>
#include <unistd.h>

static int end(void)
{
    struct termios t;
    int m = posix_openpt(O_RDWR | O_NOCTTY), s;
    if (m < 0 || grantpt(m) != 0 || unlockpt(m) != 0) exit(1);
    /* keep the other side open and raw, so nothing echoes before a program opens it */
    s = open(ptsname(m), O_RDWR | O_NOCTTY);
    if (s < 0 || tcgetattr(s, &t) != 0) exit(1);
    cfmakeraw(&t);
    tcsetattr(s, TCSANOW, &t);
    printf("%s\n", ptsname(m));
    return m;
}

int main(void)
{
    struct pollfd p[2];
    char buffer[512];
    int k;
    p[0].fd = end();
    p[1].fd = end();
    fflush(stdout);
    for (;;) {
        p[0].events = p[1].events = POLLIN;
        if (poll(p, 2, -1) < 0) return 1;
        for (k = 0; k < 2; ++k) {
            if (p[k].revents & POLLIN) {
                ssize_t n = read(p[k].fd, buffer, sizeof buffer);
                if (n > 0 && write(p[1 - k].fd, buffer, (size_t)n) != n) return 1;
            }
        }
    }
}
"#;

struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn read_csv(path: &Path) -> (Vec<String>, Vec<Vec<f64>>) {
    let text = std::fs::read_to_string(path).unwrap();
    let header = text.lines().next().unwrap().split(',').map(String::from).collect();
    (header, text.lines().skip(1).map(|l| l.split(',').map(|x| x.parse().unwrap()).collect()).collect())
}

/// Builds both halves of a test bench of the motor here, runs them for 3 s, and returns the
/// rig and the bench's log. `link` gives each side's arguments for the link.
/// The board's and the bench's arguments for the link, and what must run for it meanwhile.
type LinkArgs = (Vec<String>, Vec<String>, Option<Kill>);
/// The rig, and the bench's log: its columns and rows.
type Logged = (numera_sim::firmware::hil::Rig, Vec<String>, Vec<Vec<f64>>);

fn run_bench(tag: &str, options: &HilOptions, link: &dyn Fn(&Path) -> LinkArgs) -> Option<Logged> {
    if cfg!(windows) {
        return None;
    }
    let cc = host_cc()?;
    let rig = split_with(&motor("desktop"), "control", options).unwrap();
    let d = temp(tag);
    generate_rig(&rig).unwrap().write_to(&d).unwrap();
    for side in ["board", "bench"] {
        run(Command::new("make").arg("-C").arg(d.join(side)).env("CC", cc).env("CFLAGS", "-O2 -Wall -Wextra -Werror"));
    }
    let (board_args, bench_args, _modem) = link(&d);
    // the board starts first: until the bench's first message its inputs hold their start values
    // in lock-step the bench's answer must arrive before the board's next step: at half speed
    // there is time for that on a busy computer too
    let speed = if options.lockstep { "0.5" } else { "1" };
    let _board = Kill(Command::new(d.join("board/motor_pi_control")).args(["--quiet", "--speed", speed]).args(&board_args).spawn().unwrap());
    std::thread::sleep(std::time::Duration::from_millis(200));
    let mut bench = Command::new(d.join("bench/motor_pi_bench"));
    // live tuning stays off: the tests run at the same time
    bench.args(["--quiet", "--tuning", "0", "--duration", if options.lockstep { "2" } else { "3" }, "--log"]).arg(d.join("run.csv")).args(&bench_args);
    if options.lockstep {
        bench.arg("--lockstep");
    }
    run(&mut bench);
    let (names, rows) = read_csv(&d.join("run.csv"));
    std::fs::remove_dir_all(&d).unwrap();
    Some((rig, names, rows))
}

/// Two pseudo-terminals joined as by a null-modem cable: the board's and the bench's arguments.
fn null_modem(d: &Path) -> LinkArgs {
    std::fs::write(d.join("null_modem.c"), NULL_MODEM).unwrap();
    run(Command::new(host_cc().unwrap()).args(["-std=c99", "-Wall", "-Werror", "-o"]).arg(d.join("null_modem")).arg(d.join("null_modem.c")));
    let mut modem = Kill(Command::new(d.join("null_modem")).stdout(Stdio::piped()).spawn().unwrap());
    let mut lines = BufReader::new(modem.0.stdout.take().unwrap()).lines();
    let (a, b) = (lines.next().unwrap().unwrap(), lines.next().unwrap().unwrap());
    (vec!["--serial".into(), a], vec!["--serial".into(), b], Some(modem))
}

/// A UDP port no one uses now.
fn free_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// In lock-step the bench's log is the expected model's, up to the resolution of the link: how
/// far it is off at most.
fn off_expected(rig: &numera_sim::firmware::hil::Rig, rows: &[Vec<f64>]) -> f64 {
    let sim = simulate(&rig.expected).unwrap();
    assert_eq!(rows.len(), 200);
    let worst = rows.iter().zip(&sim.signals["duty"]).map(|(r, v)| (r[1] - v).abs()).fold(0.0, f64::max);
    eprintln!("lock-step: worst {worst}");
    assert!(rows[50][1] > 0.1 && rows[150][1] > rows[50][1], "{:?} {:?}", rows[50], rows[150]);
    worst
}

/// Runs the bench in lock-step until its log is the expected one. The board's step takes real
/// time: on a busy computer an answer can come after the board's next step, which then uses the
/// one before, so a run that is off gets another try. A wrong bench is off every time.
fn lock_step_follows(tag: &str, options: &HilOptions, link: &dyn Fn(&Path) -> LinkArgs, tolerance: f64) {
    let mut off = Vec::new();
    for _ in 0..6 {
        let Some((rig, names, rows)) = run_bench(tag, options, link) else { return };
        assert_eq!(names, ["t", "duty", "to_control/sp", "to_control/speed"]);
        off.push(off_expected(&rig, &rows));
        if off[off.len() - 1] < tolerance {
            return;
        }
    }
    panic!("off by {off:?} in every run");
}

#[test]
fn the_bench_runs_the_plant_against_the_device_under_test() {
    let Some((rig, names, rows)) = run_bench("motor", &HilOptions::default(), &null_modem) else { return };
    // the outputs, then what the bench sends to the board
    assert_eq!(names, ["t", "duty", "to_control/sp", "to_control/speed"]);
    let sim = simulate(&rig.expected).unwrap();
    assert_eq!(rows.len(), sim.t.len() - 1);
    // the two clocks are not in step: the board's numbers may be a step late or early, never wrong
    let duty = &sim.signals["duty"];
    let (mut worst, mut sum) = (0.0f64, 0.0);
    for (k, row) in rows.iter().enumerate() {
        let near = duty[k.saturating_sub(1)..(k + 2).min(duty.len())].iter().map(|v| (row[1] - v).abs()).fold(f64::INFINITY, f64::min);
        worst = worst.max(near);
        sum += near;
    }
    // the setpoint steps at 1 s, and the board's controller follows it
    assert!(rows[50][1] > 0.1 && rows[150][1] > rows[50][1], "{:?} {:?}", rows[50], rows[150]);
    assert!(worst < 0.08 && sum / (rows.len() as f64) < 0.02, "worst {worst}, mean {}", sum / rows.len() as f64);
}

#[test]
fn in_lock_step_the_bench_follows_the_board_over_the_serial_port() {
    let options = HilOptions { lockstep: true, ..HilOptions::default() };
    // numbers of 7 digits
    lock_step_follows("lock_serial", &options, &null_modem, 1e-5);
}

#[test]
fn in_lock_step_the_bench_follows_the_board_over_can() {
    let mut options = HilOptions { lockstep: true, link: Link::can() };
    if let Link::Can { scales, .. } = &mut options.link {
        scales.push(("duty".into(), 1e-6));
    }
    let link = |_: &Path| {
        // free ports, so test runs at the same time do not meet
        let (a, b) = (free_port().to_string(), free_port().to_string());
        // live tuning stays off: on both it would want the same UDP port
        (vec!["--tuning".into(), "0".into(), "--can-udp".into(), a.clone(), format!("127.0.0.1:{b}")], vec!["--can-udp".into(), b, format!("127.0.0.1:{a}")], None)
    };
    // steps of 0.0001 for the speed, 0.000001 for the duty cycle
    lock_step_follows("lock_can", &options, &link, 2e-4);
}
