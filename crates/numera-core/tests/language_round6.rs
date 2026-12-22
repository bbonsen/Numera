//! Round 6 of the language work: N-D cell and struct arrays, the error for a struct with
//! other fields, and a first step of `classdef` (value and handle classes).

use numera_core::{Interpreter, Value};

fn run_in(it: &mut Interpreter, src: &str) {
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
}
fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    run_in(&mut it, src);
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
fn nd_cell_and_struct_arrays() {
    let it = run(
        "c = cell(2, 3, 4); r1 = [size(c) ndims(c) numel(c)];\n\
         c = cat(3, {1, 2}, {3, 4}); r2 = [size(c) c{1, 2, 2}];\n\
         c = cell(2, 2, 2); c{2, 2, 2} = 5; c{1, 1, 3} = 7; r3 = [size(c) c{8} c{9}];\n\
         x = c(:, :, 2); y = c(2, :, :); r4 = [size(x) size(y)];\n\
         c(:, :, 3) = []; r5 = size(c);\n\
         q = reshape(num2cell(1:8), 2, 2, 2); p = permute(q, [3 1 2]); r6 = [size(p) p{2, 1, 1}];\n\
         z = squeeze(q(1, 1, :)); r7 = size(z); r7b = size(q(:));\n\
         clear s; s(1, 2, 3).a = 1; r8 = [size(s) isempty(s(1, 1, 1).a) s(1, 2, 3).a];\n\
         s = struct(\"a\", num2cell(reshape(1:8, 2, 2, 2))); t = s(:, :, 2); r9 = [size(s) s(2, 2, 2).a t.a];\n\
         m = arrayfun(@(e) e.a * 10, s); r10 = [size(m) m(2, 1, 2)];\n\
         k = cellfun(@isempty, cell(2, 1, 3)); r11 = size(k);\n\
         [a, b] = size(cell(2, 3, 4)); r12 = [a b];\n\
         w = repmat({0}, [1 2 2]); r13 = size(w);",
    );
    assert_eq!(num(&it, "r1"), [2.0, 3.0, 4.0, 3.0, 24.0]);
    assert_eq!(num(&it, "r2"), [1.0, 2.0, 2.0, 4.0]);
    assert_eq!(num(&it, "r3"), [2.0, 2.0, 3.0, 5.0, 7.0]);
    assert_eq!(num(&it, "r4"), [2.0, 2.0, 1.0, 2.0, 3.0]);
    assert_eq!(num(&it, "r5"), [2.0, 2.0, 2.0]);
    assert_eq!(num(&it, "r6"), [2.0, 2.0, 2.0, 5.0]);
    assert_eq!(num(&it, "r7"), [2.0, 1.0]);
    assert_eq!(num(&it, "r7b"), [8.0, 1.0]);
    assert_eq!(num(&it, "r8"), [1.0, 2.0, 3.0, 1.0, 1.0]);
    assert_eq!(num(&it, "r9"), [2.0, 2.0, 2.0, 8.0, 5.0, 6.0, 7.0, 8.0]);
    assert_eq!(num(&it, "r10"), [2.0, 2.0, 2.0, 60.0]);
    assert_eq!(num(&it, "r11"), [2.0, 1.0, 3.0]);
    assert_eq!(num(&it, "r12"), [2.0, 12.0]);
    assert_eq!(num(&it, "r13"), [1.0, 2.0, 2.0]);
    let mut it = Interpreter::new();
    let shown = it.eval("c = cat(3, {1}, {2})").unwrap();
    assert!(shown.contains("1×1×2 cell array") && shown.contains("c(:,:,2)"), "{shown}");
    let e = err("c = cell(2, 2, 2); d = c';");
    assert!(e.contains("more than two dimensions"), "{e}");
}

