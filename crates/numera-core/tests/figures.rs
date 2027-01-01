//! MATLAB's figure handling: `figure(n)`, `figure`, `clf`, `close`, `gcf`, and plots drawing
//! into the current figure (replacing it, or adding to it under `hold on`).

use numera_core::plot::Figure;
use numera_core::Interpreter;

/// Run each piece as its own cell; the figures shown after each.
fn cells(src: &[&str]) -> Vec<Vec<Figure>> {
    let mut it = Interpreter::new();
    src.iter()
        .map(|s| {
            let (_, err) = it.run(s);
            assert!(err.is_none(), "{s}\n{}", err.unwrap());
            it.take_figures()
        })
        .collect()
}

fn one(src: &str) -> Vec<Figure> {
    cells(&[src]).remove(0)
}

fn numbers(figs: &[Figure]) -> Vec<usize> {
    figs.iter().map(|f| f.number).collect()
}

#[test]
fn the_users_script_makes_one_figure_2_with_its_labels() {
    let figs = one(
        "Vx = 10*ones(1, 50); batt_cap = 20; Euse = cumsum(Vx)*1e5;
dist = cumsum(Vx/3600);
figure(2);
plot(dist, min(batt_cap, Euse/1000/3600))
xlabel('Distance [nm]');
ylabel('Energy used from battery [kWh]');",
    );
    assert_eq!(figs.len(), 1);
    let f = &figs[0];
    assert_eq!(f.number, 2);
    assert_eq!(f.xlabel.as_deref(), Some("Distance [nm]"));
    assert_eq!(f.ylabel.as_deref(), Some("Energy used from battery [kWh]"));
    assert_eq!(f.series.len(), 1);
}

#[test]
fn plots_draw_into_the_selected_figure() {
    // without hold a plot replaces what the figure shows
    let figs = one("figure(3); plot(1:3); plot(4:6); title('t')");
    assert_eq!(numbers(&figs), [3]);
    assert_eq!((figs[0].series.len(), figs[0].title.as_deref()), (1, Some("t")));
    assert_eq!(figs[0].series[0].y, vec![4.0, 5.0, 6.0]);
    // a replacing plot drops the old labels, as in MATLAB's newplot
    let figs = one("figure(1); plot(1:3); xlabel('a'); plot(1:2)");
    assert_eq!(figs[0].xlabel, None);
    // under hold on it adds
    let figs = one("figure(3); plot(1:3); hold on; plot(4:6); hold off");
    assert_eq!((numbers(&figs), figs[0].series.len()), (vec![3], 2));
    // two figures side by side, each with its own plot
    let figs = one("figure(1); plot(1:3); figure(2); bar(1:4); figure(1); title('first')");
    assert_eq!(numbers(&figs), [1, 2]);
    assert_eq!(figs[0].title.as_deref(), Some("first"));
    assert!(figs[1].title.is_none());
}

#[test]
fn without_figure_each_plot_is_its_own() {
    assert_eq!(numbers(&one("plot(1:3); plot(1:4); bar(1:2)")), [1, 2, 3]);
}

#[test]
fn bare_figure_takes_the_next_free_number_and_returns_it() {
    let mut it = Interpreter::new();
    let (out, err) = it.run("plot(1:3); f = figure, plot(2:4); g = figure(), h = gcf");
    assert!(err.is_none(), "{err:?}");
    assert!(out.contains("f = 2") && out.contains("g = 3") && out.contains("h = 3"), "{out}");
    assert_eq!(numbers(&it.take_figures()), [1, 2]);
    // figure(f) goes back to it, also from a later cell
    it.run("figure(f); xlabel('again')");
    let figs = it.take_figures();
    assert_eq!((numbers(&figs), figs[0].xlabel.as_deref()), (vec![2], Some("again")));
    // figure(n) past the numbers in use, then figure counts on from it
    let (out, _) = it.run("figure(10); k = figure");
    assert!(out.contains("k = 11"), "{out}");
}

