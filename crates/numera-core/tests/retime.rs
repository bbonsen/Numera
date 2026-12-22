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
    assert_eq!(run(&format!("{T} {at} R = retime(T(:, [\"t\" \"P\"]), nt, \"linear\"); disp(R.P')")), "     1     2     4   NaN  (kW)\n");
    assert_eq!(run(&format!("{T} {at} R = retime(T, nt, \"previous\"); disp(R.P'); disp(R.tag')")), "   1   1   3   7  (kW)\n\"a\"    \"a\"    \"b\"    \"d\"\n");
    assert_eq!(run(&format!("{T} {at} R = retime(T, nt, \"nearest\"); disp(R.P')")), "   1   1   3   7  (kW)\n", "a tie takes the earlier reading");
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
        run(&format!("{ab} S = synchronize(A, B); disp(colnames(S)); disp(S.T_1'); disp(unitof(S.p))")),
        "t, T_1, T_2, p\n    20   NaN    22  (°C)\nbar\n"
    );
    assert_eq!(run(&format!("{ab} S = synchronize(A, B, \"union\", \"linear\"); disp(S.T_1')")), "   20   21   22  (°C)\n");
    assert_eq!(run(&format!("{ab} S = synchronize(A, B, \"intersection\"); disp(height(S)); disp(S.p)")), "1\n1.1000 bar\n");
    assert_eq!(run(&format!("{ab} S = synchronize(A, B, \"first\", \"previous\"); disp(S.T_2')")), "   NaN     7  (°C)\n");
    assert_eq!(run(&format!("{ab} S = synchronize(A, B, \"hourly\", \"mean\"); disp(height(S))")), "3\n");
    assert!(err("A = table(\"t\", seconds(1), \"x\", 1); B = table(\"t\", datetime(2024, 1, 1), \"y\", 1); synchronize(A, B)").contains("durations and the other's datetimes"));
}