#[test]
fn a_struct_with_other_fields_is_an_error() {
    for src in ["p = struct(\"a\", {1, 2}); p(end + 1) = struct(\"zz\", 1);", "p = struct(\"a\", {1, 2}); p(1) = struct(\"a\", 3, \"b\", 4);", "p = struct(\"a\", {}); p(1) = struct(\"b\", 2);"] {
        let e = err(src);
        assert!(e.contains("different fields"), "{src}: {e}");
    }
    // the same fields in another order, a new field through s(k).f, and a new variable are fine
    let it = run(
        "p = struct(\"a\", {1, 2}, \"b\", {3, 4}); p(3) = struct(\"b\", 6, \"a\", 5); r1 = [p(3).a p(3).b];\n\
         s = struct(\"a\", {1, 2}); s(3).zz = 5; r2 = numel(fieldnames(s));\n\
         clear t; t(2) = struct(\"b\", 2); r3 = size(t); e = struct([]); e(1) = struct(\"q\", 1); r4 = e.q;",
    );
    assert_eq!(num(&it, "r1"), [5.0, 6.0]);
    assert_eq!(num(&it, "r2"), [2.0]);
    assert_eq!(num(&it, "r3"), [1.0, 2.0]);
    assert_eq!(num(&it, "r4"), [1.0]);
}

const POINT: &str = "classdef Point\n\
    % A point in the plane.\n\
    properties\n        x = 0\n        y (1,1) double = 0\n    end\n\
    properties (Constant)\n        NAME = \"point\"\n    end\n\
    methods\n\
        function obj = Point(x, y)\n            if nargin > 0\n                obj.x = x;\n                obj.y = y;\n            end\n        end\n\
        function d = norm(obj)\n            d = sqrt(obj.x^2 + obj.y^2);\n        end\n\
        function obj = moved(obj, dx, dy)\n            obj.x = obj.x + dx;\n            obj.y = helper(obj.y, dy);\n        end\n\
        function r = plus(a, b)\n            r = Point(a.x + b.x, a.y + b.y);\n        end\n\
        function r = mtimes(k, p)\n            if isa(k, \"Point\"), [k, p] = deal(p, k); end\n            r = Point(k * p.x, k * p.y);\n        end\n\
        function r = eq(a, b)\n            r = a.x == b.x && a.y == b.y;\n        end\n\
        function r = uminus(a)\n            r = Point(-a.x, -a.y);\n        end\n\
    end\n\
    methods (Static)\n        function p = unit()\n            p = Point(1, 0);\n        end\n    end\n\
end\n\
function v = helper(a, b)\n    v = a + b;\nend\n";

const COUNTER: &str = "classdef Counter < handle\n    properties\n        n = 0\n    end\n    methods\n\
        function bump(obj, k)\n            if nargin < 2, k = 1; end\n            obj.n = obj.n + k;\n        end\n\
        function disp(obj)\n            fprintf(\"Counter at %d\\n\", obj.n);\n        end\n    end\nend\n";

const POINT3: &str = "classdef Point3 < Point\n    properties\n        z = 0\n    end\n    methods\n\
        function d = norm(obj)\n            d = sqrt(obj.x^2 + obj.y^2 + obj.z^2);\n        end\n    end\nend\n";

/// An interpreter with Point, Counter and Point3 as classdef files on its path.
fn with_class_files() -> (Interpreter, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("numera-classdef-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, src) in [("Point", POINT), ("Counter", COUNTER), ("Point3", POINT3)] {
        std::fs::write(dir.join(format!("{name}.m")), src).unwrap();
    }
    let mut it = Interpreter::new();
    run_in(&mut it, &format!("addpath('{}');", dir.display()));
    (it, dir)
}