#[test]
fn a_later_cell_draws_into_the_figure_again() {
    let shown = cells(&["figure(2); plot(1:3)", "plot(4:6)", "hold on; plot(1:2)", "x = 1;"]);
    assert_eq!(numbers(&shown[0]), [2]);
    assert_eq!((numbers(&shown[1]), shown[1][0].series.len()), (vec![2], 1));
    assert_eq!((numbers(&shown[2]), shown[2][0].series.len()), (vec![2], 2));
    assert!(shown[3].is_empty());
}

#[test]
fn names_and_positions() {
    let figs = one("figure('Name', 'Battery', 'NumberTitle', 'off'); plot(1:3)");
    assert_eq!((figs[0].number, figs[0].name.as_deref()), (1, Some("Battery")));
    let figs = one("figure(4, 'Name', 'Range', 'Position', [100 100 500 300]); plot(1:3); plot(2:5)");
    assert_eq!((figs[0].number, figs[0].name.as_deref(), figs[0].size), (4, Some("Range"), Some((500.0, 300.0))));
    let figs = one("figure(640, 480); plot(1:3)");
    assert_eq!(figs[0].size, Some((640.0, 480.0)));
    let mut it = Interpreter::new();
    assert!(it.run("figure('Colour', 'r')").1.unwrap().to_string().contains("unknown figure option"));
}

#[test]
fn clf_clears_and_close_frees() {
    let figs = one("figure(2); plot(1:3); title('x'); hold on; clf; plot(4:6)");
    assert_eq!((numbers(&figs), figs[0].series.len(), figs[0].title.as_deref()), (vec![2], 1, None));
    // close(n) forgets the figure; later plots make new ones
    let mut it = Interpreter::new();
    it.run("figure(1); plot(1:3); figure(2); plot(1:3)");
    it.take_figures();
    assert!(it.run("close(2); saveas(2, 'x.svg')").1.unwrap().to_string().contains("there is no figure 2"));
    assert!(it.run("close(7)").1.unwrap().to_string().contains("there is no figure 7"));
    it.run("plot(1:2)");
    assert_eq!(numbers(&it.take_figures()), [2]);
    // close all starts the numbers again at 1
    let (out, err) = it.run("close all; f = figure, plot(1:3)");
    assert!(err.is_none() && out.contains("f = 1"), "{out}{err:?}");
    assert_eq!(numbers(&it.take_figures()), [1]);
    // close with no argument closes the current figure; close([1 2]) several
    let (_, err) = it.run("figure(2); close; close(1); g = gcf");
    assert!(err.is_none(), "{err:?}");
    assert_eq!(numbers(&it.take_figures()), Vec::<usize>::new());
    let (_, err) = it.run("figure(3); figure(4); close([3 4])");
    assert!(err.is_none(), "{err:?}");
}

#[test]
fn gcf_makes_a_figure_when_there_is_none() {
    let mut it = Interpreter::new();
    let (out, err) = it.run("n = gcf");
    assert!(err.is_none() && out.contains("n = 1"), "{out}");
    it.run("plot(1:3)");
    let figs = it.take_figures();
    assert_eq!(numbers(&figs), [1]);
}

#[test]
fn subplots_in_a_numbered_figure() {
    let figs = one("figure(5); subplot(2, 1, 1); plot(1:3); subplot(2, 1, 2); plot(3:-1:1); title('b')");
    assert_eq!(numbers(&figs), [5]);
    assert_eq!(figs[0].grid_layout, Some((2, 1)));
    assert_eq!(figs[0].panels[1].title.as_deref(), Some("b"));
}

