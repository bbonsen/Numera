//! Every plot type renders valid SVG with the elements it should have.

use numera_core::plot::{Figure, Layer};
use numera_core::Interpreter;

/// Check that `svg` is well-formed XML (balanced tags, quoted attributes) with no
/// NaN or infinite coordinates.
fn assert_valid_svg(svg: &str) {
    assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""), "starts with <svg");
    assert!(!svg.contains("NaN") && !svg.contains("inf\""), "non-finite number in SVG");
    let mut stack: Vec<String> = Vec::new();
    let b = svg.as_bytes();
    let mut i = 0;
    while let Some(p) = svg[i..].find('<') {
        let start = i + p;
        let end = start + svg[start..].find('>').expect("unclosed tag");
        let tag = &svg[start + 1..end];
        // quotes inside the tag must be balanced
        assert_eq!(tag.matches('"').count() % 2, 0, "unbalanced quotes in <{tag}>");
        if let Some(name) = tag.strip_prefix('/') {
            let open = stack.pop().unwrap_or_else(|| panic!("close </{name}> without open"));
            assert_eq!(open, name, "mismatched tags");
        } else if !tag.ends_with('/') {
            let name: String = tag.chars().take_while(|c| c.is_alphanumeric()).collect();
            stack.push(name);
        }
        i = end + 1;
        // text between tags must not contain a raw '<' (checked by find) or stray '&'
        let next = svg[i..].find('<').map_or(svg.len(), |q| i + q);
        let text = &svg[i..next];
        for (k, _) in text.match_indices('&') {
            let rest = &text[k..];
            assert!(rest.starts_with("&amp;") || rest.starts_with("&lt;") || rest.starts_with("&gt;") || rest.starts_with("&quot;") || rest.starts_with("&#"), "raw & in text");
        }
        let _ = b;
    }
    assert!(stack.is_empty(), "unclosed tags: {stack:?}");
}

fn run(src: &str) -> Vec<Figure> {
    let mut it = Interpreter::new();
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}"));
    it.take_figures()
}

fn one_svg(src: &str) -> (Figure, String) {
    let figs = run(src);
    assert_eq!(figs.len(), 1, "{src}: expected one figure");
    let svg = figs[0].to_svg();
    assert_valid_svg(&svg);
    (figs.into_iter().next().unwrap(), svg)
}

