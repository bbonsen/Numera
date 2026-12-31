//! The ESP32 package: planning, the generated program against stand-ins for ESP-IDF's drivers
//! (`esp_fake`), and a build with ESP-IDF if there is one (in CI, which sets NUMERA_REQUIRE_IDF
//! in a job with Espressif's container).

use numera_sim::firmware::tuning::{self, TuningInfo};
use numera_sim::{generate, load_model, parse_model, simulate, Model};
use std::path::{Path, PathBuf};
use std::process::Command;

fn example(name: &str) -> Model {
    load_model(&format!("{}/../../examples/{name}.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn file<'a>(code: &'a numera_sim::GeneratedCode, name: &str) -> &'a str {
    &code.files.iter().find(|f| f.0 == name).unwrap_or_else(|| panic!("no {name}")).1
}

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("numera_esp_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn host_cc() -> Option<&'static str> {
    let cc = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok());
    if cc.is_none() {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "no C compiler");
    }
    cc
}

fn run(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{cmd:?}\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

fn model(blocks: &str, connections: &str, target: &str) -> Result<Model, String> {
    parse_model(&format!(
        r#"{{"name":"m","dt":0.001,"t_end":1,"target":{{"board":"esp32_devkitc"{target}}},"blocks":[
        {{"id":"c","type":"constant","value":0.5}},{blocks}],"connections":[{connections}]}}"#
    ))
}

