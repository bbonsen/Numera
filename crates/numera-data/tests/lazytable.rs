//! Lazy tables: the planned result must equal the same steps on the whole table in memory,
//! and the plan must read only what it needs.

use arrow::array::{Float64Array, Int64Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use numera_core::data::{Column, Table};
use numera_core::value::Value;
use numera_core::Interpreter;
use std::sync::Arc;

fn interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_data::register(&mut it);
    it
}

fn eval(it: &mut Interpreter, src: &str) {
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

fn table(it: &Interpreter, name: &str) -> Table {
    match it.get_var(name) {
        Some(Value::Table(t)) => (**t).clone(),
        other => panic!("{name} is not a table: {other:?}"),
    }
}

fn text(it: &Interpreter, name: &str) -> String {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).as_str().unwrap().to_string()
}

fn num(it: &Interpreter, name: &str) -> f64 {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).as_scalar().unwrap()
}

/// Equal names, kinds and values (numbers to a relative 1e-12, NaN equal to NaN).
fn same(a: &Table, b: &Table) {
    assert_eq!(a.names, b.names);
    assert_eq!(a.nrows(), b.nrows(), "rows");
    for (k, (x, y)) in a.cols.iter().zip(&b.cols).enumerate() {
        match (x, y) {
            (Column::Num(x), Column::Num(y)) => {
                for (p, q) in x.iter().zip(y) {
                    assert!((p.is_nan() && q.is_nan()) || (p - q).abs() <= 1e-12 * p.abs().max(1.0), "column {}: {p} vs {q}", a.names[k]);
                }
            }
            (x, y) => assert_eq!(x, y, "column {}", a.names[k]),
        }
    }
}

fn temp(name: &str) -> String {
    std::env::temp_dir().join(format!("numera-lazy-{}-{name}", std::process::id())).to_string_lossy().replace('\\', "/")
}

const REGIONS: [&str; 4] = ["north", "south", "east", "west"];

/// 1,000 rows: id, region, price (= id, so row groups have separate ranges), qty (with NaNs).
fn write_csv(path: &str, text_after: Option<usize>) {
    let mut s = String::from("id,region,price,qty\n");
    for i in 0..1000 {
        let qty = if i % 7 == 0 { "NaN".to_string() } else { format!("{}", (i * 37) % 11) };
        let price = match text_after {
            Some(n) if i >= n => "x".to_string(),
            _ => format!("{}.5", i),
        };
        s.push_str(&format!("{i},{},{price},{qty}\n", REGIONS[(i * 13) % 4]));
    }
    std::fs::write(path, s).unwrap();
}

fn write_parquet(path: &str) {
    let ids: Vec<i64> = (0..1000).collect();
    let schema = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("region", DataType::Utf8, false),
        Field::new("price", DataType::Float64, false),
        Field::new("qty", DataType::Float64, true),
    ]));
    // regions sorted by row group, so an equality on region can skip groups too
    let batch = RecordBatch::try_new(
        schema.clone(),
        vec![
            Arc::new(Int64Array::from(ids.clone())),
            Arc::new(StringArray::from(ids.iter().map(|i| REGIONS[(*i as usize / 250) % 4]).collect::<Vec<_>>())),
            Arc::new(Float64Array::from(ids.iter().map(|i| *i as f64 + 0.5).collect::<Vec<_>>())),
            Arc::new(Float64Array::from(ids.iter().map(|i| if i % 7 == 0 { None } else { Some(((i * 37) % 11) as f64) }).collect::<Vec<_>>())),
        ],
    )
    .unwrap();
    let props = parquet::file::properties::WriterProperties::builder().set_max_row_group_row_count(Some(100)).build();
    let mut w = parquet::arrow::ArrowWriter::try_new(std::fs::File::create(path).unwrap(), schema, Some(props)).unwrap();
    w.write(&batch).unwrap();
    w.close().unwrap();
}

