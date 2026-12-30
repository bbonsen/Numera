#!/usr/bin/env node
// Preflight of the update-signing secrets (.github/workflows/preflight.yml): signs a test file
// with TAURI_SIGNING_PRIVATE_KEY and its password through the Tauri CLI, as the release build
// would, and checks the signature against plugins.updater.pubkey in tauri.conf.json, as the
// installed app would. Needs `npm ci` (the Tauri CLI). The key goes to the CLI through its
// environment, never on a command line, and no secret's value is printed.

import { spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync, readFileSync, rmSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { CONF, parsePubkey, verifySignature } from "./updater-pubkey.mjs";

let errors = 0;
const err = (secret, msg) => {
  console.log(`::error title=${secret}::${secret}: ${msg}`);
  errors++;
};

/** What a failed `tauri signer sign` says, as a message about the secrets (its output is not shown). */
export function signFailure(output) {
  // checked first: the CLI calls a key that does not parse "incorrect … password: Missing encoded key"
  if (/missing encoded key|failed to decode|invalid symbol|not a secret key|untrusted comment/i.test(output)) {
    return ["TAURI_SIGNING_PRIVATE_KEY", "is not a Tauri signing key (the whole contents of the .key file `tauri signer generate` wrote)"];
  }
  if (/wrong password|incorrect .*password/i.test(output)) return ["TAURI_SIGNING_PRIVATE_KEY_PASSWORD", "does not unlock TAURI_SIGNING_PRIVATE_KEY (wrong or missing password)"];
  return ["TAURI_SIGNING_PRIVATE_KEY", "could not sign a test file (the Tauri CLI failed for another reason)"];
}

function main() {
  const key = process.env.TAURI_SIGNING_PRIVATE_KEY ?? "";
  if (!key.trim()) {
    console.log("TAURI_SIGNING_PRIVATE_KEY is not set: nothing to check.");
    return;
  }
  const pubkey = JSON.parse(readFileSync(CONF, "utf8")).plugins?.updater?.pubkey ?? "";
  if (!pubkey.trim()) {
    err("TAURI_SIGNING_PRIVATE_KEY", "is set, but plugins.updater.pubkey in crates/numera-app/tauri.conf.json is empty, so no build could check its updates; put the public half there (node .github/scripts/updater-pubkey.mjs <key.pub>)");
    return;
  }
  try {
    parsePubkey(pubkey);
  } catch (e) {
    err("tauri.conf.json", `plugins.updater.pubkey is wrong: ${e.message}`);
    return;
  }
  const dir = mkdtempSync(join(process.env.RUNNER_TEMP || tmpdir(), "preflight-updater-"));
  try {
    const file = join(dir, "preflight.txt");
    writeFileSync(file, `preflight ${new Date().toISOString()}\n`);
    const cli = process.platform === "win32" ? "npx.cmd" : "npx";
    const env = { ...process.env, TAURI_SIGNING_PRIVATE_KEY: key, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? "", CI: "true" };
    delete env.TAURI_SIGNING_PRIVATE_KEY_PATH;
    const run = spawnSync(cli, ["--no-install", "tauri", "signer", "sign", file], { env, encoding: "utf8" });
    if (run.status !== 0 || !existsSync(`${file}.sig`)) {
      if (run.error || /could not determine executable|not found/i.test(run.stderr ?? "")) {
        err("preflight", "the Tauri CLI is missing (run npm ci first)");
      } else {
        err(...signFailure(`${run.stdout}\n${run.stderr}`));
      }
      return;
    }
    try {
      const { keyId } = verifySignature(pubkey, readFileSync(`${file}.sig`, "utf8"), readFileSync(file));
      console.log(`ok: TAURI_SIGNING_PRIVATE_KEY signs with its password, and the signature checks against the public key in tauri.conf.json (key ${keyId})`);
    } catch (e) {
      err("TAURI_SIGNING_PRIVATE_KEY", `does not belong to plugins.updater.pubkey in tauri.conf.json: ${e.message}`);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  main();
  if (errors) {
    console.log(`Updater preflight: ${errors} problem(s); fix the secrets named above (docs/RELEASING.md).`);
    process.exit(1);
  }
  console.log("Updater preflight: everything checked is in order.");
}
