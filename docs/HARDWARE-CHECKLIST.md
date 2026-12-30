# Checking the firmware targets on real boards

Every board's project is built and tested on a computer: host tests against fake registers and
drivers, Arm builds in CI, test benches with both halves as desktop programs. None of it has run on a
real board yet. This page lets you go through the boards in one sitting (about two hours with all of
them) and write down what you see. Each step names what to connect, what to run and what should
happen. Do the boards in any order and skip the ones you don't have.

Nothing here flashes a board for you: you run every command yourself.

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

## What to report back

For each box: ticked, or what happened instead (a photo of the terminal or the multimeter helps).
For a board that does not start at all, the output of the flash command and whether the board's
own power LED is on.
