//! varfun, rowfun, lag and outerjoin, and the timetable fixes of round 11: synchronize of
//! one table twice, removevars of the row times.

use numera_core::interp::Interpreter;

fn run(src: &str) -> String {
    let mut it = Interpreter::new();
    let (out, err) = it.run(src);
    assert!(err.is_none(), "{src}: {err:?}\n{out}");
    out
}

fn err(src: &str) -> String {
    let mut it = Interpreter::new();
    let e = it.run(src).1.expect("an error");
    format!("{} | {}", e.message, e.hint.unwrap_or_default())
}

const T: &str = "T = table(\"g\", [\"a\"; \"b\"; \"a\"; \"b\"], \"x\", [1; 2; 3; 4] * unit(\"m\"), \"y\", [10; 20; 30; 40]);";

#[test]
fn varfun_of_each_variable() {
    // named after the function; units stay
    assert_eq!(run(&format!("{T} V = varfun(@mean, T, \"InputVariables\", [\"x\" \"y\"]); disp(colnames(V)); disp(V.mean_x)")), "mean_x, mean_y\n2.5000 m\n");
    // an anonymous function is Fun; a value per row gives as many rows
    assert_eq!(run(&format!("{T} V = varfun(@(v) v * 2, T, \"InputVariables\", \"y\"); disp(colnames(V)); disp(V.Fun_y')")), "Fun_y\n   20   40   60   80\n");
    // groups, with GroupCount
    assert_eq!(run(&format!("{T} G = varfun(@max, T, \"GroupingVariables\", \"g\"); disp(colnames(G)); disp(G.max_y')")), "g, GroupCount, max_x, max_y\n   30   40\n");
    // uniform: an array
    assert_eq!(run(&format!("{T} disp(varfun(@sum, T, \"InputVariables\", [\"x\" \"y\"], \"OutputFormat\", \"uniform\"))")), "    10   100\n");
    assert_eq!(run(&format!("{T} disp(varfun(@sum, T, \"InputVariables\", \"y\", \"GroupingVariables\", \"g\", \"OutputFormat\", \"uniform\")')")), "   40   60\n");
    // a timetable stays one when there is a value per row
    assert_eq!(run("x = (1:3)'; TT = timetable(x, \"TimeStep\", seconds(1)); disp(class(varfun(@cumsum, TT))); disp(class(varfun(@sum, TT)))"), "timetable\ntable\n");
    assert!(err(&format!("{T} varfun(@(v) [v; v], T, \"InputVariables\", \"y\", \"GroupingVariables\", \"g\")")).contains("one value per group"));
}

#[test]
fn rowfun_of_each_row() {
    assert_eq!(run(&format!("{T} R = rowfun(@(x, y) double(x) + y, T, \"InputVariables\", [\"x\" \"y\"], \"OutputVariableNames\", \"s\"); disp(R.s')")), "   11   22   33   44\n");
    // a row's quantity keeps its unit
    assert_eq!(run(&format!("{T} R = rowfun(@(x) x * 2, T, \"InputVariables\", \"x\"); disp(R.Var1(1))")), "2 m\n");
    // groups get the group's columns; several outputs
    assert_eq!(run(&format!("{T} R = rowfun(@(y) deal(min(y), max(y)), T, \"InputVariables\", \"y\", \"GroupingVariables\", \"g\", \"OutputVariableNames\", [\"lo\" \"hi\"]); disp(colnames(R)); disp([R.lo R.hi])")), "g, GroupCount, lo, hi\n   10   30\n   20   40\n");
    // one row vector instead of separate inputs; uniform output
    assert_eq!(run(&format!("{T} disp(rowfun(@(v) sum(v), T, \"InputVariables\", [\"y\" \"y\"], \"SeparateInputs\", false, \"OutputFormat\", \"uniform\")')")), "   20   40   60   80\n");
    // text arguments are strings; a timetable keeps its row times
    assert_eq!(run(&format!("{T} R = rowfun(@(g) upper(g), T, \"InputVariables\", \"g\"); disp(R.Var1')")), "\"A\"    \"B\"    \"A\"    \"B\"\n");
    assert_eq!(run("x = (1:3)'; TT = timetable(x, \"TimeStep\", seconds(1)); R = rowfun(@(x) x^2, TT); disp(class(R)); disp(R.Var1')"), "timetable\n   1   4   9\n");
    assert!(err(&format!("{T} rowfun(@(y) y, T, \"InputVariables\", \"y\", \"NumOutputs\", 2)")).contains("outputs"));
}

