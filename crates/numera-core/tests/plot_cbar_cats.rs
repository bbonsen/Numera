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
    // MATLAB's inside place of the same side is inside the plot, above the outside one
    let (_, sy2, _, _) = cbar_box(&svg_of(&format!("{base}colorbar(\"south\")")));
    assert!(sy2 < sy);
}

#[test]
fn colorbar_ticks_and_their_labels() {
    let svg = svg_of(r#"imagesc(magic(4)); colorbar("Ticks", [2 8 14], "TickLabels", ["low" "mid" "high"], "Label", "amount")"#);
    for t in [">low<", ">mid<", ">high<", ">amount<"] {
        assert!(svg.contains(t), "{t}");
    }
    // a label stays with its tick when ticks outside the range are left out
    let out = svg_of(r#"imagesc(magic(4)); colorbar("Ticks", [0 8 30], "TickLabels", ["none" "eight" "lots"])"#);
    assert!(out.contains(">eight<") && !out.contains(">none<") && !out.contains(">lots<"));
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

/// The x, y, width and height of the plot area (the interaction mark).
fn plot_box(svg: &str) -> (f64, f64, f64, f64) {
    let at = svg.find(r#"<rect class="nm-axes""#).expect("axes");
    let tag = &svg[at..at + svg[at..].find("/>").unwrap()];
    let num = |k: &str| -> f64 {
        let i = tag.find(&format!(" {k}=\"")).unwrap() + k.len() + 3;
        tag[i..i + tag[i..].find('"').unwrap()].parse().unwrap()
    };
    (num("x"), num("y"), num("width"), num("height"))
}

#[test]
fn inside_places_keep_the_bar_in_the_plot() {
    let img = "imagesc(magic(6)); ";
    let outside = svg_of(&format!("{img}colorbar"));
    let plain = plot_box(&svg_of(&format!("{img}colorbar off")));
    for (side, at) in [("east", 0), ("west", 1), ("north", 2), ("south", 3)] {
        let svg = svg_of(&format!("{img}colorbar(\"{side}\")"));
        let (px, py, pw, ph) = plot_box(&svg);
        // no room kept beside the plot: the plot area is that of no colorbar
        assert_eq!((px, py, pw, ph), plain, "{side}");
        let (x, y, w, h) = cbar_box(&svg);
        assert!(x >= px && x + w <= px + pw && y >= py && y + h <= py + ph, "{side}: bar inside the plot");
        let near = [px + pw - (x + w), x - px, y - py, py + ph - (y + h)][at];
        // a lying bar starts in from the sides by half its widest label (at least 10 px)
        if at >= 2 {
            assert!(x - px >= 10.0 && (x - px - (px + pw - (x + w))).abs() < 0.5, "{side}: centred");
        }
        assert!((near - 10.0).abs() < 0.5, "{side}: 10 px from its side, got {near}");
        assert!(svg.contains(r#"fill="nm:bg" fill-opacity="0.85""#) || svg.contains("fill-opacity=\"0.85\""), "{side}: a panel");
    }
    assert!(plot_box(&outside).2 < plain.2, "outside, the plot makes room");
}

#[test]
fn colorbar_handles_read_and_change_it() {
    let mut it = it_after("imagesc([0 1; 2 3]); c = colorbar; t = c.Ticks; loc = c.Location; lim = c.Limits; v = c.Visible;");
    let get = |it: &Interpreter, n: &str| it.get_var(n).cloned().unwrap_or_else(|| panic!("{n}"));
    assert_eq!(get(&it, "loc").text(), Some("eastoutside"));
    assert_eq!(get(&it, "v").text(), Some("on"));
    let lim = get(&it, "lim").to_matrix().unwrap().data.into_vec();
    assert_eq!(lim, vec![0.0, 3.0]);
    assert!(!get(&it, "t").to_matrix().unwrap().data.is_empty(), "the ticks as drawn");
    it.eval("c.Ticks = [0 1.5 3]; c.TickLabels = [\"lo\" \"mid\" \"hi\"]; c.Label.String = \"level\"; c.Location = \"westoutside\"; c.Limits = [0 4];").unwrap();
    let f = &it.figures[0];
    assert_eq!(f.cbar.ticks.as_deref(), Some(&[0.0, 1.5, 3.0][..]));
    assert_eq!(f.cbar.labels.as_ref().unwrap(), &["lo", "mid", "hi"]);
    assert_eq!(f.clabel.as_deref(), Some("level"));
    assert_eq!(f.cbar.loc, numera_core::plot::CbarLoc::West);
    assert_eq!(f.clim, Some((0.0, 4.0)));
    it.eval("s = c.Label.String; l2 = get(c, \"TickLabels\"); set(c, \"Visible\", \"off\"); v2 = c.Visible;").unwrap();
    assert_eq!(get(&it, "s").text(), Some("level"));
    assert_eq!(get(&it, "v2").text(), Some("off"));
    // the colorbar of the subplot it was made for
    let it = it_after("subplot(1, 2, 1); imagesc(eye(3)); c = colorbar; subplot(1, 2, 2); imagesc(eye(3)); c.Location = \"southoutside\";");
    let f = &it.figures[0];
    assert_eq!(f.panels[0].cbar.loc, numera_core::plot::CbarLoc::South);
    assert_eq!(f.panels[1].cbar.loc, numera_core::plot::CbarLoc::East);
    // mistakes are named
    assert!(err("imagesc(eye(2)); c = colorbar; c.Wobble = 1").contains("no settable property"));
    assert!(err("imagesc(eye(2)); c = colorbar; x = c.Wobble").contains("no property"));
    assert!(err("imagesc(eye(2)); c = colorbar; c.Ticks = [2 1]").contains("rise"));
}

#[test]
fn categorical_axes_for_plot_and_scatter() {
    let it = it_after(r#"d = categorical(["Tue" "Mon" "Fri"], ["Mon" "Tue" "Wed" "Thu" "Fri"]); plot(d, [3 5 6], "o-")"#);
    let f = &it.figures[0];
    assert_eq!(names(f), ["Mon", "Tue", "Wed", "Thu", "Fri"], "all categories, in order");
    assert_eq!(f.series[0].x, vec![2.0, 1.0, 5.0]);
    assert_eq!(f.xlim, Some((0.5, 5.5)));
    // y categorical; an undefined value leaves a gap
    let it = it_after(r#"c = categorical(["lo" "zz" "mid"], ["lo" "mid" "hi"]); scatter(1:3, c)"#);
    let f = &it.figures[0];
    let y: Vec<String> = f.yticklabels.iter().map(|t| t.1.trim_start_matches('\u{e000}').to_string()).collect();
    assert_eq!(y, ["lo", "mid", "hi"]);
    let ys = &f.series[0].y;
    assert_eq!(ys[0], 1.0);
    assert!(ys[1].is_nan() && ys[2] == 2.0);
    // plot(C) alone puts the categories on y; limits given win
    let f = &it_after(r#"plot(categorical(["a" "b"]), "ylim", [0 3])"#).figures[0];
    assert_eq!(f.yticklabels.len(), 2);
    assert_eq!(f.ylim, Some((0.0, 3.0)));
    assert!(err(r#"plot(1:2, 1:2, categorical(["a" "b"]))"#).contains("goes first"));
}

#[test]
fn hovering_a_category_reads_its_name() {
    for src in [r#"bar(categorical(["b" "a" "c"]), [2 5 3])"#, r#"histogram(categorical(["x" "y" "y"]))"#] {
        let f = &it_after(src).figures[0];
        let (px, py) = (f.series[0].x[1], f.series[0].y[1]);
        let p = f.pick("", px, py, 4.0, 6.0, 0.08).expect(src);
        let want = labels(f).into_iter().find(|l| l.0 == px).unwrap().1;
        assert_eq!(p.xname.as_deref(), Some(want.as_str()), "{src}");
        assert_eq!(p.yname, None);
    }
    // a plain plot has no names
    let f = &it_after("plot(1:3, [2 4 3])").figures[0];
    assert_eq!(f.pick("", 2.0, 4.0, 3.0, 3.0, 0.08).unwrap().xname, None);
}
