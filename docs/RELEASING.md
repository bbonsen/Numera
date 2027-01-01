# Releasing Numera

Releases are built by [`.github/workflows/release.yml`](../.github/workflows/release.yml) when a
`v*` tag is pushed (Actions minutes are free for this public repository).
[`scripts/release-local.sh`](../scripts/release-local.sh) can build the macOS part on a Mac
instead, for example to sign it with a certificate that is not in the repository secrets. They
build:

| Platform | Desktop app | Command-line tool |
|---|---|---|
| macOS (Apple Silicon and Intel) | `.dmg` (with the `.app` inside) | `numera-<version>-<target>.tar.gz` |
| Windows (x64) | NSIS `.exe` installer and `.msi` | `numera-<version>-x86_64-pc-windows-msvc.zip` |
| Linux (x64) | `.AppImage`, `.deb`, `.rpm` | `numera-<version>-x86_64-unknown-linux-gnu.tar.gz` |

The Checksums job also uploads copies under names without the version
(`numera-macos-aarch64.dmg`, `numera-macos-x86_64.dmg`, `numera-windows-x64-setup.exe`,
`numera-windows-x64.msi`, `numera-linux-x86_64.AppImage`, `numera-linux-amd64.deb`,
`numera-linux-x86_64.rpm` and `numera-cli-<target>.tar.gz` / `.zip`), so the README, the release
notes and the website can link to `releases/latest/download/<name>`.

Every release also gets `SHA256SUMS.txt` (the SHA-256 of every asset) and, when a GPG key is
configured, `SHA256SUMS.txt.asc`. With the update-signing key configured it also gets the
desktop app's updater artifacts with their `.sig` files and `latest.json`, the update manifest
(see *Automatic updates* below).

## Signing: what happens with and without certificates

Signing switches itself on per platform when the matching repository secrets exist. Without
them the step is skipped and the release is built unsigned; the macOS app then gets an ad-hoc
signature, so it opens after *Open Anyway* instead of being reported as damaged.

| Secrets present | What the workflow does | What users see |
|---|---|---|
| none | builds unsigned (macOS app ad-hoc signed) | macOS: "cannot be opened because the developer cannot be verified". Windows: SmartScreen "unrecognized app" |
| Apple certificate | signs the `.app`, `.dmg` and CLI with the Developer ID, hardened runtime | still warned by Gatekeeper (not notarized) |
| Apple certificate + notarization | also notarizes the app, dmg and CLI and staples the tickets to the app and dmg | opens normally |
| Windows PFX or Azure Trusted Signing | signs `numera-app.exe`, the NSIS installer, the MSI and `numera.exe` with a timestamp | publisher name shown; SmartScreen warnings fade as the certificate gains reputation |
| GPG key | signs `SHA256SUMS.txt` | anyone can check checksums against your public key |
| update-signing key (+ its public key in `tauri.conf.json`) | signs the updater artifacts and publishes `latest.json` | the desktop app offers and installs new versions itself |

Each job ends with a **Check signatures** step that runs `codesign --verify`, `spctl --assess`
and `stapler validate` on macOS and `signtool verify /pa` plus `Get-AuthenticodeSignature` on
Windows. It lists every artifact as signed / not signed / notarized in the job log and in the
run's summary page. When a platform's secrets are set but an artifact comes out unsigned or not
notarized, that step fails, so a broken certificate never produces a release that looks signed
but isn't.

**Requiring signing.** Once every certificate is in place, set the repository variable
`SIGNING_REQUIRED` to `true` (Settings → Secrets and variables → Actions → Variables, or
`gh variable set SIGNING_REQUIRED --body true`). From then on a release started by pushing a
tag stops before building anything when the macOS (certificate and notarization), Windows, GPG
or update-signing secrets are missing, so a release can no longer come out unsigned by accident. A manual run of
the workflow may still build unsigned, as a dry run.

**macOS without signing.** When Apple's certificate or API key is set but not accepted, build the
macOS files with an ad-hoc signature and leave the secrets alone:
`gh workflow run release.yml -f tag=vX.Y.Z -f platforms=macos -f macos_unsigned=true`. Say in the
release notes that macOS asks for *Open Anyway*.

