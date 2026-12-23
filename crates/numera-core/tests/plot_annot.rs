//! Annotations: reference lines (`xline`, `yline`), bands (`xregion`, `yregion`), `text`,
//! `subtitle` and `sgtitle`.

use numera_core::plot::annot::Align;
use numera_core::Interpreter;

fn it_after(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    it
}

fn err(src: &str) -> String {
    let mut it = Interpreter::new();
    it.eval(src).expect_err(src).to_string()
}

#[test]
fn xline_and_yline_add_to_the_plot_without_hold() {
    let it = it_after("plot(1:5, [2 4 3 5 1]); xline(2.5); yline([1.5 4.5], \"r--\", [\"low\", \"high\"]);");
    assert_eq!(it.figures.len(), 1);
    let f = &it.figures[0];
    assert_eq!(f.series.len(), 1);
    assert_eq!(f.refs.len(), 3);
    assert!(f.refs[0].vertical && f.refs[0].at == 2.5 && f.refs[0].label.is_none());
    assert_eq!(f.refs[2].label.as_deref(), Some("high"));
    assert_eq!(f.refs[1].color.as_deref(), Some("#dc2626"));
    let svg = f.to_svg();
    assert!(svg.contains(">high<") && svg.contains("stroke-dasharray=\"7 4\""));
}

#[test]
fn a_reference_line_outside_the_data_widens_the_axis() {
    let it = it_after("plot([0 1], [0 1]); xline(3, \"Label\", \"far\");");
    let svg = it.figures[0].to_svg();
    // the x ticks now reach 3
    assert!(svg.contains(">3<"), "{svg}");
}

#[test]
fn xline_options() {
    let it = it_after(
        "plot(1:3, 1:3); xline(2, \"Color\", [0 0.5 0], \"LineWidth\", 2, \"Label\", \"mid\", \"LabelVerticalAlignment\", \"bottom\", \"LabelOrientation\", \"horizontal\");",
    );
    let r = &it.figures[0].refs[0];
    assert_eq!((r.color.as_deref(), r.width, r.along, r.aligned), (Some("#008000"), 2.0, Align::Start, false));
    assert!(err("plot(1:3); xline(2, \"--\", \"mid\", \"Colour\", \"r\")").contains("no option \"colour\""));
    assert!(err("plot(1:3); xline([1 2], \"Label\", [\"a\", \"b\", \"c\"])").contains("3 labels for 2 lines"));
}

#[test]
fn xline_on_an_empty_figure_starts_one() {
    let it = it_after("xline(4); yline(2);");
    assert_eq!(it.figures.len(), 1);
    assert_eq!(it.figures[0].refs.len(), 2);
    assert!(it.figures[0].to_svg().contains("<line"));
}

#[test]
fn xline_takes_quantities_and_datetimes_on_their_axis() {
    let it = it_after("t = [0 30 60] * unit(\"min\"); plot(t, [1 2 3]); xline(0.5 * unit(\"h\"));");
    assert!((it.figures[0].refs[0].at - 30.0).abs() < 1e-9);
    assert!(err("plot(1:3); xline(2 * unit(\"s\"))").contains("has no unit"));
    let it = it_after("d = datetime(2024, 1, 1:3); plot(d, [1 2 3]); xline(datetime(2024, 1, 2));");
    let f = &it.figures[0];
    assert_eq!(f.refs[0].at, f.series[0].x[1]);
}

#[test]
fn regions_shade_bands() {
    let it = it_after("plot(1:10, rand(1, 10)); xregion([2 6], [3 8]); yregion(0.2, 0.4, \"FaceColor\", \"g\", \"FaceAlpha\", 0.1);");
    let f = &it.figures[0];
    assert_eq!(f.regions.len(), 3);
    assert!(f.regions[0].vertical && f.regions[1].lo == 6.0 && f.regions[1].hi == 8.0);
    assert!(!f.regions[2].vertical && f.regions[2].alpha == 0.1);
    assert_eq!(f.to_svg().matches("fill-opacity=\"0.100\"").count(), 1);
    assert!(err("plot(1:3); xregion([1 2], 3)").contains("2 band starts but 1 ends"));
}

