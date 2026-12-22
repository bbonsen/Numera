//! Quantities with physical units: `90 * unit("km/h")`.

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
fn make_convert_and_show() {
    assert_eq!(run("v = 90 * unit(\"km/h\")"), "v = 90 km/h\n");
    assert_eq!(run("v = 90 * unit(\"km/h\"); w = convert(v, \"m/s\")"), "w = 25 m/s\n");
    assert_eq!(run("E = 3 * unit(\"kN\") * 2 * unit(\"m\"); disp(convert(E, \"SI\"))"), "6000 kg*m^2/s^2\n");
    assert_eq!(run("disp(convert(1 * unit(\"psi\"), \"kPa\"))"), "6.8948 kPa\n");
    assert_eq!(run("disp(double(90 * unit(\"km/h\"))); disp(unitof(3 * unit(\"N*m\"))); disp(class(unit(\"m\")))"), "90\nN*m\nquantity\n");
    assert_eq!(run("a = [1 2 3] * unit(\"mm\")"), "a (mm) =\n\n   1   2   3\n\n");
    assert_eq!(run("disp([1 2] * unit(\"mm\"))"), "   1   2  (mm)\n");
    assert_eq!(run("disp(isquantity(unit(\"s\"))); disp(isquantity(3))"), "1\n0\n");
    assert_eq!(run("disp(num2str(2.5 * unit(\"A\")))"), "2.5000 A\n");
    assert!(err("convert(unit(\"m\"), \"s\")").contains("cannot convert a length (m) to s"));
    assert!(err("unit(\"furlong\")").contains("unknown unit \"furlong\""));
}

#[test]
fn arithmetic_checks_dimensions() {
    // the right side is converted to the left side's unit
    assert_eq!(run("x = 1 * unit(\"km\") + 500 * unit(\"m\")"), "x = 1.5000 km\n");
    assert_eq!(run("s = 5 * unit(\"km\") / (20 * unit(\"min\")); disp(convert(s, \"km/h\"))"), "15 km/h\n");
    // terms of one dimension merge; units that cancel leave a number
    assert_eq!(run("a = unit(\"km\") * 2 * unit(\"m\")"), "a = 0.0020 km^2\n");
    assert_eq!(run("r = (5 * unit(\"km\")) / (2 * unit(\"m\"))"), "r = 2500\n");
    assert_eq!(run("r = (2 * unit(\"m\"))^2"), "r = 4 m^2\n");
    assert_eq!(run("disp(sqrt(9 * unit(\"m^2\")))"), "3 m\n");
    assert_eq!(run("f = 1 / (2 * unit(\"ms\"))"), "f = 0.5000 1/ms\n");
    assert_eq!(run("v = 90 * unit(\"km/h\"); disp(v > 20 * unit(\"m/s\")); disp(v > 0); disp(-v)"), "1\n1\n-90 km/h\n");
    // angles are dimensionless: functions take them in radians
    assert_eq!(run("disp(sin(30 * unit(\"deg\")))"), "0.5000\n");
    assert_eq!(run("disp(convert(180 * unit(\"deg\"), \"rad\"))"), "3.1416 rad\n");
    assert!(err("unit(\"m\") + unit(\"s\")").contains("cannot add or subtract a length (m) and a time (s)"));
    assert!(err("unit(\"m\") + 1").contains("cannot add a plain number to a length (m) | give the number a unit"));
    assert!(err("unit(\"m\") < unit(\"kg\")").contains("cannot compare"));
    assert!(err("sqrt(unit(\"m\"))").contains("whole powers"));
    assert!(err("exp(unit(\"m\"))").contains("exp does not take a length (m)"));
}

