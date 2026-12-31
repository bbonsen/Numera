//! pascal, and MATLAB's table(id, g) form that names columns after the variables.

use numera_core::data::Column;
use numera_core::value::Value;
use numera_core::Interpreter;

fn eval(it: &mut Interpreter, src: &str) {
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

fn nums(it: &Interpreter, name: &str) -> Vec<f64> {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).to_matrix().unwrap().data.into_vec()
}

#[test]
fn pascal_matrices() {
    let mut it = Interpreter::new();
    // column-major
    eval(&mut it, "a = pascal(4); b = pascal(3, 1); c = pascal(3, 2); d = pascal(4, 2); e = pascal(0); f = pascal(1);");
    assert_eq!(nums(&it, "a"), vec![1., 1., 1., 1., 1., 2., 3., 4., 1., 3., 6., 10., 1., 4., 10., 20.]);
    assert_eq!(nums(&it, "b"), vec![1., 1., 1., 0., -1., -2., 0., 0., 1.]);
    assert_eq!(nums(&it, "c"), vec![1., -2., 1., 1., -1., 0., 1., 0., 0.]);
    assert_eq!(nums(&it, "d"), vec![-1., 3., -3., 1., -1., 2., -1., 0., -1., 1., 0., 0., -1., 0., 0., 0.]);
    assert!(nums(&it, "e").is_empty());
    assert_eq!(nums(&it, "f"), vec![1.0]);
    // pascal(n, 1) is its own inverse and pascal(n, 2) a cube root of the identity
    eval(&mut it, "L = pascal(7, 1); M = pascal(7, 2); i1 = isequal(L * L, eye(7)); i2 = isequal(M^3, eye(7)); ch = isequal(abs(chol(pascal(7))'), abs(L));");
    assert_eq!((nums(&it, "i1"), nums(&it, "i2"), nums(&it, "ch")), (vec![1.0], vec![1.0], vec![1.0]));
    assert!(it.eval("pascal(3, 4)").is_err());
    assert!(it.eval("pascal(-1)").is_err());
}

fn table_of(it: &Interpreter, name: &str) -> numera_core::data::Table {
    match it.get_var(name) {
        Some(Value::Table(t)) => (**t).clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn table_names_columns_after_variables() {
    let mut it = Interpreter::new();
    eval(&mut it, "id = [1; 2; 3]; g = [\"a\"; \"b\"; \"a\"]; T = table(id, g); U = table(id, id * 2); V = table(id, g, \"VariableNames\", {'k', 'grp'});");
    let t = table_of(&it, "T");
    assert_eq!(t.names, ["id", "g"]);
    assert_eq!(t.cols[1], Column::Str(vec!["a".into(), "b".into(), "a".into()]));
    assert_eq!(table_of(&it, "U").names, ["id", "Var2"]);
    assert_eq!(table_of(&it, "V").names, ["k", "grp"]);
    // one text is one value in this form; a cell of text is a text column
    eval(&mut it, "s = \"Oslo, Rome\"; n = 4; W = table(s, n); c = {'p'; 'q'; 'r'}; X = table(id, c);");
    assert_eq!(table_of(&it, "W").cols[0], Column::Str(vec!["Oslo, Rome".into()]));
    assert_eq!(table_of(&it, "X").cols[1], Column::Str(vec!["p".into(), "q".into(), "r".into()]));
    // Numera's name/value pairs are unchanged
    eval(&mut it, "Y = table(\"city\", \"Oslo,Rome\", \"t\", [3 18]);");
    let y = table_of(&it, "Y");
    assert_eq!(y.names, ["city", "t"]);
    assert_eq!(y.nrows(), 2);
    assert!(it.eval("table(id, [1; 2])").unwrap_err().message.contains("different lengths"));
    assert!(it.eval("table(id, g, \"VariableNames\", [\"a\"])").unwrap_err().message.contains("1 VariableNames for 2 columns"));
}
