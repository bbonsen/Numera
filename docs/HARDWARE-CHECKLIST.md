# Checking the firmware targets on real boards

Every board's project is built and tested on a computer: host tests against fake registers and
drivers, Arm builds in CI, test benches with both halves as desktop programs. None of it has run on a
real board yet. This page lets you go through the boards in one sitting (about two hours with all of
them) and write down what you see. Each step names what to connect, what to run and what should
happen. Do the boards in any order and skip the ones you don't have.

The parts are in order of risk: **part A** connects the app to serial ports and CAN buses and needs
no board at all; **part B** flashes boards and only blinks LEDs and reads knobs; **part C** checks
the newest firmware features (encoder index pulses, a second serial port) and, last, lets the app
send to a board over CAN; **part D** times the single-precision C of the newer models on a
Nucleo and replays a run recorded from a board. Do them in that order.

Nothing here flashes a board for you: you run every command yourself.

What has **never run on real hardware** (only on fakes, pseudo-terminals and UDP):

| Feature | Tested on a computer with | Not checked |
| --- | --- | --- |
| Live serial from the app (macOS, Linux) | pseudo-terminals, UDP | a real USB serial adapter or board |
| Live serial from the app (Windows) | a type check of the code only | **anything at all**: it has never run on Windows |
| Live CAN through an slcan adapter | a pseudo-terminal playing the adapter | a real adapter on a real bus |
| Live CAN through SocketCAN (Linux) | a virtual interface (`vcan0`), when there is one | a real `can0` |
| Encoder index pulses (STM32, Pico, ESP32, Pi) | fake registers, drivers and GPIO events | a real encoder on any board |
| Second serial port for live tuning (STM32, Pico, ESP32, Pi) | fake registers and drivers | any board |
| Single-precision C of the newer models (pneumatic example, reduced PDE) | the float C built on this computer with `-Werror=double-promotion`, against the simulator; an operation and cycle count from the code | the time per step and the memory on a Cortex-M4F |
| `numera replay` of a recorded run | recordings made by the tests' fake connections | a recording of real serial or CAN traffic from a board |

## Before you start

- Numera built from this repository: `cargo build --release -p numera-cli`, then use
  `target/release/numera` (or the installed `numera`).
- For the STM32 boards and the Pico: CMake, the Arm compiler `arm-none-eabi-gcc` (with newlib) and
  OpenOCD (for the STM32 boards; the Pico flashes by drag and drop).
- For the ESP32: ESP-IDF 5.2 or later, and its shell.
- For the Raspberry Pi 4: `sudo apt install cmake gcc` on the Pi.
- Parts: a breadboard and jumper wires, a 10 kΩ potentiometer, a push button, two LEDs with 330 Ω
  resistors, a 10 kΩ resistor and a 10 µF capacitor, a multimeter. For the Pico's serial line a
  3.3 V USB serial adapter (or a Raspberry Pi Debug Probe). For CAN (optional) a 3.3 V CAN
  transceiver module (SN65HVD230) and a USB CAN adapter or a Linux computer with SocketCAN.

Make a folder for the projects and run everything from the repository:

```bash
mkdir -p hw
```

# Part A: the app's live serial and CAN, without a board

These checks use `examples/live_io_loop.nsim`: a sine wave goes out as a serial line and as CAN
message 0x200, and the receive blocks show what comes back. Open it in the app, press **Real time**,
set the end to **until Stop**, and choose the connections in the two pickers that appear next to it
(**Connections…** adds one). Before every run the app asks **Connect for this run?**: **Allow
reading** is on, **Allow writing** is off until you tick it.

The safe values: when a run ends, is stopped or fails, `send_line` sends `-7` once and `send_frame`
sends 0 once, then the port closes. Nothing is sent without **Allow writing**, not even these.

## A1. UDP to itself (nothing to connect)

In **Connections for live data**, add two connections of the kind **UDP**: one with host
`127.0.0.1`, port `17001` and local port `17001`, the other the same with `17002`. Each sends to
itself. Choose the first for the serial picker and the second for the CAN picker.

