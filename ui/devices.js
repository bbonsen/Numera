// Ready-made settings of the I²C and SPI blocks for common chips: the address, the register
// sequence that sets the chip up, the register read and its signals in SI units. Choosing one
// in a block's properties fills these fields; the generated C then carries the sequences. The
// table between the JSON markers is plain JSON: the Rust tests read it from this file.
(function (root) {
  "use strict";
  const DEVICES = /* JSON */ [
    {
      "id": "tmp102", "type": "i2c_read", "label": "TMP102 temperature (°C)",
      "fields": { "address": 72, "register": 0,
        "signals": [{ "name": "temp", "start": 7, "length": 12, "order": "big", "signed": true, "scale": 0.0625 }] }
    },
    {
      "id": "lm75", "type": "i2c_read", "label": "LM75 temperature (°C)",
      "fields": { "address": 72, "register": 0,
        "signals": [{ "name": "temp", "start": 7, "length": 16, "order": "big", "signed": true, "scale": 0.00390625 }] }
    },
    {
      "id": "mcp9808", "type": "i2c_read", "label": "MCP9808 temperature (°C)",
      "fields": { "address": 24, "register": 5,
        "signals": [{ "name": "temp", "start": 4, "length": 13, "order": "big", "signed": true, "scale": 0.0625 }] }
    },
    {
      "id": "ads1115", "type": "i2c_read", "label": "ADS1115 converter, AIN0 (V, ±4.096 V, 860/s)",
      "fields": { "address": 72, "register": 0, "setup": [[1, 66, 227]],
        "signals": [{ "name": "volts", "start": 7, "length": 16, "order": "big", "signed": true, "scale": 0.000125 }] }
    },
    {
      "id": "ina219_current", "type": "i2c_read", "label": "INA219 current (A, 0.1 Ω shunt)",
      "fields": { "address": 64, "register": 1,
        "signals": [{ "name": "current", "start": 7, "length": 16, "order": "big", "signed": true, "scale": 0.0001 }] }
    },
    {
      "id": "ina219_voltage", "type": "i2c_read", "label": "INA219 bus voltage (V)",
      "fields": { "address": 64, "register": 2,
        "signals": [{ "name": "volts", "start": 7, "length": 13, "order": "big", "scale": 0.004 }] }
    },
    {
      "id": "mpu6050", "type": "i2c_read", "label": "MPU-6050 accelerometer and gyroscope (m/s², rad/s, °C)",
      "fields": { "address": 104, "register": 59, "setup": [[107, 1], [26, 3], [27, 0], [28, 0]],
        "signals": [
          { "name": "ax", "start": 7, "length": 16, "order": "big", "signed": true, "scale": 0.000598550415039 },
          { "name": "ay", "start": 23, "length": 16, "order": "big", "signed": true, "scale": 0.000598550415039 },
          { "name": "az", "start": 39, "length": 16, "order": "big", "signed": true, "scale": 0.000598550415039 },
          { "name": "temp", "start": 55, "length": 16, "order": "big", "signed": true, "scale": 0.00294117647059, "offset": 36.53 },
          { "name": "gx", "start": 71, "length": 16, "order": "big", "signed": true, "scale": 0.000133231241809 },
          { "name": "gy", "start": 87, "length": 16, "order": "big", "signed": true, "scale": 0.000133231241809 },
          { "name": "gz", "start": 103, "length": 16, "order": "big", "signed": true, "scale": 0.000133231241809 }] }
    },
    {
      "id": "mcp3008", "type": "spi_read", "label": "MCP3008 converter, CH0 (V, 3.3 V reference)",
      "fields": { "mode": 0, "frequency": 1000000, "command": [1, 128, 0],
        "signals": [{ "name": "volts", "start": 9, "length": 10, "order": "big", "scale": 0.00322265625 }] }
    },
    {
      "id": "mcp3208", "type": "spi_read", "label": "MCP3208 converter, CH0 (V, 3.3 V reference)",
      "fields": { "mode": 0, "frequency": 1000000, "command": [6, 0, 0],
        "signals": [{ "name": "volts", "start": 11, "length": 12, "order": "big", "scale": 0.0008056640625 }] }
    },
    {
      "id": "max31855", "type": "spi_read", "label": "MAX31855 thermocouple (°C, fault)",
      "fields": { "mode": 0, "frequency": 1000000, "command": [],
        "signals": [
          { "name": "temp", "start": 7, "length": 14, "order": "big", "signed": true, "scale": 0.25 },
          { "name": "fault", "start": 8, "length": 1, "order": "big" }] }
    },
    {
      "id": "mcp4921", "type": "spi_write", "label": "MCP4921 converter out (V, 3.3 V reference)",
      "fields": { "mode": 0, "frequency": 1000000, "command": [48, 0],
        "signals": [{ "name": "volts", "start": 3, "length": 12, "order": "big", "scale": 0.0008056640625 }] }
    }
  ] /* end JSON */;

  /** The presets for blocks of `type`. */
  function forType(type) {
    return DEVICES.filter((d) => d.type === type);
  }

  /** The preset the block's fields match, or undefined. */
  function match(b) {
    const same = (x, y) => JSON.stringify(x ?? null) === JSON.stringify(y ?? null);
    return forType(b.type).find((d) => Object.keys(d.fields).every((k) => same(b[k], d.fields[k])) && same(b.setup, d.fields.setup));
  }

  /** Sets the block's fields as the preset `id` has them; the pins (chip select) stay. */
  function apply(b, id) {
    const d = DEVICES.find((x) => x.id === id && x.type === b.type);
    if (!d) throw new Error(`no device ${id} for ${b.type}`);
    delete b.setup;
    delete b.bytes;
    for (const [k, v] of Object.entries(d.fields)) b[k] = JSON.parse(JSON.stringify(v));
    return b;
  }

  const api = { DEVICES, forType, match, apply };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.NumeraDevices = api;
})(typeof window !== "undefined" ? window : globalThis);
