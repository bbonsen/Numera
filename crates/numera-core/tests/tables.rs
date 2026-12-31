//! Table operations through the language, checked against known data.

use numera_core::{Interpreter, Value};

const CSV: &str = "name,city,age,score\nAnn,Paris,31,7.5\nBob,Oslo,25,6\nCyd,Paris,40,9\nDan,Rome,25,\nEve,Oslo,35,8\n";

fn setup() -> (Interpreter, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("numera-tables-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("people.csv");
    std::fs::write(&path, CSV).unwrap();
    let mut it = Interpreter::new();
    it.set_var("path", Value::Str(path.display().to_string()));
    it.eval("T = readtable(path);").unwrap();
    (it, dir)
}

fn num(it: &mut Interpreter, expr: &str) -> Vec<f64> {
    it.eval(&format!("__v = {expr};")).unwrap_or_else(|e| panic!("{expr}: {e}"));
    it.get_var("__v").unwrap().to_matrix().unwrap().data.into_vec()
}

#[test]
fn read_columns_size_and_masks() {
    let (mut it, _) = setup();
    assert_eq!(num(&mut it, "size(T)"), [5.0, 4.0]);
    assert_eq!(num(&mut it, "T.age'"), [31.0, 25.0, 40.0, 25.0, 35.0]);
    assert_eq!(num(&mut it, "mean(T.age)"), [31.2]);
    assert_eq!(num(&mut it, "height(T(T.age > 30, :))"), [3.0]);
    assert_eq!(num(&mut it, "T(T.age > 30 & T.score > 8, :).age"), [40.0]);
    assert_eq!(num(&mut it, "T(2:3, \"age\").age'"), [25.0, 40.0]);
    assert_eq!(num(&mut it, "width(T(:, [1 3]))"), [2.0]);
    assert_eq!(num(&mut it, "T(end, :).age"), [35.0]);
    assert_eq!(num(&mut it, "height(T(matches(T, \"city\", \"Oslo\"), :))"), [2.0]);
    assert_eq!(num(&mut it, "isnan(T.score(4))"), [1.0]);
    let out = it.eval("head(T, 2)").unwrap();
    assert!(out.starts_with("ans = 2×4 table") && out.contains("Ann") && !out.contains("Cyd"), "{out}");
    assert_eq!(it.eval("class(T)").unwrap(), "ans = table\n");
}

#[test]
fn add_columns_and_write_back() {
    let (mut it, dir) = setup();
    it.eval("T.bmi = T.age / 10; T.one = 1;").unwrap();
    assert_eq!(num(&mut it, "T.bmi(1)"), [3.1]);
    assert_eq!(num(&mut it, "sum(T.one)"), [5.0]);
    let out = dir.join("out.csv");
    it.set_var("out", Value::Str(out.display().to_string()));
    it.eval("writetable(T, out); U = readtable(out);").unwrap();
    assert_eq!(num(&mut it, "size(U)"), [5.0, 6.0]);
    assert_eq!(num(&mut it, "U.bmi'"), [3.1, 2.5, 4.0, 2.5, 3.5]);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.starts_with("name,city,age,score,bmi,one\nAnn,Paris,31,7.5,3.1,1\n"), "{text}");
    assert!(text.contains("Dan,Rome,25,,2.5,1"), "NaN written as an empty field");
    // a new table from columns
    it.eval("S = table(\"x\", [3 1 2], \"tag\", \"c, a, b\"); S = sortrows(S, \"x\");").unwrap();
    assert_eq!(num(&mut it, "S.x'"), [1.0, 2.0, 3.0]);
    // text columns come out as string arrays, and filter with ==
    assert_eq!(it.eval("class(T.name)").unwrap(), "ans = string\n");
    assert_eq!(num(&mut it, "size(T.name)"), [5.0, 1.0]);
    assert_eq!(num(&mut it, "height(T(T.city == \"Paris\", :))"), [2.0]);
}