#[test]
fn csv_steps_match_memory() {
    let p = temp("sales.csv");
    write_csv(&p, None);
    let mut it = interp();
    eval(&mut it, &format!("p = \"{p}\"; L = lazytable(p, \"ReadSize\", 64); T = readtable(p); c = class(L);"));
    assert_eq!(text(&it, "c"), "lazytable");
    // a filter, then a selection
    eval(&mut it, "A = gather(select(where(L, @(T) T.price > 300 & T.region == \"north\"), [\"id\" \"qty\"])); B = T(T.price > 300 & T.region == \"north\", [\"id\" \"qty\"]);");
    same(&table(&it, "A"), &table(&it, "B"));
    // grouping while reading equals groupsummary on the whole table, for every method
    let m = "\"mean, sum, min, max, median, std, var, range, count\"";
    eval(&mut it, &format!("G = gather(groupsummary(L, \"region\", {m}, [\"price\" \"qty\"])); H = groupsummary(T, \"region\", {m}, \"price, qty\");"));
    same(&table(&it, "G"), &table(&it, "H"));
    // the default data columns, and a filter before the groups
    eval(&mut it, "G = gather(groupsummary(where(L, @(T) T.qty >= 5), \"region\", \"mean\")); H = groupsummary(T(T.qty >= 5, :), \"region\", \"mean\");");
    same(&table(&it, "G"), &table(&it, "H"));
    // steps after the groups run on the groups
    eval(&mut it, "G = gather(head(where(groupsummary(L, \"region\", \"max\", \"price\"), @(S) S.max_price > 990), 1)); n = height(G);");
    assert_eq!(num(&it, "n"), 1.0);
    // height runs the plan
    eval(&mut it, "n = height(where(L, @(T) T.price < 100)); w = width(select(L, \"id price\"));");
    assert_eq!(num(&it, "n"), 100.0);
    assert_eq!(num(&it, "w"), 2.0);
    let _ = std::fs::remove_file(&p);
}

#[test]
fn head_stops_reading() {
    // after row 500 the price column holds text: reading that far would make it text
    let p = temp("late-text.csv");
    write_csv(&p, Some(500));
    let mut it = interp();
    eval(&mut it, &format!("L = lazytable(\"{p}\", \"ReadSize\", 100); H = gather(head(L, 7)); x = H.price; e = explain(head(L, 7));"));
    let h = table(&it, "H");
    assert_eq!(h.nrows(), 7);
    assert!(matches!(h.cols[2], Column::Num(_)), "price was read past the head: {:?}", h.cols[2]);
    assert!(text(&it, "e").contains("stop reading after 7 rows"));
    let _ = std::fs::remove_file(&p);
}

