//! Firmware projects: hardware blocks in simulation, planning of pins and timers, the generated
//! drivers against simulated chip registers, and a build with the Arm compiler if there is one
//! (always in CI, which sets NUMERA_REQUIRE_ARM).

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
    let d = std::env::temp_dir().join(format!("numera_fw_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// A model on a board with the given blocks, all unconnected sources fed by constants.
fn on_board(board: &str, blocks: &str, connections: &str) -> Result<numera_sim::GeneratedCode, String> {
    generate(&parse_model(&format!(
        r#"{{"name":"m","dt":0.001,"t_end":1,"target":{{"board":"{board}"}},"blocks":[
        {{"id":"c","type":"constant","value":0.5}},{blocks}],"connections":[{connections}]}}"#
    ))?)
}

#[test]
fn the_motor_example_settles_in_simulation() {
    let r = simulate(&example("motor_drive")).unwrap();
    let v = *r.signals["view"].last().unwrap();
    assert!((v - 60.0).abs() < 0.5, "{v}");
    assert!(r.signals.contains_key("report__duty") && r.signals.contains_key("bridge"));
}

#[test]
fn a_simulated_analog_input_is_the_pin_voltage() {
    let m = parse_model(
        r#"{"name":"a","dt":0.1,"t_end":1,"blocks":[{"id":"u","type":"constant","value":2.5},
        {"id":"t","type":"analog_in","pin":"PA0","scale":100,"offset":-50,"sim_input":true},{"id":"y","type":"outport"}],
        "connections":[["u","t"],["t","y"]]}"#,
    )
    .unwrap();
    assert!((simulate(&m).unwrap().signals["y"][0] - 200.0).abs() < 1e-9);
}

#[test]
fn the_plant_is_not_in_the_firmware() {
    let code = generate(&example("motor_drive")).unwrap();
    let c = file(&code, "src/motor_drive.c");
    assert!(c.contains("control (pid)") && !c.contains("motor (") && !c.contains("tacho"), "{c}");
    assert_eq!(code.keep, ["src/user.c"]);
}

