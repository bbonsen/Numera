//! `numera update`: replace this binary with the newest release from GitHub.
//!
//! It asks the GitHub API for the latest (non-pre-)release, downloads the archive of this
//! platform and the release's `SHA256SUMS.txt`, checks the archive's SHA-256, unpacks it, runs
//! the new binary once (`--version`) and only then swaps it in for the running one. Where the
//! binary belongs to a package manager, or its folder is not writable, it prints what to do
//! instead. Downloads and unpacking use the system's `curl` and `tar` (both ship with macOS,
//! Linux and Windows 10 and later), so the CLI carries no HTTP or TLS library.

use std::cmp::Ordering;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const API: &str = "https://api.github.com/repos/bbonsen/Numera";
pub const USAGE: &str = "usage: numera update [--check] [--yes]";

pub struct Options {
    /// The GitHub API base of the repository (a local server in the tests).
    pub api: String,
    /// The binary to replace.
    pub exe: PathBuf,
    pub current: String,
    pub check_only: bool,
    /// Install without asking (`--yes`); without it the user is asked when stdin is a terminal.
    pub yes: bool,
    /// Whether there is a terminal to ask on.
    pub interactive: bool,
}

pub fn run(args: &[String]) -> Result<(), String> {
    for a in args {
        if !matches!(a.as_str(), "--check" | "--yes" | "-y") {
            return Err(format!("unknown option `{a}`\n{USAGE}"));
        }
    }
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this program's path: {e}"))?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let opts = Options {
        api: API.to_string(),
        exe,
        current: env!("CARGO_PKG_VERSION").to_string(),
        check_only: args.iter().any(|a| a == "--check"),
        yes: args.iter().any(|a| a == "--yes" || a == "-y"),
        interactive: std::io::IsTerminal::is_terminal(&std::io::stdin()),
    };
    update(&opts, &mut std::io::stdout().lock(), &mut std::io::stdin().lock())
}