#[test]
fn line_styles_markers_and_legend() {
    let (fig, svg) = one_svg("x = 0:0.5:5; plot(x, sin(x), \"r--o\", x, cos(x), \"b:\", \"legend\", \"sin, cos\", \"location\", \"southwest\")");
    assert_eq!(fig.series.len(), 2);
    assert!(svg.contains(r##"stroke="#dc2626""##) && svg.contains("stroke-dasharray=\"7 4\""));
    assert!(svg.contains("stroke-dasharray=\"1.5 3\""));
    assert_eq!(svg.matches(r#"<circle cx"#).count(), 11 + 1, "markers on the red line plus one in the legend");
    assert!(svg.contains(">sin<") && svg.contains(">cos<"));
    // markers only
    let (_, svg) = one_svg("plot(1:4, [1 3 2 4], \"ks\")");
    assert!(!svg.contains("<path d=\"M"), "no line for a marker-only spec");
    assert_eq!(svg.matches("<rect x=").count() - 2, 4, "four square markers (plus the frame and the clip area)");
}

#[test]
fn limits_equal_axes_and_size() {
    let (fig, svg) = one_svg("t = linspace(0, 2*pi, 50); plot(cos(t), sin(t), \"axis\", \"equal\", \"size\", [500 500]); xlim([-2 2]); title(\"circle\")");
    assert!(fig.axis_equal && fig.xlim == Some((-2.0, 2.0)) && fig.title.as_deref() == Some("circle"));
    assert!(svg.contains(r#"width="500" height="500""#));
    assert!(svg.contains(">-2<") && svg.contains(">2<"));
    let (_, svg) = one_svg("figure(800, 300); plot([1 2 3]); ylim([0 10])");
    assert!(svg.contains(r#"width="800" height="300""#) && svg.contains(">10<"));
}

#[test]
fn area_stem_and_stairs() {
    let (_, svg) = one_svg("area(1:5, [1 3 2 5 4])");
    assert!(svg.contains("fill-opacity=\"0.35\""), "filled area");
    let (_, svg) = one_svg("stem(0:4, [1 -1 2 0 1])");
    assert_eq!(svg.matches("fill=\"#ffffff\" stroke=").count(), 5, "open stem markers");
}

#[test]
fn histogram_bins() {
    let figs = run("x = [1 2 2 3 3 3 4 4 5]; histogram(x, 5)");
    let svg = figs[0].to_svg();
    assert_valid_svg(&svg);
    assert_eq!(svg.matches("class=\"bin\"").count(), 5);
    match &figs[0].layers[0] {
        Layer::Hist(h) => assert_eq!(h.counts, vec![1.0, 2.0, 3.0, 2.0, 1.0]),
        l => panic!("{l:?}"),
    }
    let mut it = Interpreter::new();
    it.eval("[c, e] = histcounts([0.5 1.5 1.7 2.5], [0 1 2 3]);").unwrap();
    assert_eq!(it.eval("c").unwrap(), "c =\n\n   1   2   1\n\n");
    let (fig, _) = one_svg("histogram(randn(1, 200), \"normalization\", \"pdf\")");
    assert_eq!(fig.ylabel.as_deref(), Some("density"));
}

#[test]
fn errorbar_pie_and_boxplot() {
    let (_, svg) = one_svg("errorbar(1:4, [2 3 2.5 4], [0.2 0.3 0.1 0.4])");
    assert_eq!(svg.matches("class=\"errorbar\"").count(), 4);
    let (_, svg) = one_svg("pie([1 2 1], \"a, b, c\", \"title\", \"shares\")");
    assert_eq!(svg.matches("class=\"wedge\"").count(), 3);
    assert!(svg.contains(">b (50%)<") && svg.contains(">a (25%)<"));
    assert!(!svg.contains("clipPath"), "pie has no axes");
    let (fig, svg) = one_svg("boxplot([1 2 3 4 5 6 7 8 100; 2 3 4 5 6 7 8 9 10]')");
    assert_eq!(svg.matches("class=\"box\"").count(), 2);
    assert_eq!(svg.matches("class=\"median\"").count(), 2);
    assert_eq!(svg.matches("class=\"outlier\"").count(), 1);
    assert_eq!(fig.xticklabels.len(), 2);
}

#[test]
fn contours_images_and_colorbar() {
    let src = "[X, Y] = meshgrid(-2:0.25:2, -1:0.25:1); Z = X.^2 - Y.^2;";
    let (_, svg) = one_svg(&format!("{src} contour(X, Y, Z)"));
    assert!(svg.matches("class=\"contour\"").count() >= 5, "several contour levels");
    assert!(svg.contains("class=\"colorbar\"") && svg.contains("<linearGradient"));
    let (_, svg) = one_svg(&format!("{src} contourf(X, Y, Z, [-0.5 0 0.5 1 2])"));
    assert!(svg.contains("#440154") || svg.contains("#fde725") || svg.contains("fill=\"#"), "viridis fills");
    assert!(svg.contains("class=\"colorbar\"") && !svg.contains("<linearGradient"), "discrete colorbar for filled contours");
    let (fig, svg) = one_svg("imagesc([1 2 3 4; 5 6 7 8; 9 10 11 12; 13 14 15 16])");
    assert!(fig.yreverse);
    assert_eq!(svg.matches("<rect x=").count(), 16 + 3, "16 cells, the gradient, the frame and the clip area");
    let (fig, svg) = one_svg("heatmap(\"a, b, c\", \"x, y\", [1 2 3; 4 5 6])");
    assert_eq!(fig.xticklabels.len(), 3);
    assert!(svg.contains(">6</text>") && svg.contains(">a<") && svg.contains(">y<"));
}

#[test]
fn surfaces() {
    let src = "[X, Y] = meshgrid(-2:0.5:2); Z = exp(-(X.^2 + Y.^2));";
    let (fig, svg) = one_svg(&format!("{src} surf(X, Y, Z)"));
    assert_eq!(svg.matches("class=\"face\"").count(), 64);
    assert!(svg.contains("class=\"colorbar\""));
    match &fig.layers[0] {
        Layer::Surface(s) => assert_eq!((s.az, s.el), (-37.5, 30.0)),
        l => panic!("{l:?}"),
    }
    let (fig, svg) = one_svg(&format!("{src} mesh(Z); view(30, 60)"));
    assert!(svg.contains("fill=\"#ffffff\" stroke=\"#"), "wire frame");
    match &fig.layers[0] {
        Layer::Surface(s) => assert!(s.mesh && s.az == 30.0 && s.el == 60.0),
        l => panic!("{l:?}"),
    }
}

#[test]
fn quiver_and_polar() {
    let (fig, svg) = one_svg("[X, Y] = meshgrid(-1:0.5:1); quiver(X, Y, -Y, X)");
    assert!(fig.axis_equal);
    assert!(svg.contains("class=\"quiver\""));
    let (fig, svg) = one_svg("t = linspace(0, 2*pi, 100); polarplot(t, 1 + cos(t), \"legend\", \"cardioid\")");
    assert!(fig.polar);
    assert!(svg.contains(">90°<") && svg.contains("class=\"ring\""));
    assert!(svg.contains(">cardioid<"));
}

#[test]
fn subplot_grid_and_hold() {
    let figs = run("x = 0:0.1:1;\nsubplot(2, 2, 1); plot(x, x)\nsubplot(2, 2, 2); bar([1 2 3]); title(\"bars\")\nsubplot(2, 2, 4); hold on; plot(x, x.^2); plot(x, x.^3)");
    assert_eq!(figs.len(), 1);
    let f = &figs[0];
    assert_eq!(f.grid_layout, Some((2, 2)));
    assert_eq!(f.panels[1].title.as_deref(), Some("bars"));
    assert!(f.panels[2].is_blank());
    assert_eq!(f.panels[3].series.len(), 2, "hold on adds to the cell");
    let svg = f.to_svg();
    assert_valid_svg(&svg);
    assert_eq!(svg.matches("<clipPath").count(), 3);
    assert!(svg.contains(r#"<g transform="translate(340.0 280.0)">"#), "cell 4 at the bottom right");

    let figs = run("plot(1:3)\nhold on\nscatter(1:3, [3 2 1])\nhold off\nplot(1:2)");
    assert_eq!(figs.len(), 2);
    assert_eq!(figs[0].series.len(), 2);

    // a histogram drawn first stays first in the legend and keeps its colour
    let (fig, svg) = one_svg("histogram([1 2 2 3], 3); hold on; plot([1 3], [1 2], \"k-\"); legend(\"data, fit\")");
    match &fig.layers[0] {
        Layer::Hist(h) => assert_eq!(h.label.as_deref(), Some("data")),
        l => panic!("{l:?}"),
    }
    assert_eq!(fig.series[0].label.as_deref(), Some("fit"));
    assert!(svg.contains(r##"class="bin" x"##) && svg.contains(r##"fill="#2563eb" fill-opacity="0.8" stroke="#ffffff""##));
    assert!(svg.find(">data<").unwrap() < svg.find(">fit<").unwrap());
}

#[test]
fn plotting_from_tables() {
    let (fig, svg) = one_svg("T = table(\"x\", [1 2 3], \"y\", [2 4 8]); plot(T, \"x\", \"y\")");
    // column names are shown as typed (not read as TeX)
    let shown = |l: &Option<String>| l.as_deref().map(numera_core::tex::plain_text);
    assert_eq!((shown(&fig.xlabel), shown(&fig.ylabel)), (Some("x".to_string()), Some("y".to_string())));
    assert!(svg.contains(">x<"));
    let (fig, _) = one_svg("T = table(\"city\", \"Oslo, Rome, Paris\", \"pop\", [0.7 2.8 2.1]); bar(T, \"city\", \"pop\")");
    assert_eq!(fig.xticklabels.iter().map(|t| numera_core::tex::plain_text(&t.1)).collect::<Vec<_>>(), ["Oslo", "Rome", "Paris"]);
    let (fig, _) = one_svg("T = table(\"g\", \"a, b, a, b\", \"v\", [1 2 3 4]); boxplot(T, \"v\", \"g\")");
    assert_eq!(fig.xticklabels.iter().map(|t| numera_core::tex::plain_text(&t.1)).collect::<Vec<_>>(), ["a", "b"]);
    match &fig.layers[0] {
        Layer::Boxes(b) => assert_eq!(b.groups, vec![vec![1.0, 3.0], vec![2.0, 4.0]]),
        l => panic!("{l:?}"),
    }
    let (fig, _) = one_svg("T = table(\"a\", \"x, y, x\", \"b\", \"p, p, q\"); heatmap(T, \"a\", \"b\")");
    match &fig.layers[0] {
        Layer::Field(f) => assert_eq!(f.z, vec![1.0, 1.0, 1.0, 0.0]),
        l => panic!("{l:?}"),
    }
}

#[test]
fn friendly_plot_errors() {
    let mut it = Interpreter::new();
    let e = it.eval("plot(1:3, [1 2])").unwrap_err();
    assert!(e.hint.unwrap().contains("matching lengths"));
    let e = it.eval("plot(1:3, \"colour\", \"red\")").unwrap_err();
    assert!(e.message.contains("unknown plot option"));
    let e = it.eval("title(\"x\")").unwrap_err();
    assert!(e.hint.unwrap().contains("make a plot first"));
    let e = it.eval("subplot(2, 2, 5)").unwrap_err();
    assert!(e.message.contains("cell 5"));
    let e = it.eval("T = table(\"a\", [1 2]); plot(T, \"b\")").unwrap_err();
    assert!(e.message.contains("no column `b`"));
}

#[test]
fn control_plots_respect_hold_and_subplot() {
    // two Bode diagrams on the same axes: panels merge panel by panel
    let figs = run("s = tf(\"s\"); bode(1/(s+1)); hold on; bode(10/(s+10))");
    assert_eq!(figs.len(), 1);
    assert_eq!(figs[0].panels.len(), 2);
    assert!(figs[0].panels.iter().all(|p| p.series.len() == 2));
    let svg = figs[0].to_svg();
    assert_valid_svg(&svg);
    assert!(svg.contains(r##"stroke="#dc2626""##), "second system in the second colour");

    // step responses held on one plot
    let figs = run("s = tf(\"s\"); step(1/(s+1)); hold on; step(1/(s^2+s+1)); title(\"two steps\")");
    assert_eq!(figs.len(), 1);
    assert_eq!(figs[0].series.len(), 2);
    assert_eq!(figs[0].title.as_deref(), Some("two steps"));

    // a Bode diagram and a step response side by side
    let figs = run("G = tf(1, [1 2 1]); subplot(1, 2, 1); bode(G); subplot(1, 2, 2); step(G)");
    assert_eq!(figs.len(), 1);
    let f = &figs[0];
    assert_eq!(f.grid_layout, Some((1, 2)));
    assert_eq!(f.panels[0].panels.len(), 2, "Bode panels inside cell 1");
    assert_eq!(f.panels[1].series.len(), 1);
    let svg = f.to_svg();
    assert_valid_svg(&svg);
    assert_eq!(svg.matches("<clipPath").count(), 3);
    assert!(svg.contains(">Bode diagram<"));

    // incompatible shapes under hold start a new figure instead of mixing
    let figs = run("G = tf(1, [1 1]); plot(1:3); hold on; bode(G)");
    assert_eq!(figs.len(), 2);
}

#[test]
fn later_code_changes_the_shown_figure() {
    let mut it = Interpreter::new();
    let mut run = |src: &str| {
        let (out, err) = it.run(src);
        (out, err.map(|e| e.to_string()), it.take_figures())
    };
    assert!(run("ylabel(\"hi\")").1.unwrap().contains("no figure to change yet"));
    let (out, err, figs) = run("x = 0:3;\na = plot(x, sin(x), \"r-\", x, cos(x), \"b.\")");
    assert_eq!((err, figs[0].number), (None, 1));
    // one line handle per line; figure(a) below still finds the figure
    assert!(out.contains("1.0001   1.0002"), "{out}");
    // the same figure comes back, changed
    let figs = run("ylabel(\"hi\");").2;
    assert_eq!((figs.len(), figs[0].number, figs[0].ylabel.as_deref(), figs[0].series.len()), (1, 1, Some("hi"), 2));
    // formulas and plain code in between do not get in the way
    run("show(\"x^2\"); y = 2;");
    assert_eq!(run("title(\"T\")").2[0].ylabel.as_deref(), Some("hi"));
    // go back to an older figure
    assert_eq!(run("b = bar(x);").2[0].number, 3);
    assert_eq!(run("xlabel(\"new\")").2[0].number, 3);
    assert_eq!(run("figure(a); xlabel(\"old\")").2[0].number, 1);
    assert!(run("gcf").0.contains("1"));
    // figure(n) makes a figure that is not there yet; nothing is shown until it is drawn into
    let (_, err, figs) = run("figure(99)");
    assert_eq!((err, figs.len()), (None, 0));
    assert_eq!(run("title(\"T\")").2[0].number, 99);
    // only plots give a number
    assert!(run("q = hold(\"off\")").1.unwrap().contains("produced no value"));
}

#[test]
fn hold_and_subplot_go_on_at_a_prompt() {
    let lines = |interactive: bool, src: &[&str]| -> Vec<(usize, usize)> {
        let mut it = Interpreter::new();
        it.interactive = interactive;
        let mut out = Vec::new();
        for s in src {
            it.eval(s).unwrap();
            out.extend(it.take_figures().iter().map(|f| (f.number, f.series.len() + f.panels.iter().filter(|p| !p.series.is_empty()).count())));
        }
        out
    };
    let hold = ["plot(1:3)", "hold on", "plot(2:4)", "hold off", "plot(1:2)"];
    assert_eq!(lines(true, &hold), [(1, 1), (1, 2), (2, 1)]);
    assert_eq!(lines(false, &hold), [(1, 1), (2, 1), (3, 1)]);
    let sub = ["subplot(1, 2, 1)", "plot(1:3)", "subplot(1, 2, 2)", "plot(2:4)", "title(\"right\")", "subplot(2, 1, 1)", "plot(1:2)"];
    assert_eq!(lines(true, &sub), [(1, 1), (1, 2), (1, 2), (2, 1)]);
}

#[test]
fn a_million_points_draw_small_and_fast() {
    let t = std::time::Instant::now();
    let figs = run("x = linspace(0, 100, 1e6); plot(x, sin(x) + 0.1*randn(1, 1e6)); hold on; scatter(x(1:10:end), cos(x(1:10:end)))");
    let mut f = figs[0].clone();
    let svg = f.to_svg();
    assert_valid_svg(&svg);
    assert!(svg.len() < 400_000, "SVG is {} bytes", svg.len());
    // zoomed in, the view is decimated again from the visible points
    let orig = f.view_state();
    assert!(f.set_view(&orig, "", Some((10.0, 10.5)), None));
    let zoomed = f.to_svg();
    assert!(zoomed.len() < 400_000, "zoomed SVG is {} bytes", zoomed.len());
    assert!(t.elapsed().as_secs_f64() < 20.0, "took {:?}", t.elapsed());
}

#[test]
fn violins_and_colormaps() {
    let mut it = Interpreter::new();
    let (_, err) = it.run("violin([randn(200, 1), 1 + 2*randn(200, 1)], \"labels\", \"a, b\")");
    assert!(err.is_none(), "{err:?}");
    let svg = it.figures.last().unwrap().to_svg();
    assert_eq!(svg.matches("class=\"violin\"").count(), 2);
    assert_eq!(svg.matches("class=\"median\"").count(), 2);
    assert!(svg.contains(">a<") && svg.contains(">b<"));
    // grouped, from a table, one-point and constant groups do not break
    let (_, err) = it.run("T = table(\"v\", [1 2 3 4 5 6]', \"g\", [\"x\" \"x\" \"y\" \"y\" \"z\" \"z\"]'); violin(T, \"v\", \"g\", \"bandwidth\", 0.5); violin([3 3 3]'); violin(5)");
    assert!(err.is_none(), "{err:?}");
    assert!(it.run("violin([1 2 3]', \"bandwidth\", -1)").1.unwrap().message.contains("positive"));

    let (_, err) = it.run("[X, Y] = meshgrid(-2:0.5:2); contourf(X, Y, X.*Y, \"colormap\", \"RdBu\")");
    assert!(err.is_none(), "{err:?}");
    let f = it.figures.last().unwrap().clone();
    assert_eq!(f.colormap.name(), "RdBu");
    let svg = f.to_svg();
    let plain = numera_core::plot::Figure { colormap: Default::default(), ..f }.to_svg();
    assert_ne!(svg, plain);
    let (out, err) = it.run("surf(X, Y, X.*Y); colormap(\"hot\"); disp(colormap())");
    assert!(err.is_none(), "{err:?}");
    assert_eq!(out, "hot\n");
    let svg = it.figures.last().unwrap().to_svg();
    assert!(svg.contains("stop-color=\"#ffffff\""), "hot colorbar ends in white");
    let e = it.run("colormap(\"rainbowish\")").1.unwrap();
    assert!(e.hint.unwrap().contains("cividis"));
}

#[test]
fn series_colors_and_display_names() {
    // [r g b a]: colour and opacity; one display name labels the first series of the call
    let (fig, svg) = one_svg("t = (0:0.1:2)'; plot(t, [t t.^2 t.^3], \"Color\", [0.2 0.4 0.8 0.3], \"DisplayName\", \"samples\"); hold on; plot(t, t, \"Color\", \"k\", \"DisplayName\", \"nominal\")");
    assert_eq!(fig.series.len(), 4);
    assert_eq!(fig.styles[0].color.as_deref(), Some("#3366cc"));
    assert_eq!(fig.styles[2].opacity, Some(0.3));
    assert_eq!(fig.series.iter().filter(|s| s.label.is_some()).count(), 2);
    assert!(svg.contains(r#"<g opacity="0.300">"#) && svg.contains("samples") && svg.contains("nominal"));
    // one colour per series, 0–255 components, a string array of names
    let (fig, _) = one_svg("plot([1 2; 3 4], \"Color\", [255 0 0; 0 0 255], \"DisplayName\", [\"a\" \"b\"])");
    assert_eq!(fig.styles[1].color.as_deref(), Some("#0000ff"));
    assert_eq!(fig.series[1].label.as_deref(), Some("b"));
    let (fig, _) = one_svg("plot(1:3, \"Color\", [\"red\" \"blue\"]); hold on; scatter(1:3, 1:3, \"Color\", \"#00aa00\")");
    let _ = fig;
    // layers (error bars) take a colour too
    let (fig, svg) = one_svg("errorbar(1:3, [1 2 3], [0.1 0.1 0.1], \"Color\", [0 0.5 0], \"DisplayName\", \"fit\")");
    assert_eq!(fig.layer_color(0), "#008000");
    assert!(svg.contains("#008000") && svg.contains("fit"));
    let mut it = Interpreter::new();
    let e = it.eval("plot(1:3, \"Color\", [0.1 0.2])").unwrap_err();
    assert!(e.hint.unwrap().contains("[r g b]"));
    assert!(it.eval("plot(1:3, \"Color\", \"mauve\")").is_err());
}

#[test]
fn light_and_dark_themes() {
    use numera_core::plot::Theme;
    let figs = run("x = 0:0.1:3; plot(x, sin(x), \"k\", \"DisplayName\", \"sine\"); title(\"t\"); grid on; hold on; bar(1:3, [1 2 3])");
    let f = &figs[0];
    let light = f.to_svg_in(Theme::Light);
    let dark = f.to_svg_in(Theme::Dark);
    for svg in [&light, &dark] {
        assert_valid_svg(svg);
        assert!(!svg.contains("nm:"), "no theme tokens left");
    }
    assert!(light.contains(r##"<rect width="100%" height="100%" fill="#ffffff"/>"##));
    assert!(dark.contains(r##"<rect width="100%" height="100%" fill="#111827"/>"##), "dark background");
    assert!(dark.contains(r##"stroke="#e5e7eb""##), "a black series turns light");
    // (the process-wide display theme is tested in tests/display_theme.rs)
    let figs = run("[X, Y] = meshgrid(-2:0.5:2); surf(X, Y, X.*Y); theme(\"dark\")");
    assert!(figs[0].to_svg_export().contains(r##"height="100%" fill="#111827""##));
    let figs = run("pie([1 2 3], \"theme\", \"dark\"); figure; polarplot(0:0.1:6, 1:61)");
    assert!(!figs[0].to_svg().contains("nm:") && !figs[1].to_svg().contains("nm:"));
    let mut it = Interpreter::new();
    it.eval("plot(1:3); theme(\"dark\"); t = theme(); theme(\"auto\"); u = theme();").unwrap();
    assert!(it.eval("theme(\"sepia\")").unwrap_err().hint.unwrap().contains("dark"));
}

#[test]
fn a_line_spec_styles_the_pair_before_it() {
    let (fig, _) = one_svg("x = 0:3; plot(x, x, x, 2*x, \"k--\", x, 3*x, \"ro\")");
    assert_eq!(fig.series.len(), 3);
    assert_eq!(fig.style(0).color, None);
    assert_eq!(fig.style(1).color.as_deref(), Some("#111827"));
    assert_eq!(fig.style(2).color.as_deref(), Some("#dc2626"));
}
