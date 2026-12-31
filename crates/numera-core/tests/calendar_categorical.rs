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

// ---- round 14: concatenation, calendar-duration columns, between and caldiff

#[test]
fn categorical_concatenation() {
    // the categories of all the arrays, the first's first; text adds categories
    assert_eq!(run("c = [categorical([\"x\" \"y\"]) categorical([\"z\" \"x\"])]; disp(strjoin(string(categories(c))', \",\")); disp(size(c))"), "x,y,z\n   1   4\n");
    assert_eq!(run("c = [categorical([\"x\" \"y\"]); categorical([\"z\" \"x\"])]; disp(size(c)); disp(string(c(2, 1)))"), "   2   2\n\"z\"\n");
    assert_eq!(run("c = [categorical(\"x\") \"w\" \"\"]; disp(strjoin(string(categories(c))', \",\")); disp(isundefined(c))"), "x,w\n   0   0   1\n");
    assert_eq!(run("c = vertcat(categorical(\"a\"), categorical(\"b\")); disp(size(c)); c = cat(2, categorical(\"a\"), \"b\"); disp(size(c))"), "   2   1\n   1   2\n");
    assert_eq!(run("c = categorical([\"a\" \"b\"])'; disp(size(c))"), "   2   1\n");
    // ordinal: the same categories in the same order, text among them
    assert_eq!(run("o = categorical([\"lo\" \"hi\"], [\"lo\" \"hi\"], \"Ordinal\", true); p = [o \"lo\" o]; disp(isordinal(p)); disp(size(p))"), "1\n   1   5\n");
    assert!(err("o = categorical(\"lo\", [\"lo\" \"hi\"], \"Ordinal\", true); [o categorical(\"lo\")]").contains("ordinal and a non-ordinal"));
    assert!(err("o = categorical(\"lo\", [\"lo\" \"hi\"], \"Ordinal\", true); q = categorical(\"lo\", [\"hi\" \"lo\"], \"Ordinal\", true); [o q]").contains("same categories, in the same order"));
    assert!(err("o = categorical(\"lo\", [\"lo\" \"hi\"], \"Ordinal\", true); [o \"mid\"]").contains("\"mid\" is not a category"));
    assert!(err("[categorical(\"a\") 1]").contains("not a double"));
    // tables: text and categorical columns join; [A, B] keeps the categories
    assert_eq!(
        run("A = table(\"c\", categorical([\"x\"; \"y\"])); B = table(\"c\", [\"z\"; \"x\"]); C = [A; B]; disp(class(C.c)); disp(strjoin(string(categories(C.c))', \",\")); D = [B; A]; disp(strjoin(string(categories(D.c))', \",\"))"),
        "categorical\nx,y,z\nz,x,y\n"
    );
    assert_eq!(run("E = [table(\"n\", [1; 2]), table(\"k\", categorical([\"p\"; \"q\"]))]; disp(class(E.k))"), "categorical\n");
    assert!(err("o = table(\"c\", categorical([\"lo\"; \"hi\"], [\"lo\" \"hi\"], \"Ordinal\", true)); [o; table(\"c\", \"mid\")]").contains("ordinal categorical with other categories"));
}

#[test]
fn calendar_duration_concatenation_and_assignment() {
    assert_eq!(run("k = [calmonths(1) caldays(2); calyears(1) hours(3)]; disp(size(k)); disp(k(4))"), "   2   2\n03:00:00\n");
    assert_eq!(run("k = cat(1, calmonths(1), caldays(4)); disp(size(k))"), "   2   1\n");
    assert_eq!(run("k = calmonths(1:3); k(2) = caldays(5); k(5) = calweeks(1); disp(k)"), "    1mo   5d  3mo   0d   7d\n");
    assert!(run("disp(isequal([calmonths(1) caldays(1)], [calmonths(1) caldays(1)]))").starts_with('1'));
    assert!(err("[calmonths(1) 3]").contains("not a double"));
}