/// What `update` did, for the tests.
pub fn update(o: &Options, out: &mut dyn Write, input: &mut dyn BufRead) -> Result<(), String> {
    let p = |out: &mut dyn Write, s: String| {
        let _ = writeln!(out, "{s}");
    };
    remove_stale_backup(&o.exe);
    let (target, ext) = release_target().ok_or("there is no release build of numera for this platform; build it from source")?;
    let rel = latest_release(&o.api)?;
    let latest = rel.tag.trim_start_matches('v').to_string();
    let newer = match (Version::parse(&latest), Version::parse(&o.current)) {
        (Some(l), Some(c)) => l > c,
        _ => return Err(format!("cannot compare versions `{latest}` and `{}`", o.current)),
    };
    if !newer {
        p(out, format!("numera {} is up to date (latest release: {}).", o.current, rel.tag));
        return Ok(());
    }
    p(out, format!("numera {latest} is available (this is {}).", o.current));
    if !rel.notes.trim().is_empty() {
        p(out, String::new());
        p(out, format!("Release notes ({}):", rel.page));
        for line in rel.notes.trim().lines().take(40) {
            p(out, format!("  {line}"));
        }
        if rel.notes.trim().lines().count() > 40 {
            p(out, format!("  … (the rest at {})", rel.page));
        }
        p(out, String::new());
    }
    if o.check_only {
        p(out, "Run `numera update` to install it.".into());
        return Ok(());
    }
    if let Some(why) = managed_elsewhere(&o.exe) {
        p(out, format!("{} is {why}; update it that way, or download numera {latest} from {}.", o.exe.display(), rel.page));
        return Ok(());
    }
    let dir = o.exe.parent().ok_or("this program has no folder")?;
    if !folder_writable(dir) {
        p(out, format!("Cannot write to {}. Run `sudo numera update` (or as an administrator on Windows), or download numera {latest} from {}.", dir.display(), rel.page));
        return Ok(());
    }
    if !o.yes {
        if !o.interactive {
            p(out, "Not installed: run `numera update --yes` to install without asking.".into());
            return Ok(());
        }
        let _ = write!(out, "Install it over {}? [y/N] ", o.exe.display());
        let _ = out.flush();
        let mut answer = String::new();
        let _ = input.read_line(&mut answer);
        if !matches!(answer.trim(), "y" | "Y" | "yes" | "Yes") {
            p(out, "Not installed.".into());
            return Ok(());
        }
    }

    let archive = format!("numera-{latest}-{target}.{ext}");
    let stable = format!("numera-cli-{target}.{ext}");
    let (name, url) = rel
        .asset(&archive)
        .map(|u| (archive.clone(), u))
        .or_else(|| rel.asset(&stable).map(|u| (stable.clone(), u)))
        .ok_or_else(|| format!("release {} has no {archive}", rel.tag))?;
    let sums_url = rel.asset("SHA256SUMS.txt").ok_or_else(|| format!("release {} has no SHA256SUMS.txt, so its download cannot be checked", rel.tag))?;

    let work = TempDir::new()?;
    p(out, format!("Downloading {name} …"));
    let data = download(&url)?;
    let sums = String::from_utf8(download(&sums_url)?).map_err(|_| "SHA256SUMS.txt is not text".to_string())?;
    verify_checksum(&data, &name, &sums)?;
    p(out, "Checksum verified against SHA256SUMS.txt.".into());
    let archive_path = work.0.join(&name);
    std::fs::write(&archive_path, &data).map_err(|e| format!("cannot save the download: {e}"))?;
    let unpacked = work.0.join("unpacked");
    std::fs::create_dir(&unpacked).map_err(|e| e.to_string())?;
    unpack(&archive_path, &unpacked)?;
    let exe_name = if cfg!(windows) { "numera.exe" } else { "numera" };
    let new_exe = find_file(&unpacked, exe_name).ok_or_else(|| format!("the archive holds no {exe_name}"))?;

    // The new binary must run and say it is the version we downloaded.
    let said = Command::new(&new_exe).arg("--version").output().map_err(|e| format!("the downloaded numera does not run: {e}"))?;
    let said = String::from_utf8_lossy(&said.stdout).trim().to_string();
    if said != format!("numera {latest}") {
        return Err(format!("the downloaded numera reports `{said}`, expected `numera {latest}`; nothing was changed"));
    }
    replace_exe(&new_exe, &o.exe)?;
    p(out, format!("Updated {} to numera {latest}.", o.exe.display()));
    Ok(())
}

// ---- release metadata -------------------------------------------------------------------

#[derive(Debug)]
pub struct Release {
    pub tag: String,
    pub notes: String,
    pub page: String,
    pub assets: Vec<(String, String)>,
}

impl Release {
    fn asset(&self, name: &str) -> Option<String> {
        self.assets.iter().find(|(n, _)| n == name).map(|(_, u)| u.clone())
    }
}

pub fn parse_release(json: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("unexpected answer from GitHub: {e}"))?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let tag = s("tag_name");
    if tag.is_empty() {
        let msg = s("message");
        return Err(if msg.is_empty() { "GitHub's answer names no release".into() } else { format!("GitHub: {msg}") });
    }
    let assets = v
        .get("assets")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
        .filter_map(|a| Some((a.get("name")?.as_str()?.to_string(), a.get("browser_download_url")?.as_str()?.to_string())))
        .collect();
    Ok(Release { tag, notes: s("body"), page: s("html_url"), assets })
}

fn latest_release(api: &str) -> Result<Release, String> {
    let body = download(&format!("{api}/releases/latest")).map_err(|e| format!("cannot reach GitHub to check for updates: {e}"))?;
    parse_release(&String::from_utf8_lossy(&body))
}

/// The release target triple and archive type of this build.
pub fn release_target() -> Option<(&'static str, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some(("aarch64-apple-darwin", "tar.gz")),
        ("macos", "x86_64") => Some(("x86_64-apple-darwin", "tar.gz")),
        ("linux", "x86_64") => Some(("x86_64-unknown-linux-gnu", "tar.gz")),
        ("windows", "x86_64") => Some(("x86_64-pc-windows-msvc", "zip")),
        _ => None,
    }
}

