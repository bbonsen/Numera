//! Where Numera keeps the user's own files. Every part of Numera (CLI, desktop app,
//! browser mode, MCP server, simulator) asks here, so all user libraries sit side by side:
//!
//! ```text
//! ~/Numera/            home()          ($NUMERA_HOME overrides it)
//!   lib/               lib_dir()       function files, always on the search path
//!   packages/          packages_dir()  installed packages, one folder each (`pkg`)
//!   blocks/            blocks_dir()    user block libraries for the simulator
//!   pathdef.txt        pathdef_file()  folders saved with `savepath` or in Settings
//! ```
//!
//! Nothing here creates a folder: they are made when something is first saved there.

use std::path::{Path, PathBuf};

/// The user's Numera folder: `$NUMERA_HOME`, or `Numera` in the home folder.
pub fn home() -> PathBuf {
    if let Some(d) = std::env::var_os("NUMERA_HOME").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let base = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map_or_else(|| PathBuf::from("."), PathBuf::from);
    base.join("Numera")
}

/// User function files: `lib_dir()/name.nm` can be called as `name` from anywhere.
pub fn lib_dir() -> PathBuf {
    home().join("lib")
}

/// Installed packages, one folder per package.
pub fn packages_dir() -> PathBuf {
    home().join("packages")
}

/// User block libraries for the block simulator.
pub fn blocks_dir() -> PathBuf {
    home().join("blocks")
}

/// The saved search path: one folder per line.
pub fn pathdef_file() -> PathBuf {
    home().join("pathdef.txt")
}

/// The folders listed in `pathdef_file()` (missing file: none).
pub fn saved_path() -> Vec<PathBuf> {
    read_pathdef(&pathdef_file())
}

pub(crate) fn read_pathdef(file: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(file)
        .map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(PathBuf::from).collect())
        .unwrap_or_default()
}

/// Save `folders` as the search path that every new session starts with.
pub fn save_path(folders: &[PathBuf]) -> std::io::Result<PathBuf> {
    let file = pathdef_file();
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut s = String::from("# Numera search path: one folder per line, searched in this order after the current folder.\n# The library folder and installed packages are always added after these.\n");
    for f in folders {
        s.push_str(&f.display().to_string());
        s.push('\n');
    }
    std::fs::write(&file, s)?;
    Ok(file)
}
