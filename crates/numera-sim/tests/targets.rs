//! The simulator's newer features on the firmware session's targets:
//!
//! * nonvirtual buses as C structs (filled by bus creators, kept as struct state by delays,
//!   chosen by switches and merges, made in conditional subsystems) in every board's project:
//!   its host test harness runs the model as the board does (through the board's code
//!   generator, which `generate_c` alone does not use) and must give the simulation; the
//!   board's own files must compile against the stand-ins of the firmware tests;
//! * FMU blocks (a Model Exchange FMU in a triggered subsystem), which have no generated C:
//!   refused by name for every board, and run by the desktop's real-time mode, which simulates.

use numera_sim::fmu::{self, ExportOptions, Version};
use numera_sim::realtime::{simulate_realtime, Control, RealTime};
use numera_sim::*;
use std::path::{Path, PathBuf};
use std::process::Command;
mod common;
use common::conditional;

fn host_cc() -> Option<&'static str> {
    let cc = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok());
    if cc.is_none() {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
    }
    cc
}

fn run(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{cmd:?}\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

fn on_board(model: &Model, board: &str) -> Model {
    let target = serde_json::from_value(serde_json::json!({ "board": board })).unwrap();
    Model { target: Some(target), ..model.clone() }
}

/// The C files of a project's folder `src` (or `main`), without the host harness.
fn c_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "c")).collect();
    v.sort();
    v
}

