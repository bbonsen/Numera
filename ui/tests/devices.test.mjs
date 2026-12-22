// devices.js: the presets of the I²C and SPI blocks fill a block and are recognised again.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const D = require("../devices.js");

test("every preset is for an I²C or SPI block and has signals", () => {
  const ids = new Set();
  for (const d of D.DEVICES) {
    assert.ok(["i2c_read", "i2c_write", "spi_read", "spi_write"].includes(d.type), d.id);
    assert.ok(!ids.has(d.id), `${d.id} twice`);
    ids.add(d.id);
    assert.ok(d.fields.signals.length > 0, d.id);
    if (d.type.startsWith("i2c_")) assert.ok(d.fields.address >= 8 && d.fields.address <= 0x77, d.id);
  }
});

test("a preset fills the block, keeps its chip select and is matched", () => {
  const b = { id: "imu", type: "i2c_read", address: 0x48, register: 0, bytes: 4, setup: [[1, 2]], signals: [{ name: "x", start: 7, length: 16 }], status: true };
  D.apply(b, "mpu6050");
  assert.equal(b.address, 0x68);
  assert.equal(b.register, 0x3B);
  assert.deepEqual(b.setup[0], [0x6B, 1]);
  assert.equal(b.bytes, undefined);
  assert.equal(b.status, true);
  assert.equal(D.match(b).id, "mpu6050");
  b.signals[0].scale = 1;
  assert.equal(D.match(b), undefined);
  const s = { id: "adc", type: "spi_read", cs: "GP17", signals: [] };
  D.apply(s, "mcp3008");
  assert.equal(s.cs, "GP17");
  assert.equal(D.match(s).id, "mcp3008");
  assert.throws(() => D.apply(s, "mpu6050"));
});
