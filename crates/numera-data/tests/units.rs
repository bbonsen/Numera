//! Units of table columns through Parquet, Arrow, Excel and MAT files, and through
//! groupsummary on a lazy table.

use numera_core::data::Table;
use numera_core::value::Value;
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

fn table(it: &Interpreter, name: &str) -> Table {
    match it.get_var(name) {
        Some(Value::Table(t)) => (**t).clone(),
        other => panic!("{name} is not a table: {other:?}"),
    }
}

fn units(t: &Table) -> Vec<(String, String)> {
    t.units.iter().map(|(k, u)| (k.clone(), u.text())).collect()
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("numera-units-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

const T: &str = "T = table(\"city\", [\"Oslo\"; \"Rome\"], \"v\", [50; 90] * unit(\"km/h\"), \"temp\", [3.5; 18] * unit(\"°C\"), \"n\", [1; 2]);";

fn expected() -> Vec<(String, String)> {
    vec![("temp".into(), "°C".into()), ("v".into(), "km/h".into())]
}

#[test]
fn table_files_keep_units() {
    let d = temp_dir("files");
    let mut it = interp();
    run(&mut it, T);
    for ext in ["parquet", "arrow", "xlsx", "mat", "csv"] {
        let p = d.join(format!("t.{ext}")).display().to_string().replace('\\', "/");
        run(&mut it, &format!("writetable(T, \"{p}\"); U = readtable(\"{p}\");"));
        let u = table(&it, "U");
        assert_eq!(units(&u), expected(), "{ext}");
        assert_eq!(u.names, vec!["city", "v", "temp", "n"], "{ext}");
        assert_eq!(run(&mut it, "disp(U.v')"), "   50   90  (km/h)\n", "{ext}");
    }
    // the Excel sheet has the units in a second (italic) header row
    let x = d.join("t.xlsx");
    let mut z = zip::ZipArchive::new(std::fs::File::open(&x).unwrap()).unwrap();
    let mut sheet = String::new();
    std::io::Read::read_to_string(&mut z.by_name("xl/worksheets/sheet1.xml").unwrap(), &mut sheet).unwrap();
    assert!(sheet.contains(r#"<c r="B2" t="inlineStr" s="5"><is><t>km/h</t></is></c>"#), "{sheet}");
    assert!(sheet.contains(r#"<row r="3">"#) && sheet.contains(r#"ySplit="2""#));
    // readtable of a MAT file written by writetable: the units struct is not a column
    let p = d.join("t.mat").display().to_string().replace('\\', "/");
    let (vars, _) = numera_data::mat::read_vars(std::path::Path::new(&p)).unwrap();
    let Some((_, Value::Table(v))) = vars.iter().find(|(n, _)| n == "VariableUnits") else { panic!("{vars:?}") };
    assert_eq!(v.cols[0], numera_core::data::Column::Str(vec!["km/h".into()]));
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn save_and_load_keep_units() {
    let d = temp_dir("save");
    let mut it = interp();
    for (file, flag) in [("t.mat", ""), ("t73.mat", ", \"-v7.3\""), ("t.h5", "")] {
        let p = d.join(file).display().to_string().replace('\\', "/");
        run(&mut it, &format!("{T} x = 2; save(\"{p}\", \"T\", \"x\"{flag}); clear; load(\"{p}\");"));
        let t = table(&it, "T");
        assert_eq!(units(&t), expected(), "{file}");
        // T_units is merged into T, not loaded as a variable
        assert!(it.get_var("T_units").is_none(), "{file}");
        assert_eq!(run(&mut it, "disp(T.temp')"), "   3.5000       18  (°C)\n", "{file}");
        // the file holds a struct MATLAB can read: T_units.v = 'km/h'
        let (vars, _) = numera_data::mat::read_vars(std::path::Path::new(&p)).unwrap();
        assert!(vars.iter().all(|(n, _)| n != "T_units"));
    }
    // a variable of that name already there is kept as it is
    let p = d.join("own.mat").display().to_string().replace('\\', "/");
    run(&mut it, &format!("{T} T_units = \"mine\"; save(\"{p}\", \"T\", \"T_units\"); clear; load(\"{p}\");"));
    assert_eq!(run(&mut it, "disp(T_units)"), "mine\n");
    assert!(table(&it, "T").units.is_empty());
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn excel_units_from_a_header() {
    // a sheet written elsewhere: "v (km/h)" in the header
    let d = temp_dir("xhead");
    let mut it = interp();
    let p = d.join("h.xlsx").display().to_string().replace('\\', "/");
    run(&mut it, &format!("T = table(\"v (km/h)\", [1; 2], \"name\", [\"a\"; \"b\"]); writetable(T, \"{p}\"); U = readtable(\"{p}\");"));
    let u = table(&it, "U");
    assert_eq!(u.names, vec!["v", "name"]);
    assert_eq!(units(&u), vec![("v".to_string(), "km/h".to_string())]);
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn lazy_groupsummary_keeps_units() {
    let d = temp_dir("lazy");
    let mut it = interp();
    for ext in ["csv", "parquet"] {
        let p = d.join(format!("g.{ext}")).display().to_string().replace('\\', "/");
        run(
            &mut it,
            &format!(
                "T = table(\"g\", [1; 1; 2], \"d\", [1; 3; 5] * unit(\"m\")); writetable(T, \"{p}\");\n\
                 L = lazytable(\"{p}\"); S = gather(groupsummary(L, \"g\", \"mean, var\")); M = groupsummary(readtable(\"{p}\"), \"g\", \"mean, var\");"
            ),
        );
        let (s, m) = (table(&it, "S"), table(&it, "M"));
        assert_eq!(units(&s), vec![("mean_d".to_string(), "m".to_string()), ("var_d".to_string(), "m^2".to_string())], "{ext}");
        assert_eq!(units(&s), units(&m), "{ext}");
    }
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn lazy_table_properties() {
    let d = temp_dir("lazyprops");
    let mut it = interp();
    let p = d.join("p.parquet").display().to_string().replace('\\', "/");
    run(&mut it, &format!("T = table(\"g\", [1; 1; 2], \"d\", [1; 3; 5] * unit(\"m\"), \"name\", [\"a\"; \"b\"; \"c\"]); writetable(T, \"{p}\"); L = lazytable(\"{p}\");"));
    assert_eq!(run(&mut it, "P = L.Properties; disp(P.VariableNames); disp(P.VariableUnits)"), "\"g\"    \"d\"    \"name\"\n\"\"    \"m\"    \"\"\n");
    // through the plan, without reading: a group summary has its own units
    assert_eq!(run(&mut it, "G = groupsummary(L, \"g\", \"mean, var\"); disp(G.VariableUnits)"), "\"\"    \"\"    \"m\"    \"m^2\"\n");
    assert_eq!(run(&mut it, "S = select(L, \"d\"); disp(S.Properties.VariableUnits)"), "m\n");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn setting_a_lazy_tables_units() {
    let d = temp_dir("lazyset");
    let mut it = interp();
    let p = d.join("p.parquet").display().to_string().replace('\\', "/");
    run(&mut it, &format!("T = table(\"g\", [1; 1; 2], \"d\", [1; 3; 5], \"name\", [\"a\"; \"b\"; \"c\"]); writetable(T, \"{p}\"); L = lazytable(\"{p}\");"));
    // a step in the plan; nothing is read, and the numbers stay
    run(&mut it, "L.Properties.VariableUnits = [\"\" \"km\" \"\"];");
    assert_eq!(run(&mut it, "disp(L.VariableUnits)"), "\"\"    \"km\"    \"\"\n");
    assert!(run(&mut it, "L").contains("units d (km)"), "{}", run(&mut it, "L"));
    assert_eq!(run(&mut it, "G = gather(groupsummary(L, \"g\", \"sum\")); disp(G.sum_d')"), "   4   5  (km)\n");
    run(&mut it, "L.Properties.VariableUnits(2) = \"m\";");
    assert_eq!(run(&mut it, "T2 = gather(L); disp(T2.d')"), "   1   3   5  (m)\n");
    run(&mut it, "L.VariableUnits = [\"\" \"\" \"\"];");
    assert_eq!(run(&mut it, "disp(class(gather(L).d))"), "double\n");
    for (src, msg) in [
        ("L.Properties.Description = \"x\"", "only its VariableUnits"),
        ("L.VariableUnits = [\"\" \"\" \"kg\"]", "holds text"),
        ("L.VariableUnits = \"m\"", "one text per column (3)"),
    ] {
        let e = it.run(src).1.expect("an error");
        assert!(e.message.contains(msg), "{src}: {}", e.message);
    }
    std::fs::remove_dir_all(&d).ok();
}