#[test]
fn parquet_reads_only_what_it_needs() {
    let p = temp("sales.parquet");
    write_parquet(&p);
    let mut it = interp();
    eval(&mut it, &format!("p = \"{p}\"; L = lazytable(p); T = parquetread(p);"));
    // row groups: price is the row number + 0.5, 100 rows per group
    eval(&mut it, "Q = where(L, @(T) T.price > 950); A = gather(Q); B = T(T.price > 950, :); e = explain(Q);");
    same(&table(&it, "A"), &table(&it, "B"));
    let e = text(&it, "e");
    assert!(e.contains("read 1 of 10 row groups"), "{e}");
    // a constant from the workspace, the comparison written the other way round, text equality
    eval(&mut it, "lim = 120; Q = where(L, @(T) lim >= T.price & T.region == \"north\"); A = gather(Q); B = T(lim >= T.price & T.region == \"north\", :); e = explain(Q);");
    same(&table(&it, "A"), &table(&it, "B"));
    assert!(text(&it, "e").contains("read 2 of 10 row groups"), "{}", text(&it, "e"));
    eval(&mut it, "Q = where(L, @(T) T.region == \"east\"); e = explain(Q); A = gather(Q); B = T(T.region == \"east\", :);");
    same(&table(&it, "A"), &table(&it, "B"));
    assert!(text(&it, "e").contains("read 3 of 10 row groups"), "{}", text(&it, "e"));
    // columns: the filter uses price, the result is id and qty
    eval(&mut it, "Q = select(where(L, @(T) T.price > 500), [\"qty\" \"id\"]); e = explain(Q); A = gather(Q); B = T(T.price > 500, [\"qty\" \"id\"]);");
    same(&table(&it, "A"), &table(&it, "B"));
    assert!(text(&it, "e").contains("read columns id, price, qty (3 of 4)"), "{}", text(&it, "e"));
    // a filter that uses the whole table reads every column
    eval(&mut it, "e = explain(select(where(L, @(T) T{:, 3} > 500), \"id\"));");
    assert!(text(&it, "e").contains("read all 4 columns"), "{}", text(&it, "e"));
    // grouping reads only the group and data columns
    eval(&mut it, "Q = groupsummary(L, \"region\", \"sum\", \"qty\"); e = explain(Q); G = gather(Q); H = groupsummary(T, \"region\", \"sum\", \"qty\");");
    same(&table(&it, "G"), &table(&it, "H"));
    assert!(text(&it, "e").contains("read columns region, qty (2 of 4)"), "{}", text(&it, "e"));
    // the height of a file without filters comes from its metadata
    eval(&mut it, "n = height(L); m = height(head(L, 30)); k = height(where(L, @(T) T.price < 10));");
    assert_eq!((num(&it, "n"), num(&it, "m"), num(&it, "k")), (1000.0, 30.0, 10.0));
    // nothing matches: the columns without rows
    eval(&mut it, "E = gather(where(L, @(T) T.price > 1e6)); r = height(E); c = width(E);");
    assert_eq!((num(&it, "r"), num(&it, "c")), (0.0, 4.0));
    let _ = std::fs::remove_file(&p);
}

#[test]
fn mistakes_are_found_before_reading() {
    let p = temp("errs.csv");
    write_csv(&p, None);
    let mut it = interp();
    eval(&mut it, &format!("L = lazytable(\"{p}\");"));
    for (src, msg) in [
        ("select(L, \"nope\")", "no column `nope`"),
        ("where(L, @(T) T.nope > 1)", "no column `nope`"),
        ("groupsummary(L, \"region\", \"mode\")", "unknown method"),
        ("groupsummary(L, \"id\", \"mean\", \"region\")", "holds text"),
        ("lazytable(\"/no/such/file.csv\")", "cannot open"),
    ] {
        let e = it.eval(src).unwrap_err();
        assert!(e.message.contains(msg), "{src}: {}", e.message);
    }
    // the display says nothing was read
    let shown = it.eval("L").unwrap();
    assert!(shown.contains("Nothing is read yet"), "{shown}");
    let _ = std::fs::remove_file(&p);
}

