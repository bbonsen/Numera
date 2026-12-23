//! Reshaping tables (renamevars, addvars, movevars, removevars, stack, unstack) and
//! T.Properties, with units and descriptions going along with their columns.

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

const T: &str = "T = table(\"t\", [0; 1] * unit(\"s\"), \"v\", [10; 20] * unit(\"m/s\"), \"name\", [\"a\"; \"b\"]);";

#[test]
fn renamevars_addvars_movevars_removevars() {
    // a renamed column keeps its unit; names can swap
    assert_eq!(run(&format!("{T} U = renamevars(T, \"v\", \"speed\"); disp(colnames(U)); disp(unitof(U.speed))")), "t, speed, name\nm/s\n");
    assert_eq!(run(&format!("{T} U = renamevars(T, [\"t\" \"v\"], [\"v\" \"t\"]); disp(unitof(U.t)); disp(unitof(U.v))")), "m/s\ns\n");
    assert_eq!(run(&format!("{T} U = renamevars(T, 2, \"w\"); disp(colnames(U))")), "t, w, name\n");
    assert!(err(&format!("{T} renamevars(T, \"v\", \"t\")")).contains("column name `t` is used twice"));
    assert!(err(&format!("{T} renamevars(T, \"x\", \"y\")")).contains("no column `x`"));
    // addvars: a quantity keeps its unit, placed before or after a column
    assert_eq!(
        run(&format!("{T} U = addvars(T, [5; 6] * unit(\"kg\"), \"NewVariableNames\", \"m\", \"After\", \"t\"); disp(colnames(U)); disp(unitof(U.m))")),
        "t, m, v, name\nkg\n"
    );
    assert_eq!(run(&format!("{T} U = addvars(T, [1; 2], [3; 4], \"Before\", 1); disp(colnames(U))")), "Var4, Var5, t, v, name\n");
    assert!(err(&format!("{T} addvars(T, [1; 2; 3], \"NewVariableNames\", \"x\")")).contains("3 rows but the table has 2"));
    assert!(err(&format!("{T} addvars(T, [1; 2], \"NewVariableNames\", \"v\")")).contains("already has a column `v`"));
    // movevars keeps units; to the end without a place
    assert_eq!(run(&format!("{T} U = movevars(T, \"name\", \"Before\", \"t\"); disp(colnames(U)); disp(unitof(U.v))")), "name, t, v\nm/s\n");
    assert_eq!(run(&format!("{T} U = movevars(T, \"t\"); disp(colnames(U)); disp(unitof(U.t))")), "v, name, t\ns\n");
    assert!(err(&format!("{T} movevars(T, \"t\", \"Before\", \"t\")")).contains("which is one of them"));
    // removevars drops the unit with the column
    assert_eq!(run(&format!("{T} U = removevars(T, \"v\"); U.v = [1; 2]; disp(class(U.v))")), "double\n");
}

#[test]
fn stack_and_unstack_keep_units() {
    let w = "W = table(\"day\", [1; 2], \"a\", [1; 2] * unit(\"m\"), \"b\", [300; 400] * unit(\"cm\"));";
    // the stacked values are converted to the first column's unit
    assert_eq!(
        run(&format!("{w} L = stack(W, [\"a\" \"b\"]); disp(colnames(L)); disp(L.a_b'); disp(L.a_b_Indicator')")),
        "day, a_b_Indicator, a_b\n   1   3   2   4  (m)\n\"a\"    \"b\"    \"a\"    \"b\"\n"
    );
    assert_eq!(
        run(&format!("{w} L = stack(W, \"a, b\", \"NewDataVariableName\", \"len\", \"IndexVariableName\", \"which\"); disp(colnames(L)); disp(height(L))")),
        "day, which, len\n4\n"
    );
    assert!(err("W = table(\"a\", [1] * unit(\"m\"), \"b\", [1] * unit(\"s\")); stack(W, [\"a\" \"b\"])").contains("cannot convert a time (s) to m"));
    assert!(err("W = table(\"a\", [1], \"b\", \"x\"); stack(W, [\"a\" \"b\"])").contains("cannot stack `a`"));
    // unstack: back to wide, each new column in the data's unit
    assert_eq!(
        run(&format!("{w} L = stack(W, [\"a\" \"b\"]); U = unstack(L, \"a_b\", \"a_b_Indicator\"); disp(colnames(U)); disp(U.b'); disp(unitof(U.a))")),
        "day, a, b\n   3   4  (m)\nm\n"
    );
    // several rows in one cell are added up, a missing cell is NaN
    assert_eq!(
        run("L = table(\"k\", [1; 1; 1; 2], \"what\", [\"x\"; \"x\"; \"y\"; \"x\"], \"n\", [1; 2; 5; 7] * unit(\"kg\")); U = unstack(L, \"n\", \"what\"); disp(U.x'); disp(U.y')"),
        "   3   7  (kg)\n     5   NaN  (kg)\n"
    );
    assert!(err("L = table(\"k\", [1; 1], \"what\", [\"x\"; \"x\"], \"s\", [\"p\"; \"q\"]); unstack(L, \"s\", \"what\")").contains("several `s` values"));
}

