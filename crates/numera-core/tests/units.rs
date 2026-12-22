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
