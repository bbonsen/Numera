// node --test .github/scripts/
import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { config, manifests, checkLog, OLD, NEW, IDENTIFIER } from "./update-e2e.mjs";

const { failureText } = createRequire(import.meta.url)("../../ui/updates.js");
const check = (kase, lines) => checkLog(kase, lines, failureText);
const start = (version = OLD) => ({ step: "start", version, kind: "nsis" });
const offer = (version = NEW, fits = true) => ({ step: "check", available: true, version, fits, url: "http://127.0.0.1:1/x.exe" });

test("a test build has its own identifier, the test key and only the local endpoint", () => {
  const c = config(OLD, "cHVi\n", 4321);
  assert.equal(c.identifier, IDENTIFIER);
  assert.notEqual(c.identifier, "org.numera.desktop");
  assert.equal(c.plugins.updater.pubkey, "cHVi");
  assert.deepEqual(c.plugins.updater.endpoints, ["http://127.0.0.1:4321/latest.json"]);
  assert.equal(c.bundle.createUpdaterArtifacts, true);
});

test("each case's manifest differs from the good one in one thing", () => {
  const good = { version: NEW, notes: "", pub_date: "", platforms: { "windows-x86_64": { url: "http://127.0.0.1:9/a.exe", signature: "s" } } };
  const m = manifests(good, 9);
  assert.equal(m.wrongkey.platforms["windows-x86_64"].url, "http://127.0.0.1:9/wrong/a.exe");
  assert.equal(m.changed.platforms["windows-x86_64"].url, "http://127.0.0.1:9/changed/a.exe");
  assert.equal(m.older.version, "0.9.0");
  assert.equal(m.same.version, OLD);
  assert.equal(m.mismatch.version, "1.0.5");
  assert.equal(good.version, NEW, "the good one is left as it was");
});

test("the logs the self-test writes are judged as the workflow needs", () => {
  // the plugin's own texts, as macOS gave them in a local run
  assert.equal(check("wrongkey", [start(), offer(), { step: "refused", error: "The signature was created with a different key than the one provided" }]), null);
  assert.equal(check("changed", [start(), offer(), { step: "refused", error: "The signature verification failed" }]), null);
  assert.equal(check("mismatch", [start(), offer("1.0.5"), { step: "refused", error: "The update was signed for version 1.0.1 but the update endpoint announced version 1.0.5. The endpoint response may have been tampered with to force installing a different release." }]), null);
  assert.equal(check("older", [start(), { step: "check", available: false }]), null);
  assert.equal(check("good", [start(), offer(), { step: "downloaded" }, { step: "installing" }]), null);
  assert.equal(check("after", [start(NEW), { step: "check", available: false }]), null);
  // and what must fail
  assert.match(check("wrongkey", [start(), offer(), { step: "downloaded" }, { step: "installing" }]), /not refused/);
  assert.match(check("changed", [start(), offer(), { step: "refused", error: "error sending request" }]), /another reason/);
  assert.match(check("good", [start(), offer(NEW, false)]), /does not fit/);
  assert.match(check("older", [start(), offer("0.9.0")]), /was offered/);
  assert.match(check("after", [start(OLD), { step: "check", available: false }]), /not 1\.0\.1/);
  assert.match(check("good", []), /wrote nothing/);
  assert.match(check("wrongkey", [start(NEW)]), /earlier case/);
});