#[test]
fn index_assign_concat_and_functions() {
    assert_eq!(run("a = [1 2 3] * unit(\"m\"); disp(a(2))"), "2 m\n");
    assert_eq!(run("a = [1 2 3] * unit(\"m\"); a(2) = 50 * unit(\"cm\"); disp(a)"), "        1   0.5000        3  (m)\n");
    assert_eq!(run("a = [1 2] * unit(\"m\"); b = [a, 1 * unit(\"km\")]; disp(b)"), "      1      2   1000  (m)\n");
    assert_eq!(run("a = [1 2 3] * unit(\"m\"); disp(sum(a)); disp(max(a)); disp(mean(a)); disp(size(a)); disp(a')"), "6 m\n3 m\n2 m\n   1   3\n   1\n   2\n   3  (m)\n");
    assert_eq!(run("a = [3 1 2] * unit(\"s\"); [s, i] = sort(a); disp(s); disp(i)"), "   1   2   3  (s)\n   2   3   1\n");
    assert_eq!(run("t = linspace(0, 2, 3) * unit(\"s\"); x = 3 * unit(\"m/s\") * t; disp(x)"), "   0   3   6  (m)\n");
    assert_eq!(run("for k = [1 2] * unit(\"V\"), disp(k), end"), "1 V\n2 V\n");
    assert!(err("a = [1 2] * unit(\"m\"); a(1) = 3").contains("cannot store a double in a length (m)"));
    assert!(err("[unit(\"m\"), 2]").contains("cannot put a length (m) and a double in one array"));
    assert!(err("max(unit(\"m\"), 2)").contains("give both values a unit"));
}

#[test]
fn typeset_with_formats() {
    use numera_core::notebook::values::lookup;
    let mut it = Interpreter::new();
    let (_, e) = it.run("v = 90 * unit(\"km/h\"); R = 4.7 * unit(\"kΩ\"); a = [1 2] * unit(\"m/s^2\"); s.m = 3 * unit(\"kg\");");
    assert!(e.is_none(), "{e:?}");
    assert_eq!(lookup(&it, "v").unwrap(), "90\\,\\mathrm{km/h}");
    assert_eq!(lookup(&it, "v:m/s").unwrap(), "25\\,\\mathrm{m/s}");
    assert_eq!(lookup(&it, "v:.1f m/s").unwrap(), "25.0\\,\\mathrm{m/s}");
    assert_eq!(lookup(&it, "R:si").unwrap(), "4.7\\,\\mathrm{k\\Omega}");
    assert_eq!(lookup(&it, "R:.2f Ω").unwrap(), "4700.00\\,\\mathrm{\\Omega}");
    assert_eq!(lookup(&it, "R:.1f MOhm").unwrap(), "0.0\\,\\mathrm{M\\Omega}");
    assert_eq!(lookup(&it, "a").unwrap(), "\\begin{bmatrix} 1 & 2 \\end{bmatrix}\\,\\mathrm{m/s^{2}}");
    assert_eq!(lookup(&it, "s").unwrap(), "\\begin{cases} \\text{m} = 3\\,\\mathrm{kg} \\end{cases}");
    assert!(lookup(&it, "v:kg").unwrap_err().contains("cannot convert a speed in km/h to kg"));
    assert_eq!(run("v = 90 * unit(\"km/h\"); disp(sprintf('v = %tex (%.1f)', v, v))"), "v = $90\\,\\mathrm{km/h}$ (90.0)\n");
    assert_eq!(run("disp(latex(25 * unit(\"m/s\"), \"km/h\"))"), "90\\,\\mathrm{km/h}\n");
}

