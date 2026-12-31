//! Marker sizes (`"MarkerSize"`, `set`) and axis limits (`xlim`, `ylim`, `zlim`, `axis`) in
//! 2-D and 3-D plots; and a table indexed with a cell of column names.

use numera_core::value::Value;
use numera_core::Interpreter;

fn it_after(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    it
}

fn last_svg(it: &Interpreter) -> String {
    it.figures.last().expect("a figure").to_svg()
}

fn err(src: &str) -> String {
    let mut it = Interpreter::new();
    it.eval(src).expect_err(src).to_string()
}

fn mat(it: &Interpreter, name: &str) -> Vec<f64> {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).to_matrix().unwrap().data.into_vec()
}

/// The radii of the `<circle>` elements in an SVG.
fn radii(svg: &str) -> Vec<f64> {
    svg.match_indices("<circle").filter_map(|(k, _)| {
        let tag = &svg[k..k + svg[k..].find('>')?];
        let r = &tag[tag.find(" r=\"")? + 4..];
        r[..r.find('"')?].parse().ok()
    })
    .collect()
}

#[test]
fn marker_size_scales_markers() {
    // the default stays as it was: 6 points draws a radius of 3.5 pixels
    let it = it_after("plot(1:5, (1:5).^2, \"o-\");");
    assert!(radii(&last_svg(&it)).contains(&3.5));
    let it = it_after("plot(1:5, (1:5).^2, \"o-\", \"MarkerSize\", 12);");
    let r = radii(&last_svg(&it));
    assert!(r.iter().filter(|&&x| x == 7.0).count() >= 5, "{r:?}");
    // scatter, stem and error bars take it too
    for (src, want) in [
        ("scatter(1:4, 1:4, \"MarkerSize\", 3);", 1.5),
        ("stem(1:4, 1:4, \"MarkerSize\", 12);", 7.0),
        ("errorbar(1:4, 1:4, 0.1 * (1:4), \"MarkerSize\", 12);", 5.0),
    ] {
        let it = it_after(src);
        let r = radii(&last_svg(&it));
        assert!(r.iter().filter(|&&x| (x - want).abs() < 1e-9).count() >= 4, "{src}: {r:?}");
    }
    assert!(err("plot(1:3, \"MarkerSize\", -1)").contains("between 0 and 100"));
    assert!(err("plot(1:3, \"MarkerSize\", \"big\")").contains("number of points"));
}

#[test]
fn set_changes_the_current_plot_of_a_figure() {
    let it = it_after("f = plot(1:5, 1:5, \"s\"); g = figure(); plot(1:3); set(f, \"MarkerSize\", 12, \"XLim\", [0 10], \"Title\", \"T\"); n = gcf; xl = xlim;");
    assert_eq!(mat(&it, "n"), vec![1.0], "set makes figure f current");
    assert_eq!(mat(&it, "xl"), vec![0.0, 10.0]);
    let f = it.figures.iter().find(|f| f.number == 1).unwrap();
    assert_eq!(f.styles[0].marker_size, Some(12.0));
    assert_eq!(f.title.as_deref(), Some("T"));
    // gca works as the current plot
    let it = it_after("plot(1:3); set(gca, \"YLim\", [-1 5]); yl = ylim; set(gca, \"YLim\", \"auto\"); y2 = ylim;");
    assert_eq!(mat(&it, "yl"), vec![-1.0, 5.0]);
    assert!(mat(&it, "y2").is_empty());
    assert!(err("plot(1:3); set(gcf, \"Bogus\", 1)").contains("set cannot change \"bogus\""));
    assert!(err("plot(1:3); set(gcf, \"MarkerSize\")").contains("property/value pairs"));
    assert!(err("plot(1:3); set(7, \"MarkerSize\", 3)").contains("no figure 7"));
}

#[test]
fn limits_in_two_and_three_dimensions() {
    let it = it_after("plot(1:10); xlim([2 4]); ylim([0 20]); a = xlim; b = ylim; xlim(\"auto\"); c = xlim; axis([0 1 2 3]); d = ylim;");
    assert_eq!(mat(&it, "a"), vec![2.0, 4.0]);
    assert_eq!(mat(&it, "b"), vec![0.0, 20.0]);
    assert!(mat(&it, "c").is_empty());
    assert_eq!(mat(&it, "d"), vec![2.0, 3.0]);
    assert!(err("plot(1:3); xlim([3 1])").contains("lo < hi"));
    assert!(err("plot(1:3); zlim(\"wide\")").contains("[lo hi] or \"auto\""));
    assert!(err("plot(1:3); axis([1 2 3])").contains("four or six numbers"));

    // a surface: limits fix the box and leave out the faces outside it
    let faces = |src: &str| last_svg(&it_after(src)).matches("class=\"face\"").count();
    let surf = "[X, Y] = meshgrid(-2:0.25:2); surf(X, Y, X.^2 + Y.^2);";
    let all = faces(surf);
    assert_eq!(all, 256);
    let some = faces(&format!("{surf} zlim([0 4]);"));
    assert!(some > 50 && some < all, "{some}");
    assert!(faces(&format!("{surf} xlim([-1 2]); zlim([0 4]);")) < some);
    // axis with six numbers sets z too; axis auto clears all three
    let it = it_after(&format!("{surf} axis([-2 2 -2 2 0 4]); z = zlim; axis auto; z2 = zlim;"));
    assert_eq!(mat(&it, "z"), vec![0.0, 4.0]);
    assert!(mat(&it, "z2").is_empty());
    // the option form, and the tick labels follow the limits
    let svg = last_svg(&it_after(&format!("{surf} zlim([0 20]);")));
    assert!(svg.contains(">20</text>"), "a tick at the new top");
    assert_eq!(faces("[X, Y] = meshgrid(-2:0.25:2); surf(X, Y, X.^2 + Y.^2, \"zlim\", [0 4]);"), some);
}

#[test]
fn table_columns_from_a_cell_of_names() {
    let it = it_after("T = table(\"a\", [1; 2], \"b\", [3; 4], \"c\", [5; 6]); U = T(:, {'c', 'a'}); V = T(2, {'b'});");
    match it.get_var("U") {
        Some(Value::Table(t)) => assert_eq!(t.names, vec!["c", "a"]),
        v => panic!("{v:?}"),
    }
    match it.get_var("V") {
        Some(Value::Table(t)) => assert_eq!((t.names.clone(), t.nrows()), (vec!["b".to_string()], 1)),
        v => panic!("{v:?}"),
    }
    assert!(err("T = table(\"a\", [1; 2]); T(:, {'nope'})").contains("nope"));
    assert!(err("T = table(\"a\", [1; 2]); T(:, {1})").contains("holds text"));
}
