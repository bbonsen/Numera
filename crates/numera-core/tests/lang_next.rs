//! Roadmap phase 1 language features: switch, try/catch, error carets, structs, cells.

use numera_core::{Interpreter, Value};

fn run(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
    it
}
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap().to_matrix().unwrap().data.into_vec()
}
fn text(it: &Interpreter, n: &str) -> String {
    match it.get_var(n) {
        Some(Value::Str(s) | Value::Char(s)) => s.clone(),
        other => panic!("{n} is {other:?}"),
    }
}

#[test]
fn switch_case_otherwise() {
    let it = run(
        "function r = kind(x)\n\
           switch x\n\
             case 1\n\
               r = \"one\";\n\
             case {2, 3}\n\
               r = \"two or three\";\n\
             case \"go\"\n\
               r = \"string\";\n\
             otherwise\n\
               r = \"other\";\n\
           end\n\
         end\n\
         a = kind(1); b = kind(3); c = kind(\"go\"); d = kind(9); e = kind(\"stop\");\n\
         n = 0; switch 5, case 4, n = 4; end",
    );
    assert_eq!(text(&it, "a"), "one");
    assert_eq!(text(&it, "b"), "two or three");
    assert_eq!(text(&it, "c"), "string");
    assert_eq!(text(&it, "d"), "other");
    assert_eq!(text(&it, "e"), "other");
    assert_eq!(num(&it, "n"), [0.0]);
}

#[test]
fn try_catch_and_error_identifiers() {
    let it = run(
        "try\n  x = [1 2] * [3 4];\ncatch err\n  m = err.message;\nend\n\
         try, error(\"geo:neg\", \"radius %d is negative\", -2), catch e2, id = e2.identifier; m2 = e2.message; end\n\
         function check(v)\n  if v < 0, error(\"neg:value\", \"negative\"), end\nend\n\
         try, check(-1), catch e3, m3 = e3.message; s3 = e3.stack; end\n\
         ok = 0; try, ok = 1; catch, ok = 2; end\n\
         try, undefined_fn(1), catch, last = lasterr(); end\n\
         for k = 1:3, try, if k == 2, error(\"skip\"), end, catch, continue, end, last_k = k; end",
    );
    assert!(text(&it, "m").contains("Inner matrix dimensions"));
    assert_eq!(text(&it, "id"), "geo:neg");
    assert_eq!(text(&it, "m2"), "radius -2 is negative");
    assert_eq!(text(&it, "m3"), "negative", "err.message has no function prefix");
    assert!(matches!(it.get_var("s3"), Some(Value::Cell(c)) if c.data == [Value::Char("check".into())]));
    assert_eq!(num(&it, "ok"), [1.0]);
    assert!(text(&it, "last").contains("undefined_fn"));
    assert_eq!(num(&it, "last_k"), [3.0]);

    // rethrow keeps message and identifier; uncaught errors still say where they came from
    let mut it = Interpreter::new();
    let e = it.eval("try, error(\"a:b\", \"first\"), catch err, rethrow(err), end").unwrap_err();
    assert_eq!((e.message.as_str(), e.info.identifier.as_deref()), ("first", Some("a:b")));
    let e = it.eval("function f()\n  error(\"inner\")\nend\nf()").unwrap_err();
    assert_eq!(e.full_message(), "in f: inner");
    assert_eq!(e.line, Some(2));
}

#[test]
fn errors_point_at_the_failing_column() {
    let mut it = Interpreter::new();
    let e = it.eval("x = [1 2 3] * [4 5 6]").unwrap_err();
    assert_eq!(e.col, Some(13));
    assert_eq!(
        e.to_string(),
        "error: Inner matrix dimensions must agree: 1×3 * 1×3 (line 1)\n  x = [1 2 3] * [4 5 6]\n              ^\n  hint: did you mean element-wise `.*`?"
    );
    let e = it.eval("a = 1;\n    b = a(3) + 1").unwrap_err();
    assert_eq!((e.line, e.col), (Some(2), Some(9)));
    assert!(e.to_string().contains("\n  b = a(3) + 1\n      ^"), "{e}");
    let e = it.eval("y = 2 + sinn(1)").unwrap_err();
    assert_eq!(e.col, Some(9));
    // parse errors point at the offending token
    let e = it.eval("x = (1 + 2").unwrap_err();
    assert!(e.col.is_some() && e.to_string().contains('^'), "{e}");
    // an error inside a function points at its own line, not the caller's column
    let e = it.eval("function g(v)\n  q = v * [1 2];\nend\nr = 1 + g([1 2])").unwrap_err();
    assert_eq!(e.line, Some(2));
    assert!(e.to_string().contains("\n  q = v * [1 2];\n        ^"), "{e}");
    // a deliberate error() shows the line but no caret
    let e = it.eval("error(\"stop here\")").unwrap_err();
    assert!(!e.to_string().contains('^'), "{e}");
}