- [ ] With only **Allow reading**: both scopes stay at 99 (nothing arrives).
- [ ] With **Allow writing** too: both scopes follow the sine wave (±10, in steps of 0.01 for CAN).
- [ ] Press **Stop**: the run ends at once, with no error.

To see what is sent, change the first connection's port to `17003` and run `nc -u -l 17003` in a
terminal (now the serial scope stays at 99): the terminal shows a line every 0.1 s, and `-7` after **Stop**.

## A2. A USB serial adapter with its TX joined to its RX

**Connect:** a 3.3 V USB serial adapter alone, with a jumper wire from its **TX** to its **RX**.
Add it as a connection of the kind **Serial port** (its port, 115200 bit/s) and choose it for the
serial picker; no CAN connection.

- [ ] **Test** in the Connections dialog says it opened the port.
- [ ] With **Allow writing**: the serial scope follows the sine wave, a line every 0.1 s.
- [ ] Pull the jumper: the scope holds its last value. Put it back: it follows again.
- [ ] Unplug the adapter while it runs: the run stops with an error that names the port, within a second.

## A3. The same on Windows

**This has never run on Windows.** Repeat A2 with the adapter on a `COM` port (`COM3` or the like;
Device Manager shows it).

- [ ] The port appears in the Connections dialog, and **Test** opens it.
- [ ] The scope follows the sine wave; unplugging stops the run with an error.
- [ ] After **Stop**, another program (PuTTY) can open the port: Numera closed it.

## A4. An slcan USB CAN adapter on a bench bus

**Connect:** the adapter to a bench bus that you made yourself: a second CAN node (another adapter,
a board from part B or a Linux computer with SocketCAN) and 120 Ω at both ends. **Not a vehicle or a
machine**: the adapter acknowledges every frame on the bus as soon as it opens, also when the run
only reads. Add it as a connection of the kind **CAN bus** with the adapter's serial port and the
bus's bit rate (no interface), and choose it for the CAN picker.

- [ ] **Test** says the adapter answered.
- [ ] With only **Allow reading**: send message 0x200 from the other node (two bytes, `E8 03` is
      10.00): the CAN scope shows 10.
- [ ] With **Allow writing**: the other node sees 0x200 every 0.1 s, and after **Stop** one last
      frame `00 00`.

## A5. SocketCAN on Linux

First a virtual interface, which is safe:

```bash
sudo modprobe vcan
sudo ip link add vcan0 type vcan
sudo ip link set vcan0 mtu 72 up
NUMERA_REQUIRE_VCAN=1 cargo test -p numera-kernel frames_on_a_virtual_can_interface
candump vcan0
```

- [ ] The test passes (it sends classic, extended and CAN FD frames, and runs a model on `vcan0`).
- [ ] In the app, a **CAN bus** connection with the interface `vcan0`, with **Allow writing**: `candump`
      shows 0x200 every 0.1 s and `00 00` after **Stop**; `cansend vcan0 200#E803` makes the scope show 10.

Then a real interface on the bench bus of A4: `sudo ip link set can0 up type can bitrate 500000`,
the connection on `can0`, and the same two checks.

- [ ] The same as on `vcan0`.

# Part B: the boards

## 1. STM32F4DISCOVERY: pins and the timer (`examples/blink.nsim`)

**Connect:** only the board's mini-USB cable (ST-LINK).

```bash
numera codegen examples/blink.nsim -o hw/blink
cmake -S hw/blink -B hw/blink/build
cmake --build hw/blink/build --target flash
```

**What should happen:**

- [ ] The green LED (PD12) blinks: 0.5 s on, 0.5 s off.
- [ ] The blue LED (PD15) is on while you hold the blue user button (PA0), and off when you let go.
- [ ] After pressing the black reset button it starts again the same way.

## 2. Nucleo-F446RE: ADC, PWM, fixed point and live tuning (`examples/stm32_fixed.nsim`)

