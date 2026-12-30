//! Round 12: calendar durations, calendar steps in retime and lag, join keys and variables,
//! rowfun with several rows per group, and categorical arrays.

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

#[test]
fn calendar_durations() {
    // the end of the month, leap years, the same day each month
    assert_eq!(run("disp(datetime(2024, 1, 31) + calmonths(1))"), "2024-02-29\n");
    assert_eq!(run("disp(datetime(2024, 2, 29) + calyears(1))"), "2025-02-28\n");
    assert_eq!(run("disp(datetime(2024, 3, 31) - calmonths(1))"), "2024-02-29\n");
    assert_eq!(run("t = datetime(2024, 1, 15) + calmonths(0:2); disp(t)"), "2024-01-15    2024-02-15    2024-03-15\n");
    // caldays keeps the clock time across a DST change; days is 24 hours
    assert_eq!(
        run("d = datetime(2024, 3, 30, 12, 0, 0, \"TimeZone\", \"Europe/Amsterdam\"); disp(hour(d + caldays(1))); disp(hour(d + days(1)))"),
        "12\n13\n"
    );
    assert_eq!(run("c = calendarDuration(1, 2, 3)"), "c = 1y 2mo 3d\n");
    assert_eq!(run("c = calendarDuration(0, 0, 1, hours(6)) + calmonths(14)"), "c = 1y 2mo 1d 06:00:00\n");
    assert_eq!(run("c = -calweeks(2)"), "c = -14d\n");
    assert_eq!(run("c = 3 * calmonths(2)"), "c = 6mo\n");
    assert_eq!(run("disp(calmonths(calendarDuration(1, 2, 3))); disp(caldays(calweeks(2)))"), "14\n14\n");
    assert_eq!(run("x = calmonths(1:3); disp(size(x)); y = x(2)"), "   1   3\ny = 2mo\n");
    assert_eq!(run("disp(class(caldays(1))); disp(iscalendarduration(calmonths(1))); disp(calmonths(2) == calmonths(2))"), "calendarDuration\n1\n1\n");
    assert!(err("calmonths(1.5)").contains("whole numbers"));
    assert!(err("calmonths(1) < calmonths(2)").contains("not defined for calendar durations"));
}

#[test]
fn calendar_steps_in_retime_and_lag() {
    let tt = "t = datetime(2024, 1, 10) + days([0 20 45 70 100])'; x = (1:5)'; TT = timetable(t, x);";
    assert_eq!(run(&format!("{tt} M = retime(TT, \"regular\", \"sum\", \"TimeStep\", calmonths(1)); disp(M.x'); disp(M.t(2))")), "   3   3   4   5\n2024-02-10\n");
    let monthly = "t = datetime(2024, 1, 31) + calmonths(0:3)'; y = [1; 2; 3; 4]; T = timetable(t, y);";
    assert_eq!(run(&format!("{monthly} [a, b] = isregular(T); disp(a); [c, d] = isregular(T, \"months\"); disp(c); disp(d)")), "0\n1\n1mo\n");
    assert_eq!(run(&format!("{monthly} disp(lag(T).y'); disp(lag(T, calmonths(2)).y')")), "   NaN     1     2     3\n   NaN   NaN     1     2\n");
    assert!(err(&format!("{monthly} lag(T, caldays(1))")).contains("does not match"));
    assert!(err(&format!("{monthly} lag(T, hours(1))")).contains("calendar"));
    // daily on the clock across a DST change
    let daily = "z = datetime(2024, 3, 29, 12, 0, 0, \"TimeZone\", \"Europe/Amsterdam\") + caldays(0:3)'; v = [1; 2; 3; 4]; T = timetable(z, v);";
    assert_eq!(run(&format!("{daily} disp(isregular(T, \"days\")); disp(lag(T, caldays(1)).v')")), "1\n   NaN     1     2     3\n");
    assert_eq!(run(&format!("{daily} R = retime(T, \"regular\", \"previous\", \"TimeStep\", caldays(2)); disp(R.v'); disp(hour(R.z(2)))")), "   1   3   4\n12\n");
    assert!(err("x = [1; 2]; T = timetable(x, \"TimeStep\", hours(1)); retime(T, \"regular\", \"mean\", \"TimeStep\", calmonths(1))").contains("datetime row times"));
}

