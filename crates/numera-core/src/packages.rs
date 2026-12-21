//! Packages: a folder of function files that someone can hand to someone else.
//!
//! ```text
//! mytools/
//!   DESCRIPTION        optional manifest (below)
//!   smooth.nm          function files, callable by name once the package is loaded
//!   peaks2.nm
//!   private/ examples/ any subfolder: not on the path
//! ```
//!
//! The manifest is Octave's `DESCRIPTION` shape, `Key: value` lines:
//!
//! ```text
//! Name: mytools
//! Version: 1.2.0
//! Description: Smoothing and test surfaces
//! Depends: otherpkg, thirdpkg (>= 1.0)
//! Autoload: yes
//! ```
//!
//! Without one the folder name is the package name. Installed packages live in
//! [`crate::locations::packages_dir`], one folder each: `pkg install folder` or
//! `pkg install file.zip` copies one there, and dropping a folder there by hand works too.
//! Every installed package is loaded (put on the search path) when a session starts,
//! unless its manifest says `Autoload: no`; `pkg load` / `pkg unload` change that for the
//! session. There are no `+namespace` folders: function names are global, so a package
//! should give its functions distinctive names.

use crate::error::{Error, Result};
use crate::locations;
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "DESCRIPTION";

#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub description: String,
    /// Names of the packages this one needs (version constraints dropped).
    pub depends: Vec<String>,
    pub autoload: bool,
    pub dir: PathBuf,
}

/// Read a package folder's manifest (or make one up from the folder name).
pub fn read_package(dir: &Path) -> Package {
    let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut p = Package { name: folder, version: String::new(), description: String::new(), depends: Vec::new(), autoload: true, dir: dir.to_path_buf() };
    let Ok(text) = std::fs::read_to_string(dir.join(MANIFEST)) else { return p };
    let mut last: Option<String> = None;
    for line in text.lines() {
        // indented lines continue the previous field (as in Octave's DESCRIPTION)
        if line.starts_with([' ', '\t']) && last.as_deref() == Some("description") {
            p.description.push(' ');
            p.description.push_str(line.trim());
            continue;
        }
        let Some((k, v)) = line.split_once(':') else { continue };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
        match k.as_str() {
            "name" if !v.is_empty() => p.name = v.to_string(),
            "version" => p.version = v.to_string(),
            "description" | "title" if p.description.is_empty() || k == "description" => p.description = v.to_string(),
            "depends" => {
                p.depends = v
                    .split(',')
                    .map(|d| d.split(['(', ' ', '>', '<', '=']).next().unwrap_or("").trim().to_string())
                    .filter(|d| !d.is_empty() && !d.eq_ignore_ascii_case("octave") && !d.eq_ignore_ascii_case("numera"))
                    .collect()
            }
            "autoload" => p.autoload = !matches!(v.to_ascii_lowercase().as_str(), "no" | "false" | "0"),
            _ => {}
        }
        last = Some(k);
    }
    p
}

fn hidden(name: &str) -> bool {
    name.starts_with('.') || name == "__MACOSX"
}

/// Packages in [`locations::packages_dir`], by name.
pub fn installed() -> Vec<Package> {
    installed_in(&locations::packages_dir())
}

pub(crate) fn installed_in(root: &Path) -> Vec<Package> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut v: Vec<Package> = entries
        .flatten()
        .filter(|e| e.path().is_dir() && !hidden(&e.file_name().to_string_lossy()))
        .map(|e| read_package(&e.path()))
        .collect();
    v.sort_by_key(|p| p.name.to_lowercase());
    v
}

/// The installed package called `name`.
pub fn find(name: &str) -> Option<Package> {
    installed().into_iter().find(|p| p.name == name)
}

fn check_name(name: &str) -> Result<()> {
    let ok = !name.is_empty() && !hidden(name) && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if ok {
        Ok(())
    } else {
        Err(Error::msg(format!("`{name}` cannot be a package name")).hint("use letters, digits, `_`, `-` and `.`; set it with a `Name:` line in the package's DESCRIPTION file"))
    }
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)?.flatten() {
        let name = e.file_name();
        if hidden(&name.to_string_lossy()) {
            continue;
        }
        let ty = e.file_type()?;
        if ty.is_dir() {
            copy_dir(&e.path(), &dst.join(&name))?;
        } else if ty.is_file() {
            std::fs::copy(e.path(), dst.join(&name))?;
        }
    }
    Ok(())
}

fn unzip(file: &Path, dst: &Path) -> Result<()> {
    let bad = |e: &dyn std::fmt::Display| Error::msg(format!("cannot read `{}` as a zip file: {e}", file.display()));
    let f = std::fs::File::open(file).map_err(|e| Error::msg(format!("cannot open `{}`: {e}", file.display())))?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| bad(&e))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| bad(&e))?;
        // names that would land outside the folder are skipped
        let Some(rel) = entry.enclosed_name() else { continue };
        if rel.components().any(|c| hidden(&c.as_os_str().to_string_lossy())) {
            continue;
        }
        let out = dst.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| bad(&e))?;
        } else {
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p).map_err(|e| bad(&e))?;
            }
            let mut w = std::fs::File::create(&out).map_err(|e| bad(&e))?;
            std::io::copy(&mut entry, &mut w).map_err(|e| bad(&e))?;
        }
    }
    Ok(())
}