#[test]
fn table_properties() {
    // reading
    assert_eq!(
        run(&format!("{T} P = T.Properties; disp(P.VariableNames); disp(P.VariableUnits); disp(T.Properties.VariableUnits(2))")),
        "\"t\"    \"v\"    \"name\"\n\"s\"    \"m/s\"    \"\"\nm/s\n"
    );
    // setting units, one or all; "" removes one
    assert_eq!(run(&format!("{T} T.Properties.VariableUnits = [\"min\" \"\" \"\"]; disp(unitof(T.t)); disp(class(T.v))")), "min\ndouble\n");
    assert_eq!(run(&format!("{T} T.Properties.VariableUnits(2) = \"km/h\"; disp(T.v')")), "   10   20  (km/h)\n");
    assert_eq!(run(&format!("{T} T.Properties.VariableUnits = {{\"h\", \"m\", \"\"}}; disp(unitof(T.v))")), "m\n");
    // names (units follow), descriptions and the description
    assert_eq!(
        run(&format!("{T} T.Properties.VariableNames = [\"time\" \"speed\" \"who\"]; disp(colnames(T)); disp(unitof(T.speed))")),
        "time, speed, who\nm/s\n"
    );
    assert_eq!(
        run(&format!("{T} T.Properties.VariableDescriptions = [\"start\" \"\" \"\"]; T.Properties.Description = \"a run\"; U = renamevars(T, \"t\", \"t0\"); disp(U.Properties.VariableDescriptions(1)); disp(U.Properties.Description)")),
        "start\na run\n"
    );
    // mistakes
    assert!(err(&format!("{T} T.Properties.VariableUnits = [\"s\" \"m\"]")).contains("one text per column (3), got 2"));
    assert!(err(&format!("{T} T.Properties.VariableUnits = [\"s\" \"m\" \"kg\"]")).contains("column `name` holds text values, which cannot have a unit"));
    assert!(err(&format!("{T} T.Properties.Owner = 1")).contains("a table has no property `Owner`"));
    assert!(err(&format!("{T} T.Properties.VariableUnits = [\"s\" \"furlong\" \"\"]")).contains("unknown unit"));
}

#[test]
fn groupsummary_time_bins_keep_units() {
    assert_eq!(
        run("T = table(\"when\", datetime(2024, 1, 1, [1; 1; 2], 0, 0), \"P\", [1; 3; 5] * unit(\"kW\")); S = groupsummary(T, \"when\", \"hour\", \"mean\"); disp(colnames(S)); disp(unitof(S.mean_P))"),
        "hour_when, GroupCount, mean_P\nkW\n"
    );
}

#[test]
fn unstack_with_an_aggregation_function() {
    let l = "L = table(\"k\", [1; 1; 1; 2], \"what\", [\"x\"; \"x\"; \"y\"; \"x\"], \"n\", [1; 2; 5; 7] * unit(\"kg\"));";
    // the function gets the cell's values as a quantity, so the unit carries through
    assert_eq!(run(&format!("{l} U = unstack(L, \"n\", \"what\", \"AggregationFunction\", @mean); disp(U.x')")), "   1.5000        7  (kg)\n");
    assert_eq!(run(&format!("{l} U = unstack(L, \"n\", \"what\", \"AggregationFunction\", @numel); disp(U.x'); disp(class(U.x))")), "   2   1\ndouble\n");
    assert_eq!(run(&format!("{l} U = unstack(L, \"n\", \"what\", \"AggregationFunction\", @(v) max(v) - min(v)); disp(U.x')")), "   1   0  (kg)\n");
    assert_eq!(run(&format!("{l} U = unstack(L, \"n\", \"what\", \"AggregationFunction\", \"max\"); disp(U.y')")), "     5   NaN  (kg)\n");
    // text: a function that gives one text
    assert_eq!(
        run("L = table(\"k\", [1; 1], \"what\", [\"x\"; \"x\"], \"s\", [\"p\"; \"q\"]); U = unstack(L, \"s\", \"what\", \"AggregationFunction\", @(s) strjoin(s, \"+\")); disp(U.x)"),
        "p+q\n"
    );
    assert!(err(&format!("{l} unstack(L, \"n\", \"what\", \"AggregationFunction\", @(v) v)")).contains("one value per cell"));
    assert!(err(&format!("{l} unstack(L, \"n\", \"what\", \"Aggregation\", @sum)")).contains("expected an option name"));
}