#[test]
fn lag_shifts_in_time() {
    let tt = "x = (1:4)'; s = [\"a\"; \"b\"; \"c\"; \"d\"]; TT = timetable(x, s, \"TimeStep\", hours(1));";
    assert_eq!(run(&format!("{tt} L = lag(TT); disp(L.x'); disp(L.s')")), "   NaN     1     2     3\n\"\"    \"a\"    \"b\"    \"c\"\n");
    assert_eq!(run(&format!("{tt} disp(lag(TT, -2).x')")), "     3     4   NaN   NaN\n");
    assert_eq!(run(&format!("{tt} disp(lag(TT, hours(2)).x')")), "   NaN   NaN     1     2\n");
    assert!(err(&format!("{tt} lag(TT, minutes(30))")).contains("not a whole number of time steps"));
    assert!(err("x = [1; 2; 3]; TT = timetable(x, \"RowTimes\", seconds([0; 1; 3])); lag(TT)").contains("regular timetable"));
    assert!(err("lag(table(\"x\", 1))").contains("needs a timetable"));
}

#[test]
fn outerjoin_keeps_unmatched_rows() {
    let ab = "A = table(\"id\", [1; 2; 3], \"a\", [10; 20; 30]); B = table(\"id\", [2; 3; 4], \"b\", [\"p\"; \"q\"; \"r\"]);";
    // the keys of both, named after the tables; sorted by key
    assert_eq!(run(&format!("{ab} J = outerjoin(A, B); disp(colnames(J)); disp([J.id_A J.id_B]); disp(J.b')")), "id_A, a, id_B, b\n     1   NaN\n     2     2\n     3     3\n   NaN     4\n\"\"    \"p\"    \"q\"    \"r\"\n");
    assert_eq!(run(&format!("{ab} J = outerjoin(A, B, \"MergeKeys\", true); disp(colnames(J)); disp(J.id')")), "id, a, b\n   1   2   3   4\n");
    assert_eq!(run(&format!("{ab} disp(height(outerjoin(A, B, \"Type\", \"left\"))); disp(outerjoin(A, B, \"Type\", \"right\", \"MergeKeys\", true).id')")), "3\n   2   3   4\n");
    // keys in other units are matched in A's
    assert_eq!(run("A = table(\"d\", [1; 2] * unit(\"m\"), \"a\", [1; 2]); B = table(\"d\", [200; 300] * unit(\"cm\"), \"b\", [5; 6]); J = outerjoin(A, B, \"MergeKeys\", true); disp(J.d'); disp(J.b')"), "   1   2   3  (m)\n   NaN     5     6\n");
    assert!(err("A = table(\"x\", 1); B = table(\"y\", 2); outerjoin(A, B)").contains("share no column"));
}

#[test]
fn synchronize_twice_and_removevars_of_row_times() {
    let tt = "x = (1:3)'; TT = timetable(x, \"TimeStep\", seconds(1));";
    assert_eq!(run(&format!("{tt} S = synchronize(TT, TT); disp(colnames(S))")), "Time, x_1, x_2\n");
    assert!(err(&format!("{tt} removevars(TT, \"Time\")")).contains("cannot remove the row times"));
    assert_eq!(run(&format!("{tt} TT.y = x; disp(colnames(removevars(TT, \"y\")))")), "Time, x\n");
}