#[test]
fn sort_group_and_join() {
    let (mut it, _) = setup();
    it.eval("S = sortrows(T, \"age, score\", \"descend\");").unwrap();
    assert_eq!(num(&mut it, "S.age'"), [40.0, 35.0, 31.0, 25.0, 25.0]);
    it.eval("S = sortrows(T, [3 -4]);").unwrap();
    // ages ascending; for the two 25s, score descending puts NaN (sorted last ascending) first
    assert_eq!(num(&mut it, "S.age'"), [25.0, 25.0, 31.0, 35.0, 40.0]);
    assert_eq!(num(&mut it, "sortrows([3 1; 1 2; 2 0], 1)"), [1.0, 2.0, 3.0, 2.0, 0.0, 1.0]);

    it.eval("G = groupsummary(T, \"city\", \"mean\", \"age\");").unwrap();
    assert_eq!(num(&mut it, "G.GroupCount'"), [2.0, 2.0, 1.0]);
    assert_eq!(num(&mut it, "G.mean_age'"), [30.0, 35.5, 25.0]);
    it.eval("G = groupsummary(T, \"age\");").unwrap();
    assert_eq!(num(&mut it, "G.age'"), [25.0, 31.0, 35.0, 40.0]);
    assert_eq!(num(&mut it, "G.GroupCount'"), [2.0, 1.0, 1.0, 1.0]);
    it.eval("G = groupsummary(T, \"city\", \"max, median\");").unwrap();
    let v = num(&mut it, "G.max_score'");
    assert_eq!(&v[..2], [8.0, 9.0]);
    assert!(v[2].is_nan(), "Rome has no score");
    assert_eq!(num(&mut it, "G.median_age'"), [30.0, 35.5, 25.0]);

    it.eval("C = table(\"city\", \"Paris, Oslo\", \"pop\", [2.1 0.7]); J = innerjoin(T, C); L = join(T, C, \"city\");").unwrap();
    assert_eq!(num(&mut it, "size(J)"), [4.0, 5.0]);
    assert_eq!(num(&mut it, "J.pop'"), [2.1, 0.7, 2.1, 0.7]);
    assert_eq!(num(&mut it, "height(L)"), [5.0]);
    assert!(num(&mut it, "L.pop(4)")[0].is_nan());
}

#[test]
fn summary_and_errors() {
    let (mut it, _) = setup();
    let s = it.eval("summary(T)").unwrap();
    assert!(s.contains("5×4 table"), "{s}");
    assert!(s.contains("age") && s.contains("min 25") && s.contains("median 31") && s.contains("max 40"), "{s}");
    assert!(s.contains("missing 1") && s.contains("3 unique"), "{s}");
    assert_eq!(it.eval("colnames(T)").unwrap(), "ans = name, city, age, score\n");
    let e = it.eval("T.Age").unwrap_err();
    assert!(e.hint.unwrap().contains("did you mean `age`"));
    let e = it.eval("x = T + 1").unwrap_err();
    assert!(e.hint.unwrap().contains("T.name"));
    let e = it.eval("readtable(\"no/such/file.csv\")").unwrap_err();
    assert!(e.message.contains("cannot read"));
    let e = it.eval("readtable(\"data.parquet\")").unwrap_err();
    assert!(e.message.contains("need the numera-data crate"), "{}", e.message);
    let e = it.eval("T(9, :)").unwrap_err();
    assert!(e.message.contains("Row 9 out of bounds"));
    let e = it.eval("T.bad = [1 2]").unwrap_err();
    assert!(e.message.contains("2 rows but the table has 5"));
}

#[test]
fn example_data_files_load() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/data");
    let mut it = Interpreter::new();
    it.set_var("p", Value::Str(root.join("cities.csv").display().to_string()));
    it.set_var("q", Value::Str(root.join("countries.csv").display().to_string()));
    it.eval("C = readtable(p); K = readtable(q); J = innerjoin(C, K); G = groupsummary(J, \"name\", \"sum\", \"population\");").unwrap();
    assert_eq!(num(&mut it, "size(C)"), [14.0, 5.0]);
    assert_eq!(num(&mut it, "height(G)"), [3.0]);
}