#[test]
fn row_names_dimension_names_and_user_data() {
    let t = "T = table(\"pop\", [0.7; 2.8], \"area\", [454; 1285] * unit(\"km^2\")); T.Properties.RowNames = [\"Oslo\" \"Rome\"];";
    assert_eq!(run(&format!("{t} disp(T.Properties.RowNames)")), "\"Oslo\"\n\"Rome\"\n");
    // shown as a first column, kept by row selections and sorting, used as an index
    assert!(run(&format!("{t} T")).contains("    Oslo    0.7            454\n    Rome    2.8           1285"), "{}", run(&format!("{t} T")));
    assert_eq!(run(&format!("{t} R = T(\"Rome\", :); disp(R.pop); disp(R.Properties.RowNames)")), "2.8000\nRome\n");
    assert_eq!(run(&format!("{t} S = sortrows(T, \"pop\", \"descend\"); disp(S.Properties.RowNames(1))")), "Rome\n");
    assert_eq!(run(&format!("{t} R = T([\"Rome\" \"Oslo\"], \"area\"); disp(R.area')")), "   1285    454  (km^2)\n");
    assert_eq!(run(&format!("{t} R = T(2, :); disp(R.Properties.RowNames)")), "Rome\n");
    assert!(err(&format!("{t} T(\"Paris\", :)")).contains("no row named \"Paris\""));
    assert!(err("T = table(\"a\", [1; 2]); T.Properties.RowNames = [\"x\" \"x\"]").contains("row name \"x\" is used twice"));
    assert!(err("T = table(\"a\", [1; 2]); T.Properties.RowNames = \"x\"").contains("one name per row (2), got 1"));
    assert_eq!(run(&format!("{t} T.Properties.RowNames = []; disp(isempty(T.Properties.RowNames))")), "1\n");
    // dimension names
    assert_eq!(run("T = table(\"a\", 1); disp(T.Properties.DimensionNames)"), "\"Row\"    \"Variables\"\n");
    assert_eq!(run("T = table(\"a\", 1); T.Properties.DimensionNames = [\"City\" \"Data\"]; disp(T.Properties.DimensionNames(1))"), "City\n");
    assert!(err("T = table(\"a\", 1); T.Properties.DimensionNames = [\"a\" \"Data\"]").contains("also a column name"));
    assert!(err("T = table(\"a\", 1); T.Properties.DimensionNames = \"x\"").contains("two names"));
    // user data: anything, kept through selections
    assert_eq!(run("T = table(\"a\", [1; 2]); T.Properties.UserData = struct(\"source\", \"lab\"); U = T(1, :); disp(U.Properties.UserData.source)"), "lab\n");
    assert_eq!(run("T = table(\"a\", 1); disp(isempty(T.Properties.UserData))"), "1\n");
}

#[test]
fn matlab_form_table_keeps_units() {
    // table(id, speed): a quantity column keeps its unit, as with table("speed", …)
    assert_eq!(run("id = [1; 2]; speed = [50; 90] * unit(\"km/h\"); T = table(id, speed); disp(T.speed(2)); disp(class(T.id))"), "90 km/h\ndouble\n");
}

#[test]
fn unique_rows_and_removevars_with_a_string_array() {
    let t = "T = table(\"s\", [\"a\"; \"a\"; \"b\"], \"x\", [1; 1; 2] * unit(\"kg\"), \"y\", [3; 3; 4]);";
    assert_eq!(run(&format!("{t} U = unique(T, \"stable\"); disp(height(U)); disp(unitof(U.x))")), "2\nkg\n");
    assert_eq!(run(&format!("{t} R = removevars(T, [\"s\" \"y\"]); disp(colnames(R)); disp(unitof(R.x))")), "x\nkg\n");
}
