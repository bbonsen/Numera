//! Phase 1, part 3: containers.Map, inputParser and name-value options, type checks,
//! and complex values in symbolic expressions and tables.

use numera_core::{Interpreter, Value};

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
fn texts(it: &Interpreter, n: &str) -> Vec<String> {
    match it.get_var(n) {
        Some(Value::Cell(c)) => c.data.iter().map(|v| v.text().unwrap().to_string()).collect(),
        other => panic!("{n} is {other:?}"),
    }
}
fn err(src: &str) -> String {
    let e = Interpreter::new().eval(src).unwrap_err();
    format!("{} | {}", e.message, e.hint.unwrap_or_default())
}

#[test]
fn containers_map() {
    let it = run(
        "m = containers.Map(); m('b') = 2; m('a') = 1; k = keys(m); v = cell2mat(values(m)); n = m.Count;\n\
         h = isKey(m, {'a', 'z'}); h1 = isKey(m, 'b'); x = m('b');\n\
         m2 = m; m2('c') = 3; shared = m.Count; remove(m, 'a'); k2 = m.keys(); len = length(m);\n\
         p = containers.Map({'x', 'y'}, {10, [1 2]}); y = p('y'); sel = cell2mat(values(p, {'y'}));\n\
         d = containers.Map('KeyType', 'double', 'ValueType', 'any'); d(3) = 'three'; d(1) = 'one'; dk = cell2mat(keys(d)); d3 = d(3);\n\
         e = containers.Map([1 2 3], {'a', 'b', 'c'}); e2 = e(2); cls = class(e); kt = e.KeyType; empty0 = isempty(containers.Map);\n\
         one = containers.Map('key', 42); o = one('key'); s = \"str\"; one(s) = 1; ok = isKey(one, 'str');\n\
         total = 0; for kk = keys(p), total = total + numel(p(kk{1})); end",
    );
    assert_eq!(texts(&it, "k"), ["a", "b"], "keys come sorted");
    assert_eq!(num(&it, "v"), [1.0, 2.0]);
    assert_eq!(num(&it, "n"), [2.0]);
    assert_eq!(num(&it, "h"), [1.0, 0.0]);
    assert_eq!((num(&it, "h1"), num(&it, "x")), (vec![1.0], vec![2.0]));
    assert_eq!(num(&it, "shared"), [3.0], "a copy of a map is the same map");
    assert_eq!(texts(&it, "k2"), ["b", "c"]);
    assert_eq!(num(&it, "len"), [2.0]);
    assert_eq!((num(&it, "y"), num(&it, "sel")), (vec![1.0, 2.0], vec![1.0, 2.0]));
    assert_eq!(num(&it, "dk"), [1.0, 3.0]);
    assert_eq!(text(&it, "d3"), "three");
    assert_eq!((text(&it, "e2"), text(&it, "cls"), text(&it, "kt")), ("b".into(), "containers.Map".into(), "double".into()));
    assert_eq!(num(&it, "empty0"), [1.0]);
    assert_eq!((num(&it, "o"), num(&it, "ok")), (vec![42.0], vec![1.0]));
    assert_eq!(num(&it, "total"), [3.0]);

    assert!(err("m = containers.Map(); m('nope')").contains("not present"));
    assert!(err("m = containers.Map(); m(3) = 1").contains("key type"));
    assert!(err("m = containers.Map('KeyType', 'double', 'ValueType', 'double'); m(1) = 'x'").contains("value type"));
    assert!(err("m = containers.Map({'a', 'b'}, {1})").contains("2 keys and 1 values"));
    assert!(err("m = containers.Map(); m.Count = 3").contains("cannot be set"));
    let mut it = Interpreter::new();
    assert!(it.eval("m = containers.Map({'a'}, {1})").unwrap().contains("Count: 1"));
}

#[test]
fn input_parser() {
    let src = "function r = area_of(w, varargin)\n\
                 p = inputParser;\n\
                 p.FunctionName = 'area_of';\n\
                 addRequired(p, 'w', @(x) isnumeric(x) && x > 0);\n\
                 addOptional(p, 'h', 1, @isnumeric);\n\
                 addParameter(p, 'Units', 'm', @ischar);\n\
                 p.addParameter('Scale', 1, @mustBePositive);\n\
                 parse(p, w, varargin{:});\n\
                 r = p.Results;\n\
                 r.defaults = p.UsingDefaults;\n\
               end\n";
    let it = run(&format!(
        "{src}a = area_of(2); b = area_of(2, 3, 'units', 'cm'); c = area_of(2, 'Sc', 10); s.Units = 'km'; d = area_of(2, s);\n\
         ah = a.h; au = a.Units; bh = b.h; bu = b.Units; cs = c.Scale; du = d.Units; ad = a.defaults; bd = b.defaults;\n\
         q = inputParser; q.addParameter('x', 0); q.KeepUnmatched = true; q.parse('x', 5, 'y', 6); qx = q.Results.x; qy = q.Unmatched.y;\n\
         f = fieldnames(a);"
    ));
    assert_eq!((num(&it, "ah"), text(&it, "au")), (vec![1.0], "m".to_string()));
    assert_eq!((num(&it, "bh"), text(&it, "bu")), (vec![3.0], "cm".to_string()), "names ignore case");
    assert_eq!(num(&it, "cs"), [10.0], "names may be shortened");
    assert_eq!(text(&it, "du"), "km", "a struct expands into name-value pairs");
    assert_eq!(texts(&it, "ad"), ["h", "Units", "Scale"]);
    assert_eq!(texts(&it, "bd"), ["Scale"]);
    assert_eq!((num(&it, "qx"), num(&it, "qy")), (vec![5.0], vec![6.0]));
    assert_eq!(texts(&it, "f"), ["h", "Scale", "Units", "w", "defaults"], "Results fields are sorted (defaults was added after parsing)");

    let e = err(&format!("{src}area_of(-1)"));
    assert!(e.contains("area_of: The value of 'w' is invalid"), "{e}");
    let e = err(&format!("{src}area_of(2, 'Bogus', 1)"));
    assert!(e.contains("'Bogus' is not a recognized parameter") && e.contains("Units, Scale"), "{e}");
    let e = err(&format!("{src}area_of(2, 'Scale', -1)"));
    assert!(e.contains("Value must be positive"), "{e}");
    let e = err(&format!("{src}area_of(2, 'Units')"));
    assert!(e.contains("No value was given for 'Units'"), "{e}");
    assert!(err("p = inputParser; addRequired(p, 'x'); parse(p)").contains("Not enough input arguments"));
    assert!(err("p = inputParser; addParameter(p, 'x', 1); addRequired(p, 'y')").contains("must come before"));
    assert!(err("p = inputParser; addParameter(p, 'Size', 1); addParameter(p, 'Speed', 1); parse(p, 'S', 2)").contains("several parameter names"));
}