#[test]
fn structs() {
    let it = run(
        "s.a = 1; s.b.c = [1 2 3]; s.name = \"x\";\n\
         c3 = s.b.c(3); s.b.c(2) = 20; c2 = s.b.c(2);\n\
         f = \"dyn\"; s.(f) = 4; d = s.(f);\n\
         names = fieldnames(s); n = numel(names);\n\
         has = isfield(s, \"a\"); many = isfield(s, {\"a\", \"zz\"});\n\
         t = rmfield(s, \"a\"); ta = isfield(t, \"a\");\n\
         p = struct(\"x\", {1, 2, 3}, \"tag\", \"same\"); np = numel(p); xs = [p.x]; tags = {p.tag};\n\
         p(2).x = 20; x2 = p(2).x; q = p(2); qx = q.x;\n\
         r(3).v = 7; nr = numel(r); r1 = isempty(r(1).v);\n\
         w = [p(1), p(3)]; nw = numel(w);\n\
         eq = isequal(struct(\"a\", 1, \"b\", 2), struct(\"b\", 2, \"a\", 1)); st = isstruct(s); cls = class(s);",
    );
    assert_eq!(num(&it, "c3"), [3.0]);
    assert_eq!(num(&it, "c2"), [20.0]);
    assert_eq!(num(&it, "d"), [4.0]);
    assert_eq!(num(&it, "n"), [4.0]);
    assert_eq!(num(&it, "has"), [1.0]);
    assert_eq!(num(&it, "many"), [1.0, 0.0]);
    assert_eq!(num(&it, "ta"), [0.0]);
    assert_eq!(num(&it, "np"), [3.0]);
    assert_eq!(num(&it, "xs"), [1.0, 2.0, 3.0]);
    assert!(matches!(it.get_var("tags"), Some(Value::Cell(c)) if c.numel() == 3));
    assert_eq!(num(&it, "x2"), [20.0]);
    assert_eq!(num(&it, "qx"), [20.0]);
    assert_eq!(num(&it, "nr"), [3.0]);
    assert_eq!(num(&it, "r1"), [1.0]);
    assert_eq!(num(&it, "nw"), [2.0]);
    assert_eq!(num(&it, "eq"), [1.0]);
    assert_eq!(num(&it, "st"), [1.0]);
    assert_eq!(text(&it, "cls"), "struct");

    let mut it = Interpreter::new();
    assert_eq!(it.eval("s.alpha = 1; s.b = \"hi\"; s").unwrap(), "s =\n  struct with fields:\n    alpha: 1\n        b: \"hi\"\n");
    let e = it.eval("s.alpah").unwrap_err();
    assert!(e.message.contains("alpah") && e.hint.unwrap().contains("alpha"));
    let e = it.eval("z = 5; z.a = 1").unwrap_err();
    assert!(e.message.contains("Cannot set field"));
}

