//! Animations: frames kept by `getframe` in a loop that draws them, played by `movie` in the
//! current figure (an SVG that switches frames by SMIL), and what is refused.

use numera_core::plot::Figure;
use numera_core::Interpreter;

fn figures(src: &str) -> (Interpreter, Vec<Figure>) {
    let mut it = Interpreter::new();
    let (_, err) = it.run(src);
    assert!(err.is_none(), "{src}\n{}", err.unwrap());
    let f = it.take_figures();
    (it, f)
}

#[test]
fn a_loop_of_plots_becomes_one_animated_figure() {
    let (it, figs) = figures(
        r#"
        x = linspace(0, 1, 50);
        figure(1)
        for k = 1:10
            plot(x, sin(2*pi*(x - k/10)), "xlim", [0 1], "ylim", [-1 1], "title", sprintf("k = %d", k));
            F(k) = getframe;
        end
        n = numel(F); cls = class(F(3).cdata);
        movie(F, 2, 5)
    "#,
    );
    assert_eq!(it.get_var("n").unwrap().as_scalar().unwrap(), 10.0);
    assert_eq!(it.get_var("cls").unwrap().text().unwrap(), "frame");
    // one figure, number 1, holding the ten frames
    assert_eq!(figs.len(), 1, "{:?}", figs.iter().map(|f| f.number).collect::<Vec<_>>());
    let f = &figs[0];
    assert_eq!((f.number, f.frames.len(), f.fps, f.repeat), (1, 10, 5.0, 2));
    assert_eq!(f.frames[9].title.as_deref(), Some("k = 10"));
    let svg = f.to_svg();
    assert!(svg.contains(r#"data-frames="10""#));
    assert!(svg.contains(r#"dur="2s" repeatCount="2""#));
    assert!(!svg.contains("nm-axes"), "an animation has no zoom marks");
}

#[test]
fn without_figure_n_the_loop_still_draws_into_one_figure() {
    // getframe selects the figure it kept, as MATLAB's loop leaves one figure
    let (_, figs) = figures("for k = 1:5, plot(1:3, (1:3)*k); F(k) = getframe; end; movie(F)");
    assert_eq!(figs.len(), 1, "{:?}", figs.iter().map(|f| (f.number, f.frames.len())).collect::<Vec<_>>());
    assert_eq!(figs[0].frames.len(), 5);
}

#[test]
fn hold_does_not_merge_into_an_animation() {
    let (_, figs) = figures(
        r#"
        figure(1); plot(1:3); F(1) = getframe; plot(3:-1:1); F(2) = getframe;
        movie(F); hold on; plot(1:3, "r")
    "#,
    );
    // frames are never merged: the plot takes the animation's place in figure 1, alone
    assert_eq!(figs.len(), 1);
    assert!(figs[0].frames.is_empty());
    assert_eq!(figs[0].series.len(), 1);
}

#[test]
fn what_movie_and_getframe_refuse() {
    for (src, want) in [
        ("F = getframe;", "no figure to keep"),
        ("movie(1:3)", "is not a frame"),
        ("movie(struct(\"a\", 1))", "field cdata"),
        ("plot(1:2); F = getframe; movie(F, -1)", "n must be ≥ 0"),
        ("plot(1:2); F = getframe; movie(F, 1.5)", "whole number"),
        ("plot(1:2); F = getframe; movie(repmat(F, 1, 301))", "301 frames is more than 300"),
        ("plot(1:2); F = getframe; movie(F); G = getframe;", "an animation already"),
        // about 250 KB of SVG a frame: 100 of them are over the 20 MB budget
        ("imagesc(rand(60)); colorbar; F = getframe; movie(repmat(F, 1, 100))", "more than 20 MB"),
    ] {
        let mut it = Interpreter::new();
        let e = it.eval(src).unwrap_err().to_string();
        assert!(e.contains(want), "{src}: {e}");
    }
}

