//! Datetimes, durations and calendar durations through lazy tables and files: filtered,
//! grouped, summarized, joined and written without losing their type.

use numera_core::Interpreter;

fn interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_data::register(&mut it);
    it
}

fn run(it: &mut Interpreter, src: &str) -> String {
    let (out, err) = it.run(src);
    assert!(err.is_none(), "{src}\n{err:?}\n{out}");
    out
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("numera-times-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn path(d: &std::path::Path, file: &str) -> String {
    d.join(file).display().to_string().replace('\\', "/")
}

const T: &str = r#"T = table(["a"; "b"; "a"; "b"; "a"], datetime(2024, 1, 1) + days([0; 1; 2; 3; 40]), hours([1; 2.5; 3; 4; 5]), [calmonths(1); caldays(10); calyears(1); calweeks(2); calmonths(1)], (1:5)', "VariableNames", ["g" "when" "took" "term" "x"]);"#;

#[test]
fn calendar_durations_read_back_from_csv() {
    let d = temp_dir("csv");
    let f = path(&d, "t.csv");
    let mut it = interp();
    run(&mut it, T);
    run(&mut it, &format!("writetable(T, \"{f}\"); C = readtable(\"{f}\"); G = gather(lazytable(\"{f}\"));"));
    let out = run(&mut it, "disp(class(C.term)); disp(isequal(C.term, T.term)); disp(class(G.term)); disp(class(G.when)); disp(class(G.took))");
    assert_eq!(out, "calendarDuration\n1\ncalendarDuration\ndatetime\nduration\n");
    // text that only looks a little like them stays text
    let f2 = path(&d, "codes.csv");
    std::fs::write(d.join("codes.csv"), "code,n\n10d,1\nA7,2\n").unwrap();
    assert_eq!(run(&mut it, &format!("disp(class(readtable(\"{f2}\").code))")), "string\n");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn groupsummary_of_datetimes_and_durations() {
    let d = temp_dir("group");
    let mut it = interp();
    run(&mut it, T);
    for (what, src) in [("table", "T".to_string()), ("lazy table", format!("lazytable(\"{}\")", path(&d, "t.parquet")))] {
        run(&mut it, &format!("writetable(T, \"{}\"); S = {src};", path(&d, "t.parquet")));
        let sum = if what == "table" { "S2 = groupsummary(S, \"g\", \"max,range,mean\", \"when, took\");" } else { "S2 = gather(groupsummary(S, \"g\", \"max,range,mean\", \"when, took\"));" };
        run(&mut it, sum);
        let out = run(&mut it, "disp(class(S2.max_when)); disp(class(S2.range_when)); disp(class(S2.max_took)); disp(isequal(S2.max_when(1), datetime(2024, 2, 10))); disp(isequal(S2.range_took(2), hours(1.5))); disp(isequal(S2.mean_took(1), hours(3)))");
        assert_eq!(out, "datetime\nduration\nduration\n1\n1\n1\n", "{what}");
        // the sum of dates means nothing
        let bad = if what == "table" { "groupsummary(S, \"g\", \"sum\", \"when\")" } else { "gather(groupsummary(S, \"g\", \"sum\", \"when\"))" };
        let (_, err) = it.run(bad);
        assert!(err.as_ref().is_some_and(|e| e.to_string().contains("\"sum\" of column `when` is not defined")), "{what}: {err:?}");
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn lazy_tables_keep_time_columns() {
    let d = temp_dir("lazy");
    let (pq, xl) = (path(&d, "t.parquet"), path(&d, "out.xlsx"));
    let mut it = interp();
    run(&mut it, T);
    run(&mut it, &format!("writetable(T, \"{pq}\"); L = lazytable(\"{pq}\");"));
    // filter on a date and on a duration
    let out = run(&mut it, "disp(height(gather(L(L.when > datetime(2024, 1, 2), :)))); disp(height(gather(L(L.took >= hours(3), :))))");
    assert_eq!(out, "3\n3\n");
    // grouped by a date and by a calendar duration, the keys keep their type
    let out = run(&mut it, "A = gather(groupsummary(L, \"when\", \"sum\", \"x\")); B = gather(groupsummary(L, \"term\", \"sum\", \"x\")); disp(class(A.when)); disp(class(B.term)); disp(height(B))");
    assert_eq!(out, "datetime\ncalendarDuration\n4\n");
    // joined with a table in memory, and written to Excel
    let out = run(
        &mut it,
        &format!(
            "J = gather(innerjoin(L, table([\"a\"; \"b\"], [calmonths(2); caldays(3)], [datetime(2025, 1, 1); datetime(2026, 1, 1)], \"VariableNames\", [\"g\" \"extra\" \"due\"]))); disp(class(J.extra)); disp(class(J.due)); writetable(L(L.x > 1, :), \"{xl}\"); X = readtable(\"{xl}\"); disp(class(X.when)); disp(class(X.took)); disp(class(X.term)); disp(height(X))"
        ),
    );
    assert_eq!(out, "calendarDuration\ndatetime\ndatetime\nduration\ncalendarDuration\n4\n");
    let _ = std::fs::remove_dir_all(d);
}
