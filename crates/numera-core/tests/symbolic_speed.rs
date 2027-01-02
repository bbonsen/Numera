//! Large formulas and fast evaluation: very long sums in `str2sym`, and functions from
//! `matlabFunction` that compute shared parts once.

use numera_core::Interpreter;

fn run(src: &str) -> String {
    Interpreter::new().eval(src).unwrap_or_else(|e| panic!("{src}\n{e}")).trim().to_string()
}
fn fails(src: &str) -> String {
    Interpreter::new().eval(src).expect_err(src).to_string()
}

#[test]
fn a_very_long_sum_is_read() {
    // 15,000 terms with signs, exponents (1e-3), names that end in e, and parentheses
    let out = run(r#"
        t = strings(1, 15000);
        for k = 1:15000
            if mod(k, 3) == 0, s = "-"; else, s = "+"; end
            t(k) = s + k + "*x^2*(y - 3)*1e-3" + " - 2*de" + "+ e";
        end
        f = str2sym(join(t, " "));
        k = 1:15000; c = sum(k.*(1 - 2*(mod(k, 3) == 0)))/1000;
        g = matlabFunction(f);
        v = g(0.5, 0.25, 2, 7);
        w = c*2^2*(7 - 3) - 2*0.5*15000 + 0.25*15000;
        disp(abs(v - w) < 1e-9*abs(w))
        d = diff(f, sym("x"));
        disp(isequal(expand(d), expand(sym(2)*sym(round(1000*c))/1000*sym("x")*(sym("y") - 3))))
    "#);
    assert_eq!(out.split_whitespace().collect::<Vec<_>>(), ["1", "1"], "{out}");
}

#[test]
fn a_sum_of_many_different_terms() {
    let out = run(r#"
        a = compose("%d*sin(%d*x)*y", (1:12000)', (1:12000)');
        f = str2sym(join(a, "+")); F = matlabFunction(f);
        k = 1:12000; x = [0.1; 0.7; 2.5]; want = zeros(3, 1);
        for i = 1:3, want(i) = 3*sum(k.*sin(k*x(i))); end
        disp(max(abs(F(x, 3) - want)) < 1e-5)
    "#);
    assert_eq!(out, "1");
}

#[test]
fn long_text_that_is_not_a_sum_keeps_its_message() {
    let e = fails(r#"str2sym(join(repmat("x", 1, 12000), "*"))"#);
    assert!(e.contains("too long"), "{}", &e[e.len().saturating_sub(300)..]);
}

#[test]
fn a_function_of_a_formula_keeps_its_shapes_and_types() {
    let out = run(r#"
        syms x y
        f = matlabFunction([x + y, x*y], "Vars", [x y]);
        disp(size(f([1; 2; 3], 2)))
        disp(size(f(1, 2)))
        g = matlabFunction(sqrt(x));
        disp(g(-4) == 2i)
        disp(class(g(single(4))))
        h = matlabFunction(x^2 + 1);
        disp(h(int32(3)) == 10)
        disp(func2str(h))
    "#);
    let lines: Vec<String> = out.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect();
    assert_eq!(&lines[..5], ["3 2", "1 2", "1", "single", "1"], "{out}");
    assert!(fails("syms x y; f = matlabFunction(x + y); f([1 2 3], [1 2])").contains("Size mismatch"));
}

#[test]
fn a_power_is_the_same_for_one_number_and_for_many() {
    let out = run(r#"
        x = [-3.7 -1.1 0 0.3 1/3 7.7 1e200 1e-200]; ok = true;
        for p = [-2 -1 0 1 2 3 4 5]
            v = x.^p;
            for k = 1:numel(x), ok = ok && v(k) == x(k)^p && v(k) == x(k).^p; end
        end
        disp(ok); disp(isequal([1 2 3; -4 5 6].^3, [1 8 27; -64 125 216])); disp(isequal((1:5).^2, [1 4 9 16 25]))
    "#);
    assert_eq!(out.split_whitespace().collect::<Vec<_>>(), ["1", "1", "1"], "{out}");
}
