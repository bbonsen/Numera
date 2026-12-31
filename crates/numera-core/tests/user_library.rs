//! The user library folder, the saved search path, help from comments and packages.
//!
//! `NUMERA_HOME` is process-wide, so everything that depends on it runs in one test.

use numera_core::{Interpreter, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("numera-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    // without Windows' `\\?\` prefix, which is no path one would type
    let c = std::fs::canonicalize(&d).unwrap();
    c.to_str().and_then(|s| s.strip_prefix(r"\\?\")).map_or(c.clone(), PathBuf::from)
}

fn write(path: &Path, src: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, src).unwrap();
}

/// Rewrite a file and move its time forward, so a change is seen even within one clock tick.
fn edit(path: &Path, src: &str) {
    write(path, src);
    let f = std::fs::File::options().append(true).open(path).unwrap();
    f.set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
}

fn eval(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
}

fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap_or_else(|| panic!("no {n}")).to_matrix().unwrap().data.into_vec()
}

fn text(it: &Interpreter, n: &str) -> String {
    match it.get_var(n) {
        Some(Value::Str(s) | Value::Char(s)) => s.clone(),
        other => panic!("{n} is {other:?}"),
    }
}

fn session() -> Interpreter {
    let mut it = Interpreter::new();
    it.use_user_path();
    it
}

#[test]
fn library_folder_packages_and_saved_path() {
    let home = temp_dir("home");
    std::env::set_var("NUMERA_HOME", &home);
    let lib = home.join("lib");
    assert_eq!(numera_core::locations::lib_dir(), lib);
    assert_eq!(numera_core::locations::blocks_dir(), home.join("blocks"));

    // ---- a function in the library folder runs by name; which, help and exist find it
    write(
        &lib.join("twice.nm"),
        "function y = twice(x)\n% Double a value.\n%   y = twice(x) returns 2*x, elementwise.\n  y = 2 * x;\nend\n",
    );
    let mut it = session();
    eval(&mut it, "a = twice(21); w = which(\"twice\"); e = exist(\"twice\"); eb = exist(\"sin\"); u = userpath;");
    assert_eq!(num(&it, "a"), [42.0]);
    assert_eq!(text(&it, "w"), lib.join("twice.nm").display().to_string());
    assert_eq!((num(&it, "e"), num(&it, "eb")), (vec![2.0], vec![5.0]));
    assert_eq!(text(&it, "u"), lib.display().to_string());
    let h = eval(&mut it, "help twice");
    assert!(h.starts_with("y = twice(x) — Double a value.\n"), "{h}");
    assert!(h.contains("returns 2*x, elementwise.") && h.contains("twice.nm"), "{h}");
    assert!(eval(&mut it, "path").contains("(your library folder)"));
    // the folder listing includes it, with its help
    let fns = it.user_functions();
    let f = fns.iter().find(|f| f.name == "twice").expect("twice listed");
    assert!(f.help.starts_with("y = twice(x) — Double a value.") && f.package.is_none() && !f.script);

    // ---- edits are picked up; a new file is found without restarting
    edit(&lib.join("twice.nm"), "function y = twice(x)\n  y = 3 * x;\nend\n");
    write(&lib.join("half.nm"), "function y = half(x)\n  y = x / 2;\nend\n");
    eval(&mut it, "a = twice(2); b = half(8);");
    assert_eq!((num(&it, "a"), num(&it, "b")), (vec![6.0], vec![4.0]));

    // ---- packages: install from a folder, functions work, which names the package
    let src = temp_dir("pkgsrc");
    write(&src.join("geom/DESCRIPTION"), "Name: geomtools\nVersion: 1.2.0\nDescription: Small geometry\n  helpers\nDepends: basetools (>= 1.0)\n");
    write(&src.join("geom/hyp.nm"), "% Hypotenuse of a right triangle.\nfunction c = hyp(a, b)\n  c = sqrt(a^2 + base_sq(b));\nend\n");
    write(&src.join("base/base_sq.nm"), "function y = base_sq(x)\n  y = x^2;\nend\n");
    let out = eval(&mut it, &format!("pkg install {}", src.join("geom").display()));
    assert!(out.contains("installed geomtools 1.2.0") && out.contains("needs basetools"), "{out}");
    let err = it.eval("c = hyp(3, 4)").unwrap_err();
    assert!(err.message.contains("base_sq"), "{err}");
    // the dependency, from a zip of loose files: named after the zip
    let zip_path = src.join("basetools.zip");
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        z.start_file("base_sq.nm", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"function y = base_sq(x)\n  y = x^2;\nend\n").unwrap();
        z.start_file("../evil.nm", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"x = 1;\n").unwrap();
        z.finish().unwrap();
    }
    eval(&mut it, &format!("pkg install {}", zip_path.display()));
    assert!(!home.join("packages/evil.nm").exists(), "zip entries stay inside the package");
    eval(&mut it, "c = hyp(3, 4); w = which(\"hyp\"); s = pkg(\"list\"); n = numel(s); d = s(2).description;");
    assert_eq!(num(&it, "c"), [5.0]);
    assert!(text(&it, "w").ends_with("hyp.nm (package geomtools)"), "{}", text(&it, "w"));
    assert_eq!(num(&it, "n"), [2.0]);
    assert_eq!(text(&it, "d"), "Small geometry helpers");
    assert!(eval(&mut it, "help hyp").starts_with("c = hyp(a, b) — Hypotenuse of a right triangle."));
    let listed = eval(&mut it, "pkg list");
    assert!(listed.contains("geomtools") && listed.contains("1.2.0") && listed.contains("yes"), "{listed}");
    assert!(eval(&mut it, "pkg describe geomtools").contains("functions: hyp"));

    // a new session loads the installed packages (dependencies first)
    let mut it2 = session();
    eval(&mut it2, "c = hyp(6, 8);");
    assert_eq!(num(&it2, "c"), [10.0]);
    // unload takes it off the path; load puts it back with what it needs
    eval(&mut it2, "pkg unload geomtools; pkg unload basetools; e = exist(\"hyp\");");
    assert_eq!(num(&it2, "e"), [0.0]);
    eval(&mut it2, "pkg load geomtools; c = hyp(3, 4);");
    assert_eq!(num(&it2, "c"), [5.0]);
    // a package whose manifest says Autoload: no stays off the path until loaded
    write(&home.join("packages/manual/DESCRIPTION"), "Name: manual\nAutoload: no\n");
    write(&home.join("packages/manual/manual_fn.nm"), "function y = manual_fn()\n  y = 7;\nend\n");
    let mut it3 = session();
    eval(&mut it3, "e = exist(\"manual_fn\"); pkg load manual; y = manual_fn();");
    assert_eq!((num(&it3, "e"), num(&it3, "y")), (vec![0.0], vec![7.0]));
    // uninstall removes the folder
    eval(&mut it3, "pkg uninstall manual");
    assert!(!home.join("packages/manual").exists());
    assert!(it3.eval("manual_fn()").is_err());

    // ---- savepath keeps added folders for the next session; genpath adds subfolders
    let extra = temp_dir("extra");
    write(&extra.join("sub/deeper/deep_fn.nm"), "function y = deep_fn()\n  y = 11;\nend\n");
    write(&extra.join("private/hidden_fn.nm"), "function y = hidden_fn()\n  y = 0;\nend\n");
    eval(&mut it, &format!("addpath(genpath('{}')); savepath;", extra.display()));
    let saved = numera_core::locations::saved_path();
    assert_eq!(saved, vec![extra.clone(), extra.join("sub"), extra.join("sub/deeper")], "private folders are left out");
    let mut it4 = session();
    eval(&mut it4, "y = deep_fn(); e = exist(\"hidden_fn\");");
    assert_eq!((num(&it4, "y"), num(&it4, "e")), (vec![11.0], vec![0.0]));
    // the library folder and packages come after the saved folders
    let p = it4.search_path();
    assert_eq!(&p[..3], &saved[..]);
    assert_eq!(p[3], lib);
    assert!(p[4..].iter().all(|d| d.starts_with(home.join("packages"))));
    assert_eq!(it4.user_folders(), saved);

    std::env::remove_var("NUMERA_HOME");
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&src);
    let _ = std::fs::remove_dir_all(&extra);
}