#[test]
fn temperatures_with_an_offset() {
    // conversions add the offset
    assert_eq!(run("T = 20 * unit(\"°C\"); disp(convert(T, \"K\")); disp(convert(T, \"°F\"))"), "293.1500 K\n68 °F\n");
    assert_eq!(run("disp(convert(300 * unit(\"K\"), \"degC\"))"), "26.8500 degC\n");
    assert_eq!(run("disp(convert(212 * unit(\"℉\"), \"°C\"))"), "100 °C\n");
    assert_eq!(run("disp(convert([0 100] * unit(\"°C\"), \"°F\"))"), "    32   212  (°F)\n");
    // two temperatures: their difference is in Δ°C, and converts by the scale alone
    assert_eq!(run("d = 30 * unit(\"°C\") - 68 * unit(\"°F\")"), "d = 10 Δ°C\n");
    assert_eq!(run("d = 30 * unit(\"°C\") - 20 * unit(\"°C\"); disp(convert(d, \"K\")); disp(convert(d, \"Δ°F\"))"), "10 K\n18 Δ°F\n");
    // a difference, or K, added to a temperature
    assert_eq!(run("T = 20 * unit(\"°C\") + 5 * unit(\"K\")"), "T = 25 °C\n");
    assert_eq!(run("T = 9 * unit(\"Δ°F\") + 20 * unit(\"°C\")"), "T = 25 °C\n");
    assert_eq!(run("T = 20 * unit(\"°C\") - 2 * unit(\"Δ°C\")"), "T = 18 °C\n");
    // comparisons: K is absolute there
    assert_eq!(run("disp(20 * unit(\"°C\") < 300 * unit(\"K\")); disp(50 * unit(\"°F\") > 15 * unit(\"°C\")); disp(unit(\"°C\") > 0)"), "1\n0\n1\n");
    // heat: a difference times a heat capacity
    assert_eq!(run("Q = 4186 * unit(\"J/(kg*K)\") * 2 * unit(\"kg\") * (30 * unit(\"°C\") - 20 * unit(\"°C\"))"), "Q = 83720 J\n");
    // arrays and functions
    assert_eq!(run("T = [20 * unit(\"°C\"), 300 * unit(\"K\")]; disp(double(T))"), "        20   26.8500\n");
    assert_eq!(run("T = [18 22 20] * unit(\"°C\"); m = mean(T), s = std(T), d = diff(T)"), "m = 20 °C\ns = 2 Δ°C\nd (Δ°C) =\n\n    4   -2\n\n");
    assert_eq!(run("disp(latex(21.5 * unit(\"°C\"))); disp(latex(3 * unit(\"Δ°F\")))"), "21.5\\,\\mathrm{^{\\circ}C}\n3\\,\\mathrm{\\Delta ^{\\circ}F}\n");
    // what is refused, and why
    assert!(err("20 * unit(\"°C\") + 30 * unit(\"°C\")").contains("cannot add two temperatures in °C and °C | subtract them"));
    assert!(err("20 * unit(\"°C\") + 5").contains("cannot add a plain number to a temperature in °C | give the number a unit: x * unit(\"Δ°C\")"));
    assert!(err("2 * unit(\"Δ°C\") - 20 * unit(\"°C\")").contains("cannot subtract a temperature"));
    assert!(err("20 * unit(\"°C\") * unit(\"J/K\")").contains("cannot be multiplied or divided by a unit"));
    assert!(err("(20 * unit(\"°C\"))^2").contains("convert it to K first"));
    assert!(err("sum([1 2] * unit(\"°C\"))").contains("cannot be added up"));
    assert!(err("convert(5 * unit(\"Δ°C\"), \"°C\")").contains("a temperature difference in Δ°C cannot become a temperature in °C"));
    assert!(err("convert(5 * unit(\"°C\"), \"Δ°C\")").contains("is not a difference"));
    assert!(err("unit(\"J/°C\")").contains("°C is a temperature on a scale with an offset and cannot be part of \"J/°C\"; use a difference (Δ°C) or K"));
    assert!(err("20 * unit(\"°C\") < 3 * unit(\"Δ°C\")").contains("cannot compare a temperature with a temperature difference"));
}

#[test]
fn tables_keep_units() {
    let out = run("T = table(\"t\", [0; 1] * unit(\"h\"), \"v\", [50; 90] * unit(\"km/h\"), \"name\", \"a,b\")");
    assert!(out.contains("t (h)    v (km/h)    name"), "{out}");
    // a column reads back as a quantity; assigning one keeps its unit
    assert_eq!(run("T = table(\"v\", [50; 90] * unit(\"km/h\")); d = T.v(2) * 2 * unit(\"h\")"), "d = 180 km\n");
    assert_eq!(run("T = table(\"x\", [1; 2]); T.T = [20; 21] * unit(\"°C\"); disp(unitof(T.T)); disp(unitof(T.x))"), "°C\n\n");
    assert_eq!(run("T = table(\"v\", [1; 2] * unit(\"m/s\")); T.v = [3; 4]; disp(isquantity(T.v))"), "0\n");
    // rows and columns taken out keep the units
    assert_eq!(run("T = table(\"a\", [1; 2], \"v\", [1; 2] * unit(\"m/s\")); disp(unitof(head(T, 1).v))"), "m/s\n");
    let tex = run("T = table(\"v\", [50; 90] * unit(\"km/h\")); disp(latex(T))");
    assert!(tex.contains("\\mathbf{\\text{v}}\\;(\\mathrm{km/h})"), "{tex}");
}

