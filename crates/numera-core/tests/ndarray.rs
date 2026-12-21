//! N-D arrays and the integer and single classes: display, errors and the parts the
//! Octave-compatibility table does not cover.

use numera_core::{Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    it
}

fn err(src: &str) -> String {
    Interpreter::new().eval(src).expect_err(src).message
}

#[test]
fn nd_display_is_page_by_page() {
    let out = Interpreter::new().eval("A = reshape(1:8, 2, 2, 2)").unwrap();
    assert_eq!(out, "A =\n\nans(:,:,1) =\n\n   1   3\n   2   4\n\nans(:,:,2) =\n\n   5   7\n   6   8\n\n");
    // four dimensions: pages are numbered in each trailing dimension
    let out = Interpreter::new().eval("B = zeros(1, 1, 2, 2)").unwrap();
    assert!(out.contains("ans(:,:,2,1) =") && out.contains("ans(:,:,1,2) ="), "{out}");
    let out = Interpreter::new().eval("E = zeros(2, 0, 3)").unwrap();
    assert_eq!(out, "E = [](2×0×3)\n");
    let out = Interpreter::new().eval("disp(ones(1, 2, 2))").unwrap();
    assert!(out.starts_with("ans(:,:,1) =") && out.contains("ans(:,:,2) ="), "{out}");
}

#[test]
fn integer_display() {
    let mut it = Interpreter::new();
    assert_eq!(it.eval("a = int8(-5)").unwrap(), "a = -5\n");
    assert_eq!(it.eval("b = uint8([1 20 3])").unwrap(), "b =\n\n   1  20   3\n\n");
    assert_eq!(it.eval("c = intmax('int64')").unwrap(), "c = 9223372036854775807\n");
    assert_eq!(it.eval("d = intmax('uint64')").unwrap(), "d = 18446744073709551615\n");
    assert_eq!(it.eval("e = intmin('int64')").unwrap(), "e = -9223372036854775808\n");
    assert_eq!(it.eval("s = single(1.5)").unwrap(), "s = 1.5000\n");
    assert_eq!(it.eval("disp(int16(7))").unwrap(), "7\n");
    assert_eq!(it.eval("class(c)").unwrap(), "ans = int64\n");
}

#[test]
fn nd_errors_are_clear() {
    assert!(err("ones(2, 3) + ones(3, 2, 2)").contains("2×3 and 3×2×2"));
    assert!(err("A = ones(2, 2, 2); A(3, 1)").contains("Row index 3 out of bounds"));
    assert!(err("A = ones(2, 2, 2); A(1, 1, 3)").contains("position 3"));
    assert!(err("A = ones(2, 2, 2); A(1, 9) = 1").contains("Cannot grow"));
    assert!(err("A = ones(2, 2, 2); A(1, 1, :) = []").contains("all but one"));
    assert!(err("permute(ones(2, 2, 2), [1 2])").contains("at least 3"));
    assert!(err("permute(ones(2, 2), [1 1])").contains("exactly once"));
    assert!(err("cat(3, ones(2), ones(3))").contains("sizes differ"));
    assert!(err("reshape(1:7, 2, [])").contains("cannot reshape"));
    assert!(err("eye(2, 2, 2)").contains("two-dimensional"));
    assert!(err("x = ones(2, 2, 2)'").contains("more than two dimensions"));
    assert!(err("rand(2, 'int8')").contains("\"single\""));
}

#[test]
fn integer_errors_are_clear() {
    assert!(err("int8(1) + uint8(1)").contains("same class"));
    assert!(err("int8([1 2]) * int8([1; 2])").contains("scalar operand"));
    assert!(err("bitand(1.5, 1)").contains("whole numbers"));
    assert!(err("bitand(single(1), 1)").contains("single"));
    assert!(err("idivide(7, 2)").contains("integer argument"));
    assert!(err("intmax('double')").contains("integer class"));
    assert!(err("zeros(2, 'int9')").contains("unknown numeric class"));
    assert!(err("int8(1i)").contains("complex"));
    assert!(err("max(int8(1), int16(2))").contains("different classes"));
}

#[test]
fn nd_values_work_with_other_code() {
    // a for loop goes over the columns of the 2-D view (MATLAB)
    let it = run("s = 0; for c = reshape(1:8, 2, 2, 2), s = s + c(1); end");
    assert_eq!(it.get_var("s"), Some(&Value::scalar(16.0)));
    // integer loop variables keep their class
    let it = run("k = ''; for v = uint8([1 2]), k = class(v); end");
    assert!(matches!(it.get_var("k"), Some(Value::Str(s) | Value::Char(s)) if s == "uint8"));
    // element-wise functions keep the shape
    let it = run("x = size(abs(-ones(2, 3, 4))); y = size(round(rand(2, 2, 2) * 10));");
    assert_eq!(it.get_var("x").unwrap().to_matrix().unwrap().data, vec![2.0, 3.0, 4.0]);
    assert_eq!(it.get_var("y").unwrap().to_matrix().unwrap().data, vec![2.0, 2.0, 2.0]);
    // values in cells and structs
    let it = run("c = {ones(2, 2, 2)}; x = size(c{1}); s.a = int8(4); y = class(s.a);");
    assert_eq!(it.get_var("x").unwrap().to_matrix().unwrap().data, vec![2.0, 2.0, 2.0]);
    // linear indexing keeps the shape of the index
    let it = run("A = reshape(1:24, 2, 3, 4); x = size(A(ones(2, 1, 2)));");
    assert_eq!(it.get_var("x").unwrap().to_matrix().unwrap().data, vec![2.0, 1.0, 2.0]);
    // end in each position of an N-D index
    let it = run("A = reshape(1:24, 2, 3, 4); x = A(end, 1, end); y = A(1, end);");
    assert_eq!(it.get_var("x"), Some(&Value::scalar(20.0)));
    assert_eq!(it.get_var("y"), Some(&Value::scalar(23.0)));
}

#[test]
fn integer_values_index_and_assign() {
    let it = run("a = uint8(zeros(2, 2, 3)); a(1, 2, 3) = 300; x = a(1, 2, 3); c = class(a); b = int32([]); b(3) = 2.4;");
    assert!(matches!(it.get_var("x"), Some(Value::Typed(t)) if t.m.data == vec![255.0]));
    assert!(matches!(it.get_var("b"), Some(Value::Typed(t)) if t.m.data == vec![0.0, 0.0, 2.0]));
    let it = run("x = int8([1 2 3]); x(2) = [];");
    assert!(matches!(it.get_var("x"), Some(Value::Typed(t)) if t.m.data == vec![1.0, 3.0]));
    let it = run("x = int64(2)^62;");
    assert!(matches!(it.get_var("x"), Some(Value::Typed(t)) if t.m.data == vec![2f64.powi(62)]));
}
