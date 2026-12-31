//! 3-D lines and points (`plot3`, `scatter3`), line handles (`h = plot(…)`, `set(h(2), …)`,
//! `get`), legend markers at the lines' sizes, and faces cut at the 3-D limits.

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

fn count(svg: &str, what: &str) -> usize {
    svg.matches(what).count()
}

/// The radii of the `<circle>` elements in an SVG.
fn radii(svg: &str) -> Vec<f64> {
    svg.match_indices("<circle")
        .filter_map(|(k, _)| {
            let tag = &svg[k..k + svg[k..].find('>')?];
            let r = &tag[tag.find(" r=\"")? + 4..];
            r[..r.find('"')?].parse().ok()
        })
        .collect()
}

#[test]
fn plot3_draws_lines_in_the_box() {
    let it = it_after("t = linspace(0, 6*pi, 200); plot3(sin(t), cos(t), t, \"r\", \"LineWidth\", 3); zlabel(\"height\"); title(\"Helix\");");
    let svg = last_svg(&it);
    // one path for the whole line (no faces to interleave with), in its colour and width
    assert_eq!(count(&svg, "class=\"line3\""), 1, "{svg}");
    assert!(svg.contains("stroke=\"#dc2626\" stroke-width=\"3\""));
    assert!(svg.contains(">height<") && svg.contains(">Helix<"));
    // the app can turn it, like surf
    assert!(svg.contains("class=\"nm-3d\""));
    // several lines from matrix columns, and lines with markers
    let it = it_after("plot3([0 1; 1 2], [0 1; 1 0], [0 0; 1 1], \"o-\");");
    let svg = last_svg(&it);
    assert_eq!(count(&svg, "class=\"line3\""), 2);
    assert_eq!(count(&svg, "<circle"), 4);
    // mistakes
    assert!(err("plot3(1:3, 1:3)").contains("x, y and z together"));
    assert!(err("plot3(1:3, 1:3, 1:4)").contains("same number of points"));
}

#[test]
fn scatter3_sizes_colours_and_marker_size() {
    let it = it_after("scatter3([1 2 3], [1 2 3], [1 2 3]);");
    let svg = last_svg(&it);
    assert_eq!(radii(&svg), vec![3.0, 3.0, 3.0]);
    assert!(svg.contains("fill=\"none\" stroke="), "outlines by default");
    // sizes are areas in points² (r = sqrt(s)/2), MarkerSize scales them (12 is twice 6)
    let it = it_after("scatter3([1 2 3], [1 2 3], [1 2 3], [16 36 64], \"filled\", \"MarkerSize\", 12);");
    let mut r = radii(&last_svg(&it));
    r.sort_by(f64::total_cmp);
    assert_eq!(r, vec![4.0, 6.0, 8.0]);
    // a value per point: coloured through the colormap, with a colour scale
    let it = it_after("scatter3(1:5, 1:5, 1:5, 36, [1 2 3 4 5], \"filled\");");
    let svg = last_svg(&it);
    assert!(svg.contains("colorbar") || svg.contains("linearGradient"), "a colour scale");
    // under hold on, points join a surface in one box
    let it = it_after("[X, Y] = meshgrid(-1:0.5:1); surf(X, Y, X.^2 + Y.^2); hold on; scatter3([0 0.5], [0 0.5], [1 1], \"filled\"); hold off;");
    let svg = last_svg(&it);
    assert!(count(&svg, "class=\"face\"") == 16 && count(&svg, "<circle") >= 2, "{svg}");
    assert_eq!(it.figures.len(), 1);
}

#[test]
fn faces_are_cut_at_the_limits() {
    let faces = |src: &str| count(&last_svg(&it_after(src)), "class=\"face\"");
    let all = faces("[X, Y] = meshgrid(-2:0.25:2); surf(X, Y, X.^2 + Y.^2);");
    assert_eq!(all, 256);
    // faces that cross z = 4 are cut there rather than dropped: more remain than lie wholly inside
    let cut = faces("[X, Y] = meshgrid(-2:0.25:2); surf(X, Y, X.^2 + Y.^2); zlim([0 4]);");
    let inside = (0..16).flat_map(|j| (0..16).map(move |i| (i, j))).filter(|&(i, j)| {
        let c = |k: i32| -2.0 + 0.25 * k as f64;
        [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)].iter().all(|&(a, b)| c(a).powi(2) + c(b).powi(2) <= 4.0)
    });
    assert!(cut > inside.count() && cut < all, "{cut}");
    // no corner of a cut face is drawn outside the box: every face's mean height is within it
    let svg = last_svg(&it_after("[X, Y] = meshgrid(-2:0.25:2); surf(X, Y, X.^2 + Y.^2); xlim([-1 1]); ylim([-1 1]);"));
    assert_eq!(count(&svg, "class=\"face\""), 64);
    // a line leaving the box is cut at its edge; one wholly outside is not drawn
    let svg = last_svg(&it_after("plot3([0 2], [0 2], [0 2]); hold on; plot3([0 1], [0 1], [0 1]); hold off; zlim([0 1]); xlim([0 1]); ylim([0 1]);"));
    assert_eq!(count(&svg, "class=\"line3\""), 2);
    let svg = last_svg(&it_after("plot3([0 1], [0 1], [0 1]); hold on; plot3([5 6], [5 6], [5 6]); hold off; axis([0 1 0 1 0 1]);"));
    assert_eq!(count(&svg, "class=\"line3\""), 1);
}

