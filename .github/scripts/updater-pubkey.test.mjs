import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parsePubkey, withPubkey, CONF } from "./updater-pubkey.mjs";

// A made-up key in minisign's layout: "Ed", the key id (little-endian), 32 key bytes.
const id = Buffer.from("0123456789ABCDEF", "hex").reverse();
const pub = Buffer.concat([Buffer.from("Ed"), id, Buffer.alloc(32, 7)]).toString("base64");
const twoLines = `untrusted comment: minisign public key: 0123456789ABCDEF\n${pub}\n`;
const b64 = Buffer.from(twoLines).toString("base64");

test("reads the .pub file's base64 line and the decoded form alike", () => {
  for (const input of [b64, `${b64}\n`, twoLines]) {
    const k = parsePubkey(input);
    assert.equal(k.keyId, "0123456789ABCDEF");
    assert.equal(k.pubkey, b64);
  }
});

test("refuses a private key", () => {
  const secret = Buffer.concat([Buffer.from("Edsc"), Buffer.alloc(154, 1)]).toString("base64");
  const asText = `untrusted comment: rsign encrypted secret key\n${secret}\n`;
  assert.throws(() => parsePubkey(asText), /PRIVATE/);
  assert.throws(() => parsePubkey(Buffer.from(asText).toString("base64")), /PRIVATE/);
  const noComment = `untrusted comment: minisign key\n${secret}\n`;
  assert.throws(() => parsePubkey(noComment), /PRIVATE/);
});

test("refuses what is not a key", () => {
  assert.throws(() => parsePubkey(""), /empty/);
  assert.throws(() => parsePubkey("not base64 at all!"), /neither/);
  assert.throws(() => parsePubkey(Buffer.from("hello").toString("base64")), /untrusted comment/);
});

test("changes only the pubkey line of tauri.conf.json", () => {
  const conf = readFileSync(CONF, "utf8");
  const out = withPubkey(conf, b64);
  assert.equal(JSON.parse(out).plugins.updater.pubkey, b64);
  const diff = conf.split("\n").filter((l, i) => l !== out.split("\n")[i]);
  assert.equal(diff.length, 1);
  assert.match(diff[0], /"pubkey"/);
  assert.equal(conf.split("\n").length, out.split("\n").length);
});

test("the key in tauri.conf.json is empty or a public key", () => {
  const key = JSON.parse(readFileSync(CONF, "utf8")).plugins.updater.pubkey;
  if (key.trim()) assert.doesNotThrow(() => parsePubkey(key));
});
