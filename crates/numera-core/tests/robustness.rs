//! Crashes the outside review of 0.5.0 found (CR-1, CR-2, CR-6): sizes too large for memory
//! and edge-case arguments must end the command with an error, never abort or panic.
//!
//! The limit for one array is set to 1 GB here, so nothing large is ever allocated.

use numera_core::Interpreter;

fn err(src: &str) -> String {
    numera_core::alloc::set_limit(1 << 30);
    let mut it = Interpreter::new();
    match it.eval(src) {
        Ok(_) => panic!("{src}: expected an error"),
        Err(e) => e.message,
    }
}

fn ok(it: &mut Interpreter, src: &str) {
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

#[test]
fn sizes_too_large_give_an_error() {
    // CR-1: these aborted the process (an allocation failure is not a panic)
    for src in [
        "zeros(1e7, 1e7)",
        "zeros(1e6)",
        "rand(1e8)",
        "randn(1e8)",
        "eye(1e8)",
        "cell(1e8)",
        "strings(1e7, 1e7)",
        "true(1e7, 1e7)",
        "nan(1e7, 1e7)",
        "ones(1e7, 1e7, \"int8\")",
        "x(1e17) = 1",
        "x = 1; x(1e9, 1e9) = 1",
        "x = []; x(:, 1e17) = 1",
        "c = {}; c{1e17} = 1",
        "s = struct(); s(1e17).a = 1",
        "s = \"a\"; s(1e17) = \"b\"",
        "linspace(0, 1, 1e17)",
        "repmat(1, 1e9, 1e9)",
        "magic(1e8)",
        "hilb(1e8)",
        "diag(1:3, 1e17)",
        "randperm(1e17)",
        "kron(ones(1e3), ones(1e3))",
        "toeplitz(1:1e5)",
        "accumarray(1e17, 1)",
        "full(sparse(1e9, 1e9))",
        "(1:1e5)' * (1:1e5)",
        "(1:1e5)' + (1:1e5)",
        "[X, Y] = meshgrid(1:1e5)",
        "[X, Y, Z] = ndgrid(1:1e4)",
        // CR-2: overflowing sizes gave a matrix whose shape and data disagreed, or panicked
        "zeros(2^32, 2^32)",
        "zeros(1e300, 2)",
    ] {
        let e = err(src);
        assert!(e.contains("allowed for one array") || e.contains("too large"), "{src}: {e}");
    }
}

#[test]
fn growth_within_the_limit_still_works() {
    numera_core::alloc::set_limit(1 << 30);
    let mut it = Interpreter::new();
    ok(&mut it, "x = 1:3; x(6) = 6; A = ones(2); A(3, 4) = 5; c = {}; c{3} = 1; z = zeros(2, 3, 4); r = linspace(0, 1, 5);");
    ok(&mut it, "t = isequal(x, [1 2 3 0 0 6]) && isequal(size(A), [3 4]) && numel(c) == 3 && numel(z) == 24 && numel(r) == 5;");
    assert_eq!(it.get_var("t").unwrap().to_matrix().unwrap().data, vec![1.0]);
}

#[test]
fn edge_arguments_give_an_error() {
    // CR-6: these panicked
    assert!(err("interp3([])").contains("two sample points"));
    assert!(err("interpn([])").contains("two sample points"));
    assert!(err("delsq(NaN)").contains("point numbers"));
    assert!(err("delsq(Inf)").contains("point numbers"));
    assert!(err("interpn(magic(3), 1e6)").contains("refinement"));
    // found by the sweep below
    assert!(err("anovan(NaN, NaN)").contains("two observations"));
    assert!(err("mvnrnd([], [])").contains("at least one element"));
    let mut it = Interpreter::new();
    ok(&mut it, "d = eigs([]); [V, D, flag] = eigs([]);");
    // huge counts and orders end quickly
    for src in ["hann(1e18)", "kaiser(1e18)", "fft(1, 1e18)", "pwelch(ones(3, 1), 1e18)", "speye(1e18)", "sparse(1, 1e18)", "histcounts([1 2 3], 1e18)", "pad(\"a\", 1e18)", "sym(\"a\", 1e18)", "contour(ones(3), 1e18)", "interp2(ones(3), 1e18)", "cat(1e9, 1, 2)"] {
        let e = err(src);
        assert!(!e.contains("internal error"), "{src}: {e}");
    }
    ok(&mut it, "a = sum([1 2; 3 4], 1e18); b = diff([1 4 9], 1e18); syms x; c = diff(x^2, x, 1e18);");
}

/// Runs every builtin with edge-case arguments and lists the ones that panic (reported as
/// "internal error"). Slow and noisy, so run it by hand:
/// `cargo test -p numera-core --test robustness -- --ignored --nocapture`.
#[test]
#[ignore]
fn sweep_builtins_with_edge_arguments() {
    numera_core::alloc::set_limit(1 << 28);
    let dir = std::env::temp_dir().join(format!("numera-sweep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_current_dir(&dir).unwrap();
    // side effects on the computer or the session, or waiting for input
    let skip = [
        "delete", "rmdir", "mkdir", "movefile", "copyfile", "cd", "exit", "quit", "system", "unix", "dos", "input", "keyboard", "pause", "web",
        "open", "edit", "save", "diary", "addpath", "rmpath", "savepath", "setenv", "clear", "clc", "close", "figure", "drawnow", "beep", "pkg",
        "run", "evalin", "assignin", "clearvars", "rng", "tic", "toc", "more", "format", "warning", "error", "rethrow", "throw", "fopen", "fclose",
        "fprintf", "fwrite", "writetable", "writematrix", "imwrite", "geotiffwrite", "saveas", "print", "exportgraphics", "dlmwrite", "csvwrite",
        "writecell", "writelines", "jsonwrite", "addCustomBasemap", "removeCustomBasemap", "cleanup", "simulate", "sim",
    ];
    let args = ["[]", "NaN", "Inf", "-1", "0", "{}", "\"\"", "[], []", "NaN, NaN", "[], [], []", "1e18", "zeros(0, 3)"];
    let names = Interpreter::new().builtin_names();
    // NUMERA_SWEEP_VERBOSE=1 prints each call first, to find one that aborts
    let verbose = std::env::var_os("NUMERA_SWEEP_VERBOSE").is_some();
    let mut bad = Vec::new();
    for name in names.iter().filter(|n| !skip.contains(&n.as_str())) {
        for a in args {
            let mut it = Interpreter::new();
            let src = format!("{name}({a});");
            if verbose {
                eprintln!("{src}");
            }
            // stop anything that runs for more than 3 s
            let flag = it.interrupt_flag();
            let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let d2 = done.clone();
            std::thread::spawn(move || {
                for _ in 0..30 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    if d2.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                }
                flag.store(true, std::sync::atomic::Ordering::Relaxed);
            });
            let t = std::time::Instant::now();
            let r = it.eval(&src);
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            if t.elapsed().as_secs() > 5 {
                println!("{src}  ->  slow ({:.0} s)", t.elapsed().as_secs_f64());
            }
            if let Err(e) = r {
                if e.message.contains("internal error") {
                    println!("{src}  ->  {}", e.message);
                    bad.push(src);
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(bad.is_empty(), "{} panics: {bad:?}", bad.len());
}