**Hardening.** The workflow's actions are pinned by commit (Dependabot proposes updates), the
GitHub token reaches only the steps that create or upload the release, and release jobs restore
no build cache.

## 1. Getting the certificates

### macOS: Apple Developer Program

1. Enrol in the [Apple Developer Program](https://developer.apple.com/programs/) (USD 99 a
   year), as an individual or as an organization (an organization needs a D-U-N-S number; the
   certificate then shows the organization's name).
2. Create a **Developer ID Application** certificate. Only the Account Holder can create one.
   - With Xcode: *Settings → Accounts → (your team) → Manage Certificates → + → Developer ID
     Application*.
   - Or by hand: in Keychain Access, *Certificate Assistant → Request a Certificate From a
     Certificate Authority* (saved to disk), then upload the CSR at
     [developer.apple.com → Certificates](https://developer.apple.com/account/resources/certificates/list),
     choose *Developer ID Application* (G2 Sub-CA), download the `.cer` and double-click it.
3. Find the identity name, which becomes `APPLE_SIGNING_IDENTITY`:

   ```bash
   security find-identity -v -p codesigning
   ```

   It looks like `Developer ID Application: Your Name (ABCDE12345)`. The ten characters in
   brackets are your Team ID (`APPLE_TEAM_ID`).
4. Export it with its private key: in Keychain Access, *My Certificates*, right-click the
   certificate → *Export…* → `.p12`, with a strong password (`APPLE_CERTIFICATE_PASSWORD`).

For notarization, pick **one** of:

- **App Store Connect API key (recommended)**: in
  [App Store Connect → Users and Access → Integrations → Team Keys](https://appstoreconnect.apple.com/access/integrations/api),
  create a key with the *Developer* role. Note the **Issuer ID** (`APPLE_API_ISSUER`) and
  **Key ID** (`APPLE_API_KEY`), and download the `AuthKey_<KEYID>.p8` file (only once possible):
  its contents are `APPLE_API_PRIVATE_KEY`.
- **Apple ID**: create an app-specific password at [account.apple.com](https://account.apple.com)
  → *Sign-In and Security → App-Specific Passwords*. Then `APPLE_ID` is the account's email,
  `APPLE_PASSWORD` the app-specific password (never the real one), `APPLE_TEAM_ID` the Team ID.

### Windows: code-signing certificate

Since June 2023 certificate authorities issue code-signing keys only on hardware tokens or cloud
HSMs, so a newly bought certificate usually **cannot** be exported as a `.pfx`. Two routes work
in GitHub Actions:

- **Azure Trusted Signing (recommended)**: Microsoft's managed signing service, about
  USD 10 a month. Check the current eligibility rules (organizations, and individual developers in
  some countries) in the
  [Trusted Signing documentation](https://learn.microsoft.com/azure/trusted-signing/).
  1. In an Azure subscription, create a *Trusted Signing account* (note its region endpoint,
     e.g. `https://weu.codesigning.azure.net`, and the account name).
  2. Complete *identity validation*, then create a *certificate profile* (public trust).
  3. Create an app registration (Microsoft Entra ID → App registrations), add a client secret,
     and give it the role *Trusted Signing Certificate Profile Signer* on the account.
  4. The secrets are the app's `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_TENANT_ID`, plus
     `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT` and `AZURE_SIGNING_PROFILE`. The workflow
     installs [`trusted-signing-cli`](https://crates.io/crates/trusted-signing-cli) on the
     runner and hands it to Tauri as the `signCommand`.
- **A `.pfx` certificate**: if you have an OV certificate you hold as a `.pfx` file (for example
  one issued before the HSM rule, or a test certificate), set `WINDOWS_CERTIFICATE` and
  `WINDOWS_CERTIFICATE_PASSWORD`. The workflow imports it into the runner's certificate store and
  signs with `signtool` and a DigiCert timestamp (override with the `WINDOWS_TIMESTAMP_URL`
  variable at the top of the workflow). If both are set, the PFX wins.

A certificate on a USB token (EV or OV) cannot be used from GitHub-hosted runners; it would need
a self-hosted Windows runner with the token plugged in, which this workflow does not set up.

SmartScreen still warns for a while after the first signed release; the warning goes away as
downloads build up reputation for the certificate. It does not mean the signing failed.

### Linux: GPG (optional)

Linux packages are not code-signed. To let users check downloads, create a signing key and the
workflow signs `SHA256SUMS.txt` with it:

```bash
gpg --quick-generate-key "Numera releases <you@example.org>" ed25519 sign 3y
gpg --armor --export-secret-keys <KEYID>      # → GPG_PRIVATE_KEY
gpg --armor --export <KEYID> > numera-release-key.asc   # publish this one
```

Publish the public key (README, a keyserver, or the release notes). Signing the `.deb`/`.rpm`
themselves (`dpkg-sig`, `rpm --addsign`) or the AppImage (Tauri's `SIGN`, `SIGN_KEY` and
`APPIMAGETOOL_SIGN_PASSPHRASE` variables) matters mainly once there is an apt or yum repository;
it is not wired into the workflow yet.

### Automatic updates: the update-signing key

The desktop app's automatic updates (Tauri's updater plugin) install only files signed with a
**minisign key of their own**. It is not the Apple, Windows or GPG key, and no certificate
authority is involved: you create it once, keep the private half as two CI secrets, and the
public half is built into the app. Create it on your own machine, in the repository folder
(`npm ci` first, for the Tauri CLI):

```bash
npx tauri signer generate -w ~/.tauri/numera-updater.key
```

It asks for a password (use a strong one) and writes `~/.tauri/numera-updater.key` (private)
and `~/.tauri/numera-updater.key.pub` (public). Then:

```bash
gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/numera-updater.key
```

```bash
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD          # prompts for the password
```

The public key (the one line in the `.pub` file) goes into the app as
`plugins.updater.pubkey` in `crates/numera-app/tauri.conf.json` (key id `EDC298CA26E7B2B4`
since the release after 0.9.0). It is not secret.
One command checks it and writes it there, changing only that line:

```bash
node .github/scripts/updater-pubkey.mjs ~/.tauri/numera-updater.key.pub
```

It prints the key id (the one `tauri signer` showed) and refuses anything that is not a
minisign public key, the private key above all. Then commit `crates/numera-app/tauri.conf.json`.
CI's UI-tests step and the release's *Update signing setup* step check the key in the file the
same way (`--check`) and fail when it is wrong. An app built with an empty key cannot update
itself and says so when asked; the workflow warns when the secret is set but the key in the
file is empty. The
public key must belong to the private key in the secret, or every update is refused.
**Releases made before the key was in the app cannot update themselves**: their users install
the first release with the key by hand once.

Keep the private key and its password in a password manager. **If they are lost, apps already
installed can never update themselves again**: they only accept updates signed by the key they
carry, so users would have to download a new version by hand. If the key leaks, an attacker who
can also serve a manifest could push an "update"; make a new key, ship it in a release, and
remove the old secret.

## 2. Adding the secrets

Add them in GitHub: *repository → Settings → Secrets and variables → Actions → New repository
secret*, or with the GitHub CLI from the repository folder (`gh secret set NAME` reads the value
from standard input, so it never lands in your shell history).

Binary files are stored base64-encoded, on one line:

```bash
# macOS / Linux
base64 -i DeveloperID.p12 | tr -d '\n' | gh secret set APPLE_CERTIFICATE
base64 -i codesign.pfx   | tr -d '\n' | gh secret set WINDOWS_CERTIFICATE
```

```powershell
# Windows PowerShell
[Convert]::ToBase64String([IO.File]::ReadAllBytes("codesign.pfx")) | gh secret set WINDOWS_CERTIFICATE
```

Text values are set as they are:

```bash
gh secret set APPLE_CERTIFICATE_PASSWORD          # prompts for the value
gh secret set APPLE_SIGNING_IDENTITY --body "Developer ID Application: Your Name (ABCDE12345)"
gh secret set APPLE_API_PRIVATE_KEY < AuthKey_ABC123DEFG.p8
gpg --armor --export-secret-keys <KEYID> | gh secret set GPG_PRIVATE_KEY
```

The `.p8` key and the GPG key may be given as their text (as above) or base64-encoded.

| Secret | Needed for | Value |
|---|---|---|
| `APPLE_CERTIFICATE` | macOS signing | base64 of the Developer ID Application `.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | macOS signing | the `.p12` export password |
| `APPLE_SIGNING_IDENTITY` | macOS signing | `Developer ID Application: Name (TEAMID)` |
| `APPLE_API_ISSUER` | notarization (API key) | Issuer ID |
| `APPLE_API_KEY` | notarization (API key) | Key ID |
| `APPLE_API_PRIVATE_KEY` | notarization (API key) | contents of `AuthKey_<KEYID>.p8` |
| `APPLE_ID` | notarization (Apple ID) | Apple ID email |
| `APPLE_PASSWORD` | notarization (Apple ID) | app-specific password |
| `APPLE_TEAM_ID` | notarization (Apple ID) | Team ID |
| `WINDOWS_CERTIFICATE` | Windows signing (PFX) | base64 of the `.pfx` |
| `WINDOWS_CERTIFICATE_PASSWORD` | Windows signing (PFX) | the `.pfx` password |
| `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_TENANT_ID` | Windows signing (Azure) | the app registration |
| `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`, `AZURE_SIGNING_PROFILE` | Windows signing (Azure) | the Trusted Signing account |
| `GPG_PRIVATE_KEY`, `GPG_PASSPHRASE` | checksum signature | armored secret key and its passphrase |
| `TAURI_SIGNING_PRIVATE_KEY` | update signing | contents of `numera-updater.key` (from `tauri signer generate`) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | update signing | that key's password |

A group is used only when all of its secrets are present. If both notarization sets are present,
the API key is used.

Keep the original `.p12`, `.pfx`, `.p8` and GPG key in a password manager or other safe place;
GitHub secrets cannot be read back. Secrets are not passed to workflows triggered from forks.

### Checking the secrets: the preflight

After adding or changing a secret, run *Actions → Signing preflight → Run workflow* (or
`gh workflow run preflight.yml`). It builds and releases nothing and takes about a minute. Each
check runs only when its secrets are set:

| Check | What it does |
|---|---|
| Apple (macOS runner) | imports `APPLE_CERTIFICATE` with `APPLE_CERTIFICATE_PASSWORD` into a keychain of its own; checks that `APPLE_SIGNING_IDENTITY` is a *Developer ID Application* identity, that the certificate holds exactly that identity, and that it has not expired (a warning within 30 days); checks the form of `APPLE_API_ISSUER` (a UUID), `APPLE_API_KEY` (10 characters) and `APPLE_API_PRIVATE_KEY` (a P-256 `.p8`), or of the Apple ID set (and that `APPLE_TEAM_ID` is the identity's team); then asks Apple with `xcrun notarytool history`, which only reads |
| GPG | imports `GPG_PRIVATE_KEY`, checks it is a secret key that has not expired, signs a test text with `GPG_PASSPHRASE` and verifies the signature |
| Update key | signs a test file with `TAURI_SIGNING_PRIVATE_KEY` and its password through the Tauri CLI, then checks the signature against `plugins.updater.pubkey` in `tauri.conf.json`, as the installed app would |

A failure names the secret and what is wrong with it, for example "APPLE_API_ISSUER: is not a
UUID". It never prints a secret's value or a piece of one. The only thing it shows from the
certificate is the kind of each identity in it (such as *Apple Distribution*). Tick *Skip the
Apple checks* to leave Apple out.

The Release workflow runs the same preflight as its first job, and builds nothing when it fails.
It leaves out the Apple checks when macOS is not built (`platforms: windows-linux`) or is built
with `macos_unsigned`. The scripts are `.github/scripts/preflight-apple.sh`,
`preflight-gpg.sh` and `preflight-updater.mjs`, and they run on a Mac as well with the secrets in
the environment; `PREFLIGHT_OFFLINE=1` leaves out the question to Apple.

## 3. Cutting a release

1. Set the new version in the places that carry it: `version` in the root `Cargo.toml`
   (`[workspace.package]`), `package.json`, the two `"version"` fields of the Numera package at
   the top of `package-lock.json` (or run `npm install --package-lock-only`), and
   `crates/numera-app/tauri.conf.json`. `cargo build` updates `Cargo.lock`. The app compares this
   version with `latest.json`'s, so `tauri.conf.json` must carry the new one, or installed copies
   are offered an update to the version they already run, or none.
2. Write the release notes in `docs/release-notes/<tag>.md` (for example
   `docs/release-notes/v0.3.1.md`): rename `docs/release-notes/next.md` if it was drafted there,
   and replace `vVERSION` in its links with the tag. Commit them with the version change: the
   *Create the release* job reads the file from the tagged commit, and without it GitHub
   generates the notes. The same notes become `latest.json`'s `notes`, which the update dialog
   shows, and *What's New* shows them after an update (both leave out the *Download* section and
   tables, and show links as their text).
3. If a secret changed since the last release, run the signing preflight first (*Actions →
   Signing preflight*, see above); the release runs it too, but only after the tag is pushed.
4. Tag and push the tag:

   ```bash
   git tag -a v0.2.0 -m "Numera 0.2.0"
   ```

   ```bash
   git push origin v0.2.0
   ```

   A tag with a `-` (`v0.2.0-alpha.3`, `v0.2.0-rc.1`) becomes a pre-release. The push starts the
   Release workflow, which builds every platform; follow it under *Actions → Release*. The
   release is created as a **draft**, each platform adds its assets as it finishes, and the
   **Checksums** job adds `SHA256SUMS.txt` last and publishes the release, but only when every
   platform built. Releases here are immutable once published (Settings → General → Releases):
   their files and tag can no longer change, so a broken release needs a new version number.
5. Optional, to build the macOS part on a Mac instead (this also creates the release when it
   does not exist yet):

   ```bash
   scripts/release-local.sh v0.2.0
   ```

   It builds from a clean export of the tag, for each macOS target whose Rust standard library is
   installed (`rustup target add x86_64-apple-darwin` adds Intel), and keeps the checksums of
   assets it did not build. `--dry-run` builds without uploading. For a signed and notarized
   build, set `APPLE_SIGNING_IDENTITY` and the notarization variables first (section 2 lists them);
   without them it signs ad hoc.
6. When a platform failed, the release stays a draft: fix the cause and run *Actions → Release →
   Run workflow* with the tag and **all**, **windows-linux** or **macos**. The draft's assets are
   replaced, `SHA256SUMS.txt` is recomputed, and the release is published once every platform is
   in. A published release cannot be rebuilt; tag a new version instead. A re-run keeps the
   draft's notes: edit them on GitHub if the file changed.
7. Edit the release notes on GitHub if needed, before the Checksums job publishes: it copies
   them into `latest.json` then. An edit after publishing reaches *What's New* (which reads
   GitHub's list of releases when online) but not the update dialog.
8. The tag also starts the **Help site** workflow, which publishes the help of the new version
   at <https://bbonsen.github.io/Numera/> (GitHub Pages). To publish a corrected guide between
   releases, run *Actions → Help site → Run workflow* on `main`.

## Automatic updates

**Desktop app.** With `TAURI_SIGNING_PRIVATE_KEY` set, every app job turns on Tauri's
`bundle.createUpdaterArtifacts`: the macOS jobs upload `Numera_<arch>.app.tar.gz`, Windows and
Linux sign the NSIS installer, the MSI, the AppImage, the `.deb` and the `.rpm` themselves; each
gets a `<file>.sig`. A *Check the updater signatures* step fails the job when the `.app.tar.gz`,
the NSIS installer, the MSI or the AppImage has none, and warns when the `.deb` or `.rpm` has
none (copies installed from those are then told to download the release by hand). Once
every platform has uploaded, the Checksums job runs
[`.github/scripts/updater-manifest.mjs`](../.github/scripts/updater-manifest.mjs) (tested by
`node --test .github/scripts/`, which that job also runs) and uploads `latest.json`:

```json
{ "version": "0.7.0", "notes": "<the release notes>", "pub_date": "…",
  "platforms": { "darwin-aarch64": { "signature": "…", "url": "…/Numera_aarch64.app.tar.gz" },
                 "darwin-aarch64-app": …, "darwin-x86_64": …, "darwin-x86_64-app": …,
                 "windows-x86_64": …, "windows-x86_64-nsis": …, "windows-x86_64-msi": …,
                 "linux-x86_64": …, "linux-x86_64-appimage": …, "linux-x86_64-deb": …,
                 "linux-x86_64-rpm": … } }
```

It is hashed into `SHA256SUMS.txt` with everything else. The app is to read it from
`https://github.com/bbonsen/Numera/releases/latest/download/latest.json`, which always points at
the newest published non-pre-release. If a platform's signed artifact is missing although every
app job succeeded, the job fails instead of publishing a manifest that leaves those users
behind. Its log also names the kinds of installer left without an entry of their own.

**Where the app cannot update itself.** The plugin looks for `<os>-<arch>-<installer>` (the
kind the copy was installed with) and falls back to the plain `<os>-<arch>` entry, which is the
AppImage on Linux and the NSIS setup on Windows. `updates.rs` does not let a copy install another
kind's file: a `.deb`, `.rpm` or MSI copy whose own entry is missing hears that the new version
exists and that it should download it from the releases page and install it the way it
installed Numera. The `.deb` and `.rpm` update with `pkexec` (the system asks for an
administrator's password; without a password prompt the update fails and says where to download
it), and the MSI with `msiexec /passive`, which Windows may ask to allow. Development builds and
copies installed some other way (Homebrew, a copied binary) cannot update themselves and say so.

Without the secret, the *Update signing setup* step and the Checksums job log a notice
("No TAURI_SIGNING_PRIVATE_KEY secret: update signing skipped …"), no updater artifacts or
`latest.json` are made, and the release is otherwise the same.

**In the app** (`crates/numera-app/src/updates.rs`, `ui/updates.js`): Tauri's updater plugin
reads that endpoint (`plugins.updater` in `tauri.conf.json`, with `requireSignedVersion`, so a
manifest cannot pair a new version number with an older release's signed file). Eight seconds
after start, unless *Settings ▸ Updates ▸ Check for updates when Numera starts* is off, and from
*Help ▸ Check for Updates…* or *Check Now* in Settings, the app asks for a newer version and shows
its release notes. *Install and Restart* downloads it (with progress), checks the minisign
signature against the built-in public key, asks before it stops code or simulations that run
(`update_busy`), asks to save open work as closing the window does, stops the simulations and
waits until they have sent their safe values, closed their connections and written their
recordings (as quitting does too; `numera_kernel::Runs`), installs it and restarts; on Windows the installer runs in passive mode and starts the new
version. Only the app's own commands are exposed to the page; the plugin's JavaScript commands
are not granted to any window. A Linux `.deb` or `.rpm` install may need the user's password to
update, or may not update itself at all; the AppImage does.

`scripts/release-local.sh` does not make updater artifacts: if the macOS part of a release is
built that way, the CI's `latest.json` would lack macOS, so set the key and build the macOS
part in CI, or accept that Mac users update by hand for that release.

**Command-line tool.** `numera update` needs nothing from the workflow beyond what it already
publishes: it reads the latest release from the GitHub API, downloads
`numera-<version>-<target>.tar.gz` (`.zip` on Windows) and `SHA256SUMS.txt` with the system's
`curl`, refuses the archive unless its SHA-256 matches, unpacks it with `tar`, runs the new
binary once (`--version` must name the release) and then swaps it in. `numera update --check`
only reports. Binaries from Homebrew, Nix, a system package or a source build, and folders
the user cannot write to, are left alone with a hint. The checksum file is fetched over HTTPS
from the same release; it is not yet checked against the GPG signature.

## 4. Verifying a release

Checksums (any platform), from the folder with the downloads:

```bash
shasum -a 256 -c SHA256SUMS.txt --ignore-missing      # macOS
```

```bash
sha256sum -c SHA256SUMS.txt --ignore-missing           # Linux
```

```bash
gpg --import numera-release-key.asc && gpg --verify SHA256SUMS.txt.asc SHA256SUMS.txt
```

macOS. Anyone can check a download this way, on any Mac, without an Apple account. The disk
image first, before opening it (use the file name you downloaded):

```bash
spctl -a -vv -t open --context context:primary-signature numera-macos-aarch64.dmg
```

It should end in `accepted`, `source=Notarized Developer ID`, and an `origin=Developer ID
Application: …` line that names the publisher. `rejected` or `source=no usable signature` means
the image is unsigned or was changed; don't open it.

```bash
xcrun stapler validate numera-macos-aarch64.dmg
```

`The validate action worked!` means the notarization ticket is stapled to the image, so the
check works offline too. The same two checks for the app, once it is in Applications:

```bash
spctl -a -vv /Applications/Numera.app          # accepted, source=Notarized Developer ID
```

```bash
xcrun stapler validate /Applications/Numera.app
```

```bash
codesign --verify --deep --strict --verbose=2 /Applications/Numera.app   # "valid on disk", "satisfies its Designated Requirement"
```

`codesign -dv --verbose=4 /Applications/Numera.app` shows `Authority=Developer ID Application: …`,
the `TeamIdentifier` and `flags=0x10000(runtime)` (the hardened runtime). The app and the CLI
carry one entitlement, `com.apple.security.cs.disable-library-validation`
(`codesign -d --entitlements - /Applications/Numera.app`), so that they can load an FMU's
binary, which is signed by someone else or not at all (`crates/numera-app/Entitlements.plist`).

The command-line tool cannot carry a stapled ticket; Gatekeeper looks it up online:

```bash
spctl -a -vv -t install ./numera               # accepted, source=Notarized Developer ID
```

Windows (PowerShell; or *Properties → Digital Signatures* in Explorer):

```powershell
Get-AuthenticodeSignature .\Numera_0.2.0_x64-setup.exe | Format-List Status, SignerCertificate
```

```powershell
signtool verify /pa /v .\numera.exe
```

`Status` should be `Valid` and the signer your name or organization.

Update manifest:

```bash
curl -sL https://github.com/bbonsen/Numera/releases/latest/download/latest.json
```

Each `signature` is the base64 of a minisign signature (the `.sig` file), whose trusted comment
names the version; the app checks it against its built-in public key before installing.

## Troubleshooting

0.7.1's macOS job failed four times, each time after a long build, on mistakes that the
preflight now finds in a minute:

- **"APPLE_SIGNING_IDENTITY: is an "Apple Distribution" identity"**: that certificate is for the
  App Store. Apps downloaded from elsewhere need a *Developer ID Application* certificate
  (developer.apple.com → Certificates → +). Export it from Keychain Access with its private key as
  `.p12`, and set `APPLE_SIGNING_IDENTITY` to its full name. `security find-identity -v -p
  codesigning` on your Mac lists the exact name.
- **"APPLE_API_ISSUER: is not a UUID"** (twice in 0.7.1): the issuer is the *Issuer ID* shown
  above the list of keys in App Store Connect → Users and Access → Integrations → App Store
  Connect API, like `69a6de7e-…`. It is not the Key ID (`APPLE_API_KEY`), and it is not the team
  ID.
- **"GPG_PASSPHRASE: is not set" / "does not unlock GPG_PRIVATE_KEY"**: add the passphrase of
  that key as `GPG_PASSPHRASE`. Check it locally with
  `echo test | gpg --pinentry-mode loopback --clearsign --local-user <key id>`.
- **"Apple does not accept …"**: the form of each value is right, but Apple refused them
  together. Common causes: a revoked key, a key with too few rights (it needs the *Developer*
  role), or an issuer from another team.

- **"latest.json lacks a platform"**: that platform's job built without making a `.sig`
  (check its *Update signing setup* log), or its updater artifact is named in a way
  `updater-manifest.mjs` does not know; its log lists the files it used.
- **"failed to decode secret key" in the build**: the secret is not the whole contents of the
  `.key` file, or the password secret does not match. Keys made by Tauri CLI 2.9.3 to 2.10.0
  without a password are broken; make a new one.

- **"… is only partly set up" warnings** (the *Create the release* job, and its summary): a
  kind of signing switches on only when all of its secrets exist, so one added without the rest
  is skipped. The warning names the missing secrets; add them, or remove the stray one.
- **"No Apple signing secrets" in the log although they are set**: all three of
  `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD` and `APPLE_SIGNING_IDENTITY` must exist, and
  the identity must match the certificate's name exactly.
- **Notarization "Invalid"**: the job prints the notary log. Common causes are a binary signed
  without the hardened runtime or without a secure timestamp; Tauri and the CLI step set both.
- **`spctl` says "rejected" right after notarization**: Apple's ticket service can lag a minute;
  re-run the job.
- **Windows "signature UnknownError"**: the certificate chain is not trusted (e.g. a self-signed
  test certificate). Public releases need a certificate from a public CA or Trusted Signing.

## Trying an update locally

An update can be tried on one machine without publishing anything, with a throwaway key and a
web server on 127.0.0.1. Nothing of it is committed: the key and the config files stay in a
temporary folder, and the copies get their own identifier, so their settings and
`localStorage` are apart from an installed Numera and both can run at once.

```bash
T=$(mktemp -d); npx tauri signer generate --ci -p test -w "$T/test.key"
```

For each of two versions, a config file passed with `--config` overrides the version, sets
`"identifier": "org.numera.updatetest"`, `plugins.updater.pubkey` to the contents of
`$T/test.key.pub`, `endpoints` to `["http://127.0.0.1:<port>/latest.json"]` with
`"dangerousInsecureTransportProtocol": true`, and `bundle.createUpdaterArtifacts: true` (plus
`bundle.macOS.signingIdentity: "-"` on a Mac without a certificate). Build both in
`crates/numera-app` with `TAURI_SIGNING_PRIVATE_KEY="$(cat $T/test.key)"` and
`TAURI_SIGNING_PRIVATE_KEY_PASSWORD=test`:

```bash
npx tauri build --bundles app --config "$T/conf-0.9.0.json" -- --locked
```

Copy the older `.app` out, build the newer, put its `Numera.app.tar.gz` and `.sig` in a folder,
write `latest.json` there with `updater-manifest.mjs` (and the URLs changed to the local
server), serve it with `python3 -m http.server <port> --bind 127.0.0.1`, and start the older
copy with `NUMERA_CONFIG_DIR` set to an empty folder. To try the refusals, serve a file signed
with another key, a file changed after signing, a manifest with an older version and one whose
version is not the signed one.

**Without clicking.** Built with the cargo feature `update-selftest` (`npx tauri build
--features update-selftest …`; releases never have it), the app started with
`NUMERA_UPDATE_SELFTEST=<log file>` checks, downloads and installs an update without its dialog,
writes each step to the log as a JSON line and restarts or exits.
[`.github/scripts/update-e2e.mjs`](../.github/scripts/update-e2e.mjs) writes the configs and the
manifest of each case and checks the logs, `.github/scripts/update-e2e-run.sh` starts the copy
for each case (`run_case wrongkey` …, `run_case good`, `wait_for_update`, `run_case after`).

**On Windows and Linux**: *Actions → Update test → Run workflow*
([`update-test.yml`](../.github/workflows/update-test.yml), manual only) does all of this on
GitHub's runners for the setup `.exe`, the MSI and the AppImage, with a key made in the job (it
uses none of the repository's secrets): it installs 1.0.0 as a user would (`/S`, `msiexec /qn`),
checks the refusals (another key, a changed file, a version that is not the signed one) and that
an older or equal version is not offered, updates to 1.0.1 and starts the copy again. Each job
takes about two release builds' time.

## Known gaps

- Automatic updates were tried end to end on macOS (Apple Silicon) with two local builds and a
  throwaway key, with and without the dialog (*Trying an update locally* above), but not yet
  between two real releases. The *Update test* workflow does the same for Windows and Linux and
  has not run yet: run it before the first keyed release. The `.deb` and `.rpm` (password) and a
  notarized macOS update are tried only with a real release.
- Releases up to 0.9.0 cannot update themselves: 0.6.0 and earlier have no updater, and 0.7.0
  to 0.9.0 were built with an empty `plugins.updater.pubkey` (they say so when asked). Their
  users install the first release made with the key by hand; from there on updates are
  automatic.

- With Azure Trusted Signing the Windows jobs run `cargo install trusted-signing-cli --locked`
  without a version, so they take whatever version is newest. Pin it (`--version x.y.z`) once
  you have chosen one, since that job holds the Azure credentials.
- `scripts/release-local.sh` signs the macOS CLI with the Developer ID but does not notarize
  it (the CI does), and it makes no updater artifacts.
- Linux packages and the AppImage are not signed themselves; `SHA256SUMS.txt.asc` covers them.
