//! The common plot options (Color, LineWidth, LineStyle, Marker, MarkerSize, FaceColor,
//! FaceAlpha, EdgeColor, DisplayName): each either changes the picture or is refused, never
//! silently ignored.
use numera_core::Interpreter;

fn svg(code: &str) -> String {
    let mut it = Interpreter::new();
    it.eval(code).unwrap_or_else(|e| panic!("{code}: {e}"));
    it.figures.last().expect("a figure").to_svg()
}

fn err(code: &str) -> String {
    let mut it = Interpreter::new();
    it.eval(code).expect_err(code).to_string()
}

fn quiver_path(s: &str) -> &str {
    let k = s.find(r#"<path class="quiver""#).expect("arrows");
    &s[k..k + s[k..].find("/>").unwrap()]
}

#[test]
fn quiver_takes_colour_width_style_and_a_line_spec() {
    let s = svg(r#"[X, Y] = meshgrid(-1:1); quiver(X, Y, -Y, X, "Color", "r", "LineWidth", 2)"#);
    let p = quiver_path(&s);
    assert!(p.contains(r##"stroke="#dc2626""##) && p.contains(r#"stroke-width="2""#), "{p}");
    let s = svg(r#"[X, Y] = meshgrid(-1:1); quiver(X, Y, -Y, X, "g--")"#);
    assert!(quiver_path(&s).contains("stroke-dasharray"));
    assert!(err(r#"quiver(1, 1, 1, 1, "Marker", "o")"#).contains("Marker"));
}

#[test]
fn quiver_gives_a_handle_with_dot_properties() {
    let mut it = Interpreter::new();
    it.eval(r#"[X, Y] = meshgrid(-1:1); h = quiver(X, Y, -Y, X); h.Color = "m"; h.LineWidth = 3; w = h.LineWidth;"#).unwrap();
    assert_eq!(it.get_var("w").unwrap().as_scalar().unwrap(), 3.0);
    let p = it.figures.last().unwrap().to_svg();
    let p = quiver_path(&p).to_string();
    assert!(p.contains(r#"stroke-width="3""#), "{p}");
}

#[test]
fn line_handles_read_and_set_with_dots() {
    let mut it = Interpreter::new();
    it.eval(r#"p = plot(1:3); p.LineWidth = 4; w = p.LineWidth;"#).unwrap();
    assert_eq!(it.get_var("w").unwrap().as_scalar().unwrap(), 4.0);
}

#[test]
fn bars_and_bins_take_face_and_edge_options() {
    let s = svg(r#"bar([1 3 2], "FaceColor", "r", "EdgeColor", "k", "LineWidth", 2)"#);
    assert!(s.contains(r##"fill="#dc2626""##) && s.contains(r#"stroke-width="2""#));
    let s = svg(r#"histogram([1 2 2 3 3 3], "FaceColor", "g", "EdgeColor", "none", "DisplayName", "zq"); legend show"#);
    assert!(s.contains("#16a34a") && s.contains("zq"));
    assert!(err(r#"bar([1 2], "Marker", "o")"#).contains("Marker"));
    assert!(err(r#"histogram([1 2], "LineStyle", "--")"#).contains("LineStyle"));
}

#[test]
fn contour_lines_take_colour_width_and_style() {
    let s = svg(r#"contour(magic(4), "Color", "k", "LineWidth", 3, "LineStyle", "--")"#);
    let k = s.find(r#"class="contour""#).unwrap();
    let p = &s[k..k + 300.min(s.len() - k)];
    assert!(p.contains(r#"stroke-width="3""#) && p.contains("stroke-dasharray"), "{p}");
    assert!(err(r#"imagesc(magic(3), "Color", "r")"#).contains("Color"));
}

#[test]
fn surfaces_take_edge_colour_width_and_their_own_colour_data() {
    let plain = svg("surf(magic(6))");
    let none = svg(r#"surf(magic(6), "EdgeColor", "none")"#);
    assert!(plain.contains(r#"stroke-opacity="0.25""#) && !none.contains(r#"stroke-opacity="0.25""#));
    let s = svg(r#"surf(magic(6), "EdgeColor", "k", "LineWidth", 2)"#);
    assert!(s.contains(r#"stroke-width="2""#));
    // surf(X, Y, Z, C): the colours follow C, not the heights
    let by_height = svg("[X, Y] = meshgrid(1:6); surf(X, Y, X + Y)");
    let by_c = svg("[X, Y] = meshgrid(1:6); surf(X, Y, X + Y, X - Y)");
    assert_ne!(by_height, by_c);
    assert!(err("[X, Y] = meshgrid(1:6); surf(X, Y, X + Y, ones(2))").contains("C is 2×2"));
    assert!(err(r#"surf(magic(6), "Marker", "o")"#).contains("Marker"));
}

#[test]
fn functions_without_a_use_for_an_option_refuse_it() {
    for code in [
        r#"pie([1 2 3], "Color", "r")"#,
        r#"boxplot([1 2 3]', "FaceColor", "r")"#,
        r#"heatmap(magic(3), "LineWidth", 2)"#,
        r#"scatter(1:3, 1:3, "LineStyle", "--")"#,
        r#"scatter3(1:3, 1:3, 1:3, "LineWidth", 2)"#,
        r#"fill([0 1 1], [0 0 1], "r", "Marker", "o")"#,
        r#"xregion(1, 2, "DisplayName", "band")"#,
    ] {
        let e = err(code);
        assert!(e.contains("has no"), "{code}: {e}");
    }
}

#[test]
fn the_rest_now_draw_what_they_are_given() {
    assert!(svg(r#"boxplot([1 2 3 4 9]', "Color", "r")"#).contains("#dc2626"));
    assert!(svg(r#"errorbar(1:3, 1:3, [1 1 1], "Marker", "s")"#).contains("<rect"));
    assert!(svg(r#"stem(1:3, 1:3, "LineStyle", "--")"#).contains("stroke-dasharray"));
    assert!(svg(r#"fill([0 1 1], [0 0 1], "r", "LineWidth", 3)"#).contains(r#"stroke-width="3""#));
    assert!(svg(r#"xline(2, "DisplayName", "limit")"#).contains("limit"));
}

#[test]
fn dotted_arrows_and_contours_stay_valid_svg() {
    for code in [r#"quiver(1:2, 1:2, [1 1], [1 0], "b:")"#, r#"contour(magic(4), "LineStyle", ":")"#] {
        let s = svg(code);
        for tag in s.split('<') {
            assert!(tag.matches("stroke-linecap=").count() <= 1, "{code}: <{tag}");
        }
    }
}