#[test]
fn the_esp32_refuses_what_it_cannot_do() {
    let check = |blocks: &str, conn: &str, target: &str, want: &str| {
        let e = generate(&model(blocks, conn, target).unwrap()).unwrap_err();
        assert!(e.contains(want), "{blocks}: {e}");
    };
    let out = |pin: &str| format!(r#"{{"id":"a","type":"digital_out","pin":"{pin}"}}"#);
    check(&out("GP5"), r#"["c","a"]"#, "", "not a pin name such as GPIO4");
    check(&out("GPIO7"), r#"["c","a"]"#, "", "not available");
    check(&out("GPIO34"), r#"["c","a"]"#, "", "GPIO34 can only be an input");
    check(r#"{"id":"i","type":"digital_in","pin":"GPIO36","pull":"up"},{"id":"o","type":"outport"}"#, r#"["i","o"]"#, "", "no pull resistor");
    check(r#"{"id":"i","type":"analog_in","pin":"GPIO4"},{"id":"o","type":"outport"}"#, r#"["i","o"]"#, "", "use GPIO32 to GPIO36 or GPIO39");
    let pwm: Vec<String> = (0..5).map(|k| format!(r#"{{"id":"p{k}","type":"pwm_out","pin":"GPIO{}","frequency":{}}}"#, [4, 5, 12, 13, 14][k], 1000 * (k + 1))).collect();
    let conns: Vec<String> = (0..5).map(|k| format!(r#"["c","p{k}"]"#)).collect();
    check(&pwm.join(","), &conns.join(","), "", "5 different frequencies");
    check(r#"{"id":"p","type":"pwm_out","pin":"GPIO4","frequency":1000.5}"#, r#"["c","p"]"#, "", "whole number of hertz");
    let can = r#"{"id":"t","type":"can_transmit","message":1,"signals":[{"name":"x","start":0,"length":8}]}"#;
    check(can, r#"["c","t"]"#, r#","can_bitrate":300000"#, "300000 bit/s is not possible");
    check(&format!("{can},{}", out("GPIO5").replace(r#""a""#, r#""b""#)), r#"["c","t"],["c","b"]"#, "", "pin GPIO5 is used by both b and CAN");
    check(r#"{"id":"d","type":"spi_write","cs":"GPIO5","frequency":40000000,"command":[48,0],"signals":[{"name":"v","start":3,"length":12,"order":"big"}]}"#, r#"["c","d"]"#, "", "at most 20 MHz");
    let mut fast = model(&out("GPIO4"), r#"["c","a"]"#, "").unwrap();
    fast.dt = 5e-5;
    assert!(generate(&fast).unwrap_err().contains("100 µs to 1 s"));
}

#[test]
fn the_fan_example_is_an_esp_idf_project() {
    let m = example("esp32_fan");
    let r = simulate(&m).unwrap();
    // the converter's steps of 3.1 V / 4095, times 100
    let counts = r.signals["view"][0] / 100.0 * 4095.0 / 3.1;
    assert!((counts - counts.round()).abs() < 1e-6, "{counts}");
    let code = generate(&m).unwrap();
    assert_eq!(code.keep, ["main/user.c"]);
    assert!(code.files.iter().all(|f| !f.0.starts_with("src/")), "everything in main/");
    assert!(file(&code, "CMakeLists.txt").contains("include($ENV{IDF_PATH}/tools/cmake/project.cmake)"));
    let component = file(&code, "main/CMakeLists.txt");
    assert!(component.contains(r#"SRCS "main.c" "board.c" "esp32_fan.c" "can.c""#), "{component}");
    let main = file(&code, "main/main.c");
    assert!(main.contains("void app_main(void)\n{") && main.contains("void model_tick(void)") && !main.contains("int main"));
    let config = file(&code, "sdkconfig.defaults");
    assert!(config.contains("CONFIG_ESP_TASK_WDT_TIMEOUT_S=1") && !config.contains("CONSOLE_NONE"), "{config}");
    assert!(file(&code, "main/can.c").contains("TWAI_TIMING_CONFIG_500KBITS()"));
    let info = numera_sim::firmware::boards().into_iter().find(|b| b.id == "esp32_devkitc").unwrap();
    assert!(info.pins.iter().any(|p| p.0 == "GPIO34" && p.1 == ["digital", "encoder", "analog"]));
}

/// A step as the step task makes it: the timer's alarm wakes it.
const TICK: &str = "#define TICK() do { fake_alarm(); (void)ulTaskNotifyTake(pdTRUE, portMAX_DELAY); model_tick(); } while (0)";

/// Build the program for this computer with the ESP-IDF stand-ins and run `body` as main.
fn on_fake_esp(model: &Model, tag: &str, body: &str) -> Option<String> {
    let cc = host_cc()?;
    let d = temp(tag);
    generate(model).unwrap().write_to(&d).unwrap();
    let fakes = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/esp_fake");
    std::fs::write(d.join("test.c"), format!("#include <stdio.h>\n#include \"esp_idf.h\"\n#include \"board.h\"\n#include \"{0}.h\"\n{TICK}\nint main(void)\n{{\n{body}\n    return 0;\n}}\n", numera_sim::codegen::c_name(model))).unwrap();
    let mut cmd = Command::new(cc);
    cmd.args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O1", "-I"]).arg(&fakes).arg("-I").arg(d.join("main"));
    for f in std::fs::read_dir(d.join("main")).unwrap() {
        let p = f.unwrap().path();
        if p.extension().is_some_and(|e| e == "c") {
            cmd.arg(p);
        }
    }
    run(cmd.arg(fakes.join("fake.c")).arg(d.join("test.c")).arg("-o").arg(d.join("fw")).arg("-lm"));
    let out = run(&mut Command::new(d.join("fw")));
    std::fs::remove_dir_all(d).unwrap();
    Some(out)
}

#[test]
fn the_fan_runs_on_the_drivers() {
    let body = r#"
    int k;
    const uint8_t thirty[1] = { 30u };
    board_init(); esp32_fan_init(); board_start();
    fake_adc = 1241;                                   /* 1.000 V: 100 degrees */
    TICK();
    printf("alarm %d\n", fake_pins[2]);
    fake_can_arrive(0x200u, 0u, 1u, thirty);
    fake_adc = 409;                                    /* 0.329 V */
    for (k = 0; k < 10; ++k) TICK();
    printf("alarm %d overruns %u\n", fake_pins[2], (unsigned)overruns);
    fake_alarm(); (void)ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
    fake_alarm(); model_tick();                        /* the next alarm comes during the step */
    printf("overruns %u\n", (unsigned)overruns);"#;
    let Some(out) = on_fake_esp(&example("esp32_fan"), "fan", body) else { return };
    let lines: Vec<&str> = out.lines().collect();
    let at = |prefix: &str| lines.iter().position(|l| l.starts_with(prefix)).unwrap_or_else(|| panic!("no {prefix} in\n{out}"));
    // the alarm output starts at its safe value 0, as an output
    assert_eq!(lines[at("pin 2 output")], "pin 2 output 0");
    // 25 kHz from 80 MHz: 11 bits
    assert_eq!(lines[at("ledc timer")], "ledc timer 0 25000 Hz 11 bits");
    assert_eq!(lines[at("ledc channel")], "ledc channel 0 timer 0 pin 25 inverted 0");
    assert_eq!(lines[at("adc channel")], "adc channel 6 atten 3 bits 12");
    assert_eq!(lines[at("twai")], "twai tx 5 rx 4 mode 0 500000 bit/s queue 32 all 1");
    assert_eq!(lines[at("task")], "task model 8192 bytes priority 24 core 1");
    assert_eq!(lines[at("alarm every")], "alarm every 10000 reload 1");
    // no set point yet: the start value 35 and a time-out; 100 degrees: full speed
    let tick = at("alarm 1");
    assert_eq!(lines[tick - 2], "duty 0 2048", "{out}");
    assert_eq!(lines[tick - 1], "can 201 flags 0: E8 03", "100.0 every 0.1 s");
    // 32.9 degrees, 30 wanted: 0.29 of 2048
    let late = at("alarm 0 overruns 0");
    assert_eq!(lines[late - 2], "duty 0 594");
    assert_eq!(lines.iter().filter(|l| l.starts_with("can 201 flags 0: 49 01")).count(), 1, "{out}");
    assert_eq!(lines.last().unwrap(), &"overruns 1");
}

#[test]
fn the_esp32_counts_talks_serial_and_buses() {
    let m = model(
        r#"{"id":"e","type":"encoder","pin":"GPIO32","pin_b":"GPIO33","counts":400,"pull":"up"},{"id":"a","type":"outport"},
        {"id":"r","type":"serial_receive","signals":[{"name":"x"},{"name":"y"}]},{"id":"x","type":"outport"},
        {"id":"adc","type":"i2c_read","address":72,"register":0,"setup":[[1,66,227]],"status":true,"timeout":0.004,
            "signals":[{"name":"volts","start":7,"length":16,"order":"big","signed":true,"scale":0.000125}]},
        {"id":"o","type":"outport"},{"id":"late","type":"outport"},
        {"id":"mcp","type":"spi_read","cs":"GPIO5","mode":3,"frequency":1000000,"command":[1,128,0],"signals":[{"name":"v","start":9,"length":10,"order":"big"}]},
        {"id":"os","type":"outport"}"#,
        r#"["e:1","a"],["r:2","x"],["adc:1","o"],["adc:3","late"],["mcp","os"]"#,
        r#","serial_pins":"GPIO16/GPIO17","i2c_speed":400000"#,
    )
    .unwrap();
    let body = r#"
    void devices_init(void);
    extern volatile uint32_t bus_errors;
    board_init(); devices_init(); m_init(); board_start();
    fake_count[0] = 10;
    fake_uart_in = "junk\n1.5, -2\n";
    model_tick();
    printf("%.6f %g %.4f %g %g\n", (double)m_U.e__angle, (double)m_U.r__y, (double)m_U.adc__volts, (double)m_Y.late, (double)m_U.mcp__v);
    fake_i2c_device = 0x49u;
    model_tick(); model_tick(); model_tick(); model_tick();
    printf("late %g errors %u\n", (double)m_Y.late, (unsigned)bus_errors);"#;
    let Some(out) = on_fake_esp(&m, "buses", body) else { return };
    let lines: Vec<&str> = out.lines().collect();
    let has = |l: &str| assert!(lines.contains(&l), "no `{l}` in\n{out}");
    has("pcnt -30000..30000 accumulate 1");
    has("pcnt channel edge 32 level 33");
    has("pin 32 pull up");
    has("uart 2");
    has("uart tx 17 rx 16");
    has("i2c scl 22 sda 21 pull-up 1");
    has("i2c device 48 400000 bit/s");
    has("i2c 48 w 01 42 E3");
    has("spi host 2 sck 18 miso 19 mosi 23 dma 0");
    has("spi device cs 5 mode 3 1000000 Hz");
    has("i2c 48 w 00 | r 2");
    has("spi cs 5: 01 80 00");
    let q = std::f64::consts::TAU / 400.0;
    has(&format!("{:.6} -2 2.0000 0 666", 10.0 * q));
    assert_eq!(lines.last().unwrap(), &"late 1 errors 4");
}

#[test]
fn the_esp32_obeys_live_tuning_on_the_usb_port() {
    let m = parse_model(
        r#"{"name":"pi","dt":0.002,"t_end":1,"target":{"board":"esp32_devkitc","tuning":true},"blocks":[
        {"id":"c","type":"constant","value":0.5},{"id":"a","type":"pwm_out","pin":"GPIO4","frequency":1000}],"connections":[["c","a"]]}"#,
    )
    .unwrap();
    let code = generate(&m).unwrap();
    assert!(file(&code, "sdkconfig.defaults").contains("CONFIG_ESP_CONSOLE_NONE=y"), "UART0 is the program's");
    let v = TuningInfo::new(&m).unwrap().version;
    let text: String = tuning::frame(&format!("w{v:08X}0000{:016X}", 0.8f64.to_bits())).replace('\n', "\\n");
    let body = format!(
        r#"
    board_init(); pi_init(); board_start();
    model_tick();
    fake_uart_in = "{text}";
    model_tick();
    printf("\n%g\n", (double)pi_P.c__value);"#
    );
    let Some(out) = on_fake_esp(&m, "tuning", &body) else { return };
    let got: Vec<&str> = out.lines().filter_map(tuning::unframe).collect();
    assert_eq!(got, [format!("p0000{:016X}", 0.8f64.to_bits())], "{out}");
    // 1 kHz: 16 bits would need 65 MHz, so 14
    assert!(out.contains("duty 0 13107\n"), "{out}");
    assert_eq!(out.lines().last().unwrap(), "0.8");
}

/// With ESP-IDF (`idf.py` in the path, as in Espressif's container): the projects build.
#[test]
fn esp32_projects_build() {
    if Command::new("idf.py").arg("--version").output().is_err() {
        assert!(std::env::var_os("NUMERA_REQUIRE_IDF").is_none(), "idf.py is missing");
        eprintln!("no ESP-IDF; skipping the build for the board");
        return;
    }
    let mut single = example("esp32_fan");
    single.name = "single".into();
    single.target.as_mut().unwrap().precision = numera_sim::model::Precision::Single;
    let buses = model(
        r#"{"id":"e","type":"encoder","pin":"GPIO32","pin_b":"GPIO33"},{"id":"a","type":"outport"},
        {"id":"r","type":"serial_receive","signals":[{"name":"x"}]},{"id":"x","type":"outport"},
        {"id":"adc","type":"i2c_read","address":72,"register":0,"signals":[{"name":"v","start":7,"length":16,"order":"big"}]},{"id":"o","type":"outport"},
        {"id":"d","type":"spi_write","cs":"GPIO5","command":[48,0],"signals":[{"name":"v","start":3,"length":12,"order":"big"}]}"#,
        r#"["e","a"],["r","x"],["adc","o"],["c","d"]"#,
        r#","serial_pins":"GPIO16/GPIO17""#,
    )
    .unwrap();
    let tuned = parse_model(
        r#"{"name":"tuned","dt":0.002,"t_end":1,"target":{"board":"esp32_devkitc","tuning":true},"blocks":[
        {"id":"c","type":"constant","value":0.5},{"id":"a","type":"pwm_out","pin":"GPIO4","frequency":1000}],"connections":[["c","a"]]}"#,
    )
    .unwrap();
    for (tag, m) in [("fan", example("esp32_fan")), ("single", single), ("buses", buses), ("tuned", tuned)] {
        let d = temp(&format!("idf_{tag}"));
        generate(&m).unwrap().write_to(&d).unwrap();
        run(Command::new("idf.py").arg("-C").arg(&d).arg("build"));
        assert!(d.join(format!("build/{}.bin", m.name)).exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}

#[test]
fn the_esp32_takes_the_index_at_the_next_step() {
    let m = model(
        r#"{"id":"e","type":"encoder","pin":"GPIO32","pin_b":"GPIO33","index":"GPIO25","index_mode":"first","counts":400,"pull":"up"},
        {"id":"a","type":"outport"},{"id":"h","type":"outport"}"#,
        r#"["e:1","a"],["e:3","h"]"#,
        "",
    )
    .unwrap();
    let body = r#"
    board_init(); m_init(); board_start();
    fake_count[0] = 10;
    model_tick();
    printf("%.6f %g\n", (double)m_U.e__angle, (double)m_U.e__homed);
    fake_count[0] = 25; fake_gpio_interrupt(25);      /* the index at 25 */
    fake_count[0] = 30;
    model_tick();                                      /* taken where the count is at the step: 30 */
    printf("%.6f %g\n", (double)m_U.e__angle, (double)m_U.e__homed);
    fake_count[0] = 425; fake_gpio_interrupt(25);     /* the next one: no longer 0 there */
    model_tick();
    printf("%.6f\n", (double)m_U.e__angle);"#;
    let Some(out) = on_fake_esp(&m, "index", body) else { return };
    let lines: Vec<&str> = out.lines().collect();
    let has = |l: &str| assert!(lines.contains(&l), "no `{l}` in\n{out}");
    has("pin 25 pull up");
    has("pin 25 interrupt 1");
    has("isr service 0");
    let q = std::f64::consts::TAU / 400.0;
    let n = lines.len();
    assert_eq!(&lines[n - 3..], [format!("{:.6} 0", 10.0 * q), format!("{:.6} 1", 0.0), format!("{:.6}", 395.0 * q)]);
    // the interrupt does not read the pulse counter (ESP-IDF may not allow it there)
    assert!(!out.contains("pcnt read in an interrupt"), "{out}");
}

#[test]
fn the_esp32_builds_with_a_port_for_live_tuning() {
    let m = model(
        r#"{"id":"r","type":"serial_receive","signals":[{"name":"x"}]},{"id":"g","type":"gain","k":2},{"id":"t","type":"serial_transmit","signals":[{"name":"y"}],"period":0.1}"#,
        r#"["r","g"],["g","t"]"#,
        r#","tuning":true,"serial_pins":"GPIO16/GPIO17","tuning_pins":"GPIO3/GPIO1""#,
    )
    .unwrap();
    let Some(out) = on_fake_esp(&m, "two_ports", "    board_init(); m_init(); board_start(); model_tick(); printf(\"ok\\n\");") else { return };
    assert!(out.contains("uart 2") && out.contains("uart 0") && out.ends_with("ok\n"), "{out}");
}