// ---- versions ---------------------------------------------------------------------------

/// A semantic version (`1.2.3`, `1.2.3-rc.1`); build metadata (`+…`) is ignored.
#[derive(Debug, PartialEq, Eq)]
pub struct Version {
    core: [u64; 3],
    pre: Vec<String>,
}

impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim().trim_start_matches('v');
        let s = s.split('+').next()?;
        let (core, pre) = match s.split_once('-') {
            Some((c, p)) => (c, p.split('.').map(str::to_string).collect()),
            None => (s, Vec::new()),
        };
        let mut n = core.split('.').map(|x| x.parse::<u64>().ok());
        let core = [n.next()??, n.next()??, n.next()??];
        if n.next().is_some() {
            return None;
        }
        Some(Version { core, pre })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core.cmp(&other.core).then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater, // 1.0.0 > 1.0.0-rc.1
            (false, true) => Ordering::Less,
            (false, false) => {
                for (a, b) in self.pre.iter().zip(&other.pre) {
                    let o = match (a.parse::<u64>(), b.parse::<u64>()) {
                        (Ok(x), Ok(y)) => x.cmp(&y),
                        (Ok(_), Err(_)) => Ordering::Less,
                        (Err(_), Ok(_)) => Ordering::Greater,
                        (Err(_), Err(_)) => a.cmp(b),
                    };
                    if o != Ordering::Equal {
                        return o;
                    }
                }
                self.pre.len().cmp(&other.pre.len())
            }
        })
    }
}

// ---- checksums --------------------------------------------------------------------------

