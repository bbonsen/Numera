//! Round 5 of the language work: struct arrays grow in place, the shape builtins
//! (`repmat`, `reshape`, `cat` …) take cell and struct arrays, `cell2struct`, struct
//! outputs of `arrayfun`/`cellfun`, exact int64/uint64 in `unique`, `diff`, `mean` and
//! `%f`/`%e`/`%g`, and deep recursion named once in an error message.

use numera_core::{Error, Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data.into_vec()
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
fn struct_arrays_grow_in_place() {
    let it = run(
        "s = struct(\"a\", {}); for k = 1:5, s(end + 1).a = k; end; r1 = size(s); r2 = [s.a];\n\
         t = s; s(end + 1).a = 6; r3 = [numel(t) numel(s)];\n\
         s(2).b = 20; r4 = [isempty(s(1).b) s(2).b numel(fieldnames(s))];\n\
         c = struct(\"a\", {1; 2}); c(end + 1).a = 3; r5 = size(c);\n\
         u = struct(\"a\", {1, 2}); u(end + 1) = struct(\"a\", 3); u(1) = struct(\"a\", 10); r6 = [u.a];\n\
         w = struct(\"a\", {1, 2}, \"b\", {3, 4}); w(end + 1) = struct(\"b\", 6, \"a\", 5); r7 = [w(3).a w(3).b];\n\
         q = struct(\"a\", {1, 2}); try, q(end + 1).a(0) = 1; catch, end; r8 = size(q); r8b = numel(fieldnames(q)); try, q(1).a(0) = 1; catch, end; r8c = q(1).a;\n\
         try, q(end + 1).z(0) = 1; catch, end; r9 = [numel(q) numel(fieldnames(q))];\n\
         n = struct(\"a\", {1, 2}); n(3).a.b = 7; r11 = n(3).a.b;\n\
         clear m; for k = 1:4, m(k).v = k^2; end; r12 = [m.v];",
    );
    assert_eq!(num(&it, "r1"), [1.0, 5.0]);
    assert_eq!(num(&it, "r2"), [1.0, 2.0, 3.0, 4.0, 5.0]);
    // the copy shares nothing that the assignment changes
    assert_eq!(num(&it, "r3"), [5.0, 6.0]);
    assert_eq!(num(&it, "r4"), [1.0, 20.0, 2.0]);
    assert_eq!(num(&it, "r5"), [3.0, 1.0]);
    assert_eq!(num(&it, "r6"), [10.0, 2.0, 3.0]);
    // a struct with the same fields in another order takes the array's order
    assert_eq!(num(&it, "r7"), [5.0, 6.0]);
    // a failed assignment changes nothing: no new element, no new field
    assert_eq!(num(&it, "r8"), [1.0, 2.0]);
    assert_eq!(num(&it, "r8b"), [1.0]);
    assert_eq!(num(&it, "r8c"), [1.0]);
    assert_eq!(num(&it, "r9"), [2.0, 1.0]);
    assert_eq!(num(&it, "r11"), [7.0]);
    assert_eq!(num(&it, "r12"), [1.0, 4.0, 9.0, 16.0]);
}

#[test]
fn shape_builtins_take_cells_and_structs() {
    let it = run(
        "s = repmat(struct(\"a\", 0), 1, 3); r1 = size(s);\n\
         s = repmat(struct(\"a\", {1, 2}), 2, 2); r2 = [size(s) s(2, 3).a];\n\
         s = repmat(struct(\"a\", 0), [2 2]); r3 = size(s);\n\
         s = struct(\"a\", {1, 2, 3, 4}); x = reshape(s, 2, 2); r4 = [size(x) x(1, 2).a];\n\
         s = struct(\"a\", {1, 2}); x = cat(2, s, s); r5 = [x.a];\n\
         x = horzcat(s, s); y = vertcat(s, s); r6 = [size(x) size(y)];\n\
         x = permute(s, [2 1]); r7 = size(x); x = circshift(s, 1); r8 = [x.a];\n\
         x = [struct(\"a\", 1, \"b\", 2), struct(\"b\", 4, \"a\", 3)]; x = horzcat(x, struct(\"b\", 6, \"a\", 5)); r9 = [x.a];\n\
         c = repmat({1, 2}, 2, 2); r10 = [size(c) c{2, 3}];\n\
         c = reshape({1, 2, 3, 4}, [], 2); r11 = [size(c) c{2, 2}];\n\
         c = cat(1, {1}, {2}); r12 = size(c); c = horzcat({1}, [], {2}); r13 = size(c); c = circshift({1, 2, 3}, 1); r14 = c{1};\n\
         x = horzcat(1, [], 2); r15 = x; x = vertcat([], 3); r16 = x; x = cat(2, [], [1 2]); r17 = x;\n\
         x = cell2struct({1; 2}, {\"a\"; \"b\"}, 1); r18 = [x.a x.b];\n\
         x = cell2struct({1, 2; 3, 4}, {\"a\", \"b\"}, 2); r19 = [size(x) x(2).a x(2).b];\n\
         x = cell2struct(num2cell([5 6]), {\"v\"}, 1); r20 = [size(x) x(2).v];\n\
         x = arrayfun(@(k) struct(\"a\", k), 1:3); r21 = [size(x) x(3).a];\n\
         x = cellfun(@(v) struct(\"v\", v * 2), {1; 2}); r22 = [size(x) x(2).v];\n\
         x = repmat(struct(\"a\", {}), 2, 2); r23 = size(x);",
    );
    assert_eq!(num(&it, "r1"), [1.0, 3.0]);
    assert_eq!(num(&it, "r2"), [2.0, 4.0, 1.0]);
    assert_eq!(num(&it, "r3"), [2.0, 2.0]);
    assert_eq!(num(&it, "r4"), [2.0, 2.0, 3.0]);
    assert_eq!(num(&it, "r5"), [1.0, 2.0, 1.0, 2.0]);
    assert_eq!(num(&it, "r6"), [1.0, 4.0, 2.0, 2.0]);
    assert_eq!(num(&it, "r7"), [2.0, 1.0]);
    assert_eq!(num(&it, "r8"), [2.0, 1.0]);
    assert_eq!(num(&it, "r9"), [1.0, 3.0, 5.0]);
    assert_eq!(num(&it, "r10"), [2.0, 4.0, 1.0]);
    assert_eq!(num(&it, "r11"), [2.0, 2.0, 4.0]);
    assert_eq!(num(&it, "r12"), [2.0, 1.0]);
    assert_eq!(num(&it, "r13"), [1.0, 2.0]);
    assert_eq!(num(&it, "r14"), [3.0]);
    assert_eq!(num(&it, "r15"), [1.0, 2.0]);
    assert_eq!(num(&it, "r16"), [3.0]);
    assert_eq!(num(&it, "r17"), [1.0, 2.0]);
    assert_eq!(num(&it, "r18"), [1.0, 2.0]);
    assert_eq!(num(&it, "r19"), [2.0, 1.0, 3.0, 4.0]);
    assert_eq!(num(&it, "r20"), [2.0, 1.0, 6.0]);
    assert_eq!(num(&it, "r21"), [1.0, 3.0, 3.0]);
    assert_eq!(num(&it, "r22"), [2.0, 1.0, 4.0]);
    assert_eq!(num(&it, "r23"), [0.0, 0.0]);
    let e = err("x = cat(2, struct(\"a\", 1), struct(\"b\", 2));");
    assert!(e.contains("different fields"), "{e}");
    let e = err("x = horzcat({1}, 5);");
    assert!(e.contains("cannot join a cell array and a double"), "{e}");
    // N-D cell arrays since round 6
    let it3 = run("x = cat(3, {1}, {2}); r = size(x);");
    assert_eq!(num(&it3, "r"), [1.0, 1.0, 2.0]);
    let e = err("x = arrayfun(@(k) struct(\"a\", k), 1:2, \"UniformOutput\", true); y = arrayfun(@(k) struct(sprintf(\"f%d\", k), k), 1:2);");
    assert!(e.contains("other fields"), "{e}");
}

#[test]
fn wide_integers_in_unique_diff_mean_and_formats() {
    let it = run(
        "a = int64(2)^53 + 1; x = [a + 2, a, a + 2, a - 5];\n\
         [c, ia, ic] = unique(x); r1 = sprintf(\"%d \", c); r2 = ia'; r3 = ic';\n\
         [c, ia] = unique(x, \"stable\"); r4 = sprintf(\"%d \", c); r5 = ia'; r6 = size(unique(x'));\n\
         r7 = sprintf(\"%d \", diff([a, a + 1, a + 3])); r8 = sprintf(\"%d \", diff([a, a + 1, a + 3], 2));\n\
         r9 = sprintf(\"%d \", diff([a a; a + 1, a + 4], 1, 1)); r10 = sprintf(\"%d \", diff([a a; a + 1, a + 4], 1, 2));\n\
         r11 = sprintf(\"%d\", diff([intmax(\"int64\"), intmin(\"int64\")]));\n\
         r12 = sprintf(\"%d\", mean([a, a + 1], \"native\")); r13 = class(mean([a, a + 2])); r14 = mean([a - 1, a + 1]) == 2^53;\n\
         r15 = sprintf(\"%d %d\", mean(int8([1 2]), \"native\"), mean(int8([-1 -2]), \"native\")); r16 = class(mean(int8([1 2]), \"native\"));\n\
         r17 = sprintf(\"%d \", mean([a a; a + 2, a + 4], \"native\")); r18 = sprintf(\"%d\", mean([a a + 2], \"all\", \"native\"));\n\
         r19 = sprintf(\"%f|%.0f|%.1f\", a, -a, a);\n\
         r20 = sprintf(\"%e|%.15e|%g|%.16g|%G\", a, a, a, a, a);\n\
         b = intmax(\"uint64\"); r21 = sprintf(\"%f|%.19e|%.3g|%.20g\", b, b, b, b);\n\
         r22 = sprintf(\"%.0e|%.1e\", int64(2)^60 + int64(2)^59, int64(2)^62 - 1);\n\
         r23 = sprintf(\"[%25.2f]\", a);",
    );
    assert_eq!(text(&it, "r1"), "9007199254740988 9007199254740993 9007199254740995 ");
    assert_eq!(num(&it, "r2"), [4.0, 2.0, 1.0]);
    assert_eq!(num(&it, "r3"), [3.0, 2.0, 3.0, 1.0]);
    assert_eq!(text(&it, "r4"), "9007199254740995 9007199254740993 9007199254740988 ");
    assert_eq!(num(&it, "r5"), [1.0, 2.0, 4.0]);
    assert_eq!(num(&it, "r6"), [3.0, 1.0]);
    assert_eq!(text(&it, "r7"), "1 2 ");
    assert_eq!(text(&it, "r8"), "1 ");
    assert_eq!(text(&it, "r9"), "1 4 ");
    assert_eq!(text(&it, "r10"), "0 3 ");
    // the difference saturates to the class
    assert_eq!(text(&it, "r11"), "-9223372036854775808");
    assert_eq!(text(&it, "r12"), "9007199254740994");
    assert_eq!(text(&it, "r13"), "double");
    assert_eq!(num(&it, "r14"), [1.0]);
    assert_eq!(text(&it, "r15"), "2 -2");
    assert_eq!(text(&it, "r16"), "int8");
    assert_eq!(text(&it, "r17"), "9007199254740994 9007199254740995 ");
    assert_eq!(text(&it, "r18"), "9007199254740994");
    assert_eq!(text(&it, "r19"), "9007199254740993.000000|-9007199254740993|9007199254740993.0");
    assert_eq!(text(&it, "r20"), "9.007199e+15|9.007199254740993e+15|9.0072e+15|9007199254740993|9.0072E+15");
    assert_eq!(text(&it, "r21"), "18446744073709551615.000000|1.8446744073709551615e+19|1.84e+19|18446744073709551615");
    // 1729382256910270464 rounds up to 2e+18; 4611686018427387903 to 4.6e+18
    assert_eq!(text(&it, "r22"), "2e+18|4.6e+18");
    assert_eq!(text(&it, "r23"), "[      9007199254740993.00]");
}

#[test]
fn deep_recursion_is_named_once() {
    let mut e = Error::msg("boom");
    e.info.stack = ["g", "d", "d", "d", "d", "f"].map(String::from).to_vec();
    assert_eq!(e.full_message(), "in f: in d (4 times): in g: boom");
    e.info.stack = ["b", "a", "b", "a", "b", "a", "top"].map(String::from).to_vec();
    assert_eq!(e.full_message(), "in top: in a, b (3 times): boom");
    // twice is still written out
    e.info.stack = ["f", "f"].map(String::from).to_vec();
    assert_eq!(e.full_message(), "in f: in f: boom");
    // the real thing, on a thread with room for debug-build stack frames
    let mb = if cfg!(debug_assertions) { 64 } else { 8 };
    let full = std::thread::Builder::new()
        .stack_size(mb << 20)
        .spawn(|| Interpreter::new().eval("function r = d(n)\n  r = d(n + 1);\nend\nd(1)").unwrap_err().full_message())
        .unwrap()
        .join()
        .expect("no stack overflow");
    assert!(full.starts_with("in d (256 times): ") && full.matches("in d").count() == 1, "{full}");
}