/// The package root inside an unpacked folder: the folder itself, or its only subfolder
/// when that is all there is (a zip of `mytools/`).
fn package_root(dir: &Path) -> PathBuf {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.flatten().filter(|e| !hidden(&e.file_name().to_string_lossy())).map(|e| e.path()).collect())
        .unwrap_or_default();
    match entries.as_slice() {
        [only] if only.is_dir() => only.clone(),
        _ => dir.to_path_buf(),
    }
}

/// Install the package in folder or zip file `src` into [`locations::packages_dir`],
/// replacing an installed package of the same name. Returns it and the names of the
/// packages it depends on that are not installed.
pub fn install(src: &Path) -> Result<(Package, Vec<String>)> {
    install_into(src, &locations::packages_dir())
}

pub(crate) fn install_into(src: &Path, root: &Path) -> Result<(Package, Vec<String>)> {
    let is_zip = src.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if !src.is_dir() && !(is_zip && src.is_file()) {
        return Err(Error::msg(format!("`{}` is not a folder or a .zip file", src.display())).hint(format!(
            "relative paths start at the current folder, {}",
            std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default()
        )));
    }
    let io = |e: std::io::Error| Error::msg(format!("cannot install into `{}`: {e}", root.display()));
    std::fs::create_dir_all(root).map_err(io)?;
    // unpack next to the packages, so the final move is a rename
    let tmp = root.join(format!(".installing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let staged = (|| {
        if is_zip {
            unzip(src, &tmp)?;
            Ok(package_root(&tmp))
        } else {
            let name = src.canonicalize().ok().and_then(|p| p.file_name().map(|n| n.to_os_string())).unwrap_or_else(|| "package".into());
            let dst = tmp.join(name);
            copy_dir(src, &dst).map_err(io)?;
            Ok(dst)
        }
    })();
    let result = staged.and_then(|staged| {
        let mut pkg = read_package(&staged);
        if is_zip && staged == tmp {
            // a zip of loose files: name it after the zip unless the manifest does
            if !staged.join(MANIFEST).is_file() {
                pkg.name = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            }
        }
        check_name(&pkg.name)?;
        let has_code = std::fs::read_dir(&staged)
            .map(|r| r.flatten().any(|e| e.path().extension().is_some_and(|x| x == "nm" || x == "m")))
            .unwrap_or(false);
        if !has_code {
            return Err(Error::msg(format!("`{}` has no function files (.nm) at its top level", src.display()))
                .hint("a package is a folder of name.nm files, with an optional DESCRIPTION file"));
        }
        let dest = root.join(&pkg.name);
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(io)?;
        }
        std::fs::rename(&staged, &dest).map_err(io)?;
        pkg.dir = dest;
        let have = installed_in(root);
        let missing = pkg.depends.iter().filter(|d| !have.iter().any(|p| &p.name == *d)).cloned().collect();
        Ok((pkg, missing))
    });
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// Remove the installed package `name`; returns the folder that was removed.
pub fn uninstall(name: &str) -> Result<PathBuf> {
    let p = find(name).ok_or_else(|| Error::msg(format!("there is no installed package called `{name}`")).hint("`pkg list` shows the installed packages"))?;
    std::fs::remove_dir_all(&p.dir).map_err(|e| Error::msg(format!("cannot remove `{}`: {e}", p.dir.display())))?;
    Ok(p.dir)
}

/// `name` and the packages it needs, dependencies first.
pub(crate) fn with_dependencies(name: &str, all: &[Package]) -> Result<Vec<Package>> {
    fn visit(name: &str, all: &[Package], out: &mut Vec<Package>, stack: &mut Vec<String>) -> Result<()> {
        if out.iter().any(|p| p.name == name) || stack.iter().any(|s| s == name) {
            return Ok(());
        }
        let p = all.iter().find(|p| p.name == name).ok_or_else(|| {
            let mut e = Error::msg(format!("there is no installed package called `{name}`"));
            if let Some(from) = stack.last() {
                e = Error::msg(format!("package `{from}` needs `{name}`, which is not installed"));
            }
            e.hint("install it with `pkg install <folder or zip>`; `pkg list` shows what is installed")
        })?;
        stack.push(name.to_string());
        for d in &p.depends {
            visit(d, all, out, stack)?;
        }
        stack.pop();
        out.push(p.clone());
        Ok(())
    }
    let mut out = Vec::new();
    visit(name, all, &mut out, &mut Vec::new())?;
    Ok(out)
}
