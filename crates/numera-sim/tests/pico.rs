//! The Raspberry Pi Pico (RP2040) package: planning, the generated drivers against simulated
//! registers, the UF2 converter, and a build with the Arm compiler if there is one (always in
//! CI, which sets NUMERA_REQUIRE_ARM).

use numera_sim::firmware::tuning::{self, TuningInfo};
use numera_sim::{generate, load_model, parse_model, simulate, Model};
use std::path::PathBuf;
use std::process::Command;

fn example(name: &str) -> Model {
    load_model(&format!("{}/../../examples/{name}.nsim", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("numera_pico_{tag}_{}", std::process::id()));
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
        r#"{{"name":"m","dt":0.001,"t_end":1,"target":{{"board":"raspberry_pi_pico"{target}}},"blocks":[
        {{"id":"c","type":"constant","value":0.5}},{blocks}],"connections":[{connections}]}}"#
    ))
}

#[test]
fn the_pico_refuses_what_it_cannot_do() {
    let check = |blocks: &str, conn: &str, want: &str| {
        let e = generate(&model(blocks, conn, "").unwrap()).unwrap_err();
        assert!(e.contains(want), "{blocks}: {e}");
    };
    let out = |pin: &str| format!(r#"{{"id":"a","type":"digital_out","pin":"{pin}"}}"#);
    check(&out("PA5"), r#"["c","a"]"#, "not a pin name such as GP15");
    check(&out("GP24"), r#"["c","a"]"#, "not available");
    check(r#"{"id":"i","type":"analog_in","pin":"GP4"},{"id":"o","type":"outport"}"#, r#"["i","o"]"#, "use GP26, GP27 or GP28");
    let two = r#"["c","a"],["c","b"]"#;
    check(r#"{"id":"a","type":"pwm_out","pin":"GP0"},{"id":"b","type":"pwm_out","pin":"GP16"}"#, two, "same PWM channel (0A)");
    check(r#"{"id":"a","type":"pwm_out","pin":"GP0","frequency":1000},{"id":"b","type":"pwm_out","pin":"GP1","frequency":2000}"#, two, "share PWM slice 0");
    check(r#"{"id":"a","type":"pwm_out","pin":"GP0","frequency":2}"#, r#"["c","a"]"#, "8 Hz to 1 MHz");
    check(r#"{"id":"a","type":"can_transmit","message":1,"signals":[{"name":"x","start":0,"length":8}]}"#, r#"["c","a"]"#, "no CAN controller");
    check(r#"{"id":"a","type":"serial_transmit","signals":[{"name":"x"}]},{"id":"b","type":"digital_out","pin":"GP0"}"#, two, "GP0 is used by both");
    let slow = model(&out("GP2"), r#"["c","a"]"#, "").unwrap();
    let mut slow = slow;
    slow.dt = 1.5e-5 + 1e-7;
    assert!(generate(&slow).unwrap_err().contains("whole number of microseconds"));
    // two outputs on one slice with the same frequency are fine
    assert!(generate(&model(r#"{"id":"a","type":"pwm_out","pin":"GP0"},{"id":"b","type":"pwm_out","pin":"GP1"}"#, two, "").unwrap()).is_ok());
}

#[test]
fn the_pico_example_simulates() {
    let m = example("pico_dimmer");
    let r = simulate(&m).unwrap();
    // the converter's steps of 3.3 V / 4095
    let v = r.signals["view"][0] / 0.30303030303030304;
    let counts = v * 4095.0 / 3.3;
    assert!((counts - counts.round()).abs() < 1e-6, "{counts}");
    let info = numera_sim::firmware::boards().into_iter().find(|b| b.id == "raspberry_pi_pico").unwrap();
    assert_eq!(info.chip, "RP2040");
    assert!(info.pins.iter().any(|p| p.0 == "GP26" && p.1.contains(&"analog")));
    assert!(info.pins.iter().any(|p| p.0 == "GP25" && p.2 == "green LED"));
}

/// Simulated RP2040 registers: enough for the drivers. SIO sets and clears outputs, the UART
/// takes characters from `uart_in` and prints what it sends, an I²C device at 0x48 has four
/// 16-bit registers, and SPI answers `spi_reply`.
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
void TIMER_IRQ_0_Handler(void);

#define MARK 0x80000000u  /* a register that the program has not written */
#define IS_UART(a) ((a) == 0x40034000u || (a) == 0x40038000u)  /* UART0 or UART1 */
static struct { uint32_t a; volatile uint32_t v; } regs[512];
static int n_regs, busy;
static uint32_t last, adc_value = 2048u, gpio_out;
static const char *uart_in = "";
static unsigned i2c_device = 0x48u, i2c_pointer, cs_pin = 17u;
static int i2c_phase, i2c_count;
static uint16_t i2c_regs[4] = { 16000u, 0u, 0x1234u, 0xABCDu };
static const uint8_t spi_reply[] = { 0x00u, 0x02u, 0x9Au };
static unsigned spi_at;
static int spi_pending;
static volatile uint32_t *raw(uint32_t a)
{
    int i;
    for (i = 0; i < n_regs; ++i) if (regs[i].a == a) return &regs[i].v;
    regs[n_regs].a = a;
    if (a == 0x40044010u || IS_UART(a) || a == 0x4003C008u || a == 0xD0000014u || a == 0xD0000018u) regs[n_regs].v = MARK;
    return &regs[n_regs++].v;
}
static uint8_t i2c_byte(void)
{
    const unsigned k = (unsigned)i2c_count++;
    const uint16_t r = i2c_regs[(i2c_pointer + k / 2u) & 3u];
    return (uint8_t)(k & 1u ? r : r >> 8);
}
/* Let the last write take effect. */
static void settle(void)
{
    const uint32_t a = last;
    volatile uint32_t *r;
    last = 0;
    if (!a) return;
    r = raw(a);
    if ((a == 0xD0000014u || a == 0xD0000018u) && *r != MARK) {        /* SIO set, clear */
        if (*r & (1u << cs_pin) && a == 0xD0000014u) spi_at = 0;
        gpio_out = a == 0xD0000014u ? gpio_out | *r : gpio_out & ~*r;
        *r = MARK;
    }
    if (IS_UART(a) && *r != MARK) {                               /* UART DR, written */
        if (!(*r & MARK)) putchar((int)(*r & 0xFFu));
        *r = MARK;
    }
    if (a == 0x4003C008u && !(*r & MARK)) {                             /* SPI DR, written */
        printf("spi %02X cs %u\n", (unsigned)*r, (unsigned)(gpio_out >> cs_pin & 1u));
        *r = MARK | spi_reply[spi_at++ % 3u];
        spi_pending = 1;
    } else if (a == 0x4003C008u) {
        spi_pending = 0;                                                /* read */
    }
    if (a == 0x40044010u && !(*r & MARK)) {                             /* I²C command */
        const uint32_t v = *r;
        const unsigned tar = (unsigned)*raw(0x40044004u);
        if (!i2c_phase) {
            printf("i2c %02X %c", tar, v & 0x100u ? 'r' : 'w');
            i2c_count = 0;
            i2c_phase = v & 0x100u ? 3 : 2;
            if (tar != i2c_device) {
                printf(" no answer\n");
                *raw(0x40044034u) |= (1u << 6) | (1u << 9);
                i2c_phase = 0;
                *r = MARK;
                return;
            }
        } else if (v & 0x400u) {
            printf(" | i2c %02X r", tar);
            i2c_phase = 3;
            i2c_count = 0;
        }
        if (i2c_phase == 2) {
            const uint8_t b = (uint8_t)v;
            printf(" %02X", b);
            if (i2c_count == 0) i2c_pointer = b;
            else if (i2c_count & 1) i2c_regs[(i2c_pointer + (unsigned)(i2c_count - 1) / 2u) & 3u] = (uint16_t)(b << 8);
            else i2c_regs[(i2c_pointer + (unsigned)(i2c_count - 1) / 2u) & 3u] |= b;
            ++i2c_count;
            *r = MARK;
        } else {
            *r = MARK | i2c_byte();
            *raw(0x40044078u) = 1u;
        }
        if (v & 0x200u) {
            printf("\n");
            i2c_phase = 0;
            *raw(0x40044034u) |= 1u << 9;
        }
    } else if (a == 0x40044010u) {
        *raw(0x40044078u) = 0u;                                         /* read */
    }
    if (a == 0x40044060u) *raw(0x40044034u) &= ~(1u << 9);              /* clear stop */
    if (a == 0x40044054u) *raw(0x40044034u) &= ~(1u << 6);              /* clear abort */
}
volatile uint32_t *fake_reg(uint32_t a)
{
    if (!busy) {
        busy = 1;
        settle();
        if (a == 0x4000C008u) *raw(a) = ~*raw(0x4000C000u);                  /* reset done */
        if (a == 0x40024004u) *raw(a) = 1u << 31;                            /* crystal stable */
        if (a == 0x40028000u || a == 0x4002C000u) *raw(a) |= 1u << 31;       /* PLL locked */
        if (a == 0x40008038u) *raw(a) = 1u << (*raw(0x40008030u) & 3u);
        if (a == 0x40008044u) *raw(a) = 1u << (*raw(0x4000803Cu) & 1u);
        if (a == 0x4004C000u) *raw(a) |= 1u << 8;                            /* ADC ready */
        if (a == 0x4004C004u) *raw(a) = adc_value;
        if (a == 0xD0000010u) *raw(a) = gpio_out;
        if (IS_UART(a - 0x18u)) *raw(a) = *uart_in ? 0u : 1u << 4;              /* UART: received? */
        if (IS_UART(a) && *uart_in) *raw(a) = MARK | (uint8_t)*uart_in++;
        if (a == 0x4003C00Cu) *raw(a) = 2u | (spi_pending ? 4u : 0u);
        if (a == 0x40044034u) *raw(a) |= 1u << 4;                            /* I²C sent */
        last = a;
        busy = 0;
    }
    return raw(a);
}
uint32_t get(uint32_t a) { settle(); if (a == 0xD0000010u) return gpio_out; return *raw(a); }
static void step(int n) { while (n-- > 0) TIMER_IRQ_0_Handler(); settle(); }
"#;

/// Build the project's C for this computer with simulated registers and run `body` as main.
fn on_fake_pico(model: &Model, tag: &str, body: &str) -> Option<String> {
    let cc = host_cc()?;
    let d = temp(tag);
    generate(model).unwrap().write_to(&d).unwrap();
    let name = numera_sim::codegen::c_name(model);
    std::fs::write(d.join("fake.h"), FAKE_H).unwrap();
    std::fs::write(d.join("fake.c"), format!("{}\nint main(void)\n{{\n{body}\n    return 0;\n}}\n", FAKE_C.replace("MODEL", &name))).unwrap();
    let flags = ["-std=c99", "-Wall", "-Wextra", "-Werror", "-O1", "-include"];
    let mut cmd = Command::new(cc);
    cmd.args(flags).arg(d.join("fake.h")).arg("-I").arg(d.join("src"));
    run(cmd.arg("-Dmain=firmware_main").arg("-c").arg(d.join("src/main.c")).arg("-o").arg(d.join("main.o")));
    let mut cmd = Command::new(cc);
    cmd.args(flags).arg(d.join("fake.h")).arg("-I").arg(d.join("src"));
    for f in ["board.c", "serial.c", "tuning_serial.c", "tuning.c", "bus.c", "user.c", &format!("{name}.c")] {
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
fn a_model_without_pins_builds_with_werror() {
    let m = model(r#"{"id":"g","type":"gain","k":2},{"id":"y","type":"outport"}"#, r#"["c","g"],["g","y"]"#, "").unwrap();
    let board = generate(&m).unwrap().files.into_iter().find(|f| f.0 == "src/board.c").unwrap().1;
    assert!(!board.contains("pin_function"), "{board}");
    // with a pin it is still there
    let blink = generate(&example("pico_dimmer")).unwrap().files.into_iter().find(|f| f.0 == "src/board.c").unwrap().1;
    assert!(blink.contains("static void pin_function("));
    let Some(out) = on_fake_pico(&m, "nopins", "    board_init(); m_init(); board_start(); step(3); printf(\"ok\\n\");") else { return };
    assert_eq!(out, "ok\n");
}

#[test]
fn the_dimmer_measures_dims_and_reports() {
    let body = r#"
    board_init(); pico_dimmer_init(); board_start();
    printf("div %u top %u alarm %u\n", (unsigned)get(0x40050054u), (unsigned)get(0x40050060u), (unsigned)get(0x40054010u));
    printf("pads %02X %02X\n", (unsigned)get(0x4001C040u), (unsigned)get(0x4001C06Cu));   /* GP15, GP26 */
    *raw(0xD0000004u) = 1u << 15;                                         /* not pressed */
    step(1);
    printf("cc %u lamp %u alarm %u\n", (unsigned)(get(0x4005005Cu) >> 16), (unsigned)(get(0xD0000010u) >> 16 & 1u), (unsigned)get(0x40054010u));
    *raw(0xD0000004u) = 0u;                                               /* pressed */
    adc_value = 4095u;
    step(100);
    printf("cc %u lamp %u\n", (unsigned)(get(0x4005005Cu) >> 16), (unsigned)(get(0xD0000010u) >> 16 & 1u));
    board_safe_outputs(); printf("safe %u\n", (unsigned)(get(0x4005005Cu) >> 16));"#;
    let Some(out) = on_fake_pico(&example("pico_dimmer"), "dimmer", body) else { return };
    let lines: Vec<&str> = out.lines().collect();
    // GP25 is slice 4, channel B: 1 kHz from 125 MHz / (31/16) / 64516
    assert_eq!(lines[0], "div 31 top 64515 alarm 1000");
    assert_eq!(lines[1], "pads 5A 80");
    assert_eq!(lines[2], "1.650403", "{out}");
    let level = |counts: f64| ((counts * 3.3 / 4095.0 * 0.30303030303030304) * 64516.0 + 0.5).floor();
    assert_eq!(lines[3], format!("cc {} lamp 0 alarm 2000", level(2048.0)));
    assert_eq!(lines[4], "3.3", "every 100 steps");
    assert_eq!(lines[5], format!("cc {} lamp 1", level(4095.0)));
    assert_eq!(lines[6], "safe 0");
}

#[test]
fn the_pico_counts_an_encoder_and_receives_serial() {
    let m = model(
        r#"{"id":"e","type":"encoder","pin":"GP2","pin_b":"GP3","counts":400},{"id":"a","type":"outport"},{"id":"s","type":"outport"},
        {"id":"r","type":"serial_receive","signals":[{"name":"x"},{"name":"y"}]},{"id":"x","type":"outport"},{"id":"y","type":"outport"}"#,
        r#"["e:1","a"],["e:2","s"],["r:1","x"],["r:2","y"]"#,
        r#","serial_pins":"GP5/GP4","serial_baud":115200"#,
    )
    .unwrap();
    let body = r#"
    void IO_IRQ_BANK0_Handler(void);
    void serial_interrupt(void);
    static const uint32_t forward[] = { 1u << 2, 3u << 2, 2u << 2, 0u };  /* A leads */
    int k;
    board_init(); m_init(); board_start();
    printf("baud %u %u inte %08X\n", (unsigned)get(0x40038024u), (unsigned)get(0x40038028u), (unsigned)get(0x40014100u));
    for (k = 0; k < 10; ++k) { *raw(0xD0000004u) = forward[k % 4]; IO_IRQ_BANK0_Handler(); }
    step(1); printf("%.6f %.4f\n", (double)m_U.e__angle, (double)m_U.e__speed);
    for (k = 9; k >= 6; --k) { *raw(0xD0000004u) = forward[k % 4]; IO_IRQ_BANK0_Handler(); }
    uart_in = "junk\n1.5, -2\n"; serial_interrupt();
    step(1); printf("%.6f %g %g\n", (double)m_U.e__angle, (double)m_U.r__x, (double)m_U.r__y);"#;
    let Some(out) = on_fake_pico(&m, "encoder", body) else { return };
    let lines: Vec<&str> = out.lines().collect();
    // UART1 at 125 MHz: 67 + 52/64 for 115200 bit/s; edge interrupts of GP2 and GP3
    assert_eq!(lines[0], "baud 67 52 inte 0000CC00");
    let q = std::f64::consts::TAU / 400.0;
    assert_eq!(lines[1], format!("{:.6} {:.4}", 10.0 * q, 10.0 * q / 0.001));
    assert_eq!(lines[2], format!("{:.6} 1.5 -2", 7.0 * q));
}

#[test]
fn the_pico_talks_i2c_and_spi() {
    let m = model(
        r#"{"id":"adc","type":"i2c_read","address":72,"register":0,"setup":[[1,66,227]],"status":true,"timeout":0.004,
            "signals":[{"name":"volts","start":7,"length":16,"order":"big","signed":true,"scale":0.000125}]},
        {"id":"o","type":"outport"},{"id":"late","type":"outport"},
        {"id":"dac","type":"i2c_write","address":72,"register":2,"signals":[{"name":"v","start":7,"length":16,"order":"big"}]},
        {"id":"mcp","type":"spi_read","cs":"GP17","mode":3,"frequency":1000000,"command":[1,128,0],"signals":[{"name":"v","start":9,"length":10,"order":"big"}]},
        {"id":"os","type":"outport"}"#,
        r#"["adc:1","o"],["adc:3","late"],["c","dac"],["mcp","os"]"#,
        r#","i2c_speed":400000"#,
    )
    .unwrap();
    let body = r#"
    extern volatile uint32_t bus_errors;
    void devices_init(void);
    board_init(); devices_init(); m_init(); board_start();
    printf("hcnt %u lcnt %u spklen %u hold %u\n", (unsigned)get(0x4004401Cu), (unsigned)get(0x40044020u), (unsigned)get(0x400440A0u), (unsigned)get(0x4004407Cu));
    step(1);
    printf("cr0 %04X cpsr %u\n", (unsigned)get(0x4003C000u), (unsigned)get(0x4003C010u));
    printf("in %.4f late %g spi %g errors %u\n", (double)m_U.adc__volts, (double)m_Y.late, (double)m_U.mcp__v, (unsigned)bus_errors);
    i2c_device = 0x49u;
    step(4); printf("late %g errors %u\n", (double)m_Y.late, (unsigned)bus_errors);"#;
    let Some(out) = on_fake_pico(&m, "bus", body) else { return };
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "i2c 48 w 01 42 E3", "{out}");
    // 400 kbit/s from 125 MHz as the Pico SDK does it
    assert_eq!(lines[1], "hcnt 126 lcnt 187 spklen 11 hold 38");
    assert_eq!(lines[2], "i2c 48 w 00 | i2c 48 r");
    assert_eq!(&lines[3..6], ["spi 01 cs 0", "spi 80 cs 0", "spi 00 cs 0"]);
    // 0.5 written to register 2 (rounded to raw 1)
    assert_eq!(lines[6], "i2c 48 w 02 00 01");
    // mode 3, 8 bits; 1 MHz = 125 MHz / 2 / 62.5: the next slower is 2 * 63
    assert_eq!(lines[7], "cr0 3EC7 cpsr 2");
    assert_eq!(lines[8], "in 2.0000 late 0 spi 666 errors 0");
    assert_eq!(lines.last().unwrap(), &"late 1 errors 8", "{out}");
}

#[test]
fn the_pico_obeys_live_tuning() {
    let m = parse_model(
        r#"{"name":"pi","dt":0.002,"t_end":1,"target":{"board":"raspberry_pi_pico","tuning":true},"blocks":[
        {"id":"c","type":"constant","value":0.5},{"id":"a","type":"pwm_out","pin":"GP25","frequency":1000}],"connections":[["c","a"]]}"#,
    )
    .unwrap();
    let v = TuningInfo::new(&m).unwrap().version;
    let text: String = [format!("w{v:08X}0000{:016X}", 0.8f64.to_bits())].iter().map(|l| tuning::frame(l).replace('\n', "\\n")).collect();
    let body = format!(
        r#"
    void serial_interrupt(void);
    board_init(); pi_init(); board_start();
    step(1);
    uart_in = "{text}"; serial_interrupt();
    step(1);
    printf("\n%g %u\n", (double)pi_P.c__value, (unsigned)(get(0x4005005Cu) >> 16));"#
    );
    let Some(out) = on_fake_pico(&m, "tuning", &body) else { return };
    let got: Vec<&str> = out.lines().filter_map(tuning::unframe).collect();
    assert_eq!(got, [format!("p0000{:016X}", 0.8f64.to_bits())], "{out}");
    let top = 64516.0;
    assert_eq!(out.lines().last().unwrap(), format!("0.8 {}", (0.8f64 * top + 0.5).floor()));
}

#[test]
fn the_uf2_file_is_what_the_boot_rom_takes() {
    let Some(cc) = host_cc() else { return };
    let d = temp("uf2");
    generate(&example("pico_dimmer")).unwrap().write_to(&d).unwrap();
    run(Command::new(cc).arg("-std=c99").arg("-Wall").arg("-Werror").arg(d.join("tools/uf2.c")).arg("-o").arg(d.join("uf2conv")));
    let image: Vec<u8> = (0..600u32).map(|k| k as u8).collect();
    std::fs::write(d.join("x.bin"), &image).unwrap();
    run(Command::new(d.join("uf2conv")).arg(d.join("x.bin")).arg(d.join("x.uf2")));
    let uf2 = std::fs::read(d.join("x.uf2")).unwrap();
    assert_eq!(uf2.len(), 3 * 512);
    let word = |b: usize, at: usize| u32::from_le_bytes(uf2[512 * b + at..512 * b + at + 4].try_into().unwrap());
    for b in 0..3 {
        assert_eq!([word(b, 0), word(b, 4), word(b, 8), word(b, 12), word(b, 16), word(b, 20), word(b, 24), word(b, 28), word(b, 508)],
            [0x0A32_4655, 0x9E5D_5157, 0x2000, 0x1000_0000 + 256 * b as u32, 256, b as u32, 3, 0xE48B_FF56, 0x0AB1_6F30]);
    }
    assert_eq!(&uf2[2 * 512 + 32..2 * 512 + 32 + 88], &image[512..]);
    assert!(uf2[2 * 512 + 32 + 88..2 * 512 + 32 + 256].iter().all(|&b| b == 0));
    std::fs::remove_dir_all(d).unwrap();
}

/// The boot loader in startup.c is the one the boot ROM checks: 252 bytes and their CRC-32.
#[test]
fn the_boot_loader_has_its_checksum() {
    let code = generate(&example("pico_dimmer")).unwrap();
    let startup = &code.files.iter().find(|f| f.0 == "src/startup.c").unwrap().1;
    let at = startup.find("boot2[256] = {").unwrap();
    let bytes: Vec<u8> = startup[at + 15..startup[at..].find("};").unwrap() + at]
        .split(',')
        .filter_map(|b| u8::from_str_radix(b.trim().trim_start_matches("0x"), 16).ok())
        .collect();
    assert_eq!(bytes.len(), 256);
    assert_eq!(bytes[..4], [0x00, 0xB5, 0x0C, 0x4B], "push {{lr}}; ldr r3, …");
    assert_eq!(u32::from_le_bytes(bytes[252..].try_into().unwrap()), crc32_mpeg2(&bytes[..252]));
}

/// CRC-32/MPEG-2, written apart from the generator's.
fn crc32_mpeg2(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        for k in (0..8).rev() {
            let bit = ((b >> k) & 1) as u32 ^ (crc >> 31);
            crc = (crc << 1) ^ if bit == 1 { 0x04C1_1DB7 } else { 0 };
        }
    }
    crc
}

#[test]
fn the_crc_is_crc32_mpeg2() {
    assert_eq!(crc32_mpeg2(b"123456789"), 0x0376_E6E7);
}

/// With the Arm compiler: the image starts with the boot loader and its checksum, the vectors
/// follow at 0x100, and the UF2 file is made.
#[test]
fn pico_projects_build() {
    let cc = "arm-none-eabi-gcc";
    if Command::new(cc).arg("--version").output().is_err() {
        assert!(std::env::var_os("NUMERA_REQUIRE_ARM").is_none(), "{cc} is missing");
        eprintln!("no {cc}; skipping the build for the board");
        return;
    }
    let mut single = example("pico_dimmer");
    single.target.as_mut().unwrap().precision = numera_sim::model::Precision::Single;
    let tuned = parse_model(
        r#"{"name":"tuned","dt":0.002,"t_end":1,"target":{"board":"raspberry_pi_pico","tuning":true},"blocks":[
        {"id":"c","type":"constant","value":0.5},{"id":"a","type":"pwm_out","pin":"GP25","frequency":1000}],"connections":[["c","a"]]}"#,
    )
    .unwrap();
    let bus = model(
        r#"{"id":"adc","type":"i2c_read","address":72,"register":0,"signals":[{"name":"v","start":7,"length":16,"order":"big"}]},{"id":"o","type":"outport"},
        {"id":"e","type":"encoder","pin":"GP2","pin_b":"GP3"},{"id":"oe","type":"outport"},
        {"id":"d","type":"spi_write","cs":"GP17","command":[48,0],"signals":[{"name":"v","start":3,"length":12,"order":"big"}]}"#,
        r#"["adc","o"],["e","oe"],["c","d"]"#,
        "",
    )
    .unwrap();
    for (tag, m) in [("dimmer", example("pico_dimmer")), ("single", single), ("tuned", tuned), ("bus", bus), ("fixed", example("pico_fixed"))] {
        let d = temp(&format!("arm_{tag}"));
        generate(&m).unwrap().write_to(&d).unwrap();
        let build = d.join("build");
        run(Command::new("cmake").arg("-S").arg(&d).arg("-B").arg(&build).arg("-DCMAKE_C_FLAGS=-Werror"));
        run(Command::new("cmake").arg("--build").arg(&build));
        let bin = std::fs::read(build.join(format!("{}.bin", m.name))).unwrap();
        assert_eq!(u32::from_le_bytes(bin[252..256].try_into().unwrap()), crc32_mpeg2(&bin[..252]), "boot loader checksum");
        let word = |i: usize| u32::from_le_bytes(bin[0x100 + 4 * i..0x104 + 4 * i].try_into().unwrap());
        assert_eq!(word(0), 0x2004_2000, "initial stack pointer");
        assert!((0x1000_0000..0x1000_0000 + bin.len() as u32).contains(&word(1)) && word(1) & 1 == 1, "reset vector {:08X}", word(1));
        assert_eq!(word(16) & 1, 1, "timer vector");
        let uf2 = std::fs::read(build.join(format!("{}.uf2", m.name))).unwrap();
        assert_eq!(uf2.len(), 512 * bin.len().div_ceil(256));
        assert_eq!(&uf2[32..32 + 256], &bin[..256]);
        std::fs::remove_dir_all(d).unwrap();
    }
}

/// The controller of `pico_fixed` runs in integers on the board, and drives the heater as the
/// same controller in floating point does, to a step of its 16-bit format.
#[test]
fn the_pico_runs_a_fixed_point_controller() {
    let fixed = example("pico_fixed");
    let src = generate(&fixed).unwrap().files.into_iter().find(|(n, _)| n == "src/pico_fixed.c").unwrap().1;
    assert!(src.contains("static int32_t control_fx_S[") && src.contains("nm_fx_mul("), "{src}");
    let mut float = fixed.clone();
    if let numera_sim::model::BlockKind::Subsystem { fixed_point, .. } = &mut float.blocks.iter_mut().find(|b| b.id == "control").unwrap().kind {
        *fixed_point = None;
    }
    // the sensor reads 1000 counts (0.806 V), the setpoint is 0.8 V and then 1.6 V
    let body = "board_init(); pico_fixed_init(); board_start(); adc_value = 1000u;\n    for (int k = 0; k < 8; ++k) { step(100); printf(\"%u\\n\", (unsigned)(get(0x4005005Cu) >> 16)); }";
    let Some(a) = on_fake_pico(&fixed, "fixed", body) else { return };
    let b = on_fake_pico(&float, "float", body).unwrap();
    let counts = |s: &str| s.lines().map(|l| l.parse::<f64>().unwrap()).collect::<Vec<_>>();
    let (a, b) = (counts(&a), counts(&b));
    assert_eq!(a.len(), 8);
    assert!(b[7] > b[3] && b[7] > 1000.0, "{b:?}");
    for (x, y) in a.iter().zip(&b) {
        // the duty in Q1.14 against the float duty: a few steps of 2^-14 of 64516 counts
        assert!((x - y).abs() <= 64516.0 * 4.0 / 16384.0 + 1.0, "fixed {a:?} float {b:?}");
    }
}

/// The device presets of the editor (`ui/devices.js`): each makes a block the Pico takes, and the
/// MPU-6050's set-up and readings come out of the generated program as the data sheet has them.
#[test]
fn the_device_presets_work_on_the_pico() {
    let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/devices.js")).unwrap();
    let json = text.split("/* JSON */").nth(1).unwrap().split("/* end JSON */").next().unwrap();
    let devices: Vec<serde_json::Value> = serde_json::from_str(json).unwrap();
    assert!(devices.len() >= 10);
    let block = |d: &serde_json::Value| {
        let mut b = d["fields"].clone();
        b["id"] = "d".into();
        b["type"] = d["type"].clone();
        if d["type"].as_str().unwrap().starts_with("spi_") {
            b["cs"] = "GP17".into();
        }
        b
    };
    for d in &devices {
        let reads = d["type"].as_str().unwrap().ends_with("_read");
        let (blocks, conns) = if reads {
            (format!(r#"{},{{"id":"o","type":"outport"}}"#, block(d)), r#"["d:1","o"]"#)
        } else {
            (block(d).to_string(), r#"["c","d"]"#)
        };
        let m = model(&blocks, conns, "").unwrap_or_else(|e| panic!("{}: {e}", d["id"]));
        generate(&m).unwrap_or_else(|e| panic!("{}: {e}", d["id"]));
    }
    let mpu = devices.iter().find(|d| d["id"] == "mpu6050").unwrap();
    let outs: Vec<String> = (1..=5).map(|k| format!(r#"{{"id":"o{k}","type":"outport"}}"#)).collect();
    let conns: Vec<String> = (1..=5).map(|k| format!(r#"["d:{k}","o{k}"]"#)).collect();
    let m = model(&format!("{},{}", block(mpu), outs.join(",")), &conns.join(","), "").unwrap();
    let body = r#"
    void devices_init(void);
    i2c_device = 0x68u;
    board_init(); devices_init(); m_init(); board_start();
    i2c_regs[0] = 16000u; i2c_regs[1] = 0u; i2c_regs[2] = 0x1234u; i2c_regs[3] = 0xABCDu;  /* the set-up wrote them */
    step(1);
    printf("%.4f %.4f %.4f %.4f %.6f\n", (double)m_U.d__ax, (double)m_U.d__ay, (double)m_U.d__az, (double)m_U.d__temp, (double)m_U.d__gx);"#;
    let Some(out) = on_fake_pico(&m, "mpu", body) else { return };
    let lines: Vec<&str> = out.lines().collect();
    // awake on the gyroscope's clock, 44 Hz filter, ±250 °/s, ±2 g
    assert_eq!(&lines[..4], ["i2c 68 w 6B 01", "i2c 68 w 1A 03", "i2c 68 w 1B 00", "i2c 68 w 1C 00"], "{out}");
    assert_eq!(lines[4], "i2c 68 w 3B | i2c 68 r");
    // the fake's registers from 0x3B on: 0xABCD, 16000, 0, 0x1234, 0xABCD
    let g = 9.80665 / 16384.0;
    let want = format!(
        "{:.4} {:.4} {:.4} {:.4} {:.6}",
        -21555.0 * g,
        16000.0 * g,
        0.0,
        4660.0 / 340.0 + 36.53,
        -21555.0 * std::f64::consts::PI / 180.0 / 131.0
    );
    assert_eq!(lines.last().unwrap(), &want, "{out}");
}

#[test]
fn the_pico_takes_the_count_at_the_index_pulse() {
    let m = model(
        r#"{"id":"e","type":"encoder","pin":"GP2","pin_b":"GP3","index":"GP4","counts":400},{"id":"a","type":"outport"},{"id":"h","type":"outport"}"#,
        r#"["e:1","a"],["e:3","h"]"#,
        "",
    )
    .unwrap();
    let body = r#"
    void IO_IRQ_BANK0_Handler(void);
    static const uint32_t forward[] = { 1u << 2, 3u << 2, 2u << 2, 0u };  /* A leads */
    int k;
    board_init(); m_init(); board_start();
    printf("inte %08X\n", (unsigned)get(0x40014100u));
    for (k = 0; k < 10; ++k) {
        *raw(0xD0000004u) = forward[k % 4] | (k >= 6 && k < 8 ? 1u << 4 : 0u);  /* the index from the 7th edge */
        IO_IRQ_BANK0_Handler();
    }
    step(1); printf("%.6f %g\n", (double)m_U.e__angle, (double)m_U.e__homed);
    for (k = 9; k >= 4; --k) { *raw(0xD0000004u) = forward[k % 4]; IO_IRQ_BANK0_Handler(); }
    step(1); printf("%.6f\n", (double)m_U.e__angle);"#;
    let Some(out) = on_fake_pico(&m, "index", body) else { return };
    let lines: Vec<&str> = out.lines().collect();
    // edge interrupts of GP2, GP3 and GP4
    assert_eq!(lines[0], "inte 000CCC00");
    let q = std::f64::consts::TAU / 400.0;
    assert_eq!(lines[1], format!("{:.6} 1", 3.0 * q));
    assert_eq!(lines[2], format!("{:.6}", -2.0 * q));  /* 5 back */
}

#[test]
fn the_pico_builds_with_a_port_for_live_tuning() {
    let m = model(
        r#"{"id":"r","type":"serial_receive","signals":[{"name":"x"}]},{"id":"g","type":"gain","k":2},{"id":"t","type":"serial_transmit","signals":[{"name":"y"}],"period":0.1}"#,
        r#"["r","g"],["g","t"]"#,
        r#","tuning":true,"serial_pins":"GP5/GP4","tuning_pins":"GP1/GP0""#,
    )
    .unwrap();
    let Some(out) = on_fake_pico(&m, "two_ports", "    board_init(); m_init(); board_start(); step(1); printf(\"ok\\n\");") else { return };
    assert!(out.ends_with("ok\n"), "{out}");
    let e = numera_sim::generate(&model(r#"{"id":"r","type":"serial_receive","signals":[{"name":"x"}]},{"id":"o","type":"outport"}"#, r#"["r","o"]"#, r#","tuning":true,"serial_pins":"GP1/GP0","tuning_pins":"GP17/GP16""#).unwrap()).unwrap_err();
    assert!(e.contains("would both use UART0"), "{e}");
}
