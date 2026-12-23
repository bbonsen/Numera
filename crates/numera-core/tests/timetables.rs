//! Timetables: tables whose first column holds the row times. Constructors, indexing by
//! variable and by time, properties, and the table functions that keep them timetables.
//! Also: properties through joins and summaries.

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

const TT: &str = "Time = datetime(2024, 3, 1) + hours(0:5)'; temp = [3; 4; 6; 7; 5; 4] * unit(\"°C\"); wind = [2; 3; 3; 4; 5; 5]; TT = timetable(Time, temp, wind);";

#[test]
fn constructors() {
    // the row times are named after their variable; width and size leave them out
    assert_eq!(run(&format!("{TT} disp(class(TT)); disp(size(TT)); disp(width(TT)); disp(colnames(TT))")), "timetable\n   6   2\n2\nTime, temp, wind\n");
    assert_eq!(run(&format!("{TT} disp([istimetable(TT) istable(TT) istabular(TT)])")), "   1   0   1\n");
    // RowTimes: named Time
    assert_eq!(run("x = [1; 2]; T = timetable(x, \"RowTimes\", seconds([0; 5])); disp(colnames(T))"), "Time, x\n");
    // regular times: TimeStep with StartTime, SampleRate
    assert_eq!(run("T = timetable([1; 2; 3], \"TimeStep\", minutes(15), \"StartTime\", datetime(2024, 1, 1), \"VariableNames\", \"x\"); disp(T.Time(3))"), "2024-01-01 00:30\n");
    assert_eq!(run("x = [1; 2; 3]; T = timetable(x, \"SampleRate\", 4); disp(seconds(T.Time)')"), "        0   0.2500   0.5000\n");
    // table2timetable and back
    assert_eq!(run("T = table(\"x\", [1; 2], \"t\", hours([1; 2])); U = table2timetable(T); disp(class(U)); disp(colnames(U)); V = timetable2table(U); disp(class(V))"), "timetable\nt, x\ntable\n");
    assert_eq!(run("T = table(\"x\", [1; 2]); U = table2timetable(T, \"RowTimes\", seconds([1; 2])); disp(colnames(U))"), "Time, x\n");
    // errors
    assert!(err("x = [1; 2]; T = timetable(x, \"RowTimes\", seconds(1:3)')").contains("3 row times for 2 rows"));
    assert!(err("T = table(\"x\", [1; 2]); table2timetable(T)").contains("no datetime or duration column"));
    assert!(err(&format!("{TT} TT.Time = [1; 2; 3; 4; 5; 6];")).contains("row times `Time` must be datetimes"));
}

#[test]
fn indexing_by_variable_and_time() {
    // numbers count the variables; the row times stay
    assert_eq!(run(&format!("{TT} A = TT(2:3, 1); disp(class(A)); disp(colnames(A))")), "timetable\nTime, temp\n");
    assert_eq!(run(&format!("{TT} A = TT(:, end); disp(colnames(A))")), "Time, wind\n");
    // braces: the values
    assert_eq!(run(&format!("{TT} disp(TT{{1:2, \"wind\"}}')")), "   2   3\n");
    assert_eq!(run(&format!("{TT} disp(TT{{1, 1}})")), "3 °C\n");
    assert_eq!(run(&format!("{TT} disp(TT{{1:2, :}})")), "   3   2\n   4   3\n");
    // timerange: open on the right by default; text ends; closed
    assert_eq!(run(&format!("{TT} disp(height(TT(timerange(\"2024-03-01 01:00\", \"2024-03-01 03:00\"), :)))")), "2\n");
    assert_eq!(run(&format!("{TT} r = timerange(datetime(2024, 3, 1, 1, 0, 0), datetime(2024, 3, 1, 3, 0, 0), \"closed\"); disp(height(TT(r, :))); disp(r.IntervalType)")), "3\nclosed\n");
    // exact times
    assert_eq!(run(&format!("{TT} A = TT(datetime(2024, 3, 1) + hours([4 1]), :); disp(A.wind')")), "   5   3\n");
    assert!(err(&format!("{TT} TT(seconds(1), :)")).contains("row times are datetimes, not durations"));
    // durations and a zone
    assert_eq!(run("x = (1:4)'; T = timetable(x, \"TimeStep\", seconds(1)); disp(T(timerange(seconds(1), seconds(3)), :).x')"), "   2   3\n");
    assert_eq!(run("t = datetime(2024, 7, 1, (0:3)', 0, 0, \"TimeZone\", \"Europe/Oslo\"); x = (1:4)'; T = timetable(t, x); disp(T(timerange(datetime(2024, 7, 1, 1, 0, 0, \"TimeZone\", \"Europe/Oslo\"), datetime(2024, 7, 1, 3, 0, 0, \"TimeZone\", \"Europe/Oslo\")), :).x')"), "   2   3\n");
}