#[test]
fn help_text_comes_from_the_leading_comment() {
    let dir = temp_dir("helptext");
    write(&dir.join("after.nm"), "function [s, p] = after(a, b)\n%AFTER Sum and product.\n%  [s, p] = after(a, b)\n%\n%  See also: plus\n  s = a + b; p = a * b;\nend\n");
    write(&dir.join("before.nm"), "# Octave puts help above the function.\n# Second line.\n\nfunction before()\nend\n");
    write(&dir.join("bare.nm"), "function bare(x)\n  disp(x)\nend\n");
    write(&dir.join("licensed.nm"), "% Copyright 2026 Someone\nfunction licensed()\nend\n");
    write(&dir.join("myscript.nm"), "% Set up the constants.\ng = 9.81;\n");
    write(&dir.join("sin.nm"), "function y = sin(x)\n% My own sine.\n  y = 0 * x;\nend\n");
    let mut it = Interpreter::new();
    eval(&mut it, &format!("addpath('{}')", dir.display()));
    let h = eval(&mut it, "help after");
    assert!(h.starts_with("[s, p] = after(a, b) — AFTER Sum and product.\n  [s, p] = after(a, b)\n\n  See also: plus"), "{h}");
    assert!(eval(&mut it, "help before").starts_with("before() — Octave puts help above the function.\n  Second line."));
    assert!(eval(&mut it, "help bare").starts_with("bare(x) — a function file with no help comment"));
    assert!(eval(&mut it, "help licensed").starts_with("licensed() — a function file with no help comment"));
    assert!(eval(&mut it, "help myscript").starts_with("myscript — Set up the constants."));
    // a file shadowing a built-in: its help, and a note
    let h = eval(&mut it, "help sin");
    assert!(h.starts_with("y = sin(x) — My own sine.") && h.contains("shadows the built-in sin"), "{h}");
    assert!(eval(&mut it, "doc after").contains("Sum and product"));
    // functions defined in the running code have help too
    eval(&mut it, "function r = inline_fn(x)\n  % Add one.\n  r = x + 1;\nend\n");
    assert!(eval(&mut it, "help inline_fn").starts_with("r = inline_fn(x) — Add one."));
    // unknown names
    assert!(eval(&mut it, "help nosuchthing").contains("no nosuchthing.nm is on the path"));
    // listing: scripts are marked
    let fns = it.user_functions();
    assert!(fns.iter().any(|f| f.name == "myscript" && f.script));
    // exist kinds
    eval(&mut it, &format!("x = 1; a = exist(\"x\", \"var\"); b = exist(\"after\", \"file\"); c = exist(\"sin\", \"builtin\"); d = exist('{}', \"dir\"); e = exist('{}');", dir.display(), dir.display()));
    assert_eq!([num(&it, "a"), num(&it, "b"), num(&it, "c"), num(&it, "d"), num(&it, "e")].concat(), [1.0, 2.0, 5.0, 7.0, 7.0]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn path_commands_take_paths_as_written() {
    let dir = temp_dir("rawcmd");
    write(&dir.join("sub-1/raw_fn.nm"), "function y = raw_fn()\n  y = 3;\nend\n");
    let mut it = Interpreter::new();
    eval(&mut it, &format!("addpath {}/sub-1\ny = raw_fn();", dir.display()));
    assert_eq!(num(&it, "y"), [3.0]);
    eval(&mut it, &format!("rmpath {}/sub-1\ne = exist(\"raw_fn\");", dir.display()));
    assert_eq!(num(&it, "e"), [0.0]);
    let e = it.eval("pkg frobnicate").unwrap_err();
    assert!(e.message.contains("no command `frobnicate`"), "{e}");
    let e = it.eval(&format!("pkg install {}/nothing-here", dir.display())).unwrap_err();
    assert!(e.message.contains("not a folder or a .zip file"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}
