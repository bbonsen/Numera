// updates.js: when the app looks for updates and what it says.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const U = require("../updates.js");

test("the start-up check follows the setting, and only in the desktop app", () => {
  assert.equal(U.checkAtStart(true, true), true);
  assert.equal(U.checkAtStart(undefined, true), true); // settings saved before the switch existed
  assert.equal(U.checkAtStart(false, true), false);
  assert.equal(U.checkAtStart(true, false), false); // numera web
});

test("download progress", () => {
  assert.equal(U.progressText(0, 0), "Downloading… 0.0 MB");
  assert.equal(U.progressText(3 * 1048576, 12 * 1048576), "Downloading… 3.0 MB of 12.0 MB (25 %)");
  assert.equal(U.progressText(5, 4), "Downloading… 0.0 MB of 0.0 MB (100 %)");
});

test("what a check reports", () => {
  assert.equal(U.resultText({ available: false, current: "0.7.0" }), "Numera 0.7.0 is the newest version.");
  assert.equal(U.resultText({ available: true, version: "0.8.0", current: "0.7.0" }), null);
  assert.match(U.resultText({ available: false, disabled: "No key.", page: "https://x" }), /^No key\. Download new versions from https:\/\/x\.$/);
});
