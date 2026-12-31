//! The colorbar's place, ticks and labels; histogram and bar of categorical arrays; and
//! ginput/gtext without a window to click in.

use numera_core::Interpreter;

fn it_after(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    it
}

fn svg_of(src: &str) -> String {
    it_after(src).figures[0].to_svg()
}

/// The x tick labels, without the mark that keeps them as typed (no TeX).
fn labels(f: &numera_core::plot::Figure) -> Vec<(f64, String)> {
    f.xticklabels.iter().map(|(p, n)| (*p, n.trim_start_matches('\u{e000}').to_string())).collect()
}

fn names(f: &numera_core::plot::Figure) -> Vec<String> {
    labels(f).into_iter().map(|l| l.1).collect()
}

fn err(src: &str) -> String {
    let mut it = Interpreter::new();
    it.eval(src).expect_err(src).to_string()
}

/// The x, y, width and height of the colorbar's frame.
fn cbar_box(svg: &str) -> (f64, f64, f64, f64) {
    let at = svg.find(r#"<rect class="colorbar""#).expect("a colorbar");
    let tag = &svg[at..at + svg[at..].find("/>").unwrap()];
    let num = |k: &str| -> f64 {
        let i = tag.find(&format!(" {k}=\"")).unwrap() + k.len() + 3;
        tag[i..i + tag[i..].find('"').unwrap()].parse().unwrap()
    };
    (num("x"), num("y"), num("width"), num("height"))
}

#[test]
fn colorbar_goes_on_each_side() {
    let base = "imagesc(magic(4)); ";
    let (ex, _, ew, eh) = cbar_box(&svg_of(&format!("{base}colorbar")));
    assert!(ex > 500.0 && ew < eh, "east: upright, right of the plot");
    let (wx, _, ww, wh) = cbar_box(&svg_of(&format!("{base}colorbar(\"westoutside\")")));
    assert!(wx < 80.0 && ww < wh, "west: upright, at the left");
    let (_, sy, sw, sh) = cbar_box(&svg_of(&format!("{base}colorbar(\"Location\", \"southoutside\")")));
    assert!(sy > 300.0 && sw > sh, "south: lying, under the plot");
    let (_, ny, nw, nh) = cbar_box(&svg_of(&format!("{base}colorbar(\"northoutside\", \"Label\", \"level\")")));
    assert!(ny < 100.0 && nw > nh, "north: lying, over the plot");
    // MATLAB's inside places go to the same side
    let (_, sy2, _, _) = cbar_box(&svg_of(&format!("{base}colorbar(\"south\")")));
    assert_eq!(sy2, sy);
}

#[test]
fn colorbar_ticks_and_their_labels() {
    let svg = svg_of(r#"imagesc(magic(4)); colorbar("Ticks", [2 8 14], "TickLabels", ["low" "mid" "high"], "Label", "amount")"#);
    for t in [">low<", ">mid<", ">high<", ">amount<"] {
        assert!(svg.contains(t), "{t}");
    }
    // only the ticks given: no round-number tick such as 10 on the bar
    let cb = &svg[svg.find(r#"class="colorbar""#).unwrap()..];
    assert!(!cb.contains(">10<"), "{cb}");
    // a tick outside the colour range is left out with its own label: the others keep theirs
    let part = svg_of(r#"imagesc(magic(4)); colorbar("Ticks", [0 8 20], "TickLabels", ["below" "mid" "above"])"#);
    assert!(part.contains(">mid<") && !part.contains(">below<") && !part.contains(">above<"), "{part}");
    // ticks alone keep numbers; labels alone go to the automatic ticks in order
    assert!(svg_of(r#"imagesc(magic(4)); colorbar("Ticks", [3 12])"#).contains(">12<"));
    assert!(svg_of(r#"imagesc(magic(4)); colorbar("TickLabels", ["a" "b"])"#).contains(">b<"));
    // a 3-D plot keeps its colorbar on the right, with the ticks set
    let s3 = svg_of(r#"[X, Y] = meshgrid(1:5); surf(X, Y, X + Y); colorbar("southoutside", "Ticks", [4 8], "TickLabels", ["four" "eight"])"#);
    assert!(s3.contains(">eight<"));
    // settings survive hold on
    let held = svg_of(r#"imagesc(magic(4)); colorbar("southoutside"); hold on; contour(magic(4))"#);
    assert!(cbar_box(&held).2 > cbar_box(&held).3);
}

#[test]
fn colorbar_options_are_checked() {
    assert!(err(r#"imagesc(magic(3)); colorbar("Location", "middle")"#).contains("unknown colorbar location"));
    assert!(err(r#"imagesc(magic(3)); colorbar("Ticks", [3 1])"#).contains("must rise"));
    assert!(err(r#"imagesc(magic(3)); colorbar("Ticks", [1 2], "TickLabels", ["a" "b" "c"])"#).contains("3 tick labels for 2"));
    assert!(err(r#"imagesc(magic(3)); colorbar("Wobble", 1)"#).contains("unknown colorbar mode"));
    assert!(err(r#"imagesc(magic(3)); colorbar("southoutside", "Wobble", 1)"#).contains("unknown colorbar option"));
    // the label as before
    assert!(svg_of(r#"imagesc(magic(3)); colorbar("Label", "T (°C)")"#).contains("T (°C)"));
    assert!(svg_of(r#"imagesc(magic(3)); colorbar off"#).find(r#"class="colorbar""#).is_none());
}

#[test]
fn histogram_of_categories_in_category_order() {
    let src = r#"C = categorical(["red" "blue" "red" "green" "red" "blue"], ["red" "green" "blue"]); "#;
    let it = it_after(&format!("{src}histogram(C)"));
    let f = &it.figures[0];
    assert_eq!(names(f), ["red", "green", "blue"]);
    assert_eq!(f.series[0].y, [3.0, 1.0, 2.0]);
    assert_eq!(f.ylabel.as_deref(), Some("count"));
    // sorted by count, as percentages
    let it = it_after(&format!("{src}histogram(C, \"DisplayOrder\", \"descend\", \"Normalization\", \"percentage\")"));
    let f = &it.figures[0];
    assert_eq!(names(f), ["red", "blue", "green"]);
    assert!((f.series[0].y[0] - 50.0).abs() < 1e-9);
    // only the categories asked for; a category with no values still has its place
    let it = it_after(&format!("{src}histogram(C, [\"blue\" \"red\"])"));
    assert_eq!(it.figures[0].series[0].y, [2.0, 3.0]);
    let it = it_after(r#"histogram(categorical(["a" "a"], ["a" "b"]))"#);
    assert_eq!(it.figures[0].series[0].y, [2.0, 0.0]);
    assert!(err(&format!("{src}histogram(C, \"purple\")")).contains("not a category"));
    assert!(svg_of(&format!("{src}histogram(C)")).contains(">green<"));
}

#[test]
fn bar_of_categories_in_category_order() {
    let it = it_after(r#"bar(categorical(["Tue" "Mon" "Wed"], ["Mon" "Tue" "Wed"]), [5 3 8])"#);
    let f = &it.figures[0];
    assert_eq!(labels(f), [(1.0, "Mon".to_string()), (2.0, "Tue".to_string()), (3.0, "Wed".to_string())]);
    // Tue's 5 stands at Tue's place
    let s = &f.series[0];
    let tue = s.x.iter().position(|&x| x == 2.0).unwrap();
    assert_eq!(s.y[tue], 5.0);
    // categories that do not occur take no place
    let it = it_after(r#"bar(categorical(["c" "a"], ["a" "b" "c"]), [1 2])"#);
    assert_eq!(labels(&it.figures[0]), [(1.0, "a".to_string()), (2.0, "c".to_string())]);
    assert!(err(r#"bar(categorical(["a" "a"]), [1 2])"#).contains("comes twice"));
    assert!(err(r#"bar(categorical(["a" "b"]))"#).contains("give bar(C, y)"));
}

#[test]
fn ginput_and_gtext_need_a_window() {
    assert!(err("plot(1:3); ginput(1)").contains("no figure window"));
    assert!(err("plot(1:3); gtext(\"a\")").contains("no figure window"));
    assert!(err("ginput(0)").contains("whole number"));
}
