// node --test .github/scripts/
import { test } from "node:test";
import assert from "node:assert/strict";
import { buildManifest } from "./updater-manifest.mjs";

const RELEASE = [
  "Numera_0.7.0_aarch64.dmg",
  "Numera_aarch64.app.tar.gz",
  "Numera_aarch64.app.tar.gz.sig",
  "Numera_x64.app.tar.gz",
  "Numera_x64.app.tar.gz.sig",
  "Numera_0.7.0_x64-setup.exe",
  "Numera_0.7.0_x64-setup.exe.sig",
  "Numera_0.7.0_x64_en-US.msi",
  "Numera_0.7.0_x64_en-US.msi.sig",
  "Numera_0.7.0_amd64.AppImage",
  "Numera_0.7.0_amd64.AppImage.sig",
  "Numera_0.7.0_amd64.deb",
  "Numera_0.7.0_amd64.deb.sig",
  "Numera-0.7.0-1.x86_64.rpm",
  "numera-macos-aarch64.dmg",
  "numera-linux-x86_64.AppImage",
  "numera-0.7.0-aarch64-apple-darwin.tar.gz",
  "SHA256SUMS.txt",
];
const sig = (n) => `sig of ${n}\n`;
const opts = { tag: "v0.7.0", repo: "bbonsen/Numera", notes: "Notes", pubDate: "2026-12-22T00:00:00.000Z" };

test("every platform gets its signed artifact", () => {
  const { manifest, missing, used } = buildManifest(RELEASE, sig, opts);
  assert.deepEqual(missing, []);
  assert.equal(manifest.version, "0.7.0");
  assert.equal(manifest.notes, "Notes");
  assert.equal(manifest.pub_date, "2026-12-22T00:00:00.000Z");
  const p = manifest.platforms;
  assert.equal(p["darwin-aarch64"].url, "https://github.com/bbonsen/Numera/releases/download/v0.7.0/Numera_aarch64.app.tar.gz");
  assert.equal(p["darwin-aarch64"].signature, "sig of Numera_aarch64.app.tar.gz");
  assert.equal(p["darwin-x86_64"].url.endsWith("/Numera_x64.app.tar.gz"), true);
  // NSIS is the default Windows entry, the MSI has its own key
  assert.equal(p["windows-x86_64"].url.endsWith("_x64-setup.exe"), true);
  assert.equal(p["windows-x86_64-msi"].url.endsWith(".msi"), true);
  assert.equal(p["linux-x86_64"].url.endsWith(".AppImage"), true);
  assert.equal(p["linux-x86_64-deb"].url.endsWith(".deb"), true);
  // no signature, no entry; stable copies and dmgs are never used
  assert.equal(p["linux-x86_64-rpm"], undefined);
  // and the installers left without an update are named
  assert.deepEqual(buildManifest(RELEASE, sig, opts).byHand, [".rpm"]);
  assert.ok(!used.some((n) => n.startsWith("numera-") || n.endsWith(".dmg")));
});

test("the MSI stands in for Windows when there is no NSIS installer", () => {
  const names = RELEASE.filter((n) => !n.includes("setup.exe"));
  const { manifest, missing } = buildManifest(names, sig, opts);
  assert.deepEqual(missing, []);
  assert.equal(manifest.platforms["windows-x86_64"].url.endsWith(".msi"), true);
});

test("a universal macOS build fills both architectures, but never over a native one", () => {
  const names = ["Numera_universal.app.tar.gz", "Numera_universal.app.tar.gz.sig", "Numera_aarch64.app.tar.gz", "Numera_aarch64.app.tar.gz.sig"];
  const { manifest } = buildManifest(names, sig, opts);
  assert.equal(manifest.platforms["darwin-aarch64"].url.endsWith("Numera_aarch64.app.tar.gz"), true);
  assert.equal(manifest.platforms["darwin-x86_64"].url.endsWith("Numera_universal.app.tar.gz"), true);
});

test("missing platforms are reported, unsigned builds give an empty manifest", () => {
  const unsigned = RELEASE.filter((n) => !n.endsWith(".sig"));
  const { manifest, missing } = buildManifest(unsigned, sig, opts);
  assert.deepEqual(manifest.platforms, {});
  assert.deepEqual(missing, ["darwin-aarch64", "darwin-x86_64", "windows-x86_64", "linux-x86_64"]);
});

test("names are URL-encoded and empty signatures refused", () => {
  const { manifest } = buildManifest(["Numera 2_aarch64.app.tar.gz", "Numera 2_aarch64.app.tar.gz.sig"], sig, { ...opts, tag: "v1.0.0-rc.1" });
  assert.equal(manifest.version, "1.0.0-rc.1");
  assert.equal(manifest.platforms["darwin-aarch64"].url, "https://github.com/bbonsen/Numera/releases/download/v1.0.0-rc.1/Numera%202_aarch64.app.tar.gz");
  assert.throws(() => buildManifest(["Numera_aarch64.app.tar.gz", "Numera_aarch64.app.tar.gz.sig"], () => " \n", opts), /empty/);
});
