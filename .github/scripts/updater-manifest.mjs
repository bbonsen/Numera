#!/usr/bin/env node
// Writes the desktop app's update manifest (latest.json) for Tauri's updater plugin from the
// assets of a release: every updater artifact that has a minisign signature next to it
// (<name>.sig, made by `tauri build` when TAURI_SIGNING_PRIVATE_KEY is set and
// bundle.createUpdaterArtifacts is on) becomes a platform entry.
//
//   node .github/scripts/updater-manifest.mjs <assets-dir> <tag> <owner/repo> [notes-file] > latest.json
//
// The release workflow runs it in the Checksums job, once every platform has uploaded, so the
// parallel platform jobs never race to update one latest.json. Which assets it took and which
// platforms are missing go to stderr.

import { readdirSync, readFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

// Asset name → the updater's platform keys, most specific first. The plain `<os>-<arch>` key
// is what an app that does not know its installer type asks for; it gets the NSIS installer on
// Windows and the AppImage on Linux, as tauri-action does.
const RULES = [
  { re: /_(aarch64)\.app\.tar\.gz$/, keys: ["darwin-aarch64-app", "darwin-aarch64"] },
  { re: /_(x64|x86_64)\.app\.tar\.gz$/, keys: ["darwin-x86_64-app", "darwin-x86_64"] },
  { re: /_universal\.app\.tar\.gz$/, keys: ["darwin-aarch64-app", "darwin-aarch64", "darwin-x86_64-app", "darwin-x86_64"], fallback: true },
  { re: /_x64-setup\.exe$/, keys: ["windows-x86_64-nsis", "windows-x86_64"] },
  { re: /_x64_[A-Za-z-]+\.msi$/, keys: ["windows-x86_64-msi"], plain: "windows-x86_64" },
  { re: /_amd64\.AppImage$/, keys: ["linux-x86_64-appimage", "linux-x86_64"] },
  { re: /_amd64\.deb$/, keys: ["linux-x86_64-deb"] },
  { re: /\.x86_64\.rpm$/, keys: ["linux-x86_64-rpm"] },
];

/** The platforms a complete release must offer. */
export const REQUIRED = ["darwin-aarch64", "darwin-x86_64", "windows-x86_64", "linux-x86_64"];

/** Each kind of installer's own key. A copy whose key is missing is not offered another kind's
 *  file (crates/numera-app/src/updates.rs) and is sent to the download page instead. */
export const INSTALLERS = {
  "darwin-aarch64-app": "macOS Apple Silicon", "darwin-x86_64-app": "macOS Intel",
  "windows-x86_64-nsis": "Windows setup (.exe)", "windows-x86_64-msi": "Windows MSI",
  "linux-x86_64-appimage": "AppImage", "linux-x86_64-deb": ".deb", "linux-x86_64-rpm": ".rpm",
};

/**
 * @param {string[]} names asset file names
 * @param {(name: string) => string} readSig contents of `<name>.sig`
 * @param {{tag: string, repo: string, notes?: string, pubDate?: string}} opts
 */
export function buildManifest(names, readSig, { tag, repo, notes = "", pubDate = new Date().toISOString() }) {
  const have = new Set(names);
  const platforms = {};
  const used = [];
  const later = []; // entries that only fill keys nothing more specific took
  for (const name of [...names].sort()) {
    // the version-less copies (numera-macos-aarch64.dmg …) are not updater artifacts
    if (name.endsWith(".sig") || name.startsWith("numera-") || !have.has(`${name}.sig`)) continue;
    const rule = RULES.find((r) => r.re.test(name));
    if (!rule) continue;
    const entry = {
      signature: readSig(name).trim(),
      url: `https://github.com/${repo}/releases/download/${encodeURIComponent(tag)}/${encodeURIComponent(name)}`,
    };
    if (!entry.signature) throw new Error(`${name}.sig is empty`);
    used.push(name);
    if (rule.fallback) {
      later.push([rule.keys, entry]);
      continue;
    }
    for (const k of rule.keys) {
      if (platforms[k]) throw new Error(`two updater artifacts for ${k}: ${name} and ${platforms[k].url}`);
      platforms[k] = entry;
    }
    if (rule.plain) later.push([[rule.plain], entry]);
  }
  for (const [keys, entry] of later) for (const k of keys) platforms[k] ??= entry;
  const sorted = Object.fromEntries(Object.keys(platforms).sort().map((k) => [k, platforms[k]]));
  return {
    manifest: { version: tag.replace(/^v/, ""), notes, pub_date: pubDate, platforms: sorted },
    used,
    missing: REQUIRED.filter((k) => !platforms[k]),
    byHand: Object.keys(INSTALLERS).filter((k) => !platforms[k]).map((k) => INSTALLERS[k]),
  };
}

function main() {
  const [dir, tag, repo, notesFile] = process.argv.slice(2);
  if (!dir || !tag || !repo) {
    console.error("usage: updater-manifest.mjs <assets-dir> <tag> <owner/repo> [notes-file]");
    process.exit(2);
  }
  const notes = notesFile && existsSync(notesFile) ? readFileSync(notesFile, "utf8").trim() : "";
  const { manifest, used, missing, byHand } = buildManifest(readdirSync(dir), (n) => readFileSync(join(dir, `${n}.sig`), "utf8"), { tag, repo, notes });
  console.error(`latest.json for ${tag}: ${used.length ? used.join(", ") : "no signed updater artifacts"}`);
  if (missing.length) console.error(`missing platforms: ${missing.join(", ")}`);
  if (byHand.length) console.error(`no automatic update for copies installed from: ${byHand.join(", ")} (they are told to download it)`);
  process.stdout.write(JSON.stringify(manifest, null, 2) + "\n");
  // a manifest without every platform would leave some users without updates: fail loudly
  if (missing.length) process.exit(3);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) main();
