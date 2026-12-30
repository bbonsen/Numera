import test from "node:test";
import assert from "node:assert/strict";
import { generateKeyPairSync, sign, createHash, randomBytes } from "node:crypto";
import { verifySignature } from "./updater-pubkey.mjs";
import { signFailure } from "./preflight-updater.mjs";

// A minisign key pair and signature made here, in the layout `tauri signer` writes.
function keyPair() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const raw = publicKey.export({ format: "der", type: "spki" }).subarray(12);
  const id = randomBytes(8);
  const keyId = Buffer.from(id).reverse().toString("hex").toUpperCase();
  const pubText = `untrusted comment: minisign public key: ${keyId}\n${Buffer.concat([Buffer.from("Ed"), id, raw]).toString("base64")}\n`;
  return { privateKey, id, keyId, pubkey: Buffer.from(pubText).toString("base64") };
}

function signature(k, data, { alg = "ED", comment = "timestamp:1\tfile:x.txt\tversion:1.0.0" } = {}) {
  const msg = alg === "ED" ? createHash("blake2b512").update(data).digest() : data;
  const sig = sign(null, msg, k.privateKey);
  const global = sign(null, Buffer.concat([sig, Buffer.from(comment)]), k.privateKey);
  const sigLine = Buffer.concat([Buffer.from(alg), k.id, sig]).toString("base64");
  const text = `untrusted comment: signature from tauri secret key\n${sigLine}\ntrusted comment: ${comment}\n${global.toString("base64")}\n`;
  return Buffer.from(text).toString("base64");
}

test("a signature by the key's pair checks, prehashed or not", () => {
  const k = keyPair();
  const data = Buffer.from("preflight\n");
  for (const alg of ["ED", "Ed"]) assert.equal(verifySignature(k.pubkey, signature(k, data, { alg }), data).keyId, k.keyId);
});

test("another key, other data or a changed comment is refused", () => {
  const k = keyPair();
  const other = keyPair();
  const data = Buffer.from("preflight\n");
  assert.throws(() => verifySignature(other.pubkey, signature(k, data), data), /not a pair/);
  assert.throws(() => verifySignature(k.pubkey, signature(k, data), Buffer.from("other")), /does not match/);
  const sig = Buffer.from(signature(k, data), "base64").toString().replace("version:1.0.0", "version:9.9.9");
  assert.throws(() => verifySignature(k.pubkey, Buffer.from(sig).toString("base64"), data), /trusted comment/);
  assert.throws(() => verifySignature(k.pubkey, Buffer.from("nonsense").toString("base64"), data), /not a minisign signature/);
});

test("the Tauri CLI's errors name the right secret", () => {
  // the CLI's own words (Tauri CLI 2.13)
  assert.equal(signFailure("Error incorrect updater private key password: Wrong password for that key")[0], "TAURI_SIGNING_PRIVATE_KEY_PASSWORD");
  assert.equal(signFailure("Error incorrect updater private key password: Missing encoded key in secret key")[0], "TAURI_SIGNING_PRIVATE_KEY");
  assert.equal(signFailure("failed to decode base64 secret key: Invalid symbol 32, offset 3.")[0], "TAURI_SIGNING_PRIVATE_KEY");
  assert.match(signFailure("something else")[1], /another reason/);
});