#[test]
fn value_classes_from_files() {
    let (mut it, dir) = with_class_files();
    run_in(
        &mut it,
        "p = Point(3, 4); r1 = [p.norm() norm(p)]; q = p.moved(1, 1); r2 = [p.x q.x q.y];\n\
         a = p + q; b = 2 * p; c = p * 2; d = -p; r3 = [a.x a.y b.x c.y d.x];\n\
         r4 = [p == Point(3, 4), p == q]; r5 = class(p); r6 = [isa(p, \"Point\") isobject(p) isstruct(p)];\n\
         u = Point.unit(); r7 = u.x; r8 = Point.NAME; r9 = p.NAME;\n\
         w = Point(); r10 = [w.x w.y]; s = struct(p); r11 = class(s);\n\
         p.x = 10; p.x += 1; r12 = p.x; r13 = [ismethod(p, \"norm\") isprop(p, \"x\") isprop(p, \"q\")];\n\
         z = Point3(); z.x = 1; z.z = 2; r14 = [z.norm() isa(z, \"Point\") isa(z, \"Point3\")]; r15 = numel(properties(z));\n\
         g = p; g.x = 0; r16 = [p.x g.x];",
    );
    assert_eq!(num(&it, "r1"), [5.0, 5.0]);
    assert_eq!(num(&it, "r2"), [3.0, 4.0, 5.0]);
    assert_eq!(num(&it, "r3"), [7.0, 9.0, 6.0, 8.0, -3.0]);
    assert_eq!(num(&it, "r4"), [1.0, 0.0]);
    assert_eq!(text(&it, "r5"), "Point");
    assert_eq!(num(&it, "r6"), [1.0, 1.0, 0.0]);
    assert_eq!(num(&it, "r7"), [1.0]);
    assert_eq!(text(&it, "r8"), "point");
    assert_eq!(text(&it, "r9"), "point");
    assert_eq!(num(&it, "r10"), [0.0, 0.0]);
    assert_eq!(text(&it, "r11"), "struct");
    assert_eq!(num(&it, "r12"), [11.0]);
    assert_eq!(num(&it, "r13"), [1.0, 1.0, 0.0]);
    assert_eq!(num(&it, "r14"), [5f64.sqrt(), 1.0, 1.0]);
    assert_eq!(num(&it, "r15"), [3.0]);
    // a value object is copied
    assert_eq!(num(&it, "r16"), [11.0, 0.0]);
    let shown = it.eval("p").unwrap();
    assert!(shown.contains("Point with properties:") && shown.contains("x: 11"), "{shown}");
    for (src, want) in [
        ("p.w = 1;", "Unrecognized property `w` for class `Point`"),
        ("p.nothere", "Unrecognized property `nothere`"),
        ("p - q", "Operator `minus` is not defined for class `Point`"),
        ("Point(1, 2, 3)", "too many arguments"),
    ] {
        let e = it.eval(src).unwrap_err().message;
        assert!(e.contains(want), "{src}: {e}");
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn handle_classes_share_their_object() {
    let (mut it, dir) = with_class_files();
    run_in(&mut it, "c = Counter(); c2 = c; c.bump(); bump(c2, 5); r1 = [c.n c2.n]; r2 = [c == c2, c == Counter()]; r3 = isa(c, \"handle\");");
    assert_eq!(num(&it, "r1"), [6.0, 6.0]);
    assert_eq!(num(&it, "r2"), [1.0, 0.0]);
    assert_eq!(num(&it, "r3"), [1.0]);
    // the class's disp method shows the object
    let shown = it.eval("c").unwrap();
    assert!(shown.contains("Counter at 6"), "{shown}");
    let e = it.eval("c.missing = 1;").unwrap_err().message;
    assert!(e.contains("Unrecognized property `missing`"), "{e}");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn classes_defined_in_the_running_code() {
    let it = run(
        "classdef Acc < handle\n  properties\n    total = 0\n  end\n  methods\n    function add(obj, v)\n      obj.total = obj.total + v;\n    end\n  end\nend\n\
         classdef V\n  properties\n    v = [1 2 3]\n  end\nend\n\
         a = Acc(); for k = 1:4, a.add(k); end; r1 = a.total;\n\
         x = V(); x.v(2) = 20; y = x; y.v(1) = 9; r2 = [x.v y.v];\n\
         r3 = methods(\"Acc\"); r4 = properties(\"V\");",
    );
    assert_eq!(num(&it, "r1"), [10.0]);
    assert_eq!(num(&it, "r2"), [1.0, 20.0, 3.0, 9.0, 20.0, 3.0]);
    assert!(matches!(it.get_var("r3"), Some(Value::Cell(c)) if c.numel() == 1));
    assert!(matches!(it.get_var("r4"), Some(Value::Cell(c)) if c.numel() == 1));
    let e = err("classdef W\n  properties\n    a\n  end\nend\nW(1)");
    assert!(e.contains("no constructor"), "{e}");
    let e = err("classdef E\n  events\n    Changed\n  end\nend");
    assert!(e.contains("not supported yet"), "{e}");
}