/// Build `model` for every board: run its host harness against the simulation, and compile
/// the board's own files with the firmware tests' stand-ins.
fn on_every_board(model: &Model, tag: &str, struct_state: &str) {
    let Some(cc) = host_cc() else { return };
    let sim = simulate(model).unwrap();
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    for b in firmware::boards() {
        let m = on_board(model, b.id);
        let code = generate(&m).unwrap_or_else(|e| panic!("{tag} on {}: {e}", b.id));
        let d = std::env::temp_dir().join(format!("numera_targets_{tag}_{}_{}", b.id, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        code.write_to(&d).unwrap();
        let name = codegen::c_name(&m);
        let src = if d.join("main").is_dir() { d.join("main") } else { d.join("src") };
        // the board's model keeps the bus as structs (its delay's state is one)
        let model_c = std::fs::read_to_string(src.join(format!("{name}.c"))).unwrap();
        assert!(struct_state.is_empty() || model_c.contains(&format!("static {struct_state} D")), "{tag} on {}: no struct state\n{model_c}", b.id);
        // the harness: the model as the board's code generator makes it
        let exe = d.join("model_test");
        run(Command::new(cc).args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O2", "-I"]).arg(&src).arg("-o").arg(&exe).arg(d.join("host_test/main.c")).arg(src.join(format!("{name}.c"))).arg("-lm"));
        let csv = run(&mut Command::new(&exe));
        let outs: Vec<String> = csv.lines().next().unwrap().split(',').skip(1).map(String::from).collect();
        let rows: Vec<Vec<f64>> = csv.lines().skip(1).map(|l| l.split(',').map(|x| x.parse().unwrap()).collect()).collect();
        assert!(!outs.is_empty() && rows.len() == sim.t.len() - 1, "{tag} on {}: {} rows", b.id, rows.len());
        for (k, row) in rows.iter().enumerate() {
            for (c, o) in outs.iter().enumerate() {
                let v = sim.signals[o][k];
                assert!((row[c + 1] - v).abs() <= 1e-9 * v.abs().max(1.0), "{tag} on {} step {k} `{o}`: C {} vs sim {v}", b.id, row[c + 1]);
            }
        }
        // the board's files, as the firmware tests build them for this computer
        let mut cmd = Command::new(cc);
        cmd.args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-fsyntax-only", "-I"]).arg(&src);
        match b.id {
            "esp32_devkitc" => {
                cmd.arg("-I").arg(tests.join("esp_fake"));
            }
            "raspberry_pi_4" if cfg!(windows) => {
                // its files need Linux headers (<linux/gpio.h>, <sys/mman.h>), which Windows
                // has no stand-ins for: the harness above ran, the syntax check is left out
                std::fs::remove_dir_all(&d).unwrap();
                continue;
            }
            "raspberry_pi_4" => {
                cmd.arg("-U_FORTIFY_SOURCE").arg("-include").arg(tests.join("pi_fake/fake.h"));
                if cfg!(target_os = "macos") {
                    cmd.arg("-I").arg(tests.join("pi_fake/macos")); // stand-ins for the Linux headers
                }
            }
            "desktop" => {
                // the real build, as the desktop tests make it (the library with the shadow
                // arrays of its bus ports included)
                if cfg!(unix) && Command::new("make").arg("--version").output().is_ok() {
                    run(Command::new("make").arg("-C").arg(&d).env("CC", cc).env("CFLAGS", "-O2 -Wall -Wextra -Werror -Wshadow"));
                }
                std::fs::remove_dir_all(&d).unwrap();
                continue;
            }
            _ => {
                std::fs::write(d.join("fake.h"), "#include <stdint.h>\nvolatile uint32_t *fake_reg(uint32_t address);\n#define REG(address) (*fake_reg(address))\n").unwrap();
                cmd.arg("-include").arg(d.join("fake.h"));
            }
        }
        // the vector table's ELF section does not exist on every computer (the firmware tests
        // leave the start-up file out too)
        let files: Vec<PathBuf> = c_files(&src).into_iter().filter(|f| !f.ends_with("startup.c")).collect();
        assert!(files.len() > 1, "{tag} on {}: {files:?}", b.id);
        run(cmd.args(&files));
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[test]
fn nonvirtual_buses_build_and_run_on_every_board() {
    on_every_board(&parse_model(&conditional::with_solver(conditional::BUS_THROUGH, "rk4")).unwrap(), "through", "Pair");
    on_every_board(&parse_model(&conditional::with_solver(conditional::TYPED_BUS, "rk4")).unwrap(), "typed", "");
    on_every_board(&parse_model(&conditional::with_solver(conditional::BUS_IN_CONDITIONAL, "rk4")).unwrap(), "cond", "Pair");
}

/// A first-order lag, exported as a Model Exchange FMU and put in a triggered subsystem.
fn lag_in_a_triggered_subsystem(tag: &str) -> Model {
    let lag = parse_model(
        r#"{"name":"lag","dt":0.01,"t_end":2,"solver":"rk4",
      "blocks":[{"id":"u","type":"inport","value":1},{"id":"G","type":"transfer_fn","num":[1],"den":[0.5,1]},{"id":"y","type":"outport"}],
      "connections":[["u","G"],["G","y"]]}"#,
    )
    .unwrap();
    let ex = fmu::export(&lag, &ExportOptions { version: Version::V3, model_exchange: true, binary: true }).unwrap();
    let d = std::env::temp_dir().join(format!("numera_targets_fmu_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(format!("lag_{tag}.fmu"));
    std::fs::write(&p, &ex.bytes).unwrap();
    parse_model(&format!(
        r#"{{"name":"h","dt":0.01,"t_end":0.6,"solver":"rk4","blocks":[
          {{"id":"c","type":"constant","value":1}},{{"id":"p","type":"pulse","period":0.1,"duty":0.5}},
          {{"id":"S","type":"subsystem","control":"triggered","blocks":[
            {{"id":"u","type":"inport"}},{{"id":"F","type":"fmu","file":{:?},"interface":"me"}},{{"id":"y","type":"outport"}}],
           "connections":[["u","F"],["F","y"]]}},
          {{"id":"y","type":"outport"}}],
         "connections":[["c","S:1"],["p","S:2"],["S","y"]]}}"#,
        p.to_string_lossy()
    ))
    .unwrap()
}

#[test]
fn model_exchange_fmus_in_triggered_subsystems_on_the_targets() {
    if fmu::export::c_compiler().is_none() {
        return;
    }
    let m = lag_in_a_triggered_subsystem("rt");
    let sim = simulate(&m).unwrap();
    let at = |r: &SimResult, t: f64| r.signals["y"][r.t.iter().position(|&x| (x - t).abs() < 1e-9).unwrap()];
    assert!((at(&sim, 0.45) - (1.0 - (-0.3f64 / 0.5).exp())).abs() < 1e-6, "{}", at(&sim, 0.45));
    // no board has C for an FMU: refused, naming the block in its subsystem
    for b in firmware::boards() {
        let e = generate(&on_board(&m, b.id)).unwrap_err();
        assert!(e.contains("S/F: an FMU block has no generated C"), "{}: {e}", b.id);
    }
    // the desktop's real-time mode simulates, FMU and all: the same run, paced (fast)
    let desk = on_board(&m, "desktop");
    let (r, stats) = simulate_realtime(&desk, &RealTime { speed: 20.0, ..RealTime::default() }, &mut |_, _| Control::Go).unwrap();
    assert_eq!(stats.steps, sim.t.len() as u64, "{stats:?}");
    for (k, (&a, &b)) in r.signals["y"].iter().zip(&sim.signals["y"]).enumerate() {
        assert!((a - b).abs() < 1e-12, "step {k}: real time {a} vs simulation {b}");
    }
}