#[test]
fn plot_axes_show_units() {
    let figs = |src: &str| {
        let mut it = Interpreter::new();
        let (out, e) = it.run(src);
        assert!(e.is_none(), "{src}: {e:?}\n{out}");
        it.take_figures()
    };
    let f = figs("t = (0:3) * unit(\"s\"); v = [0 1 2 3] * unit(\"km/h\"); plot(t, v); xlabel(\"Time\")");
    assert_eq!((f[0].axis_label(true).as_deref(), f[0].axis_label(false).as_deref()), (Some("Time (s)"), Some("(km/h)")));
    assert!(f[0].to_svg().contains("Time (s)"));
    // under hold on, a speed in m/s goes on the km/h axis converted
    let f = figs("t = [0 1] * unit(\"s\"); plot(t, [0 36] * unit(\"km/h\")); hold on; plot(t, [0 10] * unit(\"m/s\"))");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].series[1].y, vec![0.0, 36.0]);
    // within one call too, and the unit already in the label is not repeated
    let f = figs("plot([0 1], [0 1] * unit(\"m\"), [0 1], [0 1] * unit(\"cm\"), \"ylabel\", \"Height [m]\")");
    assert_eq!(f[0].series[1].y, vec![0.0, 0.01]);
    assert_eq!(f[0].axis_label(false).as_deref(), Some("Height [m]"));
    // limits in any unit of the axis
    let f = figs("plot([0 60] * unit(\"min\"), [1 2]); xlim([0 2] * unit(\"h\"))");
    assert_eq!(f[0].xlim, Some((0.0, 120.0)));
    // a table column with a unit
    let f = figs("T = table(\"t\", [0; 1] * unit(\"s\"), \"T\", [20; 25] * unit(\"°C\")); plot(T, \"t\", \"T\")");
    assert_eq!((f[0].axis_label(true).as_deref(), f[0].axis_label(false).as_deref()), (Some("t (s)"), Some("T (°C)")));
    assert!(err("plot([0 1], [0 1] * unit(\"m\"), [0 1], [0 1] * unit(\"s\"))").contains("the y axis shows a length (m); cannot plot a time (s) on it too"));
    assert!(err("plot([0 1], [0 1] * unit(\"m\")); hold on; plot([0 1], [2 3] * unit(\"kg\"))").contains("cannot add a mass (kg) to it under hold on"));
}

#[test]
fn stacking_and_joining_tables_with_units() {
    let ab = "A = table(\"t\", [0; 1] * unit(\"h\"), \"v\", [50; 90] * unit(\"km/h\")); B = table(\"v\", [10] * unit(\"m/s\"), \"t\", [30] * unit(\"min\"));";
    // stacking matches columns by name and converts to the first table's units
    assert_eq!(run(&format!("{ab} C = [A; B]; disp(C.t'); disp(C.v'); disp(colnames(C))")), "        0        1   0.5000  (h)\n   50   90   36  (km/h)\nt, v\n");
    assert_eq!(run(&format!("{ab} C = vertcat(A, B); disp(height(C))")), "3\n");
    assert!(err("A = table(\"x\", [1] * unit(\"m\")); B = table(\"x\", [1] * unit(\"s\")); [A; B]").contains("column `x`: cannot convert a time (s) to m"));
    assert!(err("A = table(\"x\", [1] * unit(\"m\")); B = table(\"x\", 1); [A; B]").contains("column `x` is in m in one table but has no unit in the other"));
    assert!(err("A = table(\"x\", 1); B = table(\"y\", 1); [A; B]").contains("table 2 has the columns y, but table 1 has x"));
    assert!(err("A = table(\"x\", 1); [A; 5]").contains("cannot put a table and a double in one array"));
    // side by side keeps both tables' units
    assert_eq!(run("A = table(\"x\", [1; 2] * unit(\"m\")); B = table(\"y\", [3; 4] * unit(\"s\")); C = [A, B]; disp(unitof(C.y)); D = horzcat(A, B); disp(width(D))"), "s\n2\n");
    assert!(err("A = table(\"x\", [1; 2]); [A, A]").contains("both tables have a column `x`"));
    // a key in cm finds the row in m; the other table's columns keep their units
    let j = "A = table(\"d\", [1; 2] * unit(\"m\"), \"n\", [10; 20]); B = table(\"d\", [200; 100] * unit(\"cm\"), \"F\", [5; 7] * unit(\"kN\"));";
    assert_eq!(run(&format!("{j} C = innerjoin(A, B); disp(C.n'); disp(C.F')")), "   10   20\n   7   5  (kN)\n");
    assert_eq!(run(&format!("{j} C = join(A, B, \"d\"); disp(unitof(C.d)); disp(unitof(C.F))")), "m\nkN\n");
    assert!(err("A = table(\"d\", [1] * unit(\"m\")); B = table(\"d\", [1] * unit(\"s\"), \"y\", 2); innerjoin(A, B)").contains("column `d`: cannot convert"));
}

