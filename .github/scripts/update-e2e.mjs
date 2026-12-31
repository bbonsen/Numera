#!/usr/bin/env node
// The parts of .github/workflows/update-test.yml that are not shell: build configs, the
// manifests it serves, and the checks of what the app's update self-test wrote. Everything
// uses a throwaway key made in the job and a web server on 127.0.0.1; nothing here reads a
// secret or the real update key.
//
//   node update-e2e.mjs configs <dir> <port>
//       writes <dir>/old.json and <dir>/new.json (tauri build --config) from <dir>/test.key.pub
//   node update-e2e.mjs manifests <dir> <port> <artifact>
//       <artifact> is the newer build's updater file, with <artifact>.sig beside it and
//       <dir>/srv/wrong/<name>.sig made with the other key; writes the served files in <dir>/srv
//       and one manifest per case, <dir>/latest-<case>.json
//   node update-e2e.mjs check <case> <log>
//       checks the JSON lines the self-test wrote for that case; exits 1 with the reason if wrong
//
// Cases: good (installs 1.0.1), wrongkey, changed (refused at the download), older, same (no
// update offered), mismatch (the manifest announces a version the file was not signed for),
// after (the copy started again after the good case: it is 1.0.1 and finds nothing newer).

import { readFileSync, writeFileSync, mkdirSync, copyFileSync, appendFileSync } from "node:fs";
import { basename, join } from "node:path";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
import { buildManifest } from "./updater-manifest.mjs";

export const OLD = "1.0.0";
export const NEW = "1.0.1";
export const IDENTIFIER = "org.numera.updatetest";

/** The --config of a test build: its own identifier (own settings), the test key, a local endpoint. */
export function config(version, pubkey, port) {
  return {
    version,
    identifier: IDENTIFIER,
    plugins: {
      updater: {
        pubkey: pubkey.trim(),
        endpoints: [`http://127.0.0.1:${port}/latest.json`],
        dangerousInsecureTransportProtocol: true,
      },
    },
    bundle: { createUpdaterArtifacts: true, macOS: { signingIdentity: "-" } },
  };
}

/** The manifests of every case, from the good one (`latest.json` as the release writes it). */
export function manifests(good, port) {
  const base = `http://127.0.0.1:${port}/`;
  const copy = (f) => {
    const m = JSON.parse(JSON.stringify(good));
    f(m);
    return m;
  };
  const each = (m, f) => Object.values(m.platforms).forEach(f);
  return {
    good,
    wrongkey: copy((m) => each(m, (p) => (p.url = p.url.replace(base, `${base}wrong/`)))),
    changed: copy((m) => each(m, (p) => (p.url = p.url.replace(base, `${base}changed/`)))),
    older: copy((m) => (m.version = "0.9.0")),
    same: copy((m) => (m.version = OLD)),
    mismatch: copy((m) => (m.version = "1.0.5")),
  };
}

/** What each case must show in the log, and the error the refusals name (the plugin's text). */
const REFUSED = {
  wrongkey: /signature|different key/i,
  changed: /signature verification failed/i,
  mismatch: /signed for version 1\.0\.1 but the update endpoint announced version 1\.0\.5/i,
};

/** null when the log is right for the case, else why not. `failureText`: ui/updates.js's. */
export function checkLog(kase, lines, failureText) {
  const steps = lines.map((l) => l.step);
  const start = lines.find((l) => l.step === "start");
  if (!start) return "the app wrote nothing (did it start? NUMERA_UPDATE_SELFTEST set?)";
  if (kase === "after") {
    if (start.version !== NEW) return `after the update the app is ${start.version}, not ${NEW}`;
    return lines.some((l) => l.step === "check" && l.available === false) ? null : `expected no newer update, got ${JSON.stringify(lines)}`;
  }
  if (start.version !== OLD) return `the copy under test is ${start.version}, not ${OLD} (was it updated by an earlier case?)`;
  const check = lines.find((l) => l.step === "check");
  if (!check) return `no update check: ${JSON.stringify(lines)}`;
  if (kase === "older" || kase === "same") {
    return check.available === false && !steps.includes("downloaded") ? null : `an update to ${check.version} was offered`;
  }
  if (!check.available) return "no update was offered";
  if (!check.fits) return `the offered file does not fit this installer (${check.url})`;
  if (kase === "good") return steps.includes("installing") ? (steps.includes("refused") ? `refused: ${lines.at(-1).error}` : null) : `not installed: ${JSON.stringify(lines)}`;
  const refused = lines.find((l) => l.step === "refused");
  if (!refused) return `the ${kase} update was not refused: ${JSON.stringify(lines)}`;
  if (steps.includes("installing")) return "it was refused only after installing began";
  if (!REFUSED[kase].test(refused.error)) return `refused for another reason: ${refused.error}`;
  // the dialog's plain words for it must not be the catch-all
  const said = failureText(refused.error, NEW, "https://example.invalid");
  if (said.startsWith("The update could not be downloaded or installed.")) return `the dialog would not say why: ${said}`;
  return null;
}

function main() {
  const [cmd, ...a] = process.argv.slice(2);
  if (cmd === "configs") {
    const [dir, port] = a;
    const pub = readFileSync(join(dir, "test.key.pub"), "utf8");
    writeFileSync(join(dir, "old.json"), JSON.stringify(config(OLD, pub, port), null, 2));
    writeFileSync(join(dir, "new.json"), JSON.stringify(config(NEW, pub, port), null, 2));
  } else if (cmd === "manifests") {
    const [dir, port, artifact] = a;
    const srv = join(dir, "srv");
    const name = basename(artifact);
    for (const d of ["", "wrong", "changed"]) mkdirSync(join(srv, d), { recursive: true });
    copyFileSync(artifact, join(srv, name));
    copyFileSync(`${artifact}.sig`, join(srv, `${name}.sig`));
    copyFileSync(artifact, join(srv, "wrong", name));
    copyFileSync(artifact, join(srv, "changed", name));
    appendFileSync(join(srv, "changed", name), "x"); // one byte more than was signed
    const { manifest, used } = buildManifest([name, `${name}.sig`], (n) => readFileSync(join(srv, `${n}.sig`), "utf8"), { tag: `v${NEW}`, repo: "o/r", notes: "Update test" });
    if (!used.length) throw new Error(`updater-manifest.mjs does not know the file name ${name}`);
    for (const p of Object.values(manifest.platforms)) p.url = `http://127.0.0.1:${port}/${encodeURIComponent(name)}`;
    const all = manifests(manifest, port);
    const wrongSig = readFileSync(join(srv, "wrong", `${name}.sig`), "utf8").trim();
    for (const p of Object.values(all.wrongkey.platforms)) p.signature = wrongSig;
    for (const [k, m] of Object.entries(all)) writeFileSync(join(dir, `latest-${k}.json`), JSON.stringify(m, null, 2));
    console.log(`manifests for ${name}: ${Object.keys(all).join(", ")}; platforms ${Object.keys(manifest.platforms).join(", ")}`);
  } else if (cmd === "check") {
    const [kase, log] = a;
    let text = "";
    try { text = readFileSync(log, "utf8"); } catch {}
    const lines = text.split("\n").filter(Boolean).map((l) => JSON.parse(l));
    const { failureText } = createRequire(import.meta.url)("../../ui/updates.js");
    const why = checkLog(kase, lines, failureText);
    console.log(`${kase}: ${why ?? "as expected"}\n${text}`);
    if (why) process.exit(1);
  } else {
    console.error("usage: update-e2e.mjs configs|manifests|check …");
    process.exit(2);
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) main();
