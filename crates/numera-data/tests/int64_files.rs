//! int64 and uint64 values beyond 2^53 keep every digit through MAT v5, MAT v7.3 and
//! HDF5 files (they used to go through doubles).

use numera_core::Interpreter;

#[test]
fn wide_integers_round_trip_exactly() {
    let dir = std::env::temp_dir().join(format!("numera-int64-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (file, flag) in [("v5.mat", ""), ("v73.mat", ", \"-v7.3\""), ("plain.h5", "")] {
        let path = dir.join(file).to_string_lossy().replace('\\', "/");
        let mut it = Interpreter::new();
        numera_data::register(&mut it);
        let src = format!(
            "a = intmax(\"int64\") - [0 1; 2 3]; b = intmax(\"uint64\") - [0 1 2]; c = intmin(\"int64\") + [0 1]; d = int64([5 -7]);\n\
             A = a; B = b; C = c; D = d;\n\
             save(\"{path}\", \"a\", \"b\", \"c\", \"d\"{flag}); clear a b c d; load(\"{path}\");\n\
             ok = isequal(a, A) && isequal(b, B) && isequal(c, C) && isequal(d, D) && strcmp(class(b), \"uint64\") && isequal(size(a), [2 2]);\n\
             t = sprintf(\"%d \", a(1), b(1), c(1));"
        );
        it.eval(&src).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(it.get_var("ok").unwrap().as_scalar().unwrap(), 1.0, "{file}");
        let t = match it.get_var("t") {
            Some(numera_core::value::Value::Str(s) | numera_core::value::Value::Char(s)) => s.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(t, "9223372036854775807 18446744073709551615 -9223372036854775808 ", "{file}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