#[test]
fn name_value_options_and_type_checks() {
    let it = run(
        "c = cellfun(@(x) x * 2, {1, 2}, 'uniformoutput', false); n = numel(c); cl = class(c);\n\
         t = [isnumeric(1), isnumeric(true), islogical(true), isscalar([1 2]), isvector([1 2]), isrow([1; 2]), iscolumn([1; 2]), isa(1, 'numeric'), isa('a', 'char'), isa(containers.Map, 'containers.Map'), isobject(inputParser), isinteger(3)];",
    );
    assert_eq!((num(&it, "n"), text(&it, "cl")), (vec![2.0], "cell".into()));
    assert_eq!(num(&it, "t"), [1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0]);
    assert!(Interpreter::new().eval("cellfun(@(x) x, {1}, 'Uniform', true, 'Bogus', 1)").is_err());
    assert!(err("mustBeInteger(1.5)").contains("Value must be integer"));
    assert!(err("mustBeMember('c', {'a', 'b'})").contains("member"));
    let mut it = Interpreter::new();
    assert!(it.eval("mustBeMember(2, [1 2 3]); mustBeText(\"x\"); mustBeNonempty(1)").is_ok());
}

fn cparts(it: &Interpreter, n: &str) -> (Vec<f64>, Vec<f64>) {
    match it.get_var(n) {
        Some(Value::Complex(z)) => (z.re.data.to_vec(), z.im.data.to_vec()),
        Some(v) => (v.to_matrix().unwrap().data.into_vec(), vec![]),
        None => panic!("no variable {n}"),
    }
}

#[test]
fn complex_values_in_symbolic_expressions() {
    let it = run(
        "syms x; f = x + (1 + 2i); d = double(subs(f, x, 1)); r = double(solve(x^2 + 1)); z = double(sym(2 - 3i));\n\
         h = double(sym(1i)^2); w = double(subs(x^2, x, 1 + 1i)); g = diff(1i * x^2, x); gs = char(g); real_ok = double(sym(2) * 3);",
    );
    assert_eq!(cparts(&it, "d"), (vec![2.0], vec![2.0]));
    let (re, im) = cparts(&it, "r");
    assert_eq!(re, [0.0, 0.0]);
    assert_eq!({ let mut v = im.clone(); v.sort_by(f64::total_cmp); v }, [-1.0, 1.0]);
    assert_eq!(cparts(&it, "z"), (vec![2.0], vec![-3.0]));
    assert_eq!(num(&it, "h"), [-1.0], "a real result is a plain number");
    assert_eq!(cparts(&it, "w"), (vec![0.0], vec![2.0]), "round-off in the real part is dropped");
    assert!(text(&it, "gs").contains('i'), "{}", text(&it, "gs"));
    assert_eq!(num(&it, "real_ok"), [6.0]);
}

#[test]
fn complex_values_in_tables() {
    let dir = std::env::temp_dir().join(format!("numera-cplx-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("c.csv");
    let csv = csv.to_str().unwrap();
    let mut it = Interpreter::new();
    let shown = it.eval("T = table('k', [1;2;3], 'z', [1+2i; 3; -4i])").unwrap();
    assert!(shown.contains("1 + 2i") && shown.contains("3 + 0i") && shown.contains("0 - 4i"), "{shown}");
    it.eval(&format!(
        "T.w = T.z * 2; z = T.z; T2 = T(T.k > 1, :); z2 = T2.z; writetable(T, '{csv}'); R = readtable('{csv}'); zr = R.z; T.c = 1i; zc = T.c;"
    ))
    .unwrap();
    assert_eq!(cparts(&it, "z"), (vec![1.0, 3.0, 0.0], vec![2.0, 0.0, -4.0]));
    assert_eq!(cparts(&it, "z2"), (vec![3.0, 0.0], vec![0.0, -4.0]));
    assert_eq!(cparts(&it, "zr"), cparts(&it, "z"), "CSV keeps complex values");
    assert_eq!(cparts(&it, "zc"), (vec![0.0; 3], vec![1.0; 3]), "a scalar fills the column");
    assert_eq!(std::fs::read_to_string(csv).unwrap().lines().nth(3).unwrap(), "3,0-4i,0-8i");
    let e = Interpreter::new().eval("T = table('z', [1i; 2]); M = table2array(T)").unwrap_err();
    assert!(e.message.contains("complex"), "{}", e.message);
    std::fs::remove_dir_all(&dir).ok();
}
