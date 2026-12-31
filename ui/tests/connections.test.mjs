// connections.js: the plain parts of the Connections dialog.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const C = require("../connections.js");

test("hosts and this computer", () => {
  assert.equal(C.hostOf("mqtt://192.168.1.5:1883"), "192.168.1.5");
  assert.equal(C.hostOf("http://[::1]:8080/x"), "::1");
  assert.equal(C.hostOf("broker"), "");
  assert.ok(C.hostIsLocal("localhost") && C.hostIsLocal("127.0.0.1") && C.hostIsLocal("::1"));
  assert.ok(!C.hostIsLocal("192.168.1.5") && !C.hostIsLocal("broker.local"));
});

test("addresses, plain and encrypted", () => {
  assert.equal(C.addressNote("mqtt", "mqtts://b:8883"), null);
  assert.equal(C.addressNote("http", "https://b"), null);
  assert.match(C.addressNote("http", "ftp://b").error, /http:\/\/ or https:\/\//);
  assert.ok(C.isEncrypted("mqtts://b") && C.isEncrypted("https://b") && !C.isEncrypted("http://b"));
  assert.match(C.addressNote("mqtt", "b:1883").error, /mqtt:\/\/host:port/);
  assert.equal(C.addressNote("mqtt", "mqtt://b"), null);
  assert.equal(C.addressNote("serial", "COM3"), null);
});

test("a password to another computer is warned about", () => {
  assert.match(C.plainSecretWarning("mqtt", "mqtt://10.0.0.7", { password: true }), /password would go unencrypted to 10\.0\.0\.7/);
  assert.match(C.plainSecretWarning("http", "http://srv", { password: true, token: true }), /password and the token .* them/);
  assert.equal(C.plainSecretWarning("mqtt", "mqtt://localhost", { password: true }), "");
  assert.equal(C.plainSecretWarning("mqtt", "mqtt://10.0.0.7", { password: false }), "");
  assert.equal(C.plainSecretWarning("mqtt", "mqtts://10.0.0.7", { password: true }), "");
});

test("the form's values become settings; an empty secret keeps the stored one", () => {
  const s = C.formToSettings("mqtt", { url: " mqtt://b ", username: "ada", password: "", client_id: "", keep_alive: "10", clean_session: false });
  assert.deepEqual(s, { url: "mqtt://b", username: "ada", client_id: null, keep_alive: 10, clean_session: false, ca_file: null, client_cert: null, client_key: null });
  assert.equal(C.formToSettings("mqtt", { password: "pw" }).password, "pw");
  assert.equal(C.formToSettings("mqtt", { password: "pw" }, {}, { password: true }).password, "");
});

test("a run's plan as lines", () => {
  const lines = C.planLines({ links: [
    { connection: "Broker", address: "mqtt://b:1883", exists: true, reads: ["plant/temp"], writes: ["plant/heater"], warnings: ["the password goes unencrypted to b"] },
    { connection: "Gone", exists: false, reads: ["x"], writes: [] },
  ] });
  assert.deepEqual(lines.map((l) => l.text), [
    "Reads plant/temp from Broker (mqtt://b:1883)",
    "Writes plant/heater to Broker (mqtt://b:1883)",
    "the password goes unencrypted to b",
    "“Gone” is not a connection on this computer.",
    "Reads x from Gone",
  ]);
});