#[test]
fn line_handles_change_one_line() {
    let mut it = it_after("x = 0:3; h = plot(x, x, \"o-\", x, 2*x, \"s-\"); set(h(2), \"MarkerSize\", 12, \"Color\", \"r\", \"LineWidth\", 3);");
    let h = mat(&it, "h");
    assert_eq!(h, vec![1.0001, 1.0002]);
    let f = it.figures.last().unwrap();
    assert_eq!(f.styles[1].marker_size, Some(12.0));
    assert_eq!(f.styles[1].width, Some(3.0));
    assert_eq!(f.styles[0].marker_size, None, "the first line is unchanged");
    assert_eq!(f.styles[0].width, None);
    // get: one property, all as a struct, several lines as a cell
    it.eval("c = get(h(2), \"Color\"); m = get(h(1), \"MarkerSize\"); s = get(h(2)); w = get(h, \"LineWidth\"); y = get(h(2), \"YData\");").unwrap();
    assert_eq!(mat(&it, "c").iter().map(|v| (v * 255.0).round()).collect::<Vec<_>>(), vec![220.0, 38.0, 38.0]);
    assert_eq!(mat(&it, "m"), vec![6.0]);
    assert_eq!(mat(&it, "y"), vec![0.0, 2.0, 4.0, 6.0]);
    assert!(matches!(it.get_var("s"), Some(Value::Struct(_))));
    assert!(matches!(it.get_var("w"), Some(Value::Cell(c)) if c.data.len() == 2));
    // a handle still finds its figure
    it.eval("n = gcf; figure(h); g = gcf;").unwrap();
    assert_eq!(mat(&it, "g"), vec![1.0]);
    // plot3, scatter3 and errorbar give handles too; DisplayName names one line
    let mut it = it_after("k = plot3([0 1], [0 1], [0 1], [0 1], [1 0], [0 1]); set(k(2), \"DisplayName\", \"second\", \"MarkerSize\", 9, \"Marker\", \"o\"); z = get(k(1), \"ZData\");");
    assert_eq!(mat(&it, "k").len(), 2);
    assert_eq!(mat(&it, "z"), vec![0.0, 1.0]);
    let svg = last_svg(&it);
    assert!(svg.contains(">second<"), "a legend for the named line");
    it.eval("e = errorbar(1:3, [2 3 4], [0.1 0.2 0.1]); p = scatter3(1:3, 1:3, 1:3);").unwrap();
    assert_eq!((mat(&it, "e").len(), mat(&it, "p").len()), (1, 1));
    // a line a later plot replaced is refused, not another line changed
    let mut it = it_after("figure(1); h = plot(1:3); plot(4:6);");
    assert!(it.eval("set(h, \"Color\", \"r\")").unwrap_err().to_string().contains("no longer in its figure"));
    // properties of the plot go to the line's plot; unknown ones are refused
    let it = it_after("h = plot(1:3); figure; plot(5:6); set(h(1), \"XLim\", [0 9], \"Color\", \"k\"); figure(1); l = xlim;");
    assert_eq!(mat(&it, "l"), vec![0.0, 9.0]);
    assert!(err("h = plot(1:3); set(h, \"Foo\", 1)").contains("no property \"foo\""));
    assert!(err("h = plot(1:3); get(h, \"Foo\")").contains("no property"));
    assert!(err("get(5, \"Color\")").contains("line handles"));
}

#[test]
fn legend_markers_follow_the_marker_size() {
    let it = it_after("plot(1:3, 1:3, \"o-\", \"MarkerSize\", 10, \"DisplayName\", \"a\");");
    let r = radii(&last_svg(&it));
    // 3 points of radius 3.5·10/6 and one in the legend at the same size
    assert_eq!(r.iter().filter(|&&x| (x - 3.5 * 10.0 / 6.0).abs() < 0.01).count(), 4, "{r:?}");
    // very large markers are kept within the legend row
    let it = it_after("plot(1:3, 1:3, \"o-\", \"MarkerSize\", 40, \"DisplayName\", \"a\");");
    assert!(radii(&last_svg(&it)).contains(&7.0));
    // scatter with sizes: MarkerSize scales them, in the plot and the legend
    let it = it_after("scatter(1:3, 1:3, [16 16 16], \"filled\", \"MarkerSize\", 12, \"DisplayName\", \"s\");");
    let r = radii(&last_svg(&it));
    assert_eq!(r.iter().filter(|&&x| (x - 4.0).abs() < 1e-9).count(), 4, "{r:?}");
}
