//! Regression tests for the findings of the review of 0.5.0 (IDs as in that review:
//! LA = language, CR = crashes, GL = everyday language gaps, GP = performance).

use numera_core::{Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data
}
fn text(it: &Interpreter, n: &str) -> String {
    match it.get_var(n) {
        Some(Value::Str(s) | Value::Char(s)) => s.clone(),
        other => panic!("{n} is {other:?}"),
    }
}
fn err(src: &str) -> String {
    Interpreter::new().eval(src).unwrap_err().message
}

#[test]
fn la1_end_inside_brackets_and_parentheses_of_an_index() {
    let it = run(
        "x = 10:10:50; a = x([1 end]); b = x((end + 1) / 2); A = magic(4); c = A(end, [1 end]);\n\
         y = x; y([1 end]) = 0; d = x(min(end, 10)); e = x([end; 1]); f = x(end - [0 1]);\n\
         g = @(v) v(end); h = g([4 5 6]); k = x(numel(x(1:end)));",
    );
    assert_eq!(num(&it, "a"), [10.0, 50.0]);
    assert_eq!(num(&it, "b"), [30.0]);
    assert_eq!(num(&it, "c"), [4.0, 1.0]);
    assert_eq!(num(&it, "y"), [0.0, 20.0, 30.0, 40.0, 0.0]);
    assert_eq!(num(&it, "d"), [50.0]);
    assert_eq!(num(&it, "e"), [50.0, 10.0]);
    assert_eq!(num(&it, "f"), [50.0, 40.0]);
    assert_eq!(num(&it, "h"), [6.0]);
    assert_eq!(num(&it, "k"), [50.0]);
    // outside an index `end` is still a keyword
    assert!(err("x = [1 end];").contains("end"));
}

#[test]
fn la2_block_comments() {
    let it = run("x = 1;\n%{\nx = 2;\n%}\ny = 3;\n  #{\n  %{\n  x = 4;\n  %}\n  x = 5;\n  #}\nz = x + y; % not %{ a block\n");
    assert_eq!(num(&it, "x"), [1.0]);
    assert_eq!(num(&it, "z"), [4.0]);
    // `%{` with more on the line is an ordinary comment
    let it = run("x = 1;\n%{ not a block\nx = 2;\n");
    assert_eq!(num(&it, "x"), [2.0]);
    // line numbers after a block comment are right
    let e = Interpreter::new().eval("%{\na\nb\n%}\nerror('here');").unwrap_err();
    assert_eq!(e.line, Some(5));
}

#[test]
fn la4_function_files_without_end() {
    let dir = std::env::temp_dir().join(format!("numera_la4_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("noend.m"), "function r=noend(x)\nr=x*2;\n").unwrap();
    std::fs::write(dir.join("twofns.m"), "function r = twofns(x)\n  if x > 0\n    r = helper(x);\n  else\n    r = 0;\n  end\nfunction y = helper(x)\n  y = x + 100;\n").unwrap();
    let mut it = Interpreter::new();
    it.set_search_path(vec![dir.clone()]);
    it.eval("a = noend(3); b = twofns(1); c = twofns(-1);").unwrap();
    assert_eq!(num(&it, "a"), [6.0]);
    assert_eq!(num(&it, "b"), [101.0]);
    assert_eq!(num(&it, "c"), [0.0]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Run `src` on a thread with a 2 MB stack in a release build (debug builds have frames
/// several times larger: 32 MB there; the CLI's main thread has 8 MB) and give `x`, or
/// the error message.
fn on_small_stack(src: String) -> Result<f64, String> {
    let mb = if cfg!(debug_assertions) { 32 } else { 2 };
    std::thread::Builder::new()
        .stack_size(mb << 20)
        .spawn(move || {
            let mut it = Interpreter::new();
            it.eval(&src).map_err(|e| e.message)?;
            Ok(it.get_var("x").unwrap().to_matrix().unwrap().data[0])
        })
        .unwrap()
        .join()
        .expect("no stack overflow")
}

#[test]
fn cr3_deep_input_is_an_error_not_a_crash() {
    let rep = |s: &str, n: usize| s.repeat(n);
    // long left-associative chains work
    assert_eq!(on_small_stack(format!("x = {};", vec!["1"; 5000].join(" + "))), Ok(5000.0));
    assert_eq!(on_small_stack(format!("x = 2{};", rep(" * 1", 5000))), Ok(2.0));
    // nesting up to the limit works
    assert_eq!(on_small_stack(format!("x = {}1{};", rep("(", 190), rep(")", 190))), Ok(1.0));
    assert_eq!(on_small_stack(format!("v = 1; x = {}1{};", rep("v(", 190), rep(")", 190))), Ok(1.0));
    assert_eq!(on_small_stack(format!("x = {}1{};", rep("abs(", 190), rep(")", 190))), Ok(1.0));
    // beyond it: an error
    for src in [
        format!("x = {};", vec!["1"; 20_000].join(" + ")),
        format!("x = {}1{};", rep("(", 3000), rep(")", 3000)),
        format!("x = {}1;", rep("-", 5000)),
        format!("x = {}1{};", rep("[", 3000), rep("]", 3000)),
        format!("x = {}1{};", rep("{", 3000), rep("}", 3000)),
    ] {
        let e = on_small_stack(src).unwrap_err();
        assert!(e.contains("too deeply") || e.contains("too long"), "{e}");
    }
}