A fixed-point PI controller drives PWM on PA8 and reads its result back on PA0. An RC filter turns the
PWM into a voltage, so the loop closes on the bench.

**Connect:**

- the board's USB cable (ST-LINK and serial port);
- a 10 kΩ resistor from **D7 (PA8)** to **A0 (PA0)**, and a 10 µF capacitor from **A0** to **GND**;
- the multimeter between A0 and GND.

```bash
numera codegen examples/stm32_fixed.nsim -o hw/stm32_fixed
cmake -S hw/stm32_fixed -B hw/stm32_fixed/build
cmake --build hw/stm32_fixed/build --target flash
numera tune examples/stm32_fixed.nsim
```

(or open the model in the editor and press **Live tuning**)

**What should happen:**

- [ ] After a reset, A0 settles near **0.6 V**, and from 0.5 s on near **1.2 V** (the set point's step).
      The RC filter is slower than the model's plant, so it may overshoot a little first.
- [ ] Live tuning connects and shows the parameters; the Live tab shows `view` and the outputs.
- [ ] Change the set point's `after` to 1.5: A0 moves to about 1.5 V within a second or two.
- [ ] A triggered capture in the Live tab (trigger on the sensor) shows the step.
- [ ] Unplug the RC wire from A0 for a moment: nothing crashes, and when you put it back, A0 returns to the set point.

## 3. Nucleo-F446RE: test bench over the serial port (`examples/hil_nucleo.nsim`)

The PI controller of the tutorial runs on the board, and its motor runs on this computer. They
exchange numbers over the board's USB serial port every 10 ms.

**Connect:** only the USB cable (take the RC parts off, they are not used). Find the serial port:
`ls /dev/cu.usbmodem*` on a Mac, `/dev/ttyACM0` on Linux, `COM3` or similar on Windows.

```bash
numera hil examples/hil_nucleo.nsim --dut control -o hw/bench
cmake -S hw/bench/board -B hw/bench/board/build
cmake --build hw/bench/board/build --target flash
make -C hw/bench/bench
hw/bench/bench/hil_nucleo_bench --serial /dev/cu.usbmodemXXXX --duration 3 --log hw/bench/run.csv
numera sim hw/bench/expected.nsim --csv hw/bench/expected.csv
```

**What should happen:**

- [ ] The bench runs for 3 s without an error, and `run.csv` has 300 rows.
- [ ] Its `duty` column follows `expected.csv` within about one step: the largest difference is below
      0.08, and most rows differ by less than 0.02. (The two clocks are not in step.)

Then the same in lock-step, where the bench waits for each of the board's steps:

```bash
numera hil examples/hil_nucleo.nsim --dut control --lockstep -o hw/bench_lock
cmake -S hw/bench_lock/board -B hw/bench_lock/board/build
cmake --build hw/bench_lock/board/build --target flash
make -C hw/bench_lock/bench
hw/bench_lock/bench/hil_nucleo_bench --lockstep --serial /dev/cu.usbmodemXXXX --duration 3 --log hw/bench_lock/run.csv
numera sim hw/bench_lock/expected.nsim --csv hw/bench_lock/expected.csv
```

- [ ] `duty` matches `expected.csv` to about 1e-5 (the link sends 7 digits).
- [ ] Unplug the USB cable while it runs: the bench stops after 1 s with an error (exit code 4).

## 4. Raspberry Pi Pico: ADC, PWM, pins and serial (`examples/pico_dimmer.nsim`)

**Connect** (physical pin numbers in brackets):

- the potentiometer between **3V3 OUT** (36) and **GND** (38), its wiper to **GP26** (31);
- the push button from **GP15** (20) to **GND** (18);
- an LED with its 330 Ω resistor from **GP16** (21) to **GND** (23);
- the serial adapter: its RX to **GP0** (1), its TX to **GP1** (2), its GND to **GND** (3).

```bash
numera codegen examples/pico_dimmer.nsim -o hw/pico_dimmer
cmake -S hw/pico_dimmer -B hw/pico_dimmer/build
cmake --build hw/pico_dimmer/build
```

Hold BOOTSEL while you plug the Pico in, then copy `hw/pico_dimmer/build/pico_dimmer.uf2` onto the
RPI-RP2 drive. Open the adapter's port at 115200 bit/s in a serial terminal (`screen /dev/cu.usbserial-XXXX 115200`).

**What should happen:**

- [ ] The Pico's own LED (GP25) gets brighter as you turn the knob up: off at 0 V, full at 3.3 V.
- [ ] The LED on GP16 is on while you hold the button.
- [ ] The terminal shows a line every 0.1 s with the knob's voltage (0 to 3.3).
- [ ] Unplug and replug: it starts again by itself, without BOOTSEL.

Optional, fixed point on the Pico (`examples/pico_fixed.nsim`): its heater is the Pico's own LED (GP25),
which is not on a pin. Change `heater` to `GP16` in the model, put the 10 kΩ / 10 µF RC filter from GP16 to
GP26 (take the knob's wiper off), and build it as above.

- [ ] GP26 settles near 0.8 V, then from 0.5 s on near 1.6 V.

## 5. ESP32-DevKitC: ADC, PWM, pins and CAN (`examples/esp32_fan.nsim`)

A fan controller: the knob stands for a temperature (100 °C per volt), the fan is PWM, and the set
point comes over CAN. The alarm shows that no set point has arrived for 1 s.

**Connect:**

- the potentiometer between **3V3** and **GND**, its wiper to **GPIO34**;
- an LED with its 330 Ω resistor from **GPIO25** (the fan) to GND;
- an LED with its 330 Ω resistor from **GPIO2** (the alarm) to GND. Some boards already have an LED there.

```bash
numera codegen examples/esp32_fan.nsim -o hw/esp32_fan
cd hw/esp32_fan && idf.py build && idf.py -p /dev/cu.usbserial-XXXX flash && cd ../..
```

**What should happen without CAN:**

- [ ] The alarm LED (GPIO2) is on: no set point message, so the set point stays at its start value, 35 °C.
- [ ] The fan LED is off below about 0.35 V on the knob, gets brighter from 0.35 V, and is fully on at about 0.45 V.

With CAN (optional): a transceiver between **GPIO4 (RX)**, **GPIO5 (TX)** and the bus, 500 kbit/s, 120 Ω at both ends of the bus.

- [ ] `candump can0` (or your adapter's tool) shows message 0x201 every 0.1 s, with the temperature ×10 in its first 16 bits.
- [ ] Send 0x200 with one byte, 40: the alarm goes off, and the fan starts only above about 0.40 V. Stop sending: the alarm comes back after 1 s.

## 6. Raspberry Pi 4: PWM and pins under Linux (`examples/pi_lamp.nsim`)

**Connect** (header pin numbers in brackets):

- an LED with its 330 Ω resistor from **GPIO18** (12) to **GND** (14);
- an LED with its 330 Ω resistor from **GPIO27** (13) to **GND** (9);
- the push button from **GPIO17** (11) to **GND** (6).

Once, on the Pi: add `dtparam=audio=off` and `dtoverlay=pwm,pin=18,func=2` to
`/boot/firmware/config.txt` and restart. Then copy the project to the Pi and build it there:

```bash
numera codegen examples/pi_lamp.nsim -o hw/pi_lamp
scp -r hw/pi_lamp pi@raspberrypi.local:
ssh pi@raspberrypi.local 'cd pi_lamp && cmake -B build && cmake --build build && sudo ./build/pi_lamp'
```

**What should happen:**

- [ ] The LED on GPIO18 "breathes": brighter and dimmer twice a second.
- [ ] The LED on GPIO27 is on while you hold the button.
- [ ] Ctrl+C stops it; it prints how many steps came late (a few at most).

# Part C: encoder index pulses, a second serial port, and the app on a board

## 7. Encoder index pulses, on every board

The encoder pins are for 3.3 V. **Most industrial encoders run on 5 V or 24 V**: use one for 3.3 V,
or a level shifter, or you may damage the board (the Pico, the ESP32 and the Pi take 3.3 V at most;
check the STM32's datasheet for the pins you use). Start with push buttons instead of an encoder:
they cannot break anything.

Make a model per board from `examples/nucleo_encoder.nsim`: change `board`, the pins as in the
table, and set `tuning` to false (step 8 is about live tuning). On the Nucleo you can also use the
example as it is:

| Board | A | B | Index | `homed` LED | serial lines |
| --- | --- | --- | --- | --- | --- |
| Nucleo-F446RE | PB6 | PB7 | PC4 | PA5 (the green LED) | the USB cable, 115200 bit/s |
| Pico | GP2 | GP3 | GP4 | GP25 | an adapter on GP0/GP1 |
| ESP32-DevKitC | GPIO32 | GPIO33 | GPIO25 | GPIO2 | the USB cable |
| Raspberry Pi 4 | GPIO5 | GPIO6 | GPIO13 | GPIO27 with an LED | `/dev/serial0` or `--serial` |

**With buttons first:** three buttons from A, B and the index pin to GND (the pins pull up). Press
A, then B, release A, release B: that is one cycle, four counts. Open the serial port in a terminal:
a line every 0.1 s with the angle in degrees and `homed`.

- [ ] Each cycle moves the angle by 0.6° (4 of 2400 counts); the cycle with B first moves it back.
      (A bouncing button may add a count and take it back at once; the result stays right.)
- [ ] `homed` is 0 and the LED off until you press the index button; then the angle reads 0 and
      the LED is on. A second press of the index button changes nothing (`index_mode` is `first`).
- [ ] Set `index_mode` to `reset`, rebuild: every press of the index button sets the angle to 0.
      Set it to `latch` and connect `wheel:4`: the angle goes on, and `at_index` holds the angle of the last press.

**Then with an encoder** (3.3 V, with an index output; set `counts` to 4 × its lines):

- [ ] Turning slowly forward: the angle reaches 0 at the same place on every turn (in `reset` mode),
      within a count. Turning backward through the index: just below 0 there.
- [ ] Turning fast (as fast as you can by hand, or on a motor): no lost counts on the STM32 and the ESP32
      (the hardware counts); on the Pico and the Pi a turn may come back a few counts off at high speed.
- [ ] ESP32 in `reset` mode, turning fast: the zero lies up to one step's worth of turning
      (speed × dt) after the index mark, because the ESP32 takes the index at the next step. Turning
      slowly it should sit on the mark. Write down how far off it is at a few speeds.

## 8. A second serial port for live tuning (`examples/nucleo_encoder.nsim`)

The serial blocks use the USB cable (PA3/PA2) and live tuning a USB serial adapter on **PA10/PA9**.

**Connect:** the USB cable, and the adapter's RX to **PA9 (D8)**, its TX to **PA10 (D2)**, GND to GND.

```bash
numera codegen examples/nucleo_encoder.nsim -o hw/nucleo_encoder
cmake -S hw/nucleo_encoder -B hw/nucleo_encoder/build
cmake --build hw/nucleo_encoder/build --target flash
numera tune examples/nucleo_encoder.nsim --port /dev/cu.usbserial-XXXX
```

Give `--port` the **adapter's** port, not the board's (in the app: choose the adapter's port when
you connect live tuning).

- [ ] The board's USB port shows the lines of `report` (in a terminal) while live tuning runs on the adapter.
- [ ] Change `degrees.k` to 1 in live tuning: the lines show radians from then on.
- [ ] Set `tuning_pins` to `PA3/PA2` as well and generate again: Numera refuses, saying both would use PA3/PA2.

On the Pico, the ESP32 and the Pi: the same with the pins of the table in step 7 (the Pico needs
two adapters; on the Pi start the program with `--tuning /dev/ttyUSB0`).

- [ ] Each board answers live tuning on the second port while its serial lines keep coming on the first.

## 9. The app sends to a board over CAN (`examples/esp32_fan.nsim`)

The only step where the app drives a board's output. Do step 5 first, with its CAN transceiver.

Make a model in the app with a **CAN transmit** of message 0x200, one 8-bit signal from a constant
of 40, and `safe` 35; connect the computer to the ESP32's bus with the adapter of A4 (or `can0`
of A5), choose it for the CAN picker, and run in **Real time** with **Allow writing**.

- [ ] The ESP32's alarm goes off, and its fan starts only above about 0.40 V on the knob.
- [ ] **Stop**: the last frame sets 35, and 1 s later the alarm comes back (no more messages).
- [ ] Pull the adapter out while it runs: the app stops with an error; the ESP32 raises its alarm after 1 s.

# Part D: single precision on a Cortex-M4F, and replaying a run from a board

## 10. The pneumatic example in float on the Nucleo-F446RE

The pneumatic cylinder (`examples/pneumatic_cylinder.nsim`) with the fixed-step implicit solver,
as generated C in `float`, on the Cortex-M4F. On the computer it stays within 1.5e-4 of the
simulator. The estimate in NOTES.md says a step takes about 0.3–0.7 ms at 168 MHz, so it does not
keep up at dt = 0.1 ms. That is only an estimate. Only the board can show the real time per step,
so this step measures it: first at 0.1 ms, where overruns are expected, then at slower steps.

Copy the example to `hw/pneumatic.nsim` and edit it:
- set `"solver": "ros2"` and `"dt": 0.0001`;
- add `"target": {"board": "nucleo_f446re", "precision": "single"}`;
- change the four `scope` blocks to `outport`.

```bash
numera codegen hw/pneumatic.nsim -o hw/pneumatic
cmake -S hw/pneumatic -B hw/pneumatic/build
cmake --build hw/pneumatic/build --target flash
arm-none-eabi-size hw/pneumatic/build/pneumatic_cylinder.elf
```

Let it run for 10 s, then read the counters with OpenOCD running (`openocd -f interface/stlink.cfg -f target/stm32f4x.cfg`):

```bash
arm-none-eabi-gdb hw/pneumatic/build/pneumatic_cylinder.elf -batch -ex "target extended-remote :3333" -ex "print steps" -ex "print overruns" -ex "print pneumatic_cylinder_fault"
```

- [ ] `pneumatic_cylinder_fault` is 0 (no singular matrix, nothing that is not a number). Write down
      `steps` and `overruns`: the estimate expects `overruns` to grow at 0.1 ms.
- [ ] Set `"dt"` to 0.0005, then 0.001, generate and flash again each time. Write down the smallest
      dt at which `overruns` stays 0 for 10 s: the time per step lies between it and the one before.
      The estimate says 0.0005 is borderline and 0.001 keeps up.
- [ ] Write down the `text` and `bss` sizes that `arm-none-eabi-size` prints, for comparison with
      the computer's numbers in NOTES.md.
- [ ] The same with `"precision": "double"` at dt 0.001: write down whether `overruns` grows. The
      M4F computes double in software, so it is expected to be several times slower.

## 11. A run recorded from a board, replayed through its C

This needs step 5 (ESP32 with CAN) or step 8 (Nucleo with serial lines) working.

In the app, make a model that receives the board's messages: the ESP32's 0x201 (temperature ×10,
16 bits) or the Nucleo's `report` lines. Pass the value through a gain to an outport. Run it in
**Real time** with **Record** on for about 10 s, then:

```bash
numera replay hw/app_model.nsim hw/run.nrec -o hw/replay
```

- [ ] The report ends with "the C agrees with the simulator", and the inputs line names the
      receive block's signals (and `new`, `timed_out` where the block has `status`).
- [ ] Change the gain in the app while it records, then replay again: the report lists a
      "parameter change before step …", and the C still agrees.
- [ ] Unplug the board for 2 s while it records: the replay still agrees. The timeout shows in
      `timed_out` as it did in the live run.

## What to report back

For each box: ticked, or what happened instead (a photo of the terminal or the multimeter helps).
For a board that does not start at all, the output of the flash command and whether the board's
own power LED is on.