#[test]
fn text_at_points() {
    let it = it_after("plot(1:3, [1 4 2]); text(2, 4, \"peak\", \"HorizontalAlignment\", \"center\", \"Color\", \"r\"); text([1 3], [1 2], [\"a\", \"b\"]);");
    let f = &it.figures[0];
    assert_eq!(f.notes.len(), 3);
    assert_eq!((f.notes[0].halign, f.notes[0].color.as_deref()), (Align::Middle, Some("#dc2626")));
    assert_eq!(f.notes[2].text, "b");
    let svg = f.to_svg();
    assert!(svg.contains(">peak<") && svg.contains(">a<") && svg.contains(">b<"));
    // one string at several points; text in 3-D
    let it = it_after("plot(1:3); text([1 2], [1 2], \"x\");");
    assert_eq!(it.figures[0].notes.len(), 2);
    let it = it_after("[X, Y] = meshgrid(1:3); surf(X, Y, X + Y); text(2, 2, 4, \"middle\");");
    assert!(it.figures[0].to_svg().contains(">middle<"));
    assert!(err("plot(1:3); text(1, \"a\")").contains("text(x, y"));
    assert!(err("plot(1:3); text(1, 2, \"a\", \"Size\", 3)").contains("no option \"size\""));
}

#[test]
fn subtitle_and_sgtitle() {
    let it = it_after("plot(1:3); title(\"Main\"); subtitle(\"second line\");");
    let svg = it.figures[0].to_svg();
    assert!(svg.contains(">Main<") && svg.contains(">second line<"));
    let it = it_after("subplot(1, 2, 1); plot(1:3); title(\"left\"); subplot(1, 2, 2); plot(3:-1:1); sgtitle(\"Both\");");
    let f = &it.figures[0];
    assert_eq!(f.title.as_deref(), Some("Both"));
    assert_eq!(f.panels[0].title.as_deref(), Some("left"));
}

#[test]
fn annotations_are_kept_under_hold_on() {
    let it = it_after("plot(1:3); xline(2); hold on; plot(3:-1:1); text(1, 1, \"t\"); hold off;");
    let f = &it.figures[0];
    assert_eq!((f.series.len(), f.refs.len(), f.notes.len()), (2, 1, 1));
}

#[test]
fn annotations_in_figure_units() {
    use numera_core::plot::annot::AnnotKind;
    let it = it_after(
        "plot(1:3); annotation(\"arrow\", [0.2 0.5], [0.3 0.6], \"Color\", \"r\"); annotation(\"textbox\", [0.6 0.6 0.2 0.1], \"String\", [\"two\", \"lines\"], \"EdgeColor\", \"none\"); annotation(\"ellipse\", [0.1 0.1 0.2 0.2], \"FaceColor\", \"g\", \"FaceAlpha\", 0.4); annotation(\"textarrow\", [0.8 0.7], [0.2 0.3], \"String\", \"here\")",
    );
    let f = &it.figures[0];
    assert_eq!(f.annotations.len(), 4);
    assert_eq!(f.annotations[0].kind, AnnotKind::Arrow);
    assert_eq!(f.annotations[0].at, [0.2, 0.3, 0.5, 0.6]);
    assert_eq!(f.annotations[1].text, ["two", "lines"]);
    let svg = f.to_svg();
    // 640 × 400: the arrow runs from (128, 280) to its head at (320, 160)
    assert!(svg.contains("M320.0,160.0"), "{svg}");
    assert!(svg.contains(">two<") && svg.contains(">lines<") && svg.contains(">here<"));
    assert!(svg.contains("<ellipse") && svg.contains("fill-opacity=\"0.400\""));
    // defaults, a figure is started, the type and position are checked
    let it = it_after("annotation(\"rectangle\")");
    assert_eq!(it.figures[0].annotations[0].at, [0.3, 0.3, 0.1, 0.1]);
    assert!(err("annotation(\"star\")").contains("unknown annotation type"));
    assert!(err("annotation(\"arrow\", [0 1 2], [0 1])").contains("2 finite numbers"));
    assert!(err("annotation(\"line\", [0 1], [0 1], \"Units\", \"pixels\")").contains("figure units"));
    assert!(err("annotation(\"line\", [0 1], [0 1], \"Size\", 2)").contains("no option"));
}

#[test]
fn annotations_stay_when_the_plot_is_replaced_and_go_on_the_whole_figure() {
    let it = it_after("figure(1); plot(1:3); annotation(\"line\", [0 1], [0 1]); plot(3:-1:1);");
    assert_eq!(it.figures.len(), 1);
    assert_eq!(it.figures[0].annotations.len(), 1);
    assert_eq!(it.figures[0].series[0].y, vec![3.0, 2.0, 1.0]);
    let it = it_after("subplot(1, 2, 1); plot(1:3); subplot(1, 2, 2); plot(1:3); annotation(\"arrow\", [0.4 0.6], [0.5 0.5]);");
    let f = &it.figures[0];
    assert_eq!(f.annotations.len(), 1);
    assert!(f.panels.iter().all(|p| p.annotations.is_empty()));
}
