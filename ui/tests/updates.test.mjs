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

test("a copy that cannot install an update still hears of it", () => {
  const t = U.resultText({ available: false, newer: "0.8.0", disabled: "Installed from a .deb …", page: "https://x" });
  assert.equal(t, "Numera 0.8.0 is available. Installed from a .deb … Download new versions from https://x.");
  // the page is not named twice
  assert.equal(U.resultText({ available: false, disabled: "Get it from https://x.", page: "https://x" }), "Get it from https://x.");
});

test("versions compare as semver", () => {
  const c = U.compareVersions;
  assert.ok(c("0.7.0", "0.6.0") > 0);
  assert.ok(c("v0.10.0", "0.9.9") > 0);
  assert.ok(c("1.0.0", "1.0.0-rc.1") > 0);
  assert.ok(c("1.0.0-rc.10", "1.0.0-rc.9") > 0);
  assert.ok(c("1.0.0-beta", "1.0.0-alpha.3") > 0);
  assert.ok(c("1.0.0-alpha.1", "1.0.0-alpha") > 0);
  assert.equal(c("0.6.0+build.5", "v0.6.0"), 0);
});

const RELEASES = [
  { tag_name: "v0.9.0-rc.1", prerelease: true, body: "rc" },
  { tag_name: "v0.8.0", body: "eight" },
  { tag_name: "v0.7.1", body: "seven-one" },
  { tag_name: "v0.8.0-rc.1", prerelease: true, body: "eight rc" },
  { tag_name: "v0.7.0", body: "seven" },
  { tag_name: "v0.8.1", draft: true, body: "draft" },
  { tag_name: "v0.6.0", body: "six" },
];

test("What's New lists the versions skipped, newest first", () => {
  const tags = (from, to) => U.releasesBetween(RELEASES, from, to).map((r) => r.tag_name);
  assert.deepEqual(tags("0.6.0", "0.8.0"), ["v0.8.0", "v0.7.1", "v0.7.0"]); // no pre-releases, no drafts
  assert.deepEqual(tags("0.7.1", "0.8.0"), ["v0.8.0"]);
  assert.deepEqual(tags(null, "0.7.1"), ["v0.7.1"]); // Help ▸ What's New: this version only
  // a pre-release user sees pre-releases too
  assert.deepEqual(tags("0.8.0", "0.9.0-rc.1"), ["v0.9.0-rc.1"]);
  assert.deepEqual(U.releasesBetween(undefined, "0.6.0", "0.8.0"), []);
});

test("What's New follows an update only", () => {
  assert.equal(U.updatedSince(null, "0.8.0"), false); // first start, or before this existed
  assert.equal(U.updatedSince("0.8.0", "0.8.0"), false);
  assert.equal(U.updatedSince("0.7.0", "0.8.0"), true);
  assert.equal(U.updatedSince("0.9.0", "0.8.0"), false); // went back by hand
});

test("release notes: headings, bullets, bold and code, never HTML", () => {
  const md = "## What's new\r\n\r\n**Fixes from an outside review**\nAn independent review found\n45 bugs.\n\n- **Control toolbox:** `bode` and [docs](https://x)\n  wraps on\n* second <b>item</b>\n\n---\n1. numbered ![pic](a.png)";
  const b = U.noteBlocks(md);
  assert.deepEqual(b.map((x) => x.kind), ["h", "p", "li", "li", "hr", "li"]);
  assert.deepEqual(b[0].spans, [{ text: "What's new" }]);
  assert.deepEqual(b[1].spans, [{ text: "Fixes from an outside review", strong: true }, { text: " An independent review found 45 bugs." }]);
  assert.deepEqual(b[2].spans, [{ text: "Control toolbox:", strong: true }, { text: " " }, { text: "bode", code: true }, { text: " and docs wraps on" }]);
  assert.deepEqual(b[3].spans, [{ text: "second item" }]);
  assert.deepEqual(b[5].spans, [{ text: "numbered pic" }]);
  assert.deepEqual(U.noteBlocks(""), []);
  assert.deepEqual(U.noteBlocks("<script>alert(1)</script>plain").map((x) => x.spans), [[{ text: "alert(1)plain" }]]);
});

test("release notes: the download table and its section are left out, the next release is kept", () => {
  const rel = "## What's new\n\n- one\n\n## Download\n\n| | |\n|---|---|\n| macOS | [x.dmg](https://x) |\n\nThe Windows build isn't signed yet.\n\n**Full changelog:** https://x";
  const md = `# Numera 1.0.1\n\n${rel}\n\n---\n\n# Numera 1.0.0\n\n${rel}`;
  const b = U.noteBlocks(md);
  assert.deepEqual(b.map((x) => x.kind), ["h", "h", "li", "hr", "h", "h", "li"]);
  assert.deepEqual(b[4].spans, [{ text: "Numera 1.0.0" }]);
  // a table elsewhere is left out too, the text around it kept
  assert.deepEqual(U.noteBlocks("before\n| a | b |\n|---|---|\nafter").map((x) => x.spans[0].text), ["before", "after"]);
});

test("a refused update says why, in plain words", () => {
  const f = (e) => U.failureText(e, "1.0.0", "https://x");
  // the plugin's texts, as Tauri's updater gives them
  assert.match(f("The signature verification failed"), /not signed with Numera's update key/);
  assert.match(f("The signature was created with a different key than the one provided"), /not signed with Numera's update key/);
  assert.match(f("The update was signed for version 0.9.1 but the update endpoint announced version 0.9.5. The endpoint response may have been tampered with to force installing a different release."), /signed for another version than the 1\.0\.0/);
  assert.match(f("invalid updater binary format"), /not the kind of installer/);
  assert.match(f("Authentication failed or was cancelled"), /password was not given/);
  const lost = f("failed to install the update and to restore the previous app, which was left at /tmp/x");
  assert.match(lost, /could not be put back/);
  assert.doesNotMatch(lost, /not changed/);
  // every answer keeps the details, says nothing changed and where to get it
  const r = f("error sending request for url (http://127.0.0.1:1/x)");
  assert.equal(r, "The update could not be downloaded or installed. Numera was not changed; you can download Numera 1.0.0 from https://x. Details: error sending request for url (http://127.0.0.1:1/x).");
});

test("a restart for an update says what it stops, and nothing when nothing runs", () => {
  assert.equal(U.runsToStop(null), null);
  assert.equal(U.runsToStop({ code: false, simulations: 0, realtime: 0 }), null);
  const rt = U.runsToStop({ code: false, simulations: 1, realtime: 1 });
  assert.deepEqual(rt.items, ["the real-time simulation"]);
  assert.match(rt.hint, /safe values/);
  const both = U.runsToStop({ code: true, simulations: 3, realtime: 1 });
  assert.deepEqual(both.items, ["the code that is running", "3 simulations (1 in real time)"]);
  assert.match(U.runsToStop({ code: true, simulations: 0 }).hint, /Stop button/);
  assert.match(U.runsToStop({ simulations: 2, realtime: 0 }).hint, /not kept/);
  // the update refused because a simulation would not stop: that message itself, nothing installed
  const t = "A simulation did not stop in time, so the update was not installed. Stop it, then choose Install and Restart again.";
  assert.equal(U.failureText(t, "1.0.0", "https://x"), t);
});