#[test]
fn cells() {
    let it = run(
        "c = {1, \"two\", [3 4 5]}; n = numel(c); t = c{2}; v = c{3}(2); cls = class(c);\n\
         c{5} = \"five\"; n5 = numel(c); gap = isempty(c{4});\n\
         sub = c(2:3); nsub = numel(sub); cs = class(sub);\n\
         c(4) = []; n4 = numel(c);\n\
         m = {1, 2; 3, 4}; sz = size(m); e = m{2, 1};\n\
         [a, b] = m{1, :};\n\
         all = [m{:}];\n\
         lens = cellfun(@numel, {[1 2], [], \"abc\", 'abc'});\n\
         dbl = cellfun(@(x) x * 2, {1, [2 3]}, \"UniformOutput\", false); d2 = dbl{2};\n\
         [mn, mx] = cellfun(@(x) deal(min(x), max(x)), {[3 1 2], [5 9]});\n\
         sums = cellfun(@(x, y) x + y, {1, 2}, {10, 20});\n\
         empt = cellfun(@isempty, {[], 1, '', \"\"});\n\
         sq = arrayfun(@(x) x^2, [1 2 3]);\n\
         nested = {1, {2, {3}}}; deep = nested{2}{2}{1};\n\
         k = cell(2, 3); ks = size(k);\n\
         mat = cell2mat({[1 2], [3]; [4 5], [6]});\n\
         nc = num2cell([1 2]); nc2 = nc{2};\n\
         joined = [{1, 2}, {3}]; nj = numel(joined);\n\
         names = {\"ann\", \"bob\"}; hit = strcmp(names, \"bob\");\n\
         f = {@sin, @cos}; y = f{2}(0);\n\
         s.list = {}; s.list{end + 1} = \"a\"; s.list{end + 1} = \"b\"; nl = numel(s.list);\n\
         total = 0; for x = {1, 2, 3}, total = total + x{1}; end",
    );
    assert_eq!(num(&it, "n"), [3.0]);
    assert_eq!(text(&it, "t"), "two");
    assert_eq!(num(&it, "v"), [4.0]);
    assert_eq!(text(&it, "cls"), "cell");
    assert_eq!(num(&it, "n5"), [5.0]);
    assert_eq!(num(&it, "gap"), [1.0]);
    assert_eq!(num(&it, "nsub"), [2.0]);
    assert_eq!(text(&it, "cs"), "cell");
    assert_eq!(num(&it, "n4"), [4.0]);
    assert_eq!(num(&it, "sz"), [2.0, 2.0]);
    assert_eq!(num(&it, "e"), [3.0]);
    assert_eq!((num(&it, "a"), num(&it, "b")), (vec![1.0], vec![2.0]));
    assert_eq!(num(&it, "all"), [1.0, 3.0, 2.0, 4.0]);
    assert_eq!(num(&it, "lens"), [2.0, 0.0, 1.0, 3.0], "a string is one element, characters are many");
    assert_eq!(num(&it, "d2"), [4.0, 6.0]);
    assert_eq!(num(&it, "mn"), [1.0, 5.0]);
    assert_eq!(num(&it, "mx"), [3.0, 9.0]);
    assert_eq!(num(&it, "sums"), [11.0, 22.0]);
    assert_eq!(num(&it, "empt"), [1.0, 0.0, 1.0, 0.0], "'' is empty, \"\" is one (empty) string");
    assert_eq!(num(&it, "sq"), [1.0, 4.0, 9.0]);
    assert_eq!(num(&it, "deep"), [3.0]);
    assert_eq!(num(&it, "ks"), [2.0, 3.0]);
    assert_eq!(num(&it, "mat"), [1.0, 4.0, 2.0, 5.0, 3.0, 6.0]);
    assert_eq!(num(&it, "nc2"), [2.0]);
    assert_eq!(num(&it, "nj"), [3.0]);
    assert_eq!(num(&it, "hit"), [0.0, 1.0]);
    assert_eq!(num(&it, "y"), [1.0]);
    assert_eq!(num(&it, "nl"), [2.0]);
    assert_eq!(num(&it, "total"), [6.0]);

    let mut it = Interpreter::new();
    assert_eq!(it.eval("c = {1, \"ab\"; [1 2 3], {}}").unwrap(), "c =\n  2×2 cell array\n    {1}          {\"ab\"}\n    {[1 2 3]}    {0×0 cell}\n");
    let e = it.eval("x = [1 2]; x{1}").unwrap_err();
    assert!(e.hint.unwrap().contains("parentheses"));
    let e = it.eval("c = {1}; c(2) = 5").unwrap_err();
    assert!(e.hint.unwrap().contains("c{2}"));
    let e = it.eval("c = {1, 2}; y = c + 1").unwrap_err();
    assert!(e.hint.unwrap().contains("c{1}"));
}