#[test]
fn sort_tail_join_and_indexing_match_memory() {
    let p = temp("steps5.csv");
    write_csv(&p, None);
    let mut it = interp();
    eval(&mut it, &format!("p = \"{p}\"; L = lazytable(p, \"ReadSize\", 64); T = readtable(p); lim = 700;"));
    let check = |it: &mut Interpreter, lazy: &str, mem: &str| {
        eval(it, &format!("A = gather({lazy}); B = {mem};"));
        same(&table(it, "A"), &table(it, "B"));
    };
    // sortrows then head: only the top rows are kept while reading
    check(&mut it, "head(sortrows(L, \"qty\", \"descend\"), 25)", "head(sortrows(T, \"qty\", \"descend\"), 25)");
    // ties keep the file order, as the stable sort in memory does
    check(&mut it, "head(sortrows(L, \"region\"), 300)", "head(sortrows(T, \"region\"), 300)");
    check(&mut it, "sortrows(where(L, @(T) T.qty > 8), [\"region\" \"price\"], \"descend\")", "sortrows(T(T.qty > 8, :), \"region, price\", \"descend\")");
    check(&mut it, "sortrows(L, [2 -3])", "sortrows(T, [2 -3])");
    // tail keeps the last rows
    check(&mut it, "tail(where(L, @(T) T.region == \"east\"), 15)", "tail(T(T.region == \"east\", :), 15)");
    check(&mut it, "head(tail(L, 100), 3)", "head(tail(T, 100), 3)");
    // joins with a table in memory, each chunk as it is read
    eval(&mut it, "R = table(\"region\", [\"north\"; \"south\"; \"east\"], \"code\", [1; 2; 3] * unit(\"km\"));");
    check(&mut it, "innerjoin(L, R, \"region\")", "innerjoin(T, R, \"region\")");
    check(&mut it, "join(where(L, @(T) T.id < 50), R)", "join(T(T.id < 50, :), R)");
    eval(&mut it, "J = gather(join(L, R)); u = unitof(J.code); E = gather(where(join(L, R), @(T) T.id < 0)); ue = unitof(E.code);");
    assert_eq!(text(&it, "u"), "km", "a joined column keeps its unit");
    assert_eq!(text(&it, "ue"), "km", "an empty result keeps the unit too");
    // indexing like a table: a condition on L itself becomes a filter step
    check(&mut it, "L(L.price > 300 & L.region == \"north\", [\"id\" \"qty\"])", "T(T.price > 300 & T.region == \"north\", [\"id\" \"qty\"])");
    check(&mut it, "L(L.price > lim, :)", "T(T.price > lim, :)");
    check(&mut it, "L(1:10, :)", "T(1:10, :)");
    check(&mut it, "L(:, [1 3])", "T(:, [1 3])");
    check(&mut it, "L(:, {'qty', 'id'})", "T(:, [\"qty\" \"id\"])");
    eval(&mut it, "M = L(L.price > lim, :); c = class(M); n = height(M); e = explain(head(sortrows(join(M, R), \"price\"), 4));");
    assert_eq!(text(&it, "c"), "lazytable");
    assert_eq!(num(&it, "n"), 300.0);
    let e = text(&it, "e");
    assert!(e.contains("filtered and joined as it is read"), "{e}");
    assert!(e.contains("only the first 4 rows in sorted order are kept"), "{e}");
    eval(&mut it, "e = explain(tail(L, 9));");
    assert!(text(&it, "e").contains("only the last 9 rows are kept while reading"));
    let _ = std::fs::remove_file(&p);
}

#[test]
fn csv_skips_unused_fields() {
    // an unused column with quoted delimiters, line breaks and text: never parsed
    let p = temp("notes.csv");
    let mut s = String::from("id,note,price\n");
    for i in 0..300 {
        s.push_str(&format!("{i},\"a, \"\"b\"\"\nc {i}\",{}.25\n", i * 2));
    }
    std::fs::write(&p, &s).unwrap();
    let mut it = interp();
    eval(&mut it, &format!("p = \"{p}\"; L = lazytable(p, \"ReadSize\", 50); T = readtable(p); A = gather(where(select(L, \"price id\"), @(T) T.id > 100)); B = T(T.id > 100, [\"price\" \"id\"]); e = explain(select(L, \"price\")); N = gather(select(L, \"note\")); C = T(:, \"note\");"));
    same(&table(&it, "A"), &table(&it, "B"));
    same(&table(&it, "N"), &table(&it, "C"));
    assert!(text(&it, "e").contains("parse columns price (1 of 3; the other fields of each line are skipped)"), "{}", text(&it, "e"));
    // a row with a missing field is still an error
    std::fs::write(&p, "a,b,c\n1,2,3\n4,5\n").unwrap();
    let mut it = interp();
    let err = it.eval(&format!("x = gather(select(lazytable(\"{p}\"), \"a\"));")).unwrap_err();
    assert!(format!("{err:?}").contains("2 fields but the header has 3"), "{err:?}");
    let _ = std::fs::remove_file(&p);
}

