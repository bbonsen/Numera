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