#[test]
fn own_code_is_not_overwritten() {
    let code = generate(&example("blink")).unwrap();
    let d = temp("keep");
    code.write_to(&d).unwrap();
    std::fs::write(d.join("src/user.c"), "mine").unwrap();
    std::fs::write(d.join("src/main.c"), "old").unwrap();
    code.write_to(&d).unwrap();
    assert_eq!(std::fs::read_to_string(d.join("src/user.c")).unwrap(), "mine");
    assert_ne!(std::fs::read_to_string(d.join("src/main.c")).unwrap(), "old");
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn clashes_are_reported() {
    let check = |blocks: &str, conn: &str, want: &str| {
        let e = on_board("nucleo_f446re", blocks, conn).unwrap_err();
        assert!(e.contains(want), "{e}");
    };
    let two = r#"["c","a"],["c","b"]"#;
    check(r#"{"id":"a","type":"digital_out","pin":"PA5"},{"id":"b","type":"pwm_out","pin":"PA5"}"#, two, "pin PA5 is used by both a and b");
    check(r#"{"id":"a","type":"digital_out","pin":"PB11"}"#, r#"["c","a"]"#, "PB11 is not available");
    check(r#"{"id":"a","type":"digital_out","pin":"PA13"}"#, r#"["c","a"]"#, "PA13 is not available");
    check(r#"{"id":"a","type":"digital_out","pin":"LED"}"#, r#"["c","a"]"#, "not a pin name");
    check(r#"{"id":"a","type":"pwm_out","pin":"PC0"}"#, r#"["c","a"]"#, "no timer output");
    check(
        r#"{"id":"a","type":"pwm_out","pin":"PA8","frequency":1000},{"id":"b","type":"pwm_out","pin":"PA9","frequency":2000}"#,
        two,
        "do not fit on the timers",
    );
    check(r#"{"id":"i","type":"analog_in","pin":"PB5"},{"id":"a","type":"digital_out","pin":"PA5"}"#, r#"["i","a"]"#, "cannot measure");
    check(
        r#"{"id":"a","type":"can_transmit","message":1,"signals":[{"name":"x","start":0,"length":8}]},{"id":"b","type":"digital_out","pin":"PB8"}"#,
        two,
        "pin PB8 is used by both",
    );
    check(r#"{"id":"a","type":"can_transmit","message":1,"period":0.0015,"signals":[{"name":"x","start":0,"length":8}]}"#, r#"["c","a"]"#, "whole number of steps");
    check(
        r#"{"id":"a","type":"can_transmit","message":1,"signals":[{"name":"x","start":0,"length":8},{"name":"y","start":7,"length":8}]}"#,
        r#"["c","a"],["c","a:2"]"#,
        "overlap",
    );
    check(r#"{"id":"a","type":"can_transmit","message":2048,"signals":[{"name":"x","start":0,"length":8}]}"#, r#"["c","a"]"#, "extended");
    let encoder = |id: &str, a: &str, b: &str| format!(r#"{{"id":"{id}","type":"encoder","pin":"{a}","pin_b":"{b}"}},{{"id":"o{id}","type":"outport"}}"#);
    check(&encoder("e", "PA0", "PB5"), r#"["e","oe"]"#, "no timer counts an encoder on PA0 and PB5");
    check(&encoder("e", "PA0", "PA0"), r#"["e","oe"]"#, "used by both e and e");
    // PB6 and PB7 need timer 4, and so does PB8
    check(&(encoder("e", "PB6", "PB7") + r#",{"id":"a","type":"pwm_out","pin":"PB8"}"#), r#"["e","oe"],["c","a"]"#, "timer of its own");
    let send = |id: &str, more: &str| format!(r#"{{"id":"{id}","type":"serial_transmit","signals":[{{"name":"x"}}]{more}}}"#);
    check(&send("a", ""), r#"["c","a"],["c","a:2"]"#, "does not exist");
    check(&(send("a", "") + "," + &send("b", "")), two, "both send on the serial port");
    check(&(send("a", "") + r#",{"id":"b","type":"digital_out","pin":"PA2"}"#), two, "pin PA2 is used by both");
    check(r#"{"id":"a","type":"serial_transmit","signals":[{"name":"x"},{"name":"y"}]}"#, r#"["c","a"],["c","a:2"]"#, "at least 1.4 ms");
    // PA0 and PA1 can use timer 5 when PA5 needs timer 2
    on_board("nucleo_f446re", &(encoder("e", "PA1", "PA0") + r#",{"id":"a","type":"pwm_out","pin":"PA5"}"#), r#"["e","oe"],["c","a"]"#).unwrap();
    let e = on_board("arduino", r#"{"id":"a","type":"digital_out","pin":"PA5"}"#, r#"["c","a"]"#).unwrap_err();
    assert!(e.contains("unknown board") && e.contains("nucleo_f446re"), "{e}");
    // PA0 can use TIM2 or TIM5, so different frequencies on PA0 and PA1 fit
    on_board(
        "nucleo_f446re",
        r#"{"id":"a","type":"pwm_out","pin":"PA0","frequency":1000},{"id":"b","type":"pwm_out","pin":"PA1","frequency":2000}"#,
        two,
    )
    .unwrap();
}

/// A C compiler for this computer that takes GCC options.
fn host_cc() -> Option<&'static str> {
    ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok())
}

fn run(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{cmd:?}\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    // a Windows program writes \r\n
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

/// Simulated registers: enough of the chip's behaviour for the drivers.
const FAKE_H: &str = r#"
#include <stdint.h>
volatile uint32_t *fake_reg(uint32_t address);
#define REG(address) (*fake_reg(address))
"#;
const FAKE_C: &str = r#"
#include <stdio.h>
#include <string.h>
#include "board.h"
#include "MODEL.h"
void TIM6_DAC_IRQHandler(void);
void CAN1_RX0_IRQHandler(void);
void can_init(void);

static struct { uint32_t a; volatile uint32_t v; } regs[512];
static int n_regs;
static uint32_t last, adc_value = 2048u;
static int busy;
static void bus_settle(uint32_t a);
static volatile uint32_t *raw(uint32_t a)
{
    int i;
    for (i = 0; i < n_regs; ++i) if (regs[i].a == a) return &regs[i].v;
    regs[n_regs].a = a;
    return &regs[n_regs++].v;
}
/* Let the last write take effect. */
static void settle(void)
{
    uint32_t a = last;
    last = 0;
    bus_settle(a);
    if (a >= 0x40020000u && a < 0x40022000u && (a & 0x3FFu) == 0x18u) {  /* BSRR */
        volatile uint32_t *odr = raw(a - 4u), *bsrr = raw(a);
        *odr = (*odr & ~(*bsrr >> 16)) | (*bsrr & 0xFFFFu);
        *bsrr = 0;
    }
    if (a >= 0x40006580u && a < 0x400065B0u && (a & 0xFu) == 0u && (*raw(a) & 1u)) {  /* CAN TIR */
        printf("can %08X %u %08X %08X\n", (unsigned)(*raw(a) & ~1u), (unsigned)*raw(a + 4u), (unsigned)*raw(a + 8u), (unsigned)*raw(a + 12u));
        *raw(a) &= ~1u;
    }
}
/* A device on I2C1 at address 0x48 with 16-bit registers, and SPI2 that answers spi_reply. */
static int i2c_phase, i2c_count, i2c_reading;
static unsigned i2c_device = 0x48u, i2c_pointer;
static uint16_t i2c_regs[4] = { 16000u, 0u, 0x1234u, 0xABCDu };
static const uint8_t spi_reply[] = { 0x00u, 0x02u, 0x9Au };
static unsigned spi_at;
static uint8_t i2c_byte(void)
{
    const unsigned k = (unsigned)i2c_count++;
    const uint16_t r = i2c_regs[(i2c_pointer + k / 2u) & 3u];
    return (uint8_t)(k & 1u ? r : r >> 8);
}
static void bus_settle(uint32_t a)
{
    volatile uint32_t *sr1 = raw(0x40005414u);
    if (a == 0x40005400u) {                                             /* CR1 */
        uint32_t v = *raw(a);
        if (v & (1u << 8)) { *raw(a) &= ~(1u << 8); *sr1 |= 1u; if (i2c_phase) printf(" | "); i2c_phase = 1; i2c_reading = 0; }
        if (v & (1u << 9)) { *raw(a) &= ~(1u << 9); if (i2c_phase) printf("\n"); i2c_phase = 0; *sr1 &= ~0x84u; }
    }
    if (a == 0x40005410u && i2c_phase == 1) {                           /* address */
        const uint32_t b = *raw(a);
        *sr1 &= ~1u;
        printf("i2c %02X %c", (unsigned)(b >> 1), b & 1u ? 'r' : 'w');
        if ((b >> 1) != i2c_device) { *sr1 |= 1u << 10; printf(" no answer"); i2c_phase = 4; return; }
        *sr1 |= 2u;
        i2c_reading = (int)(b & 1u);
        i2c_phase = i2c_reading ? 3 : 2;
        i2c_count = 0;
    } else if (a == 0x40005410u && i2c_phase == 2) {                    /* a byte to the device */
        const uint8_t b = (uint8_t)*raw(a);
        printf(" %02X", b);
        if (i2c_count == 0) i2c_pointer = b;
        else if (i2c_count & 1) i2c_regs[(i2c_pointer + (unsigned)(i2c_count - 1) / 2u) & 3u] = (uint16_t)(b << 8);
        else i2c_regs[(i2c_pointer + (unsigned)(i2c_count - 1) / 2u) & 3u] |= b;
        ++i2c_count;
        *sr1 |= 0x84u;
    } else if (a == 0x40005410u && i2c_reading) {                       /* the byte was read: the next one */
        *raw(a) = i2c_byte();
    }
    if (a >= 0x40020000u && a < 0x40022000u && (a & 0x3FFu) == 0x18u && (*raw(a) & 0xFFFFu)) spi_at = 0;  /* a chip select goes high */
    if (a == 0x4000380Cu && *raw(a) <= 0xFFu) {                          /* SPI2 DR, written */
        printf("spi %02X cs %u\n", (unsigned)*raw(a), (unsigned)((*raw(0x40020414u) >> 12 & 1u) | (*raw(0x40020814u) & 1u)));
        *raw(a) = 0x100u | spi_reply[spi_at++ % 3u];
    }
}
volatile uint32_t *fake_reg(uint32_t a)
{
    if (!busy) {
        busy = 1;
        settle();
        if (a == 0x40005418u && (*raw(0x40005414u) & 2u)) {             /* SR2 clears ADDR */
            *raw(0x40005414u) &= ~2u;
            if (i2c_phase == 2) *raw(0x40005414u) |= 0x80u;
            if (i2c_phase == 3) { *raw(0x40005410u) = i2c_byte(); *raw(0x40005414u) |= 0x44u; }
        }
        if (a == 0x40003808u) *raw(a) = 3u;                             /* SPI ready */
        if (a == 0x4000380Cu && *raw(a) == 0u) *raw(a) = 0x100u;         /* nothing written yet */
        if (a == 0x40023800u) *raw(a) |= (1u << 17) | (1u << 25);               /* clocks ready */
        if (a == 0x40023808u) *raw(a) = (*raw(a) & ~0xCu) | ((*raw(a) & 3u) << 2);
        if (a == 0x40006404u) *raw(a) = 1u;                                     /* CAN configurable */
        if (a == 0x40006408u) *raw(a) = 7u << 26;                               /* mailboxes empty */
        if (a == 0x40012000u) *raw(a) |= 2u;                                    /* ADC done */
        if (a == 0x4001204Cu) *raw(a) = adc_value;
        last = a;
        busy = 0;
    }
    return raw(a);
}
uint32_t get(uint32_t a) { settle(); return *raw(a); }
static void step(int n) { while (n-- > 0) TIM6_DAC_IRQHandler(); settle(); }
"#;

/// Build the project's C for this computer with simulated registers and run `body` as main.
fn on_fake_chip(model: &Model, tag: &str, body: &str) -> Option<String> {
    let cc = host_cc()?;
    let code = generate(model).unwrap();
    let d = temp(tag);
    code.write_to(&d).unwrap();
    let name = numera_sim::codegen::c_name(model);
    std::fs::write(d.join("fake.h"), FAKE_H).unwrap();
    std::fs::write(d.join("fake.c"), format!("{}\nint main(void)\n{{\n{body}\n    return 0;\n}}\n", FAKE_C.replace("MODEL", &name))).unwrap();
    let mut cmd = Command::new(cc);
    cmd.args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O1", "-include"]).arg(d.join("fake.h")).arg("-I").arg(d.join("src"));
    cmd.arg("-Dmain=firmware_main").arg("-c").arg(d.join("src/main.c")).arg("-o").arg(d.join("main.o"));
    run(&mut cmd);
    let mut cmd = Command::new(cc);
    cmd.args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O1", "-include"]).arg(d.join("fake.h")).arg("-I").arg(d.join("src"));
    for f in ["board.c", "can.c", "serial.c", "tuning_serial.c", "tuning.c", "bus.c", "user.c", &format!("{name}.c")] {
        if d.join("src").join(f).exists() {
            cmd.arg(d.join("src").join(f));
        }
    }
    run(cmd.arg(d.join("main.o")).arg(d.join("fake.c")).arg("-o").arg(d.join("fw")).arg("-lm"));
    let out = run(&mut Command::new(d.join("fw")));
    std::fs::remove_dir_all(d).unwrap();
    Some(out)
}

#[test]
fn blink_drives_its_pins() {
    let body = r#"
    board_init(); blink_init(); board_start();
    printf("mode %08X\n", (unsigned)get(0x40020C00u));                  /* PD12, PD15 outputs */
    printf("tick %g\n", (get(0x40001028u) + 1.0) * (get(0x4000102Cu) + 1.0) / 84e6);
    step(1);  printf("%04X\n", (unsigned)get(0x40020C14u));             /* LED on */
    step(60); printf("%04X\n", (unsigned)get(0x40020C14u));             /* off after half a second */
    *raw(0x40020010u) = 1u;                                             /* press the button */
    step(1);  printf("%04X\n", (unsigned)get(0x40020C14u));
    board_safe_outputs(); printf("%04X\n", (unsigned)get(0x40020C14u));"#;
    let Some(out) = on_fake_chip(&example("blink"), "blink", body) else { return };
    assert_eq!(out, "mode 41000000\ntick 0.01\n1000\n0000\n8000\n0000\n");
}

#[test]
fn motor_drive_measures_controls_and_talks_can() {
    let body = r#"
    board_init(); motor_drive_init(); board_start();
    *raw(0x40020810u) = 1u << 13;                                        /* button not pressed */
    printf("pwm %g\n", 168e6 / (get(0x40010028u) + 1.0) / (get(0x4001002Cu) + 1.0));
    step(1);
    printf("duty %u led %u\n", (unsigned)get(0x40010034u), (unsigned)(get(0x40020014u) >> 5 & 1u));  /* no command yet */
    *raw(0x400065B0u) = 0x100u << 21;                                    /* command: 80.0 */
    *raw(0x400065B4u) = 2u; *raw(0x400065B8u) = 800u; *raw(0x4000640Cu) = 1u;
    CAN1_RX0_IRQHandler();
    *raw(0x4000640Cu) = 0u;
    step(1);
    printf("in %g %g %g\n", (double)motor_drive_U.command__speed, (double)motor_drive_U.command__timed_out, (double)motor_drive_U.speed);
    printf("duty %u led %u\n", (unsigned)get(0x40010034u), (unsigned)(get(0x40020014u) >> 5 & 1u));
    step(498); printf("late %g\n", (double)motor_drive_U.command__timed_out);
    step(2);   printf("late %g\n", (double)motor_drive_U.command__timed_out);
    printf("btr %08X filter %08X\n", (unsigned)get(0x4000641Cu), (unsigned)get(0x40006640u));"#;
    let Some(out) = on_fake_chip(&example("motor_drive"), "motor", body) else { return };
    let lines: Vec<&str> = out.lines().filter(|l| !l.starts_with("can")).collect();
    assert_eq!(lines[0], "pwm 20000");
    assert_eq!(lines[1], "duty 0 led 0");
    let volts = 2048.0 * 3.3 / 4095.0 * 40.0;
    assert_eq!(lines[2], format!("in 80 0 {:.4}", volts));
    // error 13.98 * kp 0.02 = 0.28 of the 8400 timer counts
    let duty: f64 = lines[3].split(' ').nth(1).unwrap().parse().unwrap();
    assert!((duty / 8400.0 - 0.02 * (80.0 - volts)).abs() < 0.02, "{out}");
    assert!(lines[3].ends_with("led 1"));
    assert_eq!(&lines[4..6], ["late 0", "late 1"]);
    // 500 kbit/s from 42 MHz: 84 = 6 * 14 clocks; message 0x100 in the filter
    assert_eq!(lines[6], "btr 011A0005 filter 20000000");
    // every 10 ms of 502 steps: 0x101, 3 bytes, speed 66.0 = 660
    let sent: Vec<&str> = out.lines().filter(|l| l.starts_with("can")).collect();
    assert_eq!(sent.len(), 51);
    assert!(sent[0].starts_with("can 20200000 3 00000294"), "{}", sent[0]);
}

#[test]
fn the_servo_example_settles_in_whole_counts() {
    let r = simulate(&example("servo")).unwrap();
    assert!((r.signals["view"].last().unwrap() - 1.5).abs() < 0.01);
    let count = r.signals["report__angle"].last().unwrap() * 4096.0 / std::f64::consts::TAU;
    assert!((count - count.round()).abs() < 1e-6, "{count}");
}

#[test]
fn servo_counts_its_encoder_and_talks_serial() {
    let body = r#"
    const char *text = "1,2\n 1.5\r\n9";
    void serial_interrupt(void);
    int k;
    board_init(); servo_init(); board_start();
    printf("baud %g slave %u\n", 42e6 / get(0x40004408u), (unsigned)get(0x40000008u));
    step(1);
    *raw(0x40004400u) = 0x20u;                                           /* characters arrive */
    for (; *text; ++text) { *raw(0x40004404u) = (uint8_t)*text; serial_interrupt(); }
    *raw(0x40000024u) = 100u;                                            /* forward */
    step(1); printf("%g %.6f %.4f\n", (double)servo_U.command__angle, (double)servo_U.encoder__angle, (double)servo_U.encoder__speed);
    *raw(0x40000024u) = 65436u;                                          /* back, past 0 */
    step(1); printf("%g %.6f\n", (double)servo_U.command__angle, (double)servo_U.encoder__angle);
    for (k = 0; k < 600; ++k) { *raw(0x40004404u) = '7'; serial_interrupt(); }   /* too much at once */
    *raw(0x40004404u) = '\n'; serial_interrupt();
    step(1); printf("%g\n", (double)servo_U.command__angle);              /* not used */
    *raw(0x40004404u) = '\n'; serial_interrupt();
    *raw(0x40004404u) = '2'; serial_interrupt();
    *raw(0x40004400u) = 0x22u; *raw(0x40004404u) = '0'; serial_interrupt();      /* a disturbed character */
    *raw(0x40004400u) = 0x20u; *raw(0x40004404u) = '\n'; serial_interrupt();
    step(1); printf("%g\n", (double)servo_U.command__angle);
    *raw(0x40004404u) = '\n'; serial_interrupt();
    *raw(0x40004404u) = '3'; serial_interrupt();
    *raw(0x40004404u) = '\n'; serial_interrupt();
    step(21); printf("%g\n", (double)servo_U.command__angle);
    *raw(0x40004400u) = 0x80u;                                           /* ready to send */
    while (get(0x4000440Cu) & 0x80u) { serial_interrupt(); putchar((int)get(0x40004404u)); }"#;
    let Some(out) = on_fake_chip(&example("servo"), "servo", body) else { return };
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "baud 115068 slave 3");
    let q = std::f64::consts::TAU / 4096.0;
    assert_eq!(lines[1], format!("1.5 {:.6} {:.4}", 100.0 * q, 100.0 * q / 0.002));
    assert_eq!(lines[2], format!("1.5 {:.6}", -100.0 * q));
    assert_eq!(&lines[3..6], ["1.5", "1.5", "3"]);
    // steps 1 and 26
    assert_eq!(lines[6], "0,0");
    assert_eq!(lines[7], "-0.1533981,1", "{out}");
    assert_eq!(lines.len(), 8);
}

#[test]
fn converters_talk_i2c_and_spi() {
    let body = r#"
    extern volatile uint32_t bus_errors;
    void devices_init(void);
    board_init(); devices_init(); converters_init(); board_start();
    printf("ccr %X trise %u mode %08X\n", (unsigned)get(0x4000541Cu), (unsigned)get(0x40005420u), (unsigned)get(0x40020400u));
    step(1);
    printf("in %.4f out %g errors %u\n", (double)converters_U.adc__volts, (double)converters_Y.dac__volts, (unsigned)bus_errors);
    i2c_device = 0x49u;                                                  /* the converter is gone */
    step(49); printf("fault %u\n", (unsigned)(get(0x40020014u) >> 5 & 1u));
    step(1);  printf("fault %u errors %u in %.4f\n", (unsigned)(get(0x40020014u) >> 5 & 1u), (unsigned)bus_errors, (double)converters_U.adc__volts);
    i2c_device = 0x48u;
    step(1);  printf("fault %u\n", (unsigned)(get(0x40020014u) >> 5 & 1u));"#;
    let Some(out) = on_fake_chip(&example("converters"), "converters", body) else { return };
    let lines: Vec<&str> = out.lines().filter(|l| !l.starts_with("i2c 48 w no answer")).collect();
    // 400 kbit/s from 42 MHz; PB8, PB9 alternate, PB12 output, PB13-15 alternate
    assert_eq!(lines[0], "i2c 48 w 01 42 E3", "{out}");
    assert_eq!(lines[1], "ccr 8023 trise 13 mode A90A0000");
    assert_eq!(lines[2], "i2c 48 w 00 | i2c 48 r");
    // 1.0 V on the 12-bit converter: 1241 = 0x4D9 behind the bits 0011
    assert_eq!(&lines[3..5], ["spi 34 cs 0", "spi D9 cs 0"]);
    assert_eq!(lines[5], "in 2.0000 out 1 errors 0");
    assert_eq!(lines.iter().filter(|l| l.starts_with("fault")).copied().collect::<Vec<_>>(), ["fault 0", "fault 1 errors 50 in 2.0000", "fault 0"]);
}

#[test]
fn i2c_reads_of_every_length_and_an_spi_read() {
    let read = |id: &str, n: u32, len: u32| format!(
        r#"{{"id":"{id}","type":"i2c_read","address":72,"register":2,"bytes":{n},"signals":[{{"name":"x","start":7,"length":{len},"order":"big"}}]}},{{"id":"o{id}","type":"outport"}}"#
    );
    let model = format!(
        r#"{{"name":"m","dt":0.005,"t_end":1,"target":{{"board":"nucleo_f446re","i2c_speed":100000}},"blocks":[{},{},{},{},
        {{"id":"s","type":"spi_read","cs":"PC0","mode":3,"frequency":2000000,"command":[1,128,0],"signals":[{{"name":"v","start":9,"length":10,"order":"big"}}]}},{{"id":"os","type":"outport"}}],
        "connections":[["r1","or1"],["r2","or2"],["r3","or3"],["r4","or4"],["s","os"]]}}"#,
        read("r1", 1, 8), read("r2", 2, 16), read("r3", 3, 24), read("r4", 4, 32)
    );
    let body = r#"
    board_init(); m_init(); board_start();
    step(1);
    printf("%.0f %.0f %.0f %.0f %.0f\n", (double)m_U.r1__x, (double)m_U.r2__x, (double)m_U.r3__x, (double)m_U.r4__x, (double)m_U.s__v);
    printf("ccr %u cr1 %04X\n", (unsigned)get(0x4000541Cu), (unsigned)get(0x40003800u));"#;
    let Some(out) = on_fake_chip(&parse_model(&model).unwrap(), "i2c_lengths", body) else { return };
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.iter().filter(|l| *l == &"i2c 48 w 02 | i2c 48 r").count(), 4, "{out}");
    assert_eq!(lines.iter().filter(|l| l.starts_with("spi")).copied().collect::<Vec<_>>(), ["spi 01 cs 0", "spi 80 cs 0", "spi 00 cs 0"]);
    assert_eq!(lines[lines.len() - 2], format!("18 4660 {} {} 666", 0x1234AB, 0x1234ABCDu32));
    // 100 kbit/s; SPI2 at 42 MHz / 32 = 1.3 MHz, mode 3, master, software chip select
    assert_eq!(lines[lines.len() - 1], "ccr 210 cr1 0327");
}

#[test]
fn bus_blocks_are_checked() {
    let check = |board: &str, blocks: &str, conn: &str, want: &str| {
        let e = on_board(board, blocks, conn).err().unwrap_or_default();
        assert!(e.contains(want), "{blocks}: {e}");
    };
    let adc = r#"{"id":"a","type":"i2c_read","address":72,"register":0,"signals":[{"name":"v","start":7,"length":16,"order":"big"}]},{"id":"o","type":"outport"}"#;
    check("nucleo_f446re", &adc.replace("72", "200"), r#"["a","o"]"#, "an I²C address is 0x08 to 0x77");
    check(
        "nucleo_f446re",
        &format!(r#"{adc},{{"id":"t","type":"can_transmit","message":1,"signals":[{{"name":"x","start":0,"length":8}}]}}"#),
        r#"["a","o"],["c","t"]"#,
        "pin PB8 is used by both CAN and I²C",
    );
    check("nucleo_f446re", &adc.replace(r#""register":0"#, r#""register":0,"bytes":32"#), r#"["a","o"]"#, "transfers take about");
    let dac = |cs: &str| format!(r#"{{"id":"d","type":"spi_write","cs":"{cs}","command":[48,0],"signals":[{{"name":"v","start":3,"length":12,"order":"big"}}]}}"#);
    check("nucleo_f446re", &dac("PB13"), r#"["c","d"]"#, "pin PB13 is used by both SPI and d");
    check("raspberry_pi_4", &dac("GPIO17"), r#"["c","d"]"#, "the chip select is GPIO8 (CE0) or GPIO7 (CE1)");
    check("nucleo_f446re", &dac("PC0").replace("[48,0]", "[48,0,0,0]").replace(r#""cs""#, r#""bytes":2,"cs""#), r#"["c","d"]"#, "longer than the 2 byte(s)");
    check("nucleo_f446re", &dac("PC0").replace(r#""cs""#, r#""frequency":100000,"cs""#), r#"["c","d"]"#, "the slowest SPI clock");
    assert!(on_board("raspberry_pi_4", &dac("GPIO8"), r#"["c","d"]"#).is_ok());
}

/// A lamp whose brightness can be tuned; everything else in the model is fixed.
fn tuned(board: &str, pin: &str) -> Model {
    parse_model(&format!(
        r#"{{"name":"pi","dt":0.002,"t_end":1,"target":{{"board":"{board}","tuning":true}},"blocks":[
        {{"id":"c","type":"constant","value":0.5}},{{"id":"q","type":"quantizer","interval":0.25}},
        {{"id":"a","type":"pwm_out","pin":"{pin}","frequency":1000}},{{"id":"view","type":"scope"}}],"connections":[["c","q"],["q","a"],["c","view"]]}}"#
    ))
    .unwrap()
}

/// Lines to the board as a C string, and the intact lines that came back.
fn to_board(lines: &[String]) -> String {
    lines.iter().map(|l| tuning::frame(l).replace('\n', "\\n")).collect()
}
fn from_board(out: &str) -> Vec<&str> {
    out.lines().filter_map(tuning::unframe).collect()
}

#[test]
fn the_board_obeys_live_tuning() {
    let m = tuned("nucleo_f446re", "PA8");
    let info = TuningInfo::new(&m).unwrap();
    assert_eq!(info.parameters.iter().map(|p| p.name()).collect::<Vec<_>>(), ["c.value", "q.interval"]);
    assert_eq!(info.signals.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["c", "q", "a"]);
    assert_eq!(info.views, [("view".to_string(), vec![0]), ("outputs".to_string(), vec![2])]);
    let write = |version: u32, k: usize, x: f64| format!("w{version:08X}{k:04X}{:016X}", x.to_bits());
    let v = info.version;
    let text = to_board(&[
        "cBEEF".into(),
        "?".into(),
        "r0001".into(),
        write(v, 0, 0.8),
        write(v ^ 1, 0, 0.1),          // for another program
        write(v, 1, 0.0),              // a quantizer cannot work with 0
        write(v, 0, f64::NAN),
        write(v, 2, 1.0),              // no such parameter
        "s070000000200000001".into(),  // c and q, every 2 steps
        "s080000000100000009".into(),  // no such signal
    ]);
    let damaged = to_board(&[write(v, 0, 0.2)]).replace("*", "0*");
    let body = format!(
        r#"
    const char *text = "noise$w{text}{damaged}";
    void serial_interrupt(void);
    int k;
    board_init(); pi_init(); board_start();
    step(1);
    *raw(0x40004400u) = 0x20u;
    for (; *text; ++text) {{ *raw(0x40004404u) = (uint8_t)*text; serial_interrupt(); if (*text == '\n') step(1); }}
    step(3);
    *raw(0x40004400u) = 0x80u;
    for (k = 0; k < 600 && (get(0x4000440Cu) & 0x80u); ++k) {{ serial_interrupt(); putchar((int)get(0x40004404u)); }}
    printf("%g %g\n", (double)pi_P.c__value, (double)pi_P.q__interval);"#
    );
    let Some(out) = on_fake_chip(&m, "tuned", &body) else { return };
    let got = from_board(&out);
    let bits = |x: f64| format!("{:016X}", x.to_bits());
    let want = [
        format!("i{v:08X}00000001BEEF"),
        format!("i{v:08X}00000002BEEF"),
        format!("p0001{}", bits(0.25)),
        format!("p0000{}", bits(0.8)),
        format!("i{v:08X}00000005BEEF"),
        "e0001".into(),
        "e0000".into(),
        format!("i{v:08X}00000008BEEF"),
        "s07".into(),
    ];
    assert_eq!(got[..9], want, "{out}");
    let shown = |step: u32| format!("d{step:08X}{:08X}{:08X}", 0.8f32.to_bits(), 0.75f32.to_bits());
    assert_eq!(got[9..], [shown(9), shown(11), shown(13)], "{out}");
    assert_eq!(out.lines().last(), Some("0.8 0.25"));
}

/// The STM32 example with its controller in fixed point and live tuning: the integer code
/// against the same model in floating point, before and after a change of a gain.
#[test]
fn the_stm32_runs_a_tuned_fixed_point_controller() {
    let fixed = example("stm32_fixed");
    let r = simulate(&fixed).unwrap();
    let y = r.signals["view"].last().copied().unwrap();
    assert!((y - 1.2).abs() < 0.02, "the speed settles at its setpoint: {y}");
    let src = generate(&fixed).unwrap().files.into_iter().find(|(n, _)| n == "src/stm32_fixed.c").unwrap().1;
    assert!(src.contains("static int32_t control_fx_K[") && src.contains("void stm32_fixed_params_changed(void)") && src.contains("_BR["), "{src}");
    let mut float = fixed.clone();
    if let numera_sim::model::BlockKind::Subsystem { fixed_point, .. } = &mut float.blocks.iter_mut().find(|b| b.id == "control").unwrap().kind {
        *fixed_point = None;
    }
    let info = TuningInfo::new(&fixed).unwrap();
    // the same version as the program of the board, without a simulation
    assert_eq!(info.version, TuningInfo::new(&{ let mut m = fixed.clone(); m.t_end = 1.0; m }).unwrap().version);
    let kp = info.parameters.iter().position(|p| p.name() == "control/kp.k").unwrap();
    let write = format!("w{:08X}{kp:04X}{:016X}", info.version, 1.5f64.to_bits());
    let float_write = format!("w{:08X}{kp:04X}{:016X}", TuningInfo::new(&float).unwrap().version, 1.5f64.to_bits());
    // the setpoint is 0.6 V, then 1.2 V; the sensor reads 745 counts (0.6 V), then 1365 (1.1 V); then kp 1.5
    let body = |w: &str| {
        format!(
            r#"
    const char *text = "{}";
    void serial_interrupt(void);
    int k;
    board_init(); stm32_fixed_init(); board_start(); adc_value = 745u;
    for (k = 0; k < 8; ++k) {{ if (k == 5) adc_value = 1365u; step(100); printf("%u\n", (unsigned)get(0x40010034u)); }}
    *raw(0x40004400u) = 0x20u;
    for (; *text; ++text) {{ *raw(0x40004404u) = (uint8_t)*text; serial_interrupt(); }}
    *raw(0x40004400u) = 0u;
    for (k = 0; k < 4; ++k) {{ step(100); printf("%u\n", (unsigned)get(0x40010034u)); }}"#,
            to_board(&[w.to_string()])
        )
    };
    let Some(a) = on_fake_chip(&fixed, "stm32_fixed", &body(&write)) else { return };
    let b = on_fake_chip(&float, "stm32_float", &body(&float_write)).unwrap();
    let counts = |s: &str| s.lines().filter_map(|l| l.parse::<f64>().ok()).collect::<Vec<_>>();
    let (a, b) = (counts(&a), counts(&b));
    assert_eq!((a.len(), b.len()), (12, 12), "{a:?} {b:?}");
    // the gain changes the duty
    assert!((b[11] - b[7]).abs() > 100.0, "{b:?}");
    for (x, y) in a.iter().zip(&b) {
        // the duty in Q1.14 against the float duty: a few steps of 2^-14 of 8400 counts
        assert!((x - y).abs() <= 8400.0 * 4.0 / 16384.0 + 1.0, "fixed {a:?} float {b:?}");
    }
}

#[test]
fn live_tuning_belongs_to_one_version_of_a_model() {
    let m = tuned("nucleo_f446re", "PA8");
    let version = |m: &Model| TuningInfo::new(m).unwrap().version;
    let change = |f: &dyn Fn(&mut Model)| {
        let mut m = m.clone();
        f(&mut m);
        version(&m)
    };
    assert_eq!(version(&m), change(&|m| m.blocks[0].kind = numera_sim::BlockKind::Constant { value: 7.0.into() }));
    assert_ne!(version(&m), change(&|m| m.dt = 0.001));
    assert_ne!(version(&m), change(&|m| m.target.as_mut().unwrap().precision = numera_sim::model::Precision::Single));
    // the program contains the same number
    assert!(file(&generate(&m).unwrap(), "src/tuning.c").contains(&format!("#define VERSION 0x{:08X}u", version(&m))));
    // without live tuning nothing of it is in the program
    let mut off = m.clone();
    off.target.as_mut().unwrap().tuning = false;
    let code = generate(&off).unwrap();
    assert!(code.files.iter().all(|(n, c)| !n.contains("tuning") && !c.contains("pi_P") && !c.contains("tuning")));
    // the serial blocks and live tuning cannot share a port
    let mut both = example("servo");
    both.target.as_mut().unwrap().tuning = true;
    let e = generate(&both).unwrap_err();
    assert!(e.contains("the serial blocks and live tuning need a serial port each, but both would use PA3/PA2") && e.contains("(PA10/PA9 or PC11/PC10)"), "{e}");
}

/// The servo example (serial blocks) with live tuning on its own port.
fn servo_tuned(blocks: &str, tuning: &str) -> Model {
    let mut m = example("servo");
    let t = m.target.as_mut().unwrap();
    t.tuning = true;
    t.serial_pins = Some(blocks.into());
    t.tuning_pins = Some(tuning.into());
    t.tuning_baud = Some(921_600);
    m
}

#[test]
fn serial_blocks_and_live_tuning_get_a_port_each() {
    let m = servo_tuned("PA10/PA9", "PA3/PA2");
    let code = generate(&m).unwrap();
    let tuning = file(&code, "src/tuning.c");
    assert!(tuning.contains("#include \"tuning_serial.h\"") && tuning.contains("tuning_serial_read()") && !tuning.contains(" serial_read()"));
    assert!(file(&code, "src/tuning_serial.c").contains("void tuning_serial_interrupt(void)"));
    assert!(file(&code, "src/tuning_serial.c").contains("921600 bit/s"));
    assert!(file(&code, "src/serial.c").contains("void serial_interrupt(void)"));
    let startup = file(&code, "src/startup.c");
    assert!(startup.contains("[16 + 37] = serial_interrupt") && startup.contains("[16 + 38] = tuning_serial_interrupt"), "{startup}");
    assert!(file(&code, "CMakeLists.txt").contains("src/tuning_serial.c"));
    let readme = file(&code, "README.md");
    assert!(readme.contains("Live tuning's serial port (USART2) runs at 921600 bit/s") && readme.contains("The serial port (USART1) runs at 115200"), "{readme}");
    assert_eq!(TuningInfo::new(&m).unwrap().baud, 921_600);
    // it builds and runs: the blocks read their lines on USART1, live tuning answers on USART2
    let body = format!(
        r#"
    const char *text = "\n1.25\n", *tune = "{}";
    void serial_interrupt(void);
    void tuning_serial_interrupt(void);
    int k;
    board_init(); servo_init(); board_start();
    printf("usart1 %u usart2 %u\n", (unsigned)(get(0x4001100Cu) & 0x2000u), (unsigned)(get(0x4000440Cu) & 0x2000u));
    *raw(0x40011000u) = 0x20u;
    for (; *text; ++text) {{ *raw(0x40011004u) = (uint8_t)*text; serial_interrupt(); }}
    *raw(0x40011000u) = 0u;
    *raw(0x40004400u) = 0x20u;
    for (; *tune; ++tune) {{ *raw(0x40004404u) = (uint8_t)*tune; tuning_serial_interrupt(); }}
    step(1); printf("%g\n", (double)servo_U.command__angle);
    *raw(0x40004400u) = 0x80u;
    for (k = 0; k < 600 && (get(0x4000440Cu) & 0x80u); ++k) {{ tuning_serial_interrupt(); putchar((int)get(0x40004404u)); }}
    putchar('\n');"#,
        to_board(&["cBEEF".into()])
    );
    let Some(out) = on_fake_chip(&m, "two_ports", &body) else { return };
    assert!(out.starts_with("usart1 8192 usart2 8192\n1.25\n"), "{out}");
    let v = TuningInfo::new(&m).unwrap().version;
    let answer = from_board(&out).first().copied().unwrap_or_default();
    assert!(answer.starts_with(&format!("i{v:08X}")) && answer.ends_with("BEEF"), "{out}");
    // two ports on one USART, or on the same pins, are refused
    let e = generate(&servo_tuned("PA3/PA2", "PD6/PD5")).unwrap_err();
    assert!(e.contains("not possible on the Nucleo-F446RE") || e.contains("both use USART2"), "{e}");
    let mut m = parse_model(PI_SERIAL).unwrap();
    m.target.as_mut().unwrap().tuning = true;
    let code = generate(&m).unwrap();
    let main = file(&code, "src/main.c");
    assert!(main.contains("--tuning DEVICE") && main.contains("tuning_serial_init(tuning)") && main.contains("strcmp(serial, tuning) == 0"), "{main}");
    for board in ["raspberry_pi_pico", "esp32_devkitc"] {
        let (blocks, tuning) = if board == "esp32_devkitc" { ("GPIO16/GPIO17", "GPIO3/GPIO1") } else { ("GP5/GP4", "GP1/GP0") };
        let m = parse_model(&format!(
            r#"{{"name":"m","dt":0.01,"t_end":1,"target":{{"board":"{board}","tuning":true,"serial_pins":"{blocks}","tuning_pins":"{tuning}"}},"blocks":[
            {{"id":"r","type":"serial_receive","signals":[{{"name":"x"}}]}},{{"id":"g","type":"gain","k":2}},{{"id":"t","type":"serial_transmit","signals":[{{"name":"y"}}],"period":0.1}}],
            "connections":[["r","g"],["g","t"]]}}"#
        ))
        .unwrap();
        let code = generate(&m).unwrap();
        let dir = if board == "esp32_devkitc" { "main" } else { "src" };
        assert!(file(&code, &format!("{dir}/tuning.c")).contains("tuning_serial_read()"), "{board}");
        assert!(file(&code, &format!("{dir}/tuning_serial.c")).contains("tuning_serial_write"), "{board}");
        let same = generate(&parse_model(&serde_json::to_string(&m).unwrap().replace(tuning, blocks)).unwrap()).unwrap_err();
        assert!(same.contains("need a serial port each"), "{board}: {same}");
    }
}

#[cfg(unix)]
#[test]
fn the_pi_obeys_live_tuning() {
    let m = tuned("raspberry_pi_4", "GPIO18");
    let v = TuningInfo::new(&m).unwrap().version;
    let text = to_board(&[format!("w{v:08X}0000{:016X}", 0.8f64.to_bits())]);
    let user = r#"#include "user.h"
#include <signal.h>
#include <stdio.h>
#include <unistd.h>
extern int fake_wire;
extern char fake_duty[32];
void user_init(void) { }
void user_before_step(void) { }
void user_after_step(void) { }
void user_idle(void)
{
    static const char text[] = "TEXT";
    printf("duty %s\n", fake_duty);
    if (steps == 1u && write(fake_wire, text, sizeof text - 1) < 0) raise(SIGABRT);
    if (steps == 2u) {
        char sent[100];
        const ssize_t n = read(fake_wire, sent, sizeof sent);
        printf("%.*s", (int)n, sent);
        raise(SIGTERM);
    }
}
"#
    .replace("TEXT", &text);
    let Some(d) = on_fake_pi(&serde_json::to_string(&m).unwrap(), "pitune", &user) else { return };
    let out = run(&mut Command::new(d.join("pi")));
    assert!(out.starts_with("duty 500000\nduty 750000\n"), "{out}");
    assert_eq!(from_board(&out), [format!("p0000{:016X}", 0.8f64.to_bits())]);
    std::fs::remove_dir_all(d).unwrap();
}

/// The generated text conversion against the C library's.
#[test]
fn numbers_survive_the_serial_port() {
    let Some(cc) = host_cc() else { return };
    let code = generate(&example("servo")).unwrap();
    let main = file(&code, "src/main.c");
    let part = &main[main.find("\n/* Reads exactly n").unwrap()..main.find("static uint32_t report_wait").unwrap()];
    let d = temp("numbers");
    std::fs::create_dir_all(&d).unwrap();
    let c = r#"#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
static int serial_read(void) { return -1; }
PART
int main(void)
{
    static const char *good[] = { "0", "-0.5", "+3.", ".25", "1e3", "1.5E-3", "123456.789", "  7 ", "1e-400" };
    static const char *bad[] = { "", "-", ".", "1e", "1,2", "x", "1x", "nan", "1e999", "0x10", "1 2" };
    static const double exact[] = { 0.0, 1.0, -1.0, 0.1, 10.0, 999999.9, 9999999.0, 9999999.6, 1e7, 1e-5, 9.9999999e-6, 123.4567, 1e300, 1e-299, 2000.0 };
    double x[3];
    unsigned k, seed = 1;
    (void)serial_receive; (void)command_numbers; (void)encoder_count;
    for (k = 0; k < sizeof good / sizeof *good; ++k)
        if (!parse_numbers(good[k], x, 1) || fabs(x[0] - strtod(good[k], NULL)) > 1e-15 * fabs(x[0])) printf("good %s: %g\n", good[k], x[0]);
    for (k = 0; k < sizeof bad / sizeof *bad; ++k) if (parse_numbers(bad[k], x, 1)) printf("bad %s\n", bad[k]);
    if (!parse_numbers("1, 2;3", x, 3) || x[0] != 1 || x[1] != 2 || x[2] != 3) printf("three\n");
    for (k = 0; k < 200000u; ++k) {
        char s[32];
        double v;
        unsigned n;
        seed = seed * 1103515245u + 12345u;
        v = k < sizeof exact / sizeof *exact ? exact[k]
            : (seed & 64u ? -1.0 : 1.0) * (1.0 + (seed >> 8) / 16777216.0 * 9.0) * pow(10.0, (int)(k % 41u) - 20);
        n = put_number(s, v);
        s[n] = 0;
        if (n > 14u || !parse_numbers(s, x, 1) || fabs(x[0] - v) > 5.001e-7 * fabs(v)) { printf("%.17g: %s\n", v, s); return 1; }
    }
    for (k = 0; k < 3u; ++k) {
        static const double odd[] = { NAN, INFINITY, -INFINITY };
        char s[32];
        s[put_number(s, odd[k])] = 0;
        printf("%s ", s);
    }
    return 0;
}
"#;
    std::fs::write(d.join("n.c"), c.replace("PART", part)).unwrap();
    run(Command::new(cc).args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O1"]).arg(d.join("n.c")).arg("-o").arg(d.join("n")).arg("-lm"));
    assert_eq!(run(&mut Command::new(d.join("n"))), "nan inf -inf ");
    std::fs::remove_dir_all(d).unwrap();
}

/// What the generated C should put in a message: a straightforward bit-by-bit model.
fn reference_pack(data: &mut [u8; 8], start: u32, length: u32, big: bool, raw: u64) {
    for k in 0..length {
        let (bit, shift) = if big {
            // count from the most significant bit in network order
            let net = (start / 8) * 8 + (7 - start % 8) + k;
            ((net / 8) * 8 + (7 - net % 8), length - 1 - k)
        } else {
            (start + k, k)
        };
        if raw >> shift & 1 == 1 {
            data[(bit / 8) as usize] |= 1 << (bit % 8);
        }
    }
}

#[test]
fn can_signals_pack_like_a_dbc_file() {
    // start, length, big, signed, scale, offset, value, raw
    type Case = (u32, u32, bool, bool, f64, f64, f64, i64);
    let cases: &[Case] = &[
        (0, 8, false, false, 1.0, 0.0, 200.0, 200),
        (0, 8, false, false, 1.0, 0.0, 300.0, 255),
        (0, 8, false, false, 1.0, 0.0, -5.0, 0),
        (12, 12, false, true, 0.1, 0.0, -12.3, -123),
        (4, 10, false, true, 1.0, 0.0, -9999.0, -512),
        (7, 16, true, false, 0.25, -100.0, 25.0, 500),
        (19, 13, true, true, 0.5, 10.0, -40.0, -100),
        (0, 64, false, true, 1.0, 0.0, -2.0, -2),
        (7, 64, true, false, 1.0, 0.0, 65536.0, 65536),
        (33, 1, false, false, 1.0, 0.0, 1.0, 1),
    ];
    let bool_order = |b: bool| if b { "big" } else { "little" };
    for (i, &(start, length, big, signed, scale, offset, value, raw)) in cases.iter().enumerate() {
        let sig = format!(
            r#"[{{"name":"x","start":{start},"length":{length},"order":"{}","signed":{signed},"scale":{scale:?},"offset":{offset:?}}}]"#,
            bool_order(big)
        );
        let m = parse_model(&format!(
            r#"{{"name":"p","dt":0.001,"t_end":1,"target":{{"board":"nucleo_f446re"}},"blocks":[
            {{"id":"v","type":"constant","value":{value:?}}},
            {{"id":"tx","type":"can_transmit","message":5,"bytes":8,"signals":{sig}}},
            {{"id":"rx","type":"can_receive","message":6,"extended":true,"signals":{sig}}},
            {{"id":"y","type":"outport"}}],"connections":[["v","tx"],["rx","y"]]}}"#
        ))
        .unwrap();
        let mask = if length == 64 { u64::MAX } else { (1 << length) - 1 };
        let mut data = [0u8; 8];
        reference_pack(&mut data, start, length, big, raw as u64 & mask);
        let word = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
        let (lo, hi) = (word(&data[..4]), word(&data[4..]));
        let body = format!(
            r#"
    board_init(); p_init(); step(1);
    *raw(0x400065B0u) = (6u << 3) | 4u; *raw(0x400065B4u) = 8u;
    *raw(0x400065B8u) = 0x{lo:X}u; *raw(0x400065BCu) = 0x{hi:X}u; *raw(0x4000640Cu) = 1u;
    CAN1_RX0_IRQHandler(); *raw(0x4000640Cu) = 0u;
    step(1); printf("y %.12g\n", (double)p_Y.y);"#
        );
        let Some(out) = on_fake_chip(&m, &format!("pack{i}"), &body) else { return };
        let back = raw as f64 * scale + offset;
        let want = format!("can 00A00000 8 {lo:08X} {hi:08X}\n");
        assert_eq!(out, format!("{want}{want}y {back}\n"), "case {i}");
    }
}

fn arm_build(dir: &Path, name: &str) {
    let cc = "arm-none-eabi-gcc";
    if Command::new(cc).arg("--version").output().is_err() {
        assert!(std::env::var_os("NUMERA_REQUIRE_ARM").is_none(), "{cc} is missing");
        eprintln!("no {cc}; skipping the build for the board");
        return;
    }
    let build = dir.join("build");
    run(Command::new("cmake").arg("-S").arg(dir).arg("-B").arg(&build).arg("-DCMAKE_C_FLAGS=-Werror"));
    run(Command::new("cmake").arg("--build").arg(&build));
    let bin = std::fs::read(build.join(format!("{name}.bin"))).unwrap();
    let word = |i: usize| u32::from_le_bytes(bin[4 * i..4 * i + 4].try_into().unwrap());
    assert_eq!(word(0), 0x2002_0000, "initial stack pointer");
    assert!((0x0800_0000..0x0800_0000 + bin.len() as u32).contains(&word(1)) && word(1) & 1 == 1, "reset vector {:08X}", word(1));
    assert_eq!(word(16 + 54) & 1, 1, "timer vector");
}

#[test]
fn projects_build_for_the_boards() {
    let mut models = vec![("blink", example("blink")), ("motor", example("motor_drive")), ("servo", example("servo")), ("converters", example("converters"))];
    let mut single = example("motor_drive");
    single.target.as_mut().unwrap().precision = numera_sim::model::Precision::Single;
    models.push(("single", single));
    let mut other = example("blink");
    other.target.as_mut().unwrap().board = "nucleo_f446re".into();
    for b in &mut other.blocks {
        if let numera_sim::BlockKind::DigitalOut { pin, .. } = &mut b.kind {
            *pin = if pin == "PD12" { "PA5".into() } else { "PB3".into() };
        }
    }
    models.push(("nucleo", other));
    for (tag, io, conn) in [
        ("send", r#"{"id":"a","type":"can_transmit","message":1,"signals":[{"name":"x","start":0,"length":8}]}"#, r#"["c","a"]"#),
        ("receive", r#"{"id":"r","type":"can_receive","message":1,"signals":[{"name":"x","start":0,"length":8}]},{"id":"a","type":"digital_out","pin":"PA5"}"#, r#"["r","a"]"#),
    ] {
        let text = format!(
            r#"{{"name":"{tag}","dt":0.001,"t_end":1,"target":{{"board":"nucleo_f446re"}},"blocks":[{{"id":"c","type":"constant","value":1}},{io}],"connections":[{conn}]}}"#
        );
        models.push((tag, parse_model(&text).unwrap()));
    }
    let tuning = tuned("stm32f4discovery", "PA8");
    let mut tuning_single = tuning.clone();
    tuning_single.target.as_mut().unwrap().precision = numera_sim::model::Precision::Single;
    models.extend([("tuning", tuning), ("tuning_single", tuning_single), ("fixed", example("stm32_fixed"))]);
    for (tag, m) in models {
        let d = temp(&format!("arm_{tag}"));
        generate(&m).unwrap().write_to(&d).unwrap();
        arm_build(&d, &m.name);
        std::fs::remove_dir_all(d).unwrap();
    }
}

const PI: &str = r#"{"name":"pi","dt":0.002,"t_end":1,"target":{"board":"raspberry_pi_4","can_bitrate":250000},"blocks":[
    {"id":"button","type":"digital_in","pin":"GPIO17","pull":"up","invert":true},
    {"id":"led","type":"digital_out","pin":"GPIO27","safe":1},
    {"id":"command","type":"can_receive","message":256,"signals":[{"name":"duty","start":0,"length":8,"scale":0.01}]},
    {"id":"motor","type":"pwm_out","pin":"GPIO18","frequency":1000,"safe":0.1},
    {"id":"report","type":"can_transmit","message":4096,"extended":true,"bytes":2,"signals":[{"name":"on","start":8,"length":8}]}],
    "connections":[["button","led"],["command","motor"],["button","report"]]}"#;

#[test]
fn the_pi_refuses_what_it_cannot_do() {
    let check = |blocks: &str, conn: &str, want: &str| {
        let e = on_board("raspberry_pi_4", blocks, conn).unwrap_err();
        assert!(e.contains(want), "{e}");
    };
    check(r#"{"id":"i","type":"analog_in","pin":"GPIO4"},{"id":"a","type":"digital_out","pin":"GPIO5"}"#, r#"["i","a"]"#, "cannot measure voltages");
    check(r#"{"id":"a","type":"digital_out","pin":"PA5"}"#, r#"["c","a"]"#, "not a pin name such as GPIO17");
    check(r#"{"id":"a","type":"digital_out","pin":"GPIO28"}"#, r#"["c","a"]"#, "not available");
    check(r#"{"id":"a","type":"pwm_out","pin":"GPIO17"}"#, r#"["c","a"]"#, "no PWM");
    let two = r#"["c","a"],["c","b"]"#;
    check(r#"{"id":"a","type":"pwm_out","pin":"GPIO12"},{"id":"b","type":"pwm_out","pin":"GPIO18"}"#, two, "same PWM channel");
    check(r#"{"id":"a","type":"pwm_out","pin":"GPIO12"},{"id":"b","type":"digital_out","pin":"GPIO12"}"#, two, "used by both a and b");
    check(r#"{"id":"e","type":"encoder","pin":"GPIO4","pin_b":"GPIO14"},{"id":"o","type":"outport"},{"id":"a","type":"serial_transmit","signals":[{"name":"x"}]}"#, r#"["e","o"],["c","a"]"#, "GPIO14 is used by both the serial port and e");
}

/// CAN FD: the Pi and the computer have it (SocketCAN), the microcontrollers' controllers not.
#[test]
fn can_fd_on_the_pi_and_nowhere_else() {
    let fd = PI.replace(r#""can_bitrate":250000"#, r#""can_bitrate":250000,"can_fd":true,"can_data_bitrate":4000000"#);
    let code = generate(&parse_model(&fd).unwrap()).unwrap();
    assert!(file(&code, "pi.service").contains("can0 up type can bitrate 250000 dbitrate 4000000 fd on restart-ms 100"));
    assert!(file(&code, "README.md").contains("dtoverlay=mcp251xfd"));
    assert!(file(&code, "src/can.c").contains("#define FD 1 "));
    // 64 bytes with CAN FD, 8 without
    let long = r#"{"id":"t","type":"can_transmit","message":1,"bytes":@n@,"signals":[{"name":"x","start":480,"length":16}]}"#;
    let with = |board: &str, fd: bool, n: u32| {
        let target = if fd { r#","can_fd":true"# } else { "" };
        parse_model(&format!(
            r#"{{"name":"m","dt":0.01,"t_end":1,"target":{{"board":"{board}"{target}}},"blocks":[{{"id":"c","type":"constant","value":1}},{}],"connections":[["c","t"]]}}"#,
            long.replace("@n@", &n.to_string())
        ))
        .and_then(|m| generate(&m).map(|_| ()))
    };
    with("raspberry_pi_4", true, 64).unwrap();
    assert!(with("raspberry_pi_4", true, 10).unwrap_err().contains("1 to 8, 12, 16, 20, 24, 32, 48 or 64 bytes"));
    assert!(with("raspberry_pi_4", false, 64).unwrap_err().contains("CAN FD (`can_fd` in the target) takes up to 64"));
    for board in ["nucleo_f446re", "esp32_devkitc"] {
        let e = with(board, true, 64).unwrap_err();
        assert!(e.contains("has no CAN FD controller"), "{board}: {e}");
    }
    let slow = fd.replace("4000000", "100000");
    assert!(generate(&parse_model(&slow).unwrap()).unwrap_err().contains("data bit rate of 100000 bit/s is not possible"));
}

#[test]
fn the_pi_example_simulates_and_generates() {
    let m = example("pi_lamp");
    simulate(&m).unwrap();
    assert!(file(&generate(&m).unwrap(), "src/board.c").contains("{ 0u, 1000000u, 0, "));
}

#[test]
fn the_pi_project_is_complete() {
    let code = generate(&parse_model(PI).unwrap()).unwrap();
    assert!(file(&code, "pi.service").contains("can0 up type can bitrate 250000"));
    assert!(file(&code, "README.md").contains("dtoverlay=pwm,pin=18,func=2"));
    assert!(file(&code, "CMakeLists.txt").contains("src/can.c"));
    for (f, body) in &code.files {
        assert!(!body.contains('@') || f.ends_with(".c") && !body.contains("@name"), "placeholder left in {f}");
    }
}

/// The whole program, with the kernel's GPIO, PWM, CAN and serial port replaced by
/// `pi_fake/fake.c`. The test's own user.c plays the outside world.
#[cfg(unix)]
fn on_fake_pi(model: &str, tag: &str, user: &str) -> Option<PathBuf> {
    let cc = host_cc()?;
    let d = temp(tag);
    generate(&parse_model(model).unwrap()).unwrap().write_to(&d).unwrap();
    std::fs::write(d.join("src/user.c"), user).unwrap();
    let fakes = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pi_fake");
    let mut cmd = Command::new(cc);
    cmd.args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-U_FORTIFY_SOURCE", "-O0", "-include"]).arg(fakes.join("fake.h"));
    if cfg!(target_os = "macos") {
        cmd.arg("-I").arg(fakes.join("macos")); // stand-ins for the Linux headers
    }
    for f in ["main.c", "board.c", "can.c", "serial.c", "tuning_serial.c", "tuning.c", "bus.c", "user.c", "pi.c"] {
        if d.join("src").join(f).exists() {
            cmd.arg(d.join("src").join(f));
        }
    }
    run(cmd.arg(fakes.join("fake.c")).arg("-o").arg(d.join("pi")).arg("-lm"));
    Some(d)
}

const PI_BUS: &str = r#"{"name":"pi","dt":0.002,"t_end":1,"target":{"board":"raspberry_pi_4","i2c_speed":100000},"blocks":[
    {"id":"adc","type":"i2c_read","address":72,"register":0,"setup":[[1,66,227]],"status":true,"timeout":0.004,
     "signals":[{"name":"volts","start":7,"length":16,"order":"big","signed":true,"scale":0.000125}]},
    {"id":"dac","type":"spi_write","cs":"GPIO8","frequency":1000000,"command":[48,0],"signals":[{"name":"volts","start":3,"length":12,"order":"big","scale":0.0008056640625}]},
    {"id":"mcp","type":"spi_read","cs":"GPIO7","mode":3,"frequency":500000,"command":[1,128,0],"signals":[{"name":"v","start":9,"length":10,"order":"big"}]},
    {"id":"half","type":"gain","k":0.5},{"id":"late","type":"digital_out","pin":"GPIO27"},{"id":"o","type":"outport"}],
    "connections":[["adc:1","half"],["half","dac"],["adc:3","late"],["mcp","o"]]}"#;

#[cfg(unix)]
#[test]
fn the_pi_talks_i2c_and_spi() {
    let user = r#"#include "user.h"
#include <signal.h>
#include <stdio.h>
extern unsigned fake_i2c_device;
extern int fake_pin[64];
void user_init(void) { }
void user_before_step(void) { }
void user_after_step(void) { printf("in %.4f %.0f late %d\n", (double)pi_U.adc__volts, (double)pi_U.mcp__v, fake_pin[27]); }
void user_idle(void)
{
    if (steps == 1u) fake_i2c_device = 0x49u;
    if (steps == 4u) raise(SIGTERM);
}
"#;
    let Some(d) = on_fake_pi(PI_BUS, "pi_bus", user) else { return };
    let out = run(&mut Command::new(d.join("pi")));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        &lines[..5],
        [
            "/dev/spidev0.0 mode 0",
            "/dev/spidev0.0 speed 1000000",
            "/dev/spidev0.1 mode 3",
            "/dev/spidev0.1 speed 500000",
            "i2c 48 w 01 42 E3",
        ],
        "{out}"
    );
    assert_eq!(lines[5], "i2c 48 w 00 48 r2");
    assert_eq!(lines[6], "/dev/spidev0.1 500000 Hz: 01 80 00");
    assert_eq!(lines[7], "in 2.0000 666 late 0");
    assert_eq!(lines[8], "/dev/spidev0.0 1000000 Hz: 34 D9");
    // the converter is gone after step 1: the old value stays; after 4 ms (2 steps) the block says so,
    // and the pin follows when the outputs are written, after this test prints
    let ins: Vec<&str> = lines.iter().filter(|l| l.starts_with("in ")).copied().collect();
    assert_eq!(ins, ["in 2.0000 666 late 0", "in 2.0000 666 late 0", "in 2.0000 666 late 0", "in 2.0000 666 late 1"], "{out}");
    let readme = std::fs::read_to_string(d.join("README.md")).unwrap();
    assert!(readme.contains("dtparam=i2c_arm_baudrate=100000") && readme.contains("dtparam=spi=on"), "{readme}");
    std::fs::remove_dir_all(d).unwrap();
}

const PI_SERIAL: &str = r#"{"name":"pi","dt":0.002,"t_end":1,"target":{"board":"raspberry_pi_4"},"blocks":[
    {"id":"wheel","type":"encoder","pin":"GPIO5","pin_b":"GPIO6","counts":4,"pull":"up"},
    {"id":"in","type":"serial_receive","signals":[{"name":"a"},{"name":"b"}],"status":true},
    {"id":"late","type":"digital_out","pin":"GPIO27"},
    {"id":"out","type":"serial_transmit","signals":[{"name":"a"},{"name":"b"},{"name":"angle"}],"period":0.004}],
    "connections":[["in:1","out:1"],["in:2","out:2"],["wheel:1","out:3"],["in:4","late"]]}"#;

#[cfg(unix)]
#[test]
fn the_pi_counts_an_encoder_and_talks_serial() {
    let user = r#"#include "user.h"
#include <linux/gpio.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
extern int fake_wire, fake_edges, fake_pin[64];
static void edge(unsigned pin, int up)
{
    static uint32_t n;
    struct gpio_v2_line_event e;
    memset(&e, 0, sizeof e);
    e.id = up ? GPIO_V2_LINE_EVENT_RISING_EDGE : GPIO_V2_LINE_EVENT_FALLING_EDGE;
    e.offset = pin;
    e.seqno = ++n;
    if (write(fake_edges, &e, sizeof e) != (ssize_t)sizeof e) raise(SIGABRT);
}
void user_init(void) { }
void user_before_step(void) { }
void user_after_step(void) { }
void user_idle(void)
{
    static const char text[] = "9 9\n1.5;-2e1\r\n3,";
    if (steps == 1u || steps == 2u) printf("late %d\n", fake_pin[27]);
    if (steps == 1u && write(fake_wire, text, sizeof text - 1) < 0) raise(SIGABRT);
    if (steps == 2u) {
        edge(5, 1); edge(6, 1); edge(5, 0); edge(6, 0);  /* a turn forward */
        edge(6, 1);                                      /* and a quarter back */
    }
    if (steps == 3u) {
        char sent[100];
        const ssize_t n = read(fake_wire, sent, sizeof sent);
        printf("%.*s", (int)n, sent);
        raise(SIGTERM);
    }
}
"#;
    let Some(d) = on_fake_pi(PI_SERIAL, "piserial", user) else { return };
    let out = run(&mut Command::new(d.join("pi")));
    assert!(out.starts_with("late 1\nlate 0\n0,0,0\n1.5,-20,4.712389\npi: 3 steps"), "{out}");
    assert!(!out.contains("lost"), "{out}");
    std::fs::remove_dir_all(d).unwrap();
}

#[cfg(unix)]
#[test]
fn the_pi_program_runs() {
    let user = r#"#include "user.h"
#include <signal.h>
#include <stdio.h>
extern int fake_pin[64];
extern char fake_duty[32];
void fake_can_put(uint32_t id, unsigned n, const uint8_t *data);
void fake_can_print(void);
void user_init(void) { printf("safe: led %d duty %s\n", fake_pin[27], fake_duty); fake_pin[17] = 1; }
void user_before_step(void) { }
void user_after_step(void) { }
void user_idle(void)
{
    const uint8_t duty[1] = { 75 };
    printf("%u: led %d duty %s ", (unsigned)steps, fake_pin[27], fake_duty);
    fake_can_print();
    if (steps == 1u) fake_can_put(0x100u, 1u, duty);
    if (steps == 2u) fake_pin[17] = 0;  /* press */
    if (steps == 3u) raise(SIGTERM);
}
"#;
    let Some(d) = on_fake_pi(PI, "pi", user) else { return };
    let out = run(&mut Command::new(d.join("pi")));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        &lines[..4],
        [
            "safe: led 1 duty 100000",
            "1: led 0 duty 0 can 80001000 2 00 00",
            "2: led 0 duty 750000 can 80001000 2 00 00",
            "3: led 1 duty 750000 can 80001000 2 00 01",
        ],
        "{out}"
    );
    assert!(lines[4].starts_with("pi: 3 steps"), "{out}");
    assert_eq!(lines[5], "end: led 1 duty 100000 period 1000000 polarity normal enable 1");
    let safe = run(Command::new(d.join("pi")).arg("--safe"));
    assert_eq!(safe, "end: led 1 duty 100000 period 1000000 polarity normal enable 1\n");
    std::fs::remove_dir_all(d).unwrap();
}

/// With the real Linux headers and CMake, as on the Pi.
#[cfg(target_os = "linux")]
#[test]
fn the_pi_project_builds_on_linux() {
    if Command::new("cmake").arg("--version").output().is_err() {
        assert!(std::env::var_os("NUMERA_REQUIRE_ARM").is_none(), "cmake is missing");
        return;
    }
    let only_send = r#"{"name":"pi","dt":0.01,"t_end":1,"target":{"board":"raspberry_pi_4"},"blocks":[
        {"id":"c","type":"constant","value":1},
        {"id":"a","type":"can_transmit","message":1,"signals":[{"name":"x","start":0,"length":8}]}],"connections":[["c","a"]]}"#;
    let tuning = serde_json::to_string(&tuned("raspberry_pi_4", "GPIO18")).unwrap();
    let fd = PI.replace(r#""can_bitrate":250000"#, r#""can_bitrate":250000,"can_fd":true"#);
    for (tag, m) in [("pi_all", PI), ("pi_send", only_send), ("pi_serial", PI_SERIAL), ("pi_tuning", &tuning), ("pi_bus", PI_BUS), ("pi_fd", &fd)] {
        let d = temp(tag);
        generate(&parse_model(m).unwrap()).unwrap().write_to(&d).unwrap();
        run(Command::new("cmake").arg("-S").arg(&d).arg("-B").arg(d.join("build")).arg("-DCMAKE_C_FLAGS=-Werror"));
        run(Command::new("cmake").arg("--build").arg(d.join("build")));
        let out = Command::new(d.join("build/pi")).arg("--nonsense").output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        std::fs::remove_dir_all(d).unwrap();
    }
}

/// A button enables a subsystem that counts steps and lights the LED (inside it, through a
/// bus) after 50 of them; releasing the button holds the count and the LED.
const HELD_COUNT: &str = r#"{"name":"held","dt":0.01,"t_end":2,"target":{"board":"stm32f4discovery"},"blocks":[
    {"id":"button","type":"digital_in","pin":"PA0","pull":"down"},
    {"id":"count","type":"subsystem","control":"enabled","blocks":[
      {"id":"one","type":"constant","value":1},{"id":"s","type":"sum","signs":"++"},{"id":"d","type":"unit_delay"},
      {"id":"lim","type":"constant","value":50},{"id":"gt","type":"relational","op":">"},
      {"id":"b","type":"bus_creator","inputs":2,"names":["n","on"]},{"id":"sel","type":"bus_selector","select":["on"]},
      {"id":"led","type":"digital_out","pin":"PD12"},{"id":"n","type":"outport"}],
     "connections":[["one","s:1"],["d","s:2"],["s","d"],["s","gt:1"],["lim","gt:2"],["s","b:1"],["gt","b:2"],["b","sel"],["sel","led"],["s","n"]]},
    {"id":"n","type":"outport"}],
    "connections":[["button","count"],["count","n"]]}"#;

#[test]
fn a_conditional_subsystem_runs_on_the_board() {
    let m = parse_model(HELD_COUNT).unwrap();
    let r = simulate(&m).unwrap();
    assert_eq!(*r.signals["n"].last().unwrap(), 0.0, "the button is not pressed in simulation");
    let body = r#"
    board_init(); held_init(); board_start();
    step(100); printf("%04X\n", (unsigned)get(0x40020C14u));   /* not pressed: off */
    *raw(0x40020010u) = 1u;
    step(40); printf("%04X\n", (unsigned)get(0x40020C14u));    /* 40 steps: still off */
    step(20); printf("%04X\n", (unsigned)get(0x40020C14u));    /* 60: on */
    *raw(0x40020010u) = 0u;
    step(50); printf("%04X\n", (unsigned)get(0x40020C14u));    /* released: held on */"#;
    let Some(out) = on_fake_chip(&m, "held", body) else { return };
    assert_eq!(out, "0000\n0000\n1000\n1000\n");
    let d = temp("arm_held");
    generate(&m).unwrap().write_to(&d).unwrap();
    arm_build(&d, &m.name);
    std::fs::remove_dir_all(d).unwrap();
    // the same on a Raspberry Pi
    let pi = HELD_COUNT.replace("stm32f4discovery", "raspberry_pi_4").replace("PA0", "GPIO17").replace("PD12", "GPIO27");
    let code = generate(&parse_model(&pi).unwrap()).unwrap();
    assert!(file(&code, "src/held.c").contains("count__nm_cond"));
}

/// motor_drive with a motor of physical components: the plant (linked components) stays out
/// of the firmware, with its links; the simulation still runs it.
#[test]
fn a_physical_plant_is_not_in_the_firmware() {
    let text = std::fs::read_to_string(format!("{}/../../examples/motor_drive.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let blocks = v["blocks"].as_array_mut().unwrap();
    blocks.retain(|b| b["id"] != "motor");
    for b in [
        r#"{"id":"V1","type":"SignalVoltage"}"#, r#"{"id":"Ra","type":"Resistor","R":1}"#, r#"{"id":"La","type":"Inductor","L":0.01}"#,
        r#"{"id":"emf","type":"EMF","k":0.1}"#, r#"{"id":"GND","type":"Ground"}"#, r#"{"id":"rotor","type":"Inertia","J":0.001}"#,
        r#"{"id":"W","type":"AngularSpeedSensor"}"#,
    ] {
        blocks.push(serde_json::from_str(b).unwrap());
    }
    let conns = v["connections"].as_array_mut().unwrap();
    conns.retain(|c| c[0] != "voltage" && c[0] != "motor");
    conns.push(serde_json::json!(["voltage", "V1"]));
    conns.push(serde_json::json!(["W", "tacho"]));
    v["links"] = serde_json::json!([["V1.p", "Ra.p"], ["Ra.n", "La.p"], ["La.n", "emf.p"], ["emf.n", "GND.p"], ["V1.n", "GND.p"], ["emf.flange", "rotor.flange_a"], ["W.flange", "rotor.flange_b"]]);
    let m = parse_model(&v.to_string()).unwrap();
    let r = simulate(&m).unwrap();
    assert!(r.signals["view"].iter().any(|x| *x > 10.0), "the motor turns in simulation");
    let code = generate(&m).unwrap();
    let c = file(&code, "src/motor_drive.c");
    assert!(c.contains("control (pid)") && !c.contains("physical network") && !c.contains("rotor"), "{c}");
}

/// Physical components that compute something the firmware outputs (an RC filter of the
/// command) are in the firmware.
#[test]
fn a_physical_filter_is_in_the_firmware() {
    let m = parse_model(
        r#"{"name":"m","dt":0.001,"t_end":1,"solver":"rk4","target":{"board":"nucleo_f446re"},"blocks":[
        {"id":"c","type":"constant","value":0.5},{"id":"V1","type":"SignalVoltage"},{"id":"R1","type":"Resistor","R":1000},{"id":"C1","type":"Capacitor","C":1e-4},
        {"id":"G","type":"Ground"},{"id":"vc","type":"probe","signal":"C1.v"},{"id":"pwm","type":"pwm_out","pin":"PA8","frequency":20000}],
        "connections":[["c","V1"],["vc","pwm"]],
        "links":[["V1.p","R1.p"],["R1.n","C1.p"],["C1.n","G.p"],["V1.n","G.p"]]}"#,
    )
    .unwrap();
    let code = generate(&m).unwrap();
    let c = file(&code, "src/m.c");
    assert!(c.contains("physical network of V1, R1, C1, G") && c.contains("N1_values("), "{c}");
    // built for the chip (with simulated registers) and run: after 0.1 s (one RC) the duty
    // cycle is 0.5 (1 − e⁻¹)
    let body = r#"
    board_init(); m_init(); board_start();
    step(100);
    printf("%g\n", get(0x40010034u) / (get(0x4001002Cu) + 1.0));"#;
    let Some(out) = on_fake_chip(&m, "physical_filter", body) else { return };
    let duty: f64 = out.trim().parse().unwrap();
    assert!((duty - 0.5 * (1.0 - (-1.0f64).exp())).abs() < 0.01, "{out}");
}

/// A model without hardware blocks on an STM32 board: `board.c` has no unused `pin_mode`, so the
/// project builds with -Werror (on the fake chip here, and with the Arm compiler in CI).
#[test]
fn a_model_without_pins_builds_with_werror() {
    let m = parse_model(
        r#"{"name":"nopins","dt":0.001,"t_end":1,"target":{"board":"nucleo_f446re"},"blocks":[
        {"id":"s","type":"sine","amplitude":1,"frequency":1},{"id":"g","type":"gain","k":2},{"id":"y","type":"outport"}],
        "connections":[["s","g"],["g","y"]]}"#,
    )
    .unwrap();
    let board = file(&generate(&m).unwrap(), "src/board.c").to_string();
    assert!(!board.contains("pin_mode"), "{board}");
    // with a pin it is still there
    assert!(file(&generate(&example("blink")).unwrap(), "src/board.c").contains("static void pin_mode("));
    let Some(out) = on_fake_chip(&m, "nopins", "    board_init(); nopins_init(); board_start(); step(3); printf(\"ok\\n\");") else { return };
    assert_eq!(out, "ok\n");
}

/// A shaft that turns a bit over a turn and a half forward and back, read by an encoder with an
/// index pulse in each mode.
fn index_run(mode: &str) -> numera_sim::SimResult {
    let latch = mode == "latch";
    let ports = if latch { r#"["e:1","a"],["e:2","s"],["e:3","h"],["e:4","at"],["e:1","a2"]"# } else { r#"["e:1","a"],["e:2","s"],["e:3","h"],["e:1","at"],["e:1","a2"]"# };
    simulate(
        &parse_model(&format!(
            r#"{{"name":"m","dt":0.001,"t_end":4,"blocks":[
            {{"id":"theta","type":"sine","amplitude":10,"frequency":0.25}},
            {{"id":"e","type":"encoder","pin":"PA0","pin_b":"PA1","index":"PA2","index_mode":"{mode}","counts":400,"sim_input":true}},
            {{"id":"a","type":"outport"}},{{"id":"s","type":"outport"}},{{"id":"h","type":"outport"}},{{"id":"at","type":"outport"}},{{"id":"a2","type":"outport"}},
            {{"id":"q","type":"outport"}}],
            "connections":[["theta","e"],["theta","q"],{ports}]}}"#
        ))
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn an_encoder_index_in_simulation() {
    let tau = std::f64::consts::TAU;
    let q = tau / 400.0;
    for mode in ["reset", "first", "latch"] {
        let r = index_run(mode);
        let (theta, a, s, h) = (&r.signals["q"], &r.signals["a"], &r.signals["s"], &r.signals["h"]);
        // the board's count: the angle in whole counts, sampled
        let count = |k: usize| (theta[k] / q).round();
        // the index: where the count passes a whole turn (400 counts): first going up through 400
        let first = (1..theta.len()).find(|&k| count(k) >= 400.0).unwrap();
        assert!(h[..first].iter().all(|v| *v == 0.0) && h[first..].iter().all(|v| *v == 1.0), "{mode}: homed");
        for k in 1..theta.len() {
            assert!((s[k] - (count(k) - count(k - 1)) * q / 0.001).abs() < 1e-6, "{mode}: speed at {k}");
            let expect = match mode {
                // after the first pulse the angle starts at 0 there
                "first" if k >= first => (count(k) - 400.0) * q,
                "latch" | "first" => count(k) * q,
                // on every pulse; between pulses it moves with the shaft
                _ => a[k - 1] + (count(k) - count(k - 1)) * q,
            };
            if mode != "reset" || (count(k) / 400.0).floor() == (count(k - 1) / 400.0).floor() {
                assert!((a[k] - expect).abs() < 1e-9, "{mode}: angle at {k}: {} not {expect}", a[k]);
            }
            if mode == "reset" {
                assert!(a[k].abs() < tau + q, "{mode}: within a turn of the last pulse at {k}");
            }
        }
        if mode == "reset" {
            // up past 400: 0 there; back down through 400: just below 0 there; and again at 0 counts
            assert_eq!(a[first], (count(first) - 400.0) * q);
            let down = (first..theta.len()).find(|&k| count(k) < 400.0).unwrap();
            assert!((a[down] - (count(down) - 400.0) * q).abs() < 1e-9);
            let zero = (down..theta.len()).find(|&k| count(k) < 0.0).unwrap();
            assert!((a[zero] - count(zero) * q).abs() < 1e-9);
        }
        if mode == "latch" {
            let at = &r.signals["at"];
            assert_eq!(at[first - 1], 0.0);
            assert!((at[first] - tau).abs() < 1e-9);
            assert_eq!(r.signals["a2"], *a);
        }
    }
}

#[test]
fn stm32_encoders_take_the_count_at_the_index_pulse() {
    let m = parse_model(
        r#"{"name":"m","dt":0.001,"t_end":1,"target":{"board":"nucleo_f446re"},"blocks":[
        {"id":"e","type":"encoder","pin":"PB6","pin_b":"PB7","index":"PC4","counts":400},
        {"id":"l","type":"encoder","pin":"PA6","pin_b":"PA7","index":"PB5","index_mode":"latch","counts":400,"pull":"up"},
        {"id":"a","type":"outport"},{"id":"h","type":"outport"},{"id":"la","type":"outport"},{"id":"lat","type":"outport"}],
        "connections":[["e:1","a"],["e:3","h"],["l:1","la"],["l:4","lat"]]}"#,
    )
    .unwrap();
    let body = r#"
    void EXTI4_IRQHandler(void);
    void EXTI9_5_IRQHandler(void);
    board_init(); m_init(); board_start();
    printf("exticr %X rtsr %X imr %X apb2 %X\n", (unsigned)get(0x4001380Cu), (unsigned)get(0x40013C08u), (unsigned)get(0x40013C00u), (unsigned)(get(0x40023844u) >> 14 & 1u));
    *raw(0x40000824u) = 100u;                                                  /* TIM4 */
    step(1); printf("%.6f %g\n", (double)m_U.e__angle, (double)m_U.e__homed);
    *raw(0x40000824u) = 150u;
    *raw(0x40013C14u) = 1u << 4; EXTI4_IRQHandler(); *raw(0x40013C14u) = 0u;   /* the index at 150 */
    *raw(0x40000824u) = 170u;
    step(1); printf("%.6f %g\n", (double)m_U.e__angle, (double)m_U.e__homed);
    *raw(0x40000824u) = 65530u;                                                /* back, past 0 */
    step(1); printf("%.6f\n", (double)m_U.e__angle);
    *raw(0x40000424u) = 300u;                                                  /* TIM3 */
    *raw(0x40013C14u) = 1u << 5; EXTI9_5_IRQHandler(); *raw(0x40013C14u) = 0u;
    *raw(0x40000424u) = 310u;
    step(1); printf("%.6f %.6f\n", (double)m_U.l__angle, (double)m_U.l__at_index);"#;
    let Some(out) = on_fake_chip(&m, "index", body) else { return };
    let lines: Vec<&str> = out.lines().collect();
    // PC4 and PB5 on lines 4 and 5 (EXTICR2), on the rising edge
    assert_eq!(lines[0], "exticr 12 rtsr 30 imr 30 apb2 1");
    let q = std::f64::consts::TAU / 400.0;
    assert_eq!(lines[1], format!("{:.6} 0", 100.0 * q));
    assert_eq!(lines[2], format!("{:.6} 1", 20.0 * q));
    assert_eq!(lines[3], format!("{:.6}", (20.0 - 176.0) * q));
    assert_eq!(lines[4], format!("{:.6} {:.6}", 310.0 * q, 300.0 * q));
}

#[test]
fn index_pins_that_clash_are_refused() {
    let enc = |id: &str, a: &str, b: &str, z: &str| format!(r#"{{"id":"{id}","type":"encoder","pin":"{a}","pin_b":"{b}","index":"{z}"}},{{"id":"o{id}","type":"outport"}}"#);
    let two = format!("{},{}", enc("e", "PB6", "PB7", "PC4"), enc("f", "PA6", "PA7", "PB4"));
    let e = on_board("nucleo_f446re", &two, r#"["e","oe"],["f","of"]"#).err().unwrap();
    assert!(e.contains("share interrupt line EXTI4"), "{e}");
    let e = on_board("nucleo_f446re", &enc("e", "PB6", "PB7", "PB6"), r#"["e","oe"]"#).err().unwrap();
    assert!(e.contains("used by both e and e"), "{e}");
    let e = on_board("raspberry_pi_pico", &enc("e", "GP2", "GP3", "GP2"), r#"["e","oe"]"#).err().unwrap();
    assert!(e.contains("used by both e and e"), "{e}");
}

#[cfg(unix)]
#[test]
fn the_pi_takes_the_count_at_the_index_pulse() {
    let model = r#"{"name":"pi","dt":0.002,"t_end":1,"target":{"board":"raspberry_pi_4"},"blocks":[
    {"id":"wheel","type":"encoder","pin":"GPIO5","pin_b":"GPIO6","index":"GPIO13","index_mode":"latch","counts":4,"pull":"up"},
    {"id":"out","type":"serial_transmit","signals":[{"name":"angle"},{"name":"homed"},{"name":"at"}],"period":0.01}],
    "connections":[["wheel:1","out:1"],["wheel:3","out:2"],["wheel:4","out:3"]]}"#;
    let user = r#"#include "user.h"
#include <linux/gpio.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
extern int fake_edges;
static void edge(unsigned pin, int up)
{
    static uint32_t n;
    struct gpio_v2_line_event e;
    memset(&e, 0, sizeof e);
    e.id = up ? GPIO_V2_LINE_EVENT_RISING_EDGE : GPIO_V2_LINE_EVENT_FALLING_EDGE;
    e.offset = pin;
    e.seqno = ++n;
    if (write(fake_edges, &e, sizeof e) != (ssize_t)sizeof e) raise(SIGABRT);
}
void user_init(void) { }
void user_before_step(void) { }
void user_after_step(void) { printf("%.6f %g %.6f\n", (double)pi_U.wheel__angle, (double)pi_U.wheel__homed, (double)pi_U.wheel__at_index); }
void user_idle(void)
{
    if (steps == 1u) {
        edge(5, 1); edge(6, 1);      /* two counts forward */
        edge(13, 1);                 /* the index */
        edge(5, 0); edge(13, 0);     /* and one more */
    }
    if (steps == 2u) raise(SIGTERM);
}
"#;
    let Some(d) = on_fake_pi(model, "piindex", user) else { return };
    let out = run(&mut Command::new(d.join("pi")));
    let q = std::f64::consts::TAU / 4.0;
    assert!(out.starts_with(&format!("{:.6} 0 {:.6}\n{:.6} 1 {:.6}\n", 0.0, 0.0, 3.0 * q, 2.0 * q)), "{out}");
    std::fs::remove_dir_all(d).unwrap();
}

#[cfg(unix)]
#[test]
fn the_pi_builds_with_a_port_for_live_tuning() {
    let model = PI_SERIAL.replace(r#""target":{"board":"raspberry_pi_4"}"#, r#""target":{"board":"raspberry_pi_4","tuning":true,"tuning_baud":230400}"#);
    let user = "#include \"user.h\"\nvoid user_init(void) { }\nvoid user_before_step(void) { }\nvoid user_after_step(void) { }\nvoid user_idle(void) { }\n";
    let Some(d) = on_fake_pi(&model, "pi_two_ports", user) else { return };
    let readme = std::fs::read_to_string(d.join("README.md")).unwrap();
    assert!(readme.contains("Live tuning has a serial port of its own, at 230400 bit/s"), "{readme}");
    std::fs::remove_dir_all(d).unwrap();
}
