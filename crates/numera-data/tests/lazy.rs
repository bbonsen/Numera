//! Chunked reading: parquetinfo, parquetread (selection, row filter), scantable.

use numera_core::value::Value;
use numera_core::Interpreter;

fn interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_data::register(&mut it);
    it
}

fn mat(it: &Interpreter, name: &str) -> Vec<f64> {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).to_matrix().unwrap().data.into_vec()
}

#[test]
fn chunks_filters_and_sums() {
    let dir = std::env::temp_dir().join(format!("numera-lazy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = |f: &str| dir.join(f).display().to_string().replace('\\', "/");
    // a quoted field over two lines; `code` is numeric in the first chunks, text later
    let csv = "id,code,price,note\n1,10,2.5,plain\n2,11,3.5,\"two\nlines\"\n\n3,12,4.5,x\n4,A7,5.5,y\n5,,6.5,z\n";
    std::fs::write(dir.join("t.csv"), csv).unwrap();
    let (c, q) = (p("t.csv"), p("t.parquet"));
    let mut it = interp();
    it.eval(&format!(
        "S = scantable(\"{c}\", @(T) [height(T) sum(T.price)], \"ReadSize\", 2);
         K = scantable(\"{c}\", @(T) T, \"ReadSize\", 2); n = height(K); note2 = K.note(2); code4 = K.code(4); code1 = K.code(1);
         E = scantable(\"{c}\", @(T) T(T.price > 100, :), \"ReadSize\", 2); e = height(E);
         P = scantable(\"{c}\", @(T) T, \"SelectedVariableNames\", [\"price\" \"id\"]); pn = width(P);"
    ))
    .unwrap();
    assert_eq!(mat(&it, "S"), vec![2.0, 2.0, 1.0, 6.0, 10.0, 6.5], "per-chunk counts and sums (column-major)");
    assert_eq!(mat(&it, "n"), vec![5.0]);
    assert!(matches!(it.get_var("note2"), Some(Value::Str(s)) if s == "two\nlines"), "{:?}", it.get_var("note2"));
    assert!(matches!(it.get_var("code4"), Some(Value::Str(s)) if s == "A7"));
    assert!(matches!(it.get_var("code1"), Some(Value::Str(s)) if s == "10"), "numbers of earlier chunks become text");
    assert_eq!(mat(&it, "e"), vec![0.0]);
    assert_eq!(mat(&it, "pn"), vec![2.0]);
    // Parquet: info without reading, column selection, row filter in chunks
    it.eval(&format!(
        "id = (1:10)'; g = mod(id, 3); T = table(\"id\", id, \"g\", g); writetable(T, \"{q}\");
         I = parquetinfo(\"{q}\"); rows = I.NumRows; names = I.VariableNames;
         A = parquetread(\"{q}\", \"SelectedVariableNames\", \"g\"); aw = width(A); ah = height(A);
         B = parquetread(\"{q}\", \"RowFilter\", @(T) T.g == 0, \"SelectedVariableNames\", [\"id\"], \"ReadSize\", 3); bid = B.id;"
    ))
    .unwrap();
    assert_eq!(mat(&it, "rows"), vec![10.0]);
    assert!(matches!(it.get_var("names"), Some(Value::Strs(s)) if s.data == ["id", "g"]));
    assert_eq!((mat(&it, "aw"), mat(&it, "ah")), (vec![1.0], vec![10.0]));
    assert_eq!(mat(&it, "bid"), vec![3.0, 6.0, 9.0]);
    for (src, hint) in [
        (format!("parquetread(\"{q}\", \"SelectedVariableNames\", \"nope\")"), "no column `nope`"),
        (format!("parquetread(\"{q}\", \"RowFilter\", @(T) [1 0])"), "returned 2 values for 10 rows"),
        (format!("parquetread(\"{c}\")"), "scantable"),
        (format!("scantable(\"{c}\", @(T) T.price', \"ReadSize\", 2)"), "rows of 2 and of 1 values"),
        (format!("scantable(\"{c}\", 3)"), "must be a function"),
    ] {
        let e = it.eval(&src).unwrap_err();
        assert!(format!("{e:?}").contains(hint), "{src}: {e:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