/// A fresh folder for function files.
fn temp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("numera-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn function_files_on_the_search_path() {
    let dir = temp_dir("path");
    let w = |name: &str, src: &str| std::fs::write(dir.join(name), src).unwrap();
    w("area.nm", "function a = area(r)\n  % shadows the built-in area plot\n  a = sq(r) * pi;\nend\n\nfunction y = sq(x)\n  y = x .^ 2;\nend\n");
    w("fact.m", "function r = fact(n)\n  if n <= 1\n    r = 1;\n  else\n    r = n * fact(n - 1);\n  end\nend\n");
    w("bad.nm", "function y = bad(x)\n  z = 1;\n  y = x * [1 2 3];\nend\n");
    w("setup_vals.nm", "k = 42;\nm = k + 1;\n");
    w("twoout.nm", "function [s, p] = twoout(a, b)\n  s = a + b;\n  p = a * b;\nend\n");
    w("mixed.nm", "function f = mixed()\n  f = 1;\nend\ndisp(2)\n");
    let d = dir.display().to_string().replace('\\', "/");

    let it = run(&format!(
        "addpath(\"{d}\");\n\
         a = area(2); f = fact(5); setup_vals; [s, p] = twoout(3, 4);\n\
         h = @area; ah = h(1); c = cellfun(@area, {{1, 2}}); e = exist(\"fact\"); w = which(\"area\");"
    ));
    assert!((num(&it, "a")[0] - 4.0 * std::f64::consts::PI).abs() < 1e-12);
    assert_eq!(num(&it, "f"), [120.0]);
    assert_eq!(num(&it, "m"), [43.0], "a script file runs in the caller's workspace");
    assert_eq!((num(&it, "s"), num(&it, "p")), (vec![7.0], vec![12.0]));
    assert!((num(&it, "ah")[0] - std::f64::consts::PI).abs() < 1e-12);
    assert_eq!(num(&it, "c").len(), 2);
    assert_eq!(num(&it, "e"), [2.0]);
    assert!(text(&it, "w").contains("shadows the built-in area"));

    let mut it = Interpreter::new();
    it.eval(&format!("addpath(\"{d}\")")).unwrap();
    // local functions stay private to their file
    let e = it.eval("y = sq(2)").unwrap_err();
    assert!(e.message.contains("not defined"));
    // errors inside a file show its line and name
    let e = it.eval("y = bad([1 2])").unwrap_err();
    assert_eq!(e.line, Some(3));
    assert!(e.to_string().contains("(line 3 of bad.nm)\n  y = x * [1 2 3];\n        ^"), "{e}");
    let e = it.eval("mixed()").unwrap_err();
    assert!(e.message.contains("only contain functions"), "{e}");
    // edits are picked up
    w("fact.m", "function r = fact(n)\n  r = -1;\nend\n");
    std::thread::sleep(std::time::Duration::from_millis(20));
    let f = std::fs::File::options().append(true).open(dir.join("fact.m")).unwrap();
    f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(it.eval("x = fact(3)").unwrap(), "x = -1\n");
    // without the folder on the path the builtin comes back
    it.eval(&format!("rmpath(\"{d}\")")).unwrap();
    it.eval("y = area(2)").unwrap();
    assert_eq!(it.take_figures().len(), 1, "the built-in area plots");
    let e = it.eval("addpath(\"/no/such/folder/here\")").unwrap_err();
    assert!(e.message.contains("not a folder"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Real and imaginary parts of a variable.
fn cparts(it: &Interpreter, n: &str) -> (Vec<f64>, Vec<f64>) {
    match it.get_var(n) {
        Some(Value::Complex(z)) => (z.re.data.to_vec(), z.im.data.to_vec()),
        Some(v) => {
            let m = v.to_matrix().unwrap();
            let z = vec![0.0; m.numel()];
            (m.data.into_vec(), z)
        }
        None => panic!("no variable {n}"),
    }
}
fn cclose(it: &Interpreter, n: &str, re: &[f64], im: &[f64]) {
    let (r, i) = cparts(it, n);
    let ok = r.len() == re.len() && r.iter().zip(re).chain(i.iter().zip(im)).all(|(a, b)| (a - b).abs() < 1e-12);
    assert!(ok, "{n} = {r:?} + {i:?}i, expected {re:?} + {im:?}i");
}

#[test]
fn complex_numbers() {
    let it = run(
        "z = 3 + 4i; a = abs(z); p = angle(1i); r = real(2 - 5j); m = imag(2 - 5j); c = conj(z);\n\
         w = (1 + 2i) * (1 - 2i); q = (1 + 2i) / (3 - 4i); u = 1i^2; v = 3i^2;\n\
         s = sqrt(-4); l = log(-1); e = exp(1i * pi); cube = (-8)^(1/3);\n\
         M = [1 + 2i, 3; -1i, 4]; Mh = M'; Mt = M.'; el = M(2, 1); M(1, 2) = 5i;\n\
         A = [1 1i; -1i 2]; b = [1; 1i]; x = A \\ b; res = norm(abs(A * x - b));\n\
         P = A * A; Pi = A^-1 * A;\n\
         t = sum([1i, 2, 3 - 1i]); pr = prod([1i, 1i]); cat = [1i, 2];\n\
         eqs = [1i 2] == [1i 3]; isr = isreal(z); isr2 = isreal(5); cl = class(z);\n\
         rt = roots([1 2 5]); ev = eig([0 1; -1 0]); back = poly(rt); pc = complex(1, 2);\n\
         total = 0; for k = [1i, 2i], total = total + k; end\n\
         i = 3; shadowed = 2 * i;",
    );
    cclose(&it, "z", &[3.0], &[4.0]);
    cclose(&it, "a", &[5.0], &[0.0]);
    cclose(&it, "p", &[std::f64::consts::FRAC_PI_2], &[0.0]);
    cclose(&it, "r", &[2.0], &[0.0]);
    cclose(&it, "m", &[-5.0], &[0.0]);
    cclose(&it, "c", &[3.0], &[-4.0]);
    assert!(matches!(it.get_var("w"), Some(Value::Num(_))), "results with no imaginary part are real");
    cclose(&it, "w", &[5.0], &[0.0]);
    cclose(&it, "q", &[-0.2], &[0.4]);
    cclose(&it, "u", &[-1.0], &[0.0]);
    cclose(&it, "v", &[-9.0], &[0.0]);
    cclose(&it, "s", &[0.0], &[2.0]);
    cclose(&it, "l", &[0.0], &[std::f64::consts::PI]);
    let (er, ei) = cparts(&it, "e");
    assert!((er[0] + 1.0).abs() < 1e-12 && ei[0].abs() < 1e-12);
    cclose(&it, "cube", &[1.0], &[3f64.sqrt()]);
    cclose(&it, "Mh", &[1.0, 3.0, 0.0, 4.0], &[-2.0, 0.0, 1.0, 0.0]);
    cclose(&it, "Mt", &[1.0, 3.0, 0.0, 4.0], &[2.0, 0.0, -1.0, 0.0]);
    cclose(&it, "el", &[0.0], &[-1.0]);
    cclose(&it, "M", &[1.0, 0.0, 0.0, 4.0], &[2.0, -1.0, 5.0, 0.0]);
    cclose(&it, "x", &[3.0, 0.0], &[0.0, 2.0]);
    assert!(num(&it, "res")[0] < 1e-12);
    cclose(&it, "P", &[2.0, 0.0, 0.0, 5.0], &[0.0, -3.0, 3.0, 0.0]);
    cclose(&it, "Pi", &[1.0, 0.0, 0.0, 1.0], &[0.0, 0.0, 0.0, 0.0]);
    cclose(&it, "t", &[5.0], &[0.0]);
    cclose(&it, "pr", &[-1.0], &[0.0]);
    cclose(&it, "cat", &[0.0, 2.0], &[1.0, 0.0]);
    assert_eq!(num(&it, "eqs"), [1.0, 0.0]);
    assert_eq!((num(&it, "isr"), num(&it, "isr2")), (vec![0.0], vec![1.0]));
    assert_eq!(text(&it, "cl"), "double");
    let (rr, ri) = cparts(&it, "rt");
    assert!(rr.iter().all(|x| (x + 1.0).abs() < 1e-12) && (ri[0].abs() - 2.0).abs() < 1e-12 && (ri[0] + ri[1]).abs() < 1e-12);
    cclose(&it, "ev", &[0.0, 0.0], &[1.0, -1.0]);
    let back = num(&it, "back");
    assert!(back.iter().zip([1.0, 2.0, 5.0]).all(|(a, b)| (a - b).abs() < 1e-12), "{back:?}");
    cclose(&it, "pc", &[1.0], &[2.0]);
    cclose(&it, "total", &[0.0], &[3.0]);
    assert_eq!(num(&it, "shadowed"), [6.0], "a variable named i shadows the imaginary unit");

    let mut it = Interpreter::new();
    assert_eq!(it.eval("z = 3 - 4i").unwrap(), "z = 3 - 4i\n");
    assert_eq!(it.eval("z = [1+2i, 3; 0.5i, 4]").unwrap(), "z =\n\n        1 + 2i        3 + 0i\n   0 + 0.5000i        4 + 0i\n\n");
    assert_eq!(it.eval("disp(1i)").unwrap(), "0 + 1i\n");
    let e = it.eval("y = mod(1i, 2)").unwrap_err();
    assert!(e.hint.unwrap().contains("real(z)"));
    // control: complex poles are complex values, and complex poles are accepted
    let it = run("p = pole(tf(1, [1 2 5])); G = zpk([], [-1+2i, -1-2i], 5); q = pole(G); [~, d] = tfdata(G);");
    cclose(&it, "p", &[-1.0, -1.0], &[2.0, -2.0]);
    cclose(&it, "q", &[-1.0, -1.0], &[2.0, -2.0]);
    assert_eq!(num(&it, "d"), [1.0, 2.0, 5.0]);
}

#[test]
fn varargin_and_varargout() {
    let it = run(
        "function s = total(varargin)\n  s = 0;\n  for k = 1:numel(varargin), s = s + varargin{k}; end\nend\n\
         function varargout = spread(v)\n  for k = 1:nargout, varargout{k} = v(k); end\nend\n\
         function [first, varargout] = split(varargin)\n  first = varargin{1};\n  varargout = varargin(2:end);\nend\n\
         function r = show(fmt, varargin)\n  r = sprintf(fmt, varargin{:});\nend\n\
         function [n, sz] = count(a, varargin)\n  n = nargin; sz = size(varargin);\nend\n\
         function varargout = one()\n  varargout{1} = 7;\nend\n\
         a = total(1, 2, 3); b = total(); [x, y, z] = spread([10 20 30]);\n\
         [p, q, r] = split(1, 'two', 3); t = show('%d-%d', 4, 5);\n\
         [n, sz] = count(1, 2, 3, 4); [n0, sz0] = count(1); w = one();\n\
         f = @(varargin) numel(varargin); m = f(1, 2, 3); g = @(x, varargin) x + numel(varargin); g2 = g(10, 'a', 'b');",
    );
    assert_eq!(num(&it, "a"), [6.0]);
    assert_eq!(num(&it, "b"), [0.0]);
    assert_eq!((num(&it, "x"), num(&it, "y"), num(&it, "z")), (vec![10.0], vec![20.0], vec![30.0]));
    assert_eq!((num(&it, "p"), text(&it, "q"), num(&it, "r")), (vec![1.0], "two".to_string(), vec![3.0]));
    assert_eq!(text(&it, "t"), "4-5");
    assert_eq!((num(&it, "n"), num(&it, "sz")), (vec![4.0], vec![1.0, 3.0]));
    assert_eq!((num(&it, "n0"), num(&it, "sz0")), (vec![1.0], vec![0.0, 0.0]));
    assert_eq!(num(&it, "w"), [7.0]);
    assert_eq!((num(&it, "m"), num(&it, "g2")), (vec![3.0], vec![12.0]));

    let mut it = Interpreter::new();
    it.eval("function varargout = one()\n  varargout{1} = 7;\nend\nfunction varargout = bad()\n  varargout = 3;\nend\nfunction r = h(a)\n  r = a;\nend").unwrap();
    assert_eq!(it.eval("one()").unwrap(), "ans = 7\n");
    assert!(it.eval("[u, v] = one();").unwrap_err().message.contains("varargout has too few elements"));
    assert!(it.eval("x = bad();").unwrap_err().message.contains("varargout must be a cell array"));
    assert!(it.eval("h(1, 2)").unwrap_err().hint.unwrap().contains("varargin"));
}
