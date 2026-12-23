//! retime and synchronize on tables with a time column, keeping units.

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

/// Readings at 00:10, 00:40, 01:20 and 02:50.
const T: &str = "T = table(\"t\", datetime(2024, 1, 1, 0, [10; 40; 80; 170], 0), \"P\", [1; 3; 5; 7] * unit(\"kW\"), \"tag\", [\"a\"; \"b\"; \"c\"; \"d\"]);";

#[test]
fn retime_to_a_regular_step() {
    // hourly means: 00:00 has 1 and 3, 01:00 has 5, 02:00 has 7
    assert_eq!(
        run(&format!("{T} R = retime(T(:, [\"t\" \"P\"]), \"hourly\", \"mean\"); disp(R.P'); disp(unitof(R.P)); disp(R.t(2))")),
        "   2   5   7  (kW)\nkW\n2024-01-01 01:00\n"
    );
    assert_eq!(run(&format!("{T} R = retime(T, \"hourly\", \"count\"); disp(R.P'); disp(class(R.P))")), "   2   1   1\ndouble\n");
    assert_eq!(run(&format!("{T} R = retime(T, \"hourly\", \"lastvalue\"); disp(R.tag')")), "\"b\"    \"c\"    \"d\"\n");
    assert_eq!(run(&format!("{T} R = retime(T(:, [\"t\" \"P\"]), \"regular\", \"sum\", \"TimeStep\", minutes(90)); disp(R.P')")), "   9   7  (kW)\n");
    assert!(err(&format!("{T} retime(T, \"hourly\", \"mean\", \"TimeStep\", 5)")).contains("positive duration"));
    assert!(err(&format!("{T} retime(T, \"regular\", \"mean\")")).contains("needs a \"TimeStep\""));
    assert!(err(&format!("{T} retime(T, \"hourly\", \"mean\", \"Tag\", 1)")).contains("unknown option"));
    assert!(err(&format!("{T} retime(T, \"fortnightly\")")).contains("unknown new times"));
    assert!(err("T = table(\"a\", 1); retime(T, \"hourly\")").contains("datetime or duration column"));
    assert!(err(&format!("{T} retime(T, \"hourly\", \"mean\")")).contains("column `tag` holds text values"));
}

#[test]
fn retime_to_given_times() {
    let at = "nt = datetime(2024, 1, 1, 0, [10; 25; 60; 200], 0);";
    // linear: between readings, missing outside them; the unit stays
    assert_eq!(run(&format!("{T} {at} R = retime(T(:, [\"t\" \"P\"]), nt, \"linear\"); disp(R.P')")), "        1        2        4   7.6667  (kW)\n", "linear extrapolates, as MATLAB's EndValues \"extrap\"");
    assert_eq!(run(&format!("{T} {at} R = retime(T(:, [\"t\" \"P\"]), nt, \"linear\", \"EndValues\", NaN); disp(R.P')")), "     1     2     4   NaN  (kW)\n");
    assert_eq!(run(&format!("{T} {at} R = retime(T, nt, \"previous\"); disp(R.P'); disp(R.tag')")), "   1   1   3   7  (kW)\n\"a\"    \"a\"    \"b\"    \"d\"\n");
    assert_eq!(run(&format!("{T} {at} R = retime(T, nt, \"nearest\"); disp(R.P')")), "   1   3   5   7  (kW)\n", "a tie takes the later reading");
    assert_eq!(run(&format!("{T} {at} R = retime(T, nt, \"next\"); disp(R.P')")), "     1     3     5   NaN  (kW)\n");
    assert_eq!(run(&format!("{T} {at} R = retime(T, nt); disp(R.P')")), "     1   NaN   NaN   NaN  (kW)\n");
    assert_eq!(run(&format!("{T} {at} R = retime(T, nt, \"fillwithconstant\", \"Constant\", 0); disp(R.P'); disp(R.tag')")), "   1   0   0   0  (kW)\n\"a\"    \"\"    \"\"    \"\"\n");
    assert_eq!(run(&format!("{T} {at} R = retime(T, nt, \"fillwithconstant\", \"Constant\", 500 * unit(\"W\")); disp(R.P')")), "        1   0.5000   0.5000   0.5000  (kW)\n");
    assert!(err(&format!("{T} {at} retime(T, nt, \"fillwithconstant\", \"Constant\", 5 * unit(\"s\"))")).contains("cannot convert"));
    assert!(err(&format!("{T} {at} retime(T, nt, \"linear\")")).contains("column `tag` holds text, which cannot be interpolated"));
    // durations as row times, and the time column by name
    assert_eq!(
        run("T = table(\"x\", [1; 2], \"el\", seconds([0; 10])); R = retime(T, seconds([0; 5; 10]), \"linear\", \"TimeVariable\", \"el\"); disp(R.x')"),
        "        1   1.5000        2\n"
    );
}