#[test]
fn saveas_and_exportgraphics_by_number() {
    let dir = std::env::temp_dir().join(format!("numera-figures-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.svg");
    let b = dir.join("b.svg");
    let mut it = Interpreter::new();
    let src = format!(
        "figure(2); plot(1:3); title('two'); figure(1); plot(1:2); title('one'); saveas(2, '{}'); exportgraphics(figure(1), '{}')",
        a.display(),
        b.display()
    );
    let (_, err) = it.run(&src);
    assert!(err.is_none(), "{err:?}");
    assert!(std::fs::read_to_string(&a).unwrap().contains(">two<"));
    assert!(std::fs::read_to_string(&b).unwrap().contains(">one<"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn saveas_gcf_saves_a_formula_from_show() {
    let dir = std::env::temp_dir().join(format!("numera-formula-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.svg"), dir.join("b.svg"));
    let mut it = Interpreter::new();
    let (_, err) = it.run(&format!("show('E = mc^2'); saveas(gcf, '{}')", a.display()));
    assert!(err.is_none(), "{err:?}");
    assert!(std::fs::read_to_string(&a).unwrap().contains("aria-label=\"E = mc^2\""), "the formula, not an empty figure");
    assert_eq!(numbers(&it.take_figures()), [1], "gcf made no new figure");
    // in the next cell too (the formula was taken for display)
    let (_, err) = it.run(&format!("saveas(gcf, '{}')", b.display()));
    assert!(err.is_none(), "{err:?}");
    assert!(std::fs::read_to_string(&b).unwrap().contains("aria-label=\"E = mc^2\""));
    assert!(it.take_figures().is_empty());
    // with a plot, gcf is the plot
    let (_, err) = it.run(&format!("plot(1:3); title('p'); show('x'); saveas(gcf, '{}')", b.display()));
    assert!(err.is_none(), "{err:?}");
    assert!(std::fs::read_to_string(&b).unwrap().contains(">p<"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn console_lines_draw_into_the_figure() {
    let mut it = Interpreter::new();
    it.interactive = true;
    let mut line = |s: &str| {
        let (_, err) = it.run(s);
        assert!(err.is_none(), "{s}: {err:?}");
        numbers(&it.take_figures())
    };
    assert_eq!(line("figure(2)"), Vec::<usize>::new());
    assert_eq!(line("plot(1:3)"), [2]);
    assert_eq!(line("xlabel('d')"), [2]);
    assert_eq!(line("plot(1:4)"), [2]);
    assert_eq!(line("figure"), Vec::<usize>::new());
    assert_eq!(line("plot(1:4)"), [3]);
}

/// What a screen reader says for a figure: its title, else its axes, else what an animation
/// ends with; the SVG carries it as its <title>.
#[test]
fn figures_have_a_name_for_screen_readers() {
    let f = one("plot(1:3, [1 4 9]); title(\"Growth of $x^2$\")").remove(0);
    assert_eq!(f.accessible_name().as_deref(), Some("Growth of x^2"));
    // exported: a <title>, which documents read; on screen: aria-label, which shows no tooltip
    let svg = f.to_svg_export();
    assert!(svg[svg.find('>').unwrap() + 1..].starts_with("<title>Growth of x^2</title>"), "{}", &svg[..300.min(svg.len())]);
    let svg = f.to_svg();
    let root = &svg[..svg.find('>').unwrap()];
    assert!(root.starts_with("<svg xmlns=") && root.ends_with(" role=\"img\" aria-label=\"Growth of x^2\"") && !svg.contains("<title>"), "{}", &svg[..300.min(svg.len())]);
    let f = one("plot(1:3, [1 4 9]); xlabel(\"time (s)\"); ylabel(\"height\")").remove(0);
    assert_eq!(f.accessible_name().as_deref(), Some("height against time (s)"));
    assert_eq!(one("plot(1:3, [1 4 9])").remove(0).accessible_name(), None);
    let f = one("for k = 1:3\n plot(1:3, k*(1:3)); title(sprintf(\"step %d\", k)); F(k) = getframe;\nend\nmovie(F)").remove(0);
    assert_eq!(f.accessible_name().as_deref(), Some("Animation of 3 frames, ending with: step 3"));
}