#[test]
fn parquet_tail_and_joins_plan() {
    let p = temp("steps5.parquet");
    write_parquet(&p);
    let mut it = interp();
    eval(&mut it, &format!("p = \"{p}\"; L = lazytable(p, \"ReadSize\", 64); T = parquetread(p);"));
    // a tail reads only the last row groups (100 rows each)
    eval(&mut it, "A = gather(tail(L, 150)); B = tail(T, 150); e = explain(tail(select(L, \"id\"), 150)); n = height(tail(L, 150));");
    same(&table(&it, "A"), &table(&it, "B"));
    assert!(text(&it, "e").contains("read the last 2 of 10 row groups"), "{}", text(&it, "e"));
    assert_eq!(num(&it, "n"), 150.0);
    // a filter after a tail cannot skip groups by its own test, and still reads the tail right
    eval(&mut it, "A = gather(where(tail(L, 150), @(T) T.price < 900)); n = height(A);");
    assert_eq!(num(&it, "n"), 50.0);
    // a filter on a file column after a join still skips row groups
    eval(&mut it, "R = table(\"region\", [\"north\"; \"south\"; \"east\"; \"west\"], \"qty\", [1000; 0; 0; 0]); e = explain(where(join(L, R, \"region\"), @(T) T.price < 150));");
    assert!(text(&it, "e").contains("read 2 of 10 row groups"), "{}", text(&it, "e"));
    // but not one on a joined column that shares a name with a dropped file column
    eval(&mut it, "J = gather(where(join(select(L, [\"id\" \"region\"]), R), @(T) T.qty > 500)); n = height(J); e = explain(where(join(select(L, [\"id\" \"region\"]), R), @(T) T.qty > 500));");
    assert_eq!(num(&it, "n"), 250.0);
    assert!(!text(&it, "e").contains("row groups"), "{}", text(&it, "e"));
    // top rows by sorting, on Parquet
    eval(&mut it, "A = gather(L(L.region == \"west\", :)); B = T(T.region == \"west\", :); C = gather(head(sortrows(L, \"qty\", \"descend\"), 12)); D = head(sortrows(T, \"qty\", \"descend\"), 12);");
    same(&table(&it, "A"), &table(&it, "B"));
    same(&table(&it, "C"), &table(&it, "D"));
    let _ = std::fs::remove_file(&p);
}

#[test]
fn indexing_mistakes() {
    let p = temp("mistakes5.csv");
    write_csv(&p, None);
    let mut it = interp();
    eval(&mut it, &format!("L = lazytable(\"{p}\");"));
    for (src, msg) in [
        ("x = L(L.nope > 1, :);", "no column `nope`"),
        ("x = L(3:5, :);", "the rows of a lazy table"),
        ("x = L(logical([1 0 1]), :);", "no rows to mask yet"),
        ("x = L(:, 9);", "there is no column 9"),
        ("x = L(1);", "rows and columns"),
        ("x = join(L, L);", "only one side of a join can be lazy"),
        ("x = sortrows(L, \"nope\");", "no column `nope`"),
    ] {
        let err = it.eval(src).unwrap_err();
        assert!(format!("{err:?}").contains(msg), "{src}: {err:?}");
    }
    let _ = std::fs::remove_file(&p);
}

#[test]
fn time_bins_match_memory() {
    // 500 readings 7 minutes apart from 1 March 2024
    let p = temp("readings.csv");
    let mut s = String::from("t,x\n");
    for i in 0..500 {
        let m = i * 7;
        s.push_str(&format!("2024-03-{:02} {:02}:{:02}:00,{}\n", 1 + m / 1440, (m / 60) % 24, m % 60, (i * 31) % 17));
    }
    std::fs::write(&p, s).unwrap();
    let mut it = interp();
    eval(&mut it, &format!("L = lazytable(\"{p}\", \"ReadSize\", 50); T = readtable(\"{p}\");"));
    for unit in ["hour", "day", "minute"] {
        eval(&mut it, &format!("A = gather(groupsummary(L, \"t\", \"{unit}\", \"mean, max\", \"x\")); B = groupsummary(T, \"t\", \"{unit}\", \"mean, max\", \"x\");"));
        let (a, b) = (table(&it, "A"), table(&it, "B"));
        same(&a, &b);
        assert_eq!(a.names[0], format!("{unit}_t"));
    }
    // 500 × 7 minutes = 58 h 20 min: 59 hours, 3 days
    eval(&mut it, "A = gather(groupsummary(L, \"t\", \"hour\")); D = groupsummary(T, \"t\", \"day\"); n = height(A); d = height(D); c = sum(A.GroupCount);");
    assert_eq!((num(&it, "n"), num(&it, "d"), num(&it, "c")), (59.0, 3.0, 500.0));
    // the bins start on the hour
    eval(&mut it, "m = minute(A.hour_t); s = sum(abs(m));");
    assert_eq!(num(&it, "s"), 0.0);
    eval(&mut it, "e = explain(groupsummary(L, \"t\", \"hour\", \"mean\", \"x\"));");
    assert!(text(&it, "e").contains("hour_t"), "{}", text(&it, "e"));
    // mistakes
    assert!(it.eval("groupsummary(T, \"x\", \"hour\")").unwrap_err().to_string().contains("no times"));
    assert!(it.eval("gather(groupsummary(L, \"x\", \"day\"))").unwrap_err().to_string().contains("no times"));
}