#[test]
fn synchronize_two_tables() {
    let ab = "A = table(\"t\", datetime(2024, 1, 1, [0; 2], 0, 0), \"T\", [20; 22] * unit(\"°C\")); B = table(\"t\", datetime(2024, 1, 1, [1; 2], 0, 0), \"T\", [5; 7] * unit(\"°C\"), \"p\", [1; 1.1] * unit(\"bar\"));";
    assert_eq!(
        run(&format!("{ab} S = synchronize(A, B); disp(colnames(S)); disp(S.T_A'); disp(unitof(S.p))")),
        "t, T_A, T_B, p\n    20   NaN    22  (°C)\nbar\n"
    );
    assert_eq!(run(&format!("{ab} S = synchronize(A, B, \"union\", \"linear\"); disp(S.T_A')")), "   20   21   22  (°C)\n");
    assert_eq!(run(&format!("{ab} S = synchronize(A, B, \"intersection\"); disp(height(S)); disp(S.p)")), "1\n1.1000 bar\n");
    assert_eq!(run(&format!("{ab} S = synchronize(A, B, \"first\", \"previous\"); disp(S.T_B')")), "   NaN     7  (°C)\n");
    assert_eq!(run(&format!("{ab} S = synchronize(A, B, \"hourly\", \"mean\"); disp(height(S))")), "3\n");
    assert!(err("A = table(\"t\", seconds(1), \"x\", 1); B = table(\"t\", datetime(2024, 1, 1), \"y\", 1); synchronize(A, B)").contains("durations and another's datetimes"));
}

#[test]
fn missing_values_duplicates_and_end_values() {
    // NaN readings are skipped by the named methods
    let t = "T = table(\"t\", hours([0; 1; 2; 3]), \"x\", [1; NaN; 3; NaN] * unit(\"m\"));";
    assert_eq!(run(&format!("{t} R = retime(T, hours([1; 3]), \"previous\"); disp(R.x')")), "   1   3  (m)\n");
    assert_eq!(run(&format!("{t} R = retime(T, hours([1; 3]), \"linear\"); disp(R.x')")), "   2   4  (m)\n");
    assert_eq!(run(&format!("{t} R = retime(T, hours([1; 3])); disp(R.x')")), "   NaN   NaN  (m)\n", "the fill methods take the row as it is");
    assert_eq!(run(&format!("{t} R = retime(T, \"regular\", \"count\", \"TimeStep\", hours(2)); disp(R.x')")), "   1   1\n");
    assert_eq!(run(&format!("{t} R = retime(T, \"regular\", \"lastvalue\", \"TimeStep\", hours(2)); disp(R.x')")), "   1   3  (m)\n");
    assert_eq!(run(&format!("{t} R = retime(T, \"regular\", \"sum\", \"SampleRate\", 1/7200); disp(R.x')")), "   1   3  (m)\n");
    // an empty bin: sum 0, mean NaN, count 0
    let g = "T = table(\"t\", hours([0; 2]), \"x\", [4; 6]);";
    assert_eq!(run(&format!("{g} R = retime(T, \"hourly\", \"sum\"); disp(R.x')")), "   4   0   6\n");
    assert_eq!(run(&format!("{g} R = retime(T, \"hourly\", \"mean\"); disp(R.x')")), "     4   NaN     6\n");
    // duplicate times: previous takes the last, next and the fill the first; linear refuses
    let d = "T = table(\"t\", hours([0; 1; 1; 2]), \"x\", [1; 2; 3; 4]);";
    assert_eq!(run(&format!("{d} R = retime(T, hours(1), \"previous\"); disp(R.x)")), "3\n");
    assert_eq!(run(&format!("{d} R = retime(T, hours(1), \"next\"); disp(R.x)")), "2\n");
    assert_eq!(run(&format!("{d} R = retime(T, hours(1)); disp(R.x)")), "2\n");
    assert!(err(&format!("{d} retime(T, hours(1.5), \"linear\")")).contains("needs unique row times"));
    // EndValues fills outside the data's time range, for any non-fill method
    assert_eq!(run(&format!("{g} R = retime(T, hours([-1; 1; 3]), \"previous\", \"EndValues\", 0); disp(R.x')")), "   0   4   0\n");
    assert_eq!(run(&format!("{g} R = retime(T, hours([-1; 1; 3]), \"nearest\"); disp(R.x')")), "   4   6   6\n");
    assert!(err(&format!("{g} retime(T, hours([2; 1]))")).contains("sorted and unique"));
}