#[test]
fn units_in_csv_files() {
    let dir = std::env::temp_dir().join(format!("numera-units-csv-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = |n: &str| dir.join(n).display().to_string().replace('\\', "/");
    // written with the unit in the header, read back as quantities
    let w = f("speeds.csv");
    run(&format!("T = table(\"t\", [0; 1] * unit(\"s\"), \"v\", [3; 4] * unit(\"km/h\"), \"who\", \"a,b\"); writetable(T, \"{w}\")"));
    assert_eq!(std::fs::read_to_string(&w).unwrap(), "t (s),v (km/h),who\n0,3,a\n1,4,b\n");
    assert_eq!(run(&format!("T = readtable(\"{w}\"); disp(colnames(T)); disp(unitof(T.v)); disp(isquantity(T.who))")), "t, v, who\nkm/h\n0\n");
    // a row of units under the header; brackets that are not a unit stay in the name
    let r = f("rows.csv");
    std::fs::write(&r, "time,T,price (EUR),name\ns,°C,,\n0,20,3,x\n60,21,4,y\n").unwrap();
    assert_eq!(run(&format!("T = readtable(\"{r}\"); disp(colnames(T)); disp(unitof(T.T)); disp(height(T))")), "time, T, price_EUR, name\n°C\n2\n");
    let b = f("brackets.csv");
    std::fs::write(&b, "x [mm],y\n1,2\n").unwrap();
    assert_eq!(run(&format!("T = readtable(\"{b}\"); disp(unitof(T.x)); disp(isquantity(T.y))")), "mm\n0\n");
    // or say them
    assert_eq!(run(&format!("T = readtable(\"{b}\", \"VariableUnits\", [\"cm\" \"N\"]); disp(unitof(T.x)); disp(unitof(T.y))")), "cm\nN\n");
    assert_eq!(run(&format!("T = readtable(\"{b}\", \"VariableUnits\", \",kg\"); disp(isquantity(T.x)); disp(unitof(T.y))")), "0\nkg\n");
    assert!(err(&format!("readtable(\"{b}\", \"VariableUnits\", [\"m\"])")).contains("1 units for 2 columns"));
    assert!(err(&format!("readtable(\"{r}\", \"VariableUnits\", [\"\" \"\" \"\" \"m\"])")).contains("column `name` holds text values, which cannot have a unit"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn groupsummary_keeps_units() {
    let t = "T = table(\"g\", [1; 1; 2], \"T\", [20; 22; 30] * unit(\"°C\"), \"d\", [1; 3; 5] * unit(\"m\"));";
    // the key keeps its unit; mean, min, max and sum keep the column's; std and range of a
    // temperature are differences; var is squared; GroupCount has none
    assert_eq!(
        run(&format!("{t} S = groupsummary(T, \"g\", \"mean, sum, std, var, range\", \"T, d\"); disp(unitof(S.mean_T)); disp(unitof(S.mean_d)); disp(unitof(S.sum_d)); disp(unitof(S.std_T)); disp(unitof(S.var_d)); disp(unitof(S.range_T)); disp(class(S.GroupCount)); disp(class(S.sum_T))")),
        "°C\nm\nm\nΔ°C\nm^2\nΔ°C\ndouble\ndouble\n"
    );
    assert_eq!(run(&format!("{t} S = groupsummary(T, \"g\", \"max\"); disp(S.max_d')")), "   3   5  (m)\n");
    // a key with a unit keeps it
    assert_eq!(run("T = table(\"k\", [1; 1; 2] * unit(\"kg\"), \"x\", [1; 2; 3]); S = groupsummary(T, \"k\"); disp(unitof(S.k))"), "kg\n");
}
