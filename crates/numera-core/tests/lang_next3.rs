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
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data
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