#[test]
fn bins_methods_and_steps() {
    // a step for an aggregation ends with the step that holds the last time; for any other
    // method with the first step at or after it (MATLAB's 10:59:34 gives 11:00)
    assert_eq!(run(&format!("{T} R = retime(T, \"hourly\", \"previous\"); disp(height(R)); disp(R.t(end))")), "4\n2024-01-01 03:00\n");
    assert_eq!(run(&format!("{T} R = retime(T(:, [\"t\" \"P\"]), \"hourly\", \"max\"); disp(height(R))")), "3\n");
    // the last bin holds both edges; with "right" each new time closes its bin
    let e = "T = table(\"t\", hours([0; 1; 2]), \"x\", [1; 2; 4]);";
    assert_eq!(run(&format!("{e} R = retime(T, hours([0; 1]), \"sum\"); disp(R.x')")), "   1   6\n");
    assert_eq!(run(&format!("{e} R = retime(T, hours([1; 2]), \"sum\", \"IncludedEdge\", \"right\"); disp(R.x')")), "   3   4\n");
    // more methods, a function handle with units
    let m = "T = table(\"t\", minutes([0; 10; 20; 70]), \"x\", [2; 2; 5; 3] * unit(\"kW\"));";
    assert_eq!(run(&format!("{m} R = retime(T, \"hourly\", \"mode\"); disp(R.x')")), "   2   3  (kW)\n");
    assert_eq!(run(&format!("{m} R = retime(T, \"hourly\", \"prod\"); disp(R.x'); disp(class(R.x))")), "   20    3\ndouble\n");
    assert_eq!(run(&format!("{m} R = retime(T, \"hourly\", @(v) max(v) - min(v)); disp(R.x')")), "   3   0  (kW)\n");
    assert_eq!(run(&format!("{m} R = retime(T, minutes([0; 30]), \"pchip\"); disp(R.x(1))")), "2 kW\n");
    // a time column of values: min and max work, sum of datetimes does not
    let w = "T = table(\"t\", hours([0; 1]), \"seen\", datetime(2024, 1, [5; 3]));";
    assert_eq!(run(&format!("{w} R = retime(T, \"daily\", \"min\"); disp(R.seen)")), "2024-01-03\n");
    assert!(err(&format!("{w} retime(T, \"daily\", \"sum\")")).contains("cannot combine"));
}

#[test]
fn synchronize_bases_and_zones() {
    let abc = "A = table(\"t\", hours([0; 1; 2; 3]), \"a\", [1; 2; 3; 4]); B = table(\"t\", hours([1; 2; 5]), \"b\", [5; 6; 7]); C = table(\"t\", hours([2; 3]), \"c\", [8; 9]);";
    assert_eq!(run(&format!("{abc} S = synchronize(A, B, \"commonrange\"); disp(hours(S.t'))")), "   1   2   3\n");
    assert_eq!(run(&format!("{abc} S = synchronize(A, B, C, \"intersection\"); disp(colnames(S)); disp(hours(S.t'))")), "t, a, b, c\n2\n");
    assert_eq!(run(&format!("{abc} S = synchronize(A, B, \"linear\"); disp(S.b')")), "        4        5        6   6.3333        7\n", "union 0, 1, 2, 3, 5 h; extrapolated at 0");
    // zoned datetimes are compared as instants and shown in the first table's zone
    let z = "A = table(\"t\", datetime(2024, 1, 1, 1, 0, 0, \"TimeZone\", \"Europe/Amsterdam\"), \"a\", 1); B = table(\"t\", datetime(2024, 1, 1, 0, 0, 0, \"TimeZone\", \"UTC\"), \"b\", 2);";
    assert_eq!(run(&format!("{z} S = synchronize(A, B); disp(height(S)); disp(S.t); disp(S.t.TimeZone); disp(S.b)")), "1\n2024-01-01 01:00 CET\nEurope/Amsterdam\n2\n");
    assert!(err("A = table(\"t\", datetime(2024, 1, 1, \"TimeZone\", \"UTC\"), \"a\", 1); B = table(\"t\", datetime(2024, 1, 1), \"b\", 2); synchronize(A, B)").contains("with and without a time zone"));
    // a table keeps a column's zone; retime days follow the zone's clock
    let d = "T = table(\"t\", datetime(2024, 3, 30, 12, 0, 0, \"TimeZone\", \"Europe/Amsterdam\") + hours([0; 24]), \"x\", [1; 2]);";
    assert_eq!(run(&format!("{d} disp(T.t.TimeZone); R = retime(T, \"daily\", \"sum\"); disp(R.t'); disp(R.x')")), "Europe/Amsterdam\n2024-03-30 CET    2024-03-31 CET\n   1   2\n");
}