#[test]
fn between_and_caldiff() {
    assert_eq!(run("disp(between(datetime(2024, 1, 31), datetime(2024, 3, 1)))"), "1mo 1d\n");
    assert_eq!(run("disp(between(datetime(2024, 3, 1), datetime(2024, 1, 31)))"), "-1mo -1d\n");
    assert_eq!(run("a = datetime(2024, 1, 15, 8, 0, 0); b = datetime(2025, 3, 20, 6, 30, 0); d = between(a, b); disp(d); disp(a + d == b)"), "1y 2mo 4d 22:30:00\n1\n");
    assert_eq!(run("disp(between(datetime(2024, 1, 15), datetime(2024, 3, 20), \"days\"))"), "65d\n");
    assert_eq!(run("disp(between(datetime(2024, 1, 15), datetime(2026, 3, 20), \"quarters\"))"), "2y\n");
    // a DST change: one calendar day, 23 hours
    assert_eq!(
        run("z = datetime(2024, 3, 30, 12, 0, 0, \"TimeZone\", \"Europe/Amsterdam\"); disp(between(z, z + caldays(1)))"),
        "1d\n"
    );
    assert_eq!(run("t = datetime(2024, 1, 31) + calmonths(0:3); disp(caldiff(t))"), "       1mo  1mo 2d     1mo\n");
    assert_eq!(run("t = datetime(2024, 1, 31) + calmonths(0:3); disp(caldiff(t', \"days\"))"), "    29d\n    31d\n    30d\n");
    assert!(err("between(1, 2)").contains("needs datetimes"));
    assert!(err("between(datetime(2024, 1, 1), datetime(2024, 2, 1), \"fortnights\")").contains("unknown unit"));
}

#[test]
fn calendar_duration_columns() {
    let src = "T = table(\"start\", datetime(2024, [1; 3], 31), \"len\", [calmonths(1); calendarDuration(1, 0, 0, 2, 0, 0.5)]);";
    assert_eq!(run(&format!("{src} disp(class(T.len)); T.stop = T.start + T.len; disp(T.stop(1))")), "calendarDuration\n2024-02-29\n");
    assert!(run(&format!("{src} T")).contains("1y 02:00:00.5"));
    assert_eq!(run(&format!("{src} T.len(2) = calweeks(1); disp(T.len(2)); S = [T; T(1, :)]; disp(class(S.len)); disp(height(S))")), "7d\ncalendarDuration\n3\n");
    assert_eq!(run(&format!("{src} U = convertvars(T, \"len\", \"string\"); V = convertvars(U, \"len\", \"calendarDuration\"); disp(isequal(V.len, T.len))")), "1\n");
    assert!(err(&format!("{src} [T; table(\"start\", datetime(2024, 1, 1), \"len\", \"x\")]")).contains("calendar durations in one table"));
}

#[test]
fn convertvars_types() {
    let src = "T = table(\"size\", [\"M\"; \"S\"; \"M\"], \"n\", [1; 2; 3]);";
    assert_eq!(run(&format!("{src} U = convertvars(T, \"size\", \"categorical\"); disp(class(U.size)); disp(strjoin(string(categories(U.size))', \",\"))")), "categorical\nM,S\n");
    assert_eq!(run(&format!("{src} U = convertvars(T, 1, @(x) categorical(x, [\"S\" \"M\" \"L\"], \"Ordinal\", true)); disp(isordinal(U.size))")), "1\n");
    assert_eq!(run(&format!("{src} U = convertvars(T, [false true], \"string\"); disp(class(U.n))")), "string\n");
}

#[test]
fn split_and_time_of_calendar_durations() {
    let c = "c = calyears(2) + calmonths(2) + caldays(10) + hours(5.5);";
    assert_eq!(run(&format!("{c} [y, m, d, t] = split(c, [\"years\" \"months\" \"days\" \"time\"]); disp([y m d]); disp(t)")), "    2    2   10\n05:30:00\n");
    // the larger units take their whole parts first; months alone counts every month
    assert_eq!(run(&format!("{c} [q, m] = split(c, [\"quarters\" \"months\"]); disp([q m]); disp(split(c, \"months\"))")), "   8   2\n26\n");
    assert_eq!(run("[w, d] = split(caldays(17), [\"weeks\" \"days\"]); disp([w d])"), "   2   3\n");
    assert_eq!(run(&format!("{c} disp(time(c)); disp(time([caldays(1) + hours(2), calmonths(1)]))")), "05:30:00\n02:00:00    00:00:00\n");
    assert!(err("split(calmonths(1), \"fortnights\")").contains("fortnights"));
}

#[test]
fn sorting_categoricals_goes_by_category_order() {
    let c = r#"s = categorical(["M" "S" "" "L" "S"], ["S" "M" "L"], "Ordinal", true);"#;
    // undefined last, or first when descending; the indices come back too
    assert_eq!(run(&format!("{c} [b, i] = sort(s); disp(i); disp(isundefined(b))")), "   2   5   1   4   3\n   0   0   0   0   1\n");
    assert_eq!(run(&format!("{c} [b, i] = sort(s, \"descend\"); disp(i)")), "   3   4   1   2   5\n");
    assert_eq!(run(&format!("{c} T = table(\"s\", s', \"v\", (1:5)'); disp(sortrows(T, \"s\").v')")), "   2   5   1   4   3\n");
}
