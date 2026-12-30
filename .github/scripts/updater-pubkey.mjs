#!/usr/bin/env node
// Puts the update-signing public key into the desktop app (plugins.updater.pubkey in
// crates/numera-app/tauri.conf.json), after checking that it is a minisign public key and not
// the private key by mistake:
//
//   node .github/scripts/updater-pubkey.mjs ~/.tauri/numera-updater.key.pub
//   node .github/scripts/updater-pubkey.mjs --check      (exit 1 when the key in the file is wrong)
//
// The argument is the `.pub` file `tauri signer generate` wrote (one base64 line), or that line
// itself, or the decoded two-line minisign form. Only the pubkey line of the file changes. The
// release workflow runs --check before it builds anything signed.

import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { createHash, createPublicKey, verify as cryptoVerify } from "node:crypto";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, join } from "node:path";

// NUMERA_TAURI_CONF points elsewhere, for tests
export const CONF = process.env.NUMERA_TAURI_CONF || join(dirname(fileURLToPath(import.meta.url)), "../../crates/numera-app/tauri.conf.json");

/**
 * Reads a public key in any of the forms above.
 * @returns {{ pubkey: string, keyId: string }} the base64 form tauri.conf.json takes, and the key id
 */
export function parsePubkey(input) {
  let text = input.trim();
  if (!text) throw new Error("the key is empty");
  if (!text.startsWith("untrusted comment:")) {
    if (!/^[A-Za-z0-9+/=\s]+$/.test(text)) throw new Error("the key is neither base64 nor a minisign key");
    text = Buffer.from(text.replace(/\s+/g, ""), "base64").toString("utf8").trim();
  }
  const lines = text.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  if (!lines[0]?.startsWith("untrusted comment:")) throw new Error("not a minisign key (no 'untrusted comment:' line)");
  if (/secret key/i.test(lines[0])) throw new Error("this is the PRIVATE key: use the .pub file, and keep this one secret");
  if (lines.length !== 2) throw new Error(`a minisign public key has 2 lines, this has ${lines.length}`);
  const raw = Buffer.from(lines[1], "base64");
  // signature algorithm "Ed", 8 bytes key id, 32 bytes Ed25519 public key
  if (raw.length !== 42) {
    throw new Error(raw.length > 42 ? "this looks like a PRIVATE key (too long): use the .pub file" : `the key is ${raw.length} bytes, not 42`);
  }
  if (raw.subarray(0, 2).toString("latin1") !== "Ed") throw new Error("not an Ed25519 minisign key");
  const keyId = Buffer.from(raw.subarray(2, 10)).reverse().toString("hex").toUpperCase();
  return { pubkey: Buffer.from(lines.join("\n") + "\n", "utf8").toString("base64"), keyId };
}

/**
 * Checks a minisign signature (the base64 `.sig` text `tauri signer sign` writes) of `data`
 * against a public key in the form tauri.conf.json holds, as the updater plugin does: the key
 * ids must agree, the signature must cover the data (BLAKE2b-512 prehashed for "ED"), and the
 * global signature must cover the trusted comment.
 * @returns {{ keyId: string, signedBy: string }}
 */
export function verifySignature(pubkeyB64, sigB64, data) {
  const { keyId } = parsePubkey(pubkeyB64);
  const lines = Buffer.from(sigB64.trim(), "base64").toString("utf8").split(/\r?\n/);
  const [, sigLine, trusted, globalLine] = lines;
  if (!sigLine || !trusted?.startsWith("trusted comment: ") || !globalLine) throw new Error("not a minisign signature");
  const sig = Buffer.from(sigLine, "base64");
  if (sig.length !== 74) throw new Error(`the signature is ${sig.length} bytes, not 74`);
  const alg = sig.subarray(0, 2).toString("latin1");
  const signedBy = Buffer.from(sig.subarray(2, 10)).reverse().toString("hex").toUpperCase();
  if (signedBy !== keyId) throw new Error(`signed by key ${signedBy}, but the public key is ${keyId}: they are not a pair`);
  const pub = Buffer.from(Buffer.from(Buffer.from(pubkeyB64, "base64").toString("utf8").trim().split(/\r?\n/)[1], "base64").subarray(10));
  const key = createPublicKey({ key: Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), pub]), format: "der", type: "spki" });
  const message = alg === "ED" ? createHash("blake2b512").update(data).digest() : alg === "Ed" ? Buffer.from(data) : null;
  if (!message) throw new Error(`unknown signature algorithm ${JSON.stringify(alg)}`);
  if (!cryptoVerify(null, message, key, sig.subarray(10))) throw new Error("the signature does not match the data and key");
  const comment = Buffer.from(trusted.slice("trusted comment: ".length), "utf8");
  if (!cryptoVerify(null, Buffer.concat([sig.subarray(10), comment]), key, Buffer.from(globalLine, "base64"))) {
    throw new Error("the trusted comment's signature does not match");
  }
  return { keyId, signedBy };
}

/** The config text with its pubkey replaced; every other byte stays. */
export function withPubkey(confText, pubkey) {
  const re = /("pubkey"\s*:\s*)"[^"]*"/g;
  const n = [...confText.matchAll(re)].length;
  if (n !== 1) throw new Error(`expected one "pubkey" in tauri.conf.json, found ${n}`);
  const out = confText.replace(re, (_, head) => `${head}${JSON.stringify(pubkey)}`);
  if (JSON.parse(out).plugins?.updater?.pubkey !== pubkey) throw new Error("the pubkey is not at plugins.updater.pubkey");
  return out;
}

function main() {
  const arg = process.argv[2];
  if (!arg) {
    console.error("usage: updater-pubkey.mjs <key.pub | base64 key> | --check");
    process.exit(2);
  }
  const conf = readFileSync(CONF, "utf8");
  if (arg === "--check") {
    const key = JSON.parse(conf).plugins?.updater?.pubkey ?? "";
    if (!key.trim()) {
      console.log("plugins.updater.pubkey is empty: this build cannot update itself.");
      return;
    }
    try {
      console.log(`plugins.updater.pubkey: minisign key ${parsePubkey(key).keyId}`);
    } catch (e) {
      console.error(`plugins.updater.pubkey in tauri.conf.json is wrong: ${e.message}`);
      process.exit(1);
    }
    return;
  }
  const input = existsSync(arg) ? readFileSync(arg, "utf8") : arg;
  const { pubkey, keyId } = parsePubkey(input);
  writeFileSync(CONF, withPubkey(conf, pubkey));
  console.log(`plugins.updater.pubkey set to minisign key ${keyId}. Commit crates/numera-app/tauri.conf.json.`);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  try {
    main();
  } catch (e) {
    console.error(e.message);
    process.exit(1);
  }
}