#[test]
fn bin_edges_match_memory() {
    let p = temp("edges.csv");
    let mut s = String::from("x,y\n");
    for i in 0..300 {
        s.push_str(&format!("{},{}\n", (i * 37) % 110 - 5, i % 13));
    }
    std::fs::write(&p, s).unwrap();
    let mut it = interp();
    eval(&mut it, &format!("L = lazytable(\"{p}\", \"ReadSize\", 40); T = readtable(\"{p}\");"));
    eval(&mut it, "A = gather(groupsummary(L, \"x\", [0 25 50 100], \"mean, max\", \"y\")); B = groupsummary(T, \"x\", [0 25 50 100], \"mean, max\", \"y\");");
    let (a, b) = (table(&it, "A"), table(&it, "B"));
    same(&a, &b);
    assert_eq!(a.names[0], "disc_x");
    // groups named as intervals, in order; rows below 0 or above 100 left out, 100 itself in the last bin
    eval(&mut it, "k = A.disc_x'; c = sum(A.GroupCount); n = sum(T.x >= 0 & T.x <= 100);");
    let Some(numera_core::Value::Strs(k)) = it.get_var("k") else { panic!("disc_x holds text") };
    assert_eq!(k.data, vec!["[0, 25)", "[25, 50)", "[50, 100]"]);
    assert_eq!(num(&it, "c"), num(&it, "n"));
    assert!(it.eval("groupsummary(T, \"x\", [5 1], \"mean\", \"y\")").unwrap_err().to_string().contains("increasing"));
}

#[test]
fn writetable_writes_chunk_by_chunk() {
    let p = temp("w-sales.csv");
    write_csv(&p, None);
    let mut it = interp();
    eval(&mut it, &format!("L = lazytable(\"{p}\", \"ReadSize\", 64); T = readtable(\"{p}\"); B = T(T.price > 300, :);"));
    for ext in ["csv", "parquet", "arrow"] {
        let out = temp(&format!("w-out.{ext}"));
        eval(&mut it, &format!("writetable(where(L, @(T) T.price > 300), \"{out}\"); A = readtable(\"{out}\");"));
        same(&table(&it, "A"), &table(&it, "B"));
    }
    // a plan that needs every row is written once, at the end
    let out = temp("w-groups.csv");
    eval(&mut it, &format!("writetable(groupsummary(L, \"region\", \"mean\", \"qty\"), \"{out}\"); A = readtable(\"{out}\"); G = groupsummary(T, \"region\", \"mean\", \"qty\");"));
    same(&table(&it, "A"), &table(&it, "G"));
    // nothing kept: the header alone
    let out = temp("w-none.csv");
    eval(&mut it, &format!("writetable(where(L, @(T) T.price < 0), \"{out}\");"));
    assert_eq!(std::fs::read_to_string(&out).unwrap().trim(), "id,region,price,qty");
    // TSV by extension, and a delimiter option
    let out = temp("w-semi.txt");
    eval(&mut it, &format!("writetable(head(L, 3), \"{out}\", \"Delimiter\", \";\");"));
    assert!(std::fs::read_to_string(&out).unwrap().starts_with("id;region;price;qty\n0;"));
}