/// Checks `data` against the line for `name` in a `sha256sum` listing.
pub fn verify_checksum(data: &[u8], name: &str, sums: &str) -> Result<(), String> {
    let want = sums
        .lines()
        .filter_map(|l| {
            let (hash, file) = l.trim_end().split_once(char::is_whitespace)?;
            let file = file.trim_start().trim_start_matches('*');
            (file == name).then(|| hash.to_ascii_lowercase())
        })
        .next()
        .ok_or_else(|| format!("SHA256SUMS.txt has no line for {name}"))?;
    let got = hex(&sha256(data));
    if got != want {
        return Err(format!("checksum mismatch for {name}: expected {want}, got {got}; the download is damaged or was altered, nothing was changed"));
    }
    Ok(())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// SHA-256 (FIPS 180-4).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, c) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*c);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

// ---- files and processes ----------------------------------------------------------------

/// Fetches a URL with the system's curl. Only https is allowed, except for a local server.
fn download(url: &str) -> Result<Vec<u8>, String> {
    let local = url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:");
    let proto = if local { "=http" } else { "=https" };
    let out = Command::new("curl")
        .args(["--fail", "--silent", "--show-error", "--location", "--proto", proto, "--proto-redir", proto, "--max-time", "600"])
        .args(["--header", "Accept: application/vnd.github+json", "--user-agent", concat!("numera-cli/", env!("CARGO_PKG_VERSION"))])
        .arg(url)
        .output()
        .map_err(|e| format!("cannot run curl ({e}); numera update needs curl"))?;
    if !out.status.success() {
        return Err(format!("download of {url} failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

fn unpack(archive: &Path, into: &Path) -> Result<(), String> {
    // bsdtar (macOS, Windows) reads .zip as well as .tar.gz; GNU tar needs only .tar.gz here
    let flag = if archive.extension().is_some_and(|e| e == "gz") { "-xzf" } else { "-xf" };
    let out = Command::new("tar").arg(flag).arg(archive).arg("-C").arg(into).output().map_err(|e| format!("cannot run tar ({e})"))?;
    if !out.status.success() {
        return Err(format!("cannot unpack {}: {}", archive.display(), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n == name) {
            return Some(p);
        }
    }
    None
}

/// Why this binary should not be replaced in place, if it should not.
pub fn managed_elsewhere(exe: &Path) -> Option<&'static str> {
    let s = exe.to_string_lossy().replace('\\', "/");
    if s.contains("/Cellar/") || s.contains("/homebrew/") || s.contains("/linuxbrew/") {
        Some("installed by Homebrew (`brew upgrade`)")
    } else if s.starts_with("/nix/store/") {
        Some("in the Nix store")
    } else if s.starts_with("/usr/bin/") || s.starts_with("/bin/") {
        Some("installed by the system's package manager")
    } else if s.contains("/target/debug/") || (s.contains("/target/") && s.contains("/release/")) {
        Some("a build from source (`git pull` and `cargo build --release -p numera-cli`)")
    } else {
        None
    }
}

fn folder_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".numera-update-probe-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

fn backup_path(exe: &Path) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(".old");
    PathBuf::from(s)
}

/// Windows cannot delete a running program, so the previous one is left as `numera.exe.old`
/// and removed by the next run of `numera update`.
fn remove_stale_backup(exe: &Path) {
    let _ = std::fs::remove_file(backup_path(exe));
}

/// Puts `new` in place of `exe`: copied next to it first, so the final step is a rename within
/// one folder (atomic on Unix, where a running program may be replaced).
fn replace_exe(new: &Path, exe: &Path) -> Result<(), String> {
    let dir = exe.parent().ok_or("no folder")?;
    let staged = dir.join(format!(".numera-update-{}", std::process::id()));
    std::fs::copy(new, &staged).map_err(|e| format!("cannot copy the new numera to {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755));
    }
    if cfg!(windows) {
        // a running .exe cannot be overwritten, but it can be renamed
        let old = backup_path(exe);
        let _ = std::fs::remove_file(&old);
        if exe.exists() {
            std::fs::rename(exe, &old).map_err(|e| {
                let _ = std::fs::remove_file(&staged);
                format!("cannot move {} aside: {e}", exe.display())
            })?;
        }
        if let Err(e) = std::fs::rename(&staged, exe) {
            let _ = std::fs::rename(&old, exe);
            let _ = std::fs::remove_file(&staged);
            return Err(format!("cannot install the new numera: {e}"));
        }
    } else if let Err(e) = std::fs::rename(&staged, exe) {
        let _ = std::fs::remove_file(&staged);
        return Err(format!("cannot install the new numera: {e}"));
    }
    Ok(())
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<TempDir, String> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("numera-update-{}-{n}-{nanos}", std::process::id()));
        // create_dir, not create_dir_all: a folder that already exists is not ours
        std::fs::create_dir(&p).map_err(|e| format!("cannot create {}: {e}", p.display()))?;
        Ok(TempDir(p))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_the_standard_vectors() {
        assert_eq!(hex(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            hex(&sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(hex(&sha256(&vec![b'a'; 1_000_000])), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn versions_compare_as_semver() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("0.7.0") > v("0.6.0"));
        assert!(v("v0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("1.0.0-rc.1"));
        assert!(v("1.0.0-rc.2") > v("1.0.0-rc.1"));
        assert!(v("1.0.0-rc.10") > v("1.0.0-rc.9"));
        assert!(v("1.0.0-beta") > v("1.0.0-alpha.3"));
        assert!(v("1.0.0-alpha.1") > v("1.0.0-alpha"));
        assert!(v("1.0.0-alpha.beta") > v("1.0.0-alpha.1"));
        assert_eq!(v("0.6.0+build.5"), v("0.6.0"));
        assert!(Version::parse("0.6").is_none());
        assert!(Version::parse("0.6.0.1").is_none());
        assert!(Version::parse("latest").is_none());
    }

    #[test]
    fn checksums_are_checked_by_name() {
        let data = b"abc";
        let good = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let sums = format!("0000  other.tar.gz\n{good}  numera-1.0.0-x.tar.gz\n");
        assert!(verify_checksum(data, "numera-1.0.0-x.tar.gz", &sums).is_ok());
        // binary-mode marker and upper case are accepted
        assert!(verify_checksum(data, "a.zip", &format!("{} *a.zip", good.to_uppercase())).is_ok());
        assert!(verify_checksum(b"abd", "numera-1.0.0-x.tar.gz", &sums).unwrap_err().contains("mismatch"));
        assert!(verify_checksum(data, "missing.zip", &sums).unwrap_err().contains("no line"));
        // a name that only ends like the wanted one does not count
        assert!(verify_checksum(data, "x.tar.gz", &format!("{good}  numera-x.tar.gz")).is_err());
    }

    #[test]
    fn release_json_is_read() {
        let r = parse_release(
            r#"{"tag_name":"v0.7.0","body":"Notes","html_url":"https://example.org/r",
                "assets":[{"name":"SHA256SUMS.txt","browser_download_url":"https://example.org/s"}]}"#,
        )
        .unwrap();
        assert_eq!(r.tag, "v0.7.0");
        assert_eq!(r.asset("SHA256SUMS.txt").as_deref(), Some("https://example.org/s"));
        assert!(parse_release(r#"{"message":"API rate limit exceeded"}"#).unwrap_err().contains("rate limit"));
    }

    #[test]
    fn package_managed_binaries_are_left_alone() {
        assert!(managed_elsewhere(Path::new("/opt/homebrew/Cellar/numera/0.6.0/bin/numera")).is_some());
        assert!(managed_elsewhere(Path::new("/nix/store/abc-numera/bin/numera")).is_some());
        assert!(managed_elsewhere(Path::new("/home/a/src/Numera/target/release/numera")).is_some());
        assert!(managed_elsewhere(Path::new("/usr/local/bin/numera")).is_none());
        assert!(managed_elsewhere(Path::new(r"C:\Users\a\bin\numera.exe")).is_none());
    }

    /// The whole update against a fake GitHub on 127.0.0.1: a newer release whose archive holds
    /// a stand-in `numera` script. Needs curl and tar, as `numera update` itself does.
    #[cfg(unix)]
    mod fake_server {
        use super::super::*;
        use std::collections::HashMap;
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        fn serve(routes: Arc<Mutex<HashMap<String, Vec<u8>>>>) -> String {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
            std::thread::spawn(move || {
                for s in l.incoming() {
                    let Ok(mut s) = s else { continue };
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let body = routes.lock().unwrap().get(&path).cloned();
                    let _ = match body {
                        Some(b) => {
                            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len());
                            s.write_all(&b)
                        }
                        None => write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
                    };
                }
            });
            base
        }

        struct Fixture {
            dir: TempDir,
            base: String,
            routes: Arc<Mutex<HashMap<String, Vec<u8>>>>,
            exe: PathBuf,
        }

        /// A release v9.9.0 with an archive whose `numera` prints `numera <says>`.
        fn fixture(says: &str) -> Fixture {
            let (target, _) = release_target().expect("a release platform");
            let dir = TempDir::new().unwrap();
            let name = format!("numera-9.9.0-{target}");
            let pkg = dir.0.join("pkg").join(&name);
            std::fs::create_dir_all(&pkg).unwrap();
            let script = pkg.join("numera");
            std::fs::write(&script, format!("#!/bin/sh\necho 'numera {says}'\n")).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            let archive = dir.0.join(format!("{name}.tar.gz"));
            let ok = Command::new("tar").arg("-czf").arg(&archive).arg("-C").arg(dir.0.join("pkg")).arg(&name).status().unwrap();
            assert!(ok.success());
            let data = std::fs::read(&archive).unwrap();

            let routes = Arc::new(Mutex::new(HashMap::new()));
            let base = serve(routes.clone());
            let release = serde_json::json!({
                "tag_name": "v9.9.0",
                "body": "- Faster everything",
                "html_url": format!("{base}/release"),
                "assets": [
                    {"name": format!("{name}.tar.gz"), "browser_download_url": format!("{base}/dl/{name}.tar.gz")},
                    {"name": "SHA256SUMS.txt", "browser_download_url": format!("{base}/dl/SHA256SUMS.txt")}
                ]
            });
            let sums = format!("{}  {name}.tar.gz\n", hex(&sha256(&data)));
            {
                let mut r = routes.lock().unwrap();
                r.insert("/repo/releases/latest".into(), release.to_string().into_bytes());
                r.insert(format!("/dl/{name}.tar.gz"), data);
                r.insert("/dl/SHA256SUMS.txt".into(), sums.into_bytes());
            }
            let bin = dir.0.join("bin");
            std::fs::create_dir(&bin).unwrap();
            let exe = bin.join("numera");
            std::fs::write(&exe, "old").unwrap();
            Fixture { dir, base, routes, exe }
        }

        fn opts(f: &Fixture, current: &str) -> Options {
            Options { api: format!("{}/repo", f.base), exe: f.exe.clone(), current: current.into(), check_only: false, yes: true, interactive: false }
        }

        fn run(o: &Options) -> (Result<(), String>, String) {
            let mut out = Vec::new();
            let r = update(o, &mut out, &mut std::io::empty());
            (r, String::from_utf8(out).unwrap())
        }

        #[test]
        fn installs_a_verified_newer_release() {
            let f = fixture("9.9.0");
            let (r, out) = run(&opts(&f, "0.6.0"));
            assert!(r.is_ok(), "{r:?}\n{out}");
            assert!(out.contains("Faster everything"), "{out}");
            assert!(out.contains("Checksum verified"), "{out}");
            assert!(std::fs::read_to_string(&f.exe).unwrap().contains("numera 9.9.0"));
            // nothing staged is left behind
            let left: Vec<_> = std::fs::read_dir(f.exe.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect();
            assert_eq!(left.len(), 1, "{left:?}");
            let _ = &f.dir;
        }

        #[test]
        fn up_to_date_and_check_only_change_nothing() {
            let f = fixture("9.9.0");
            let (r, out) = run(&opts(&f, "9.9.0"));
            assert!(r.is_ok() && out.contains("up to date"), "{out}");
            let mut o = opts(&f, "0.6.0");
            o.check_only = true;
            let (r, out) = run(&o);
            assert!(r.is_ok() && out.contains("9.9.0 is available"), "{out}");
            // without --yes and without a terminal nothing is installed either
            let mut o = opts(&f, "0.6.0");
            o.yes = false;
            let (r, out) = run(&o);
            assert!(r.is_ok() && out.contains("--yes"), "{out}");
            assert_eq!(std::fs::read_to_string(&f.exe).unwrap(), "old");
        }

        #[test]
        fn asks_before_installing_when_interactive() {
            let f = fixture("9.9.0");
            let mut o = opts(&f, "0.6.0");
            o.yes = false;
            o.interactive = true;
            let mut out = Vec::new();
            update(&o, &mut out, &mut "n\n".as_bytes()).unwrap();
            assert_eq!(std::fs::read_to_string(&f.exe).unwrap(), "old");
            update(&o, &mut out, &mut "y\n".as_bytes()).unwrap();
            assert!(std::fs::read_to_string(&f.exe).unwrap().contains("9.9.0"));
        }

        #[test]
        fn a_tampered_archive_is_refused() {
            let f = fixture("9.9.0");
            f.routes.lock().unwrap().insert("/dl/SHA256SUMS.txt".into(), format!("{}  numera-9.9.0-{}.tar.gz\n", "0".repeat(64), release_target().unwrap().0).into_bytes());
            let (r, _) = run(&opts(&f, "0.6.0"));
            assert!(r.unwrap_err().contains("checksum mismatch"));
            assert_eq!(std::fs::read_to_string(&f.exe).unwrap(), "old");
        }

        #[test]
        fn a_binary_that_reports_another_version_is_refused() {
            let f = fixture("1.2.3");
            let (r, _) = run(&opts(&f, "0.6.0"));
            assert!(r.unwrap_err().contains("expected `numera 9.9.0`"));
            assert_eq!(std::fs::read_to_string(&f.exe).unwrap(), "old");
        }

        #[test]
        fn a_missing_checksum_file_is_refused() {
            let f = fixture("9.9.0");
            f.routes.lock().unwrap().remove("/dl/SHA256SUMS.txt");
            let (r, _) = run(&opts(&f, "0.6.0"));
            assert!(r.is_err());
            assert_eq!(std::fs::read_to_string(&f.exe).unwrap(), "old");
        }
    }
}