#[test]
fn join_keys_and_variables() {
    let ab = "A = table(\"id\", [1; 2; 3], \"a\", [10; 20; 30], \"c\", [\"x\"; \"y\"; \"z\"]); B = table(\"ID\", [2; 3; 4], \"b\", [\"p\"; \"q\"; \"r\"], \"w\", [7; 8; 9]);";
    assert_eq!(run(&format!("{ab} J = innerjoin(A, B, \"LeftKeys\", \"id\", \"RightKeys\", \"ID\"); disp(colnames(J)); disp(J.w')")), "id, a, c, b, w\n   7   8\n");
    assert_eq!(run(&format!("{ab} J = innerjoin(A, B, \"LeftKeys\", 1, \"RightKeys\", 1, \"LeftVariables\", [\"id\" \"a\"], \"RightVariables\", \"w\"); disp(colnames(J))")), "id, a, w\n");
    assert_eq!(run(&format!("{ab} J = join(A, B, \"LeftKeys\", \"id\", \"RightKeys\", \"ID\", \"RightVariables\", \"b\"); disp(colnames(J)); disp(height(J))")), "id, a, c, b\n3\n");
    // outerjoin keeps both key names when they differ
    assert_eq!(run(&format!("{ab} J = outerjoin(A, B, \"LeftKeys\", \"id\", \"RightKeys\", \"ID\"); disp(colnames(J)); disp(J.ID')")), "id, a, c, ID, b, w\n   NaN     2     3     4\n");
    assert_eq!(run(&format!("{ab} J = outerjoin(A, B, \"LeftKeys\", \"id\", \"RightKeys\", \"ID\", \"MergeKeys\", true, \"LeftVariables\", \"a\", \"RightVariables\", \"w\"); disp(colnames(J)); disp(J.id')")), "id, a, w\n   1   2   3   4\n");
    assert!(err(&format!("{ab} innerjoin(A, B, \"LeftKeys\", \"id\")")).contains("go together"));
    assert!(err(&format!("{ab} innerjoin(A, B, \"LeftKeys\", \"id\", \"RightKeys\", \"ID\", \"RightVariables\", \"ID\")")).contains("once, from A"));
    // the old forms still work
    assert_eq!(run("A = table(\"k\", [1; 2], \"a\", [5; 6]); B = table(\"k\", [2; 1], \"b\", [7; 8]); disp(innerjoin(A, B, \"k\").b')"), "   8   7\n");
}

#[test]
fn rowfun_rows_per_group() {
    let g = "G = table(\"g\", [\"x\"; \"y\"; \"x\"; \"x\"; \"y\"], \"v\", [4; 5; 1; 3; 2]);";
    assert_eq!(run(&format!("{g} R = rowfun(@(v) sort(v), G, \"InputVariables\", \"v\", \"GroupingVariables\", \"g\", \"OutputVariableNames\", \"s\"); disp(R.g'); disp(R.GroupCount'); disp(R.s')")), "\"x\"    \"x\"    \"x\"    \"y\"    \"y\"\n   3   3   3   2   2\n   1   3   4   2   5\n");
    assert!(err(&format!("{g} rowfun(@(v) deal(min(v), [1; 2]), G, \"InputVariables\", \"v\", \"GroupingVariables\", \"g\", \"NumOutputs\", 2)")).contains("as many rows"));
}

#[test]
fn categorical_arrays() {
    let c = "c = categorical([\"red\" \"blue\" \"red\" \"green\" \"\"]);";
    assert_eq!(run(&format!("{c} disp(class(c)); disp(size(c)); disp(countcats(c)); disp(isundefined(c))")), "categorical\n   1   5\n   1   1   2\n   0   0   0   0   1\n");
    assert_eq!(run(&format!("{c} k = categories(c); disp(numel(k)); disp(k{{1}})")), "3\nblue\n");
    assert_eq!(run(&format!("{c} disp(c == \"red\"); x = c(2)")), "   1   0   1   0   0\nx = blue\n");
    assert_eq!(run(&format!("{c} disp(string(c))")), "\"red\"    \"blue\"    \"red\"    \"green\"    <missing>\n");
    assert_eq!(run(&format!("{c} disp(double(c))")), "     3     1     3     2   NaN\n");
    assert_eq!(run(&format!("{c} r = renamecats(c, [\"b\" \"g\" \"r\"]); x = r(1)")), "x = r\n");
    assert_eq!(run(&format!("{c} m = mergecats(c, [\"red\" \"green\"], \"warm\"); disp(countcats(m))")), "   1   3\n");
    assert_eq!(run(&format!("{c} d = removecats(addcats(c, \"pink\")); disp(numel(categories(d)))")), "3\n");
    assert_eq!(run(&format!("{c} u = unique(c); disp(size(u)); disp(ismember(c, [\"red\" \"blue\"]))")), "   1   3\n   1   1   1   0   0\n");
    // ordinal: order comparisons
    let s = "s = categorical([\"M\"; \"S\"; \"L\"; \"M\"], [\"S\" \"M\" \"L\"], \"Ordinal\", true);";
    assert_eq!(run(&format!("{s} disp((s > \"S\")'); disp(isordinal(s))")), "   1   0   1   1\n1\n");
    assert!(err(&format!("{c} c < \"red\"")).contains("only ordinal"));
    assert!(err(&format!("{s} s > \"XL\"")).contains("not one of the categories"));
    // numbers as categories
    assert_eq!(run("n = categorical([3 1 2 3]); k = categories(n); disp(k{1}); disp(countcats(n))"), "1\n   1   1   2\n");
    // table columns stay categorical; groups come in category order
    let t = format!("{s} T = table(\"size\", s, \"n\", [1; 2; 3; 4]);");
    assert_eq!(run(&format!("{t} disp(class(T.size)); G = groupsummary(T, \"size\", \"sum\", \"n\"); disp(G.sum_n'); disp(class(G.size))")), "categorical\n   2   5   3\ncategorical\n");
    assert_eq!(run(&format!("{t} T.size(2) == \"S\"")), "ans = 1\n");
    // assigning values; text that is not a category is an error
    assert_eq!(run(&format!("{c} c(5) = \"blue\"; c(6) = \"red\"; disp(countcats(c)); disp(size(c))")), "   2   1   3\n   1   6\n");
    assert!(err(&format!("{c} c(1) = \"pink\"")).contains("addcats"));
    assert_eq!(run("T = table(\"k\", categorical([\"a\"; \"b\"])); U = table(\"k\", categorical([\"c\"; \"a\"])); V = [T; U]; disp(numel(categories(V.k)))"), "3\n");
}
