//! jsondecode and jsonencode (GL-1).

use numera_core::Interpreter;

fn interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_data::register(&mut it);
    it
}

fn eval(it: &mut Interpreter, src: &str) {
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

fn text(it: &Interpreter, name: &str) -> String {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).as_str().unwrap().to_string()
}

fn nums(it: &Interpreter, name: &str) -> Vec<f64> {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).to_matrix().unwrap().data.into_vec()
}

#[test]
fn decode_as_matlab() {
    let mut it = interp();
    eval(&mut it, r#"s = jsondecode('{"b": 2, "a": [1, 2.5, null], "m": [[1,2],[3,4]], "ok": true, "people": [{"n":"x","k":1},{"n":"y","k":2}], "mixed": [1, "x"], "first name": "Ada", "none": null}');"#);
    eval(&mut it, "f = fieldnames(s); a = s.a; m = s.m; ok = islogical(s.ok); k = s.people(2).k; n = s.people(2).n; mixed = iscell(s.mixed); fn = s.first_name; e = isempty(s.none);");
    let f = it.get_var("f").unwrap();
    let names: Vec<String> = match f {
        numera_core::value::Value::Cell(c) => c.data.iter().map(|v| v.as_str().unwrap().to_string()).collect(),
        other => panic!("{other:?}"),
    };
    assert_eq!(names, ["b", "a", "m", "ok", "people", "mixed", "first_name", "none"]);
    let a = nums(&it, "a");
    assert_eq!(&a[..2], &[1.0, 2.5]);
    assert!(a[2].is_nan());
    assert_eq!(nums(&it, "m"), vec![1.0, 3.0, 2.0, 4.0]);
    assert_eq!(nums(&it, "ok"), vec![1.0]);
    assert_eq!(nums(&it, "k"), vec![2.0]);
    assert_eq!(text(&it, "n"), "y");
    assert_eq!(nums(&it, "mixed"), vec![1.0]);
    assert_eq!(text(&it, "fn"), "Ada");
    assert_eq!(nums(&it, "e"), vec![1.0]);
    assert!(it.eval("jsondecode('[1, 2')").unwrap_err().message.contains("line 1, column 6"));
}

#[test]
fn encode_and_round_trip() {
    let mut it = interp();
    eval(&mut it, r#"a = jsonencode(struct("x", [1 2 3], "s", "hi", "n", NaN, "t", true)); b = jsonencode({1, "two", [3 4]}); c = jsonencode(magic(3)); d = jsonencode([]);"#);
    assert_eq!(text(&it, "a"), r#"{"x":[1,2,3],"s":"hi","n":null,"t":true}"#);
    assert_eq!(text(&it, "b"), r#"[1,"two",[3,4]]"#);
    assert_eq!(text(&it, "c"), "[[8,1,6],[3,5,7],[4,9,2]]");
    assert_eq!(text(&it, "d"), "[]");
    eval(&mut it, r#"T = table("x", [1; 2], "y", ["p"; "q"]); e = jsonencode(T); r = jsondecode(jsonencode(struct("v", 0.1, "w", "a\"b\n"))); v = r.v; w = r.w;"#);
    assert_eq!(text(&it, "e"), r#"[{"x":1,"y":"p"},{"x":2,"y":"q"}]"#);
    assert_eq!(nums(&it, "v"), vec![0.1]);
    assert_eq!(text(&it, "w"), "a\"b\n");
    eval(&mut it, r#"p = jsonencode(struct("a", 1), "PrettyPrint", true);"#);
    assert_eq!(text(&it, "p"), "{\n  \"a\": 1\n}");
}