#[test]
fn properties() {
    let out = run(&format!("{TT} P = TT.Properties; disp(P.VariableNames); disp(P.DimensionNames); disp(P.StartTime); disp(P.TimeStep); disp(P.SampleRate * 3600); disp(isfield(P, \"RowNames\"))"));
    assert_eq!(out, "\"temp\"    \"wind\"\n\"Time\"    \"Variables\"\n2024-03-01\n01:00:00\n1\n0\n");
    // the units and descriptions are the variables'
    assert_eq!(run(&format!("{TT} TT.Properties.VariableUnits = [\"K\" \"m/s\"]; disp(unitof(TT.wind))")), "m/s\n");
    // the first dimension name renames the row times
    assert_eq!(run(&format!("{TT} TT.Properties.DimensionNames = [\"When\" \"Data\"]; disp(colnames(TT)); disp(TT.Properties.DimensionNames)")), "When, temp, wind\n\"When\"    \"Data\"\n");
    // StartTime shifts, TimeStep and SampleRate respace, RowTimes replaces
    assert_eq!(run("x = (1:3)'; T = timetable(x, \"TimeStep\", seconds(1)); T.Properties.StartTime = seconds(10); disp(seconds(T.Time)')"), "   10   11   12\n");
    assert_eq!(run("x = (1:3)'; T = timetable(x, \"TimeStep\", seconds(1)); T.Properties.TimeStep = seconds(5); disp(seconds(T.Time)')"), "    0    5   10\n");
    assert_eq!(run("x = (1:3)'; T = timetable(x, \"TimeStep\", seconds(1)); T.Properties.SampleRate = 2; disp(seconds(T.Time)')"), "        0   0.5000        1\n");
    assert_eq!(run("x = (1:3)'; T = timetable(x, \"TimeStep\", seconds(1)); T.Properties.RowTimes = minutes(1:3)'; disp(minutes(T.Time)')"), "   1   2   3\n");
    assert_eq!(run("x = [1; 2; 4]; T = timetable(x, \"RowTimes\", seconds([0; 1; 3])); [tf, dt] = isregular(T); disp(tf); disp(isnan(seconds(dt)))"), "0\n1\n");
    assert!(err(&format!("{TT} TT.Properties.RowNames = [\"a\" \"b\" \"c\" \"d\" \"e\" \"f\"];")).contains("row times, not row names"));
}

#[test]
fn functions_keep_timetables() {
    let tt = "t = datetime(2024, 3, 1) + hours([2; 0; 1]); A = timetable(t, [1; 2; 3], \"VariableNames\", \"x\");";
    for (expr, kind) in [
        ("sortrows(A)", "timetable"),
        ("[A; A]", "timetable"),
        ("unique([A; A])", "timetable"),
        ("head(A, 2)", "timetable"),
        ("addvars(A, [7; 8; 9], \"NewVariableNames\", \"w\")", "timetable"),
        ("renamevars(A, \"x\", \"y\")", "timetable"),
        ("retime(A, \"hourly\", \"linear\")", "timetable"),
        ("synchronize(A, renamevars(A, \"x\", \"y\"))", "timetable"),
        ("join(A, table(\"x\", [1; 2; 3], \"lab\", [\"a\"; \"b\"; \"c\"]), \"x\")", "timetable"),
        // a summary is a table, as in MATLAB
        ("groupsummary(A, \"t\", \"day\", \"sum\", \"x\")", "table"),
        ("timetable2table(A)", "table"),
    ] {
        assert_eq!(run(&format!("{tt} disp(class({expr}))")), format!("{kind}\n"), "{expr}");
    }
    // sortrows sorts by the row times; table2array leaves them out
    assert_eq!(run(&format!("{tt} disp(sortrows(A).x'); disp(table2array(A)')")), "   2   3   1\n   1   2   3\n");
    // display and summary say timetable
    assert!(run(&format!("{tt} A")).starts_with("A = 3×1 timetable"));
}

#[test]
fn properties_through_joins_and_summaries() {
    let t = "T = table(\"site\", [\"a\"; \"b\"; \"a\"], \"temp\", [1; 2; 3] * unit(\"°C\")); T.Properties.VariableDescriptions = [\"the station\" \"air temperature\"]; T.Properties.Description = \"run 4\";";
    // groupsummary: the description, the keys' descriptions, "mean of …"
    assert_eq!(
        run(&format!("{t} G = groupsummary(T, \"site\", \"mean\", \"temp\"); disp(G.Properties.VariableDescriptions); disp(G.Properties.Description)")),
        "\"the station\"    \"\"    \"mean of air temperature\"\nrun 4\n"
    );
    // join: the other table's descriptions come with its columns
    assert_eq!(
        run(&format!("{t} S = table(\"site\", [\"a\"; \"b\"], \"h\", [10; 20]); S.Properties.VariableDescriptions = [\"\" \"height\"]; J = join(T, S, \"site\"); disp(J.Properties.VariableDescriptions)")),
        "\"the station\"    \"air temperature\"    \"height\"\n"
    );
    // time bins keep a zone and a description under the new name
    assert_eq!(
        run("t = datetime(2024, 1, 1, [1; 2; 25], 0, 0, \"TimeZone\", \"Europe/Oslo\"); Z = table(\"t\", t, \"x\", [1; 2; 3]); Z.Properties.VariableDescriptions = [\"when\" \"\"]; D = groupsummary(Z, \"t\", \"day\", \"sum\", \"x\"); disp(D.day_t.TimeZone); disp(D.Properties.VariableDescriptions(1))"),
        "Europe/Oslo\nwhen\n"
    );
}
