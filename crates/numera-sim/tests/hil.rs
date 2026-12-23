//! Test benches (`numera hil`): a model split at its device under test into board firmware and a
//! desktop program that talk over the serial port. Without a board, both halves run here as
//! desktop programs, joined by a null modem made of two pseudo-terminals.

use numera_sim::firmware::hil::{generate_rig, split};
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
    for board in ["nucleo_f446re", "stm32f4discovery", "raspberry_pi_pico"] {
        let d = temp(board);
        let rig = split(&motor(board), "control").unwrap();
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
        blocks.push(numera_sim::model::Block::new("tx", BlockKind::SerialTransmit { signals: vec![], period: None }));
    }
    assert!(err("control", &serial).contains("uses the serial port (tx)"));
    let pins = numera_sim::load_model(&format!("{}/../../examples/tutorial/motor_pi_board.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    assert!(err("control", &pins).contains("is outside `control`, but the bench is a computer without pins"), "{}", err("control", &pins));
    let mut fast = m.clone();
    fast.dt = 0.001;
    let rig = split(&fast, "control").unwrap();
    let e = generate_rig(&rig).unwrap_err();
    assert!(e.contains("too much for 115200 bit/s") && e.contains("raise the target's `serial_baud`"), "{e}");
}

/// Two pseudo-terminals whose bytes cross over, like a null-modem cable.
const NULL_MODEM: &str = r#"
#define _XOPEN_SOURCE 600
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

#[test]
fn the_bench_runs_the_plant_against_the_device_under_test() {
    if cfg!(windows) {
        return;
    }
    let Some(cc) = host_cc() else { return };
    let m = motor("desktop");
    let rig = split(&m, "control").unwrap();
    let d = temp("motor");
    generate_rig(&rig).unwrap().write_to(&d).unwrap();
    for side in ["board", "bench"] {
        run(Command::new("make").arg("-C").arg(d.join(side)).env("CC", cc).env("CFLAGS", "-O2 -Wall -Wextra -Werror"));
    }
    std::fs::write(d.join("null_modem.c"), NULL_MODEM).unwrap();
    run(Command::new(cc).arg("-o").arg(d.join("null_modem")).arg(d.join("null_modem.c")));
    let mut modem = Kill(Command::new(d.join("null_modem")).stdout(Stdio::piped()).spawn().unwrap());
    let mut lines = BufReader::new(modem.0.stdout.take().unwrap()).lines();
    let (a, b) = (lines.next().unwrap().unwrap(), lines.next().unwrap().unwrap());
    // the board waits for the bench (its numbers hold until the first line)
    let _board = Kill(Command::new(d.join("board/motor_pi_control")).args(["--quiet", "--serial", &a]).spawn().unwrap());
    std::thread::sleep(std::time::Duration::from_millis(200));
    run(Command::new(d.join("bench/motor_pi_bench")).args(["--quiet", "--duration", "3", "--log"]).arg(d.join("run.csv")).args(["--serial", &b]));
    let (names, rows) = read_csv(&d.join("run.csv"));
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
    eprintln!("worst {worst}, mean {}", sum / rows.len() as f64);
    assert!(worst < 0.08 && sum / (rows.len() as f64) < 0.02, "worst {worst}, mean {}", sum / rows.len() as f64);
    std::fs::remove_dir_all(&d).unwrap();
}
