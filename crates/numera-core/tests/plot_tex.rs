//! TeX in plot text (MATLAB's default `"Interpreter"`) and two y axes (`yyaxis`, `plotyy`).

use numera_core::Interpreter;

fn it_after(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    it
}

fn svg_of(src: &str) -> String {
    it_after(src).figures[0].to_svg()
}

fn err(src: &str) -> String {
    let mut it = Interpreter::new();
    it.eval(src).expect_err(src).to_string()
}

#[test]
fn labels_typeset_scripts_greek_and_symbols() {
    let svg = svg_of(r#"plot(1:3, 1:3); xlabel('t_{1} in s'); ylabel('v^2 (m^2/s^2)'); title('\alpha = 30^\circ \pm 2, \Omega \leq \infty');"#);
    // scripts are tspans raised or lowered, without the braces and carets
    assert!(svg.contains(r#"<tspan>t</tspan><tspan dy="2.40" font-size="8.64">1</tspan><tspan dy="-2.40"> in s</tspan>"#), "{svg}");
    assert!(svg.contains(r#"<tspan>v</tspan><tspan dy="-5.04" font-size="8.64">2</tspan>"#), "{svg}");
    assert!(!svg.contains("t_{1}") && !svg.contains("v^2"));
    for c in ["α", "∘", "±", "Ω", "≤", "∞"] {
        assert!(svg.contains(c), "{c}: {svg}");
    }
    // plain text is one element, as before
    let plain = svg_of("plot(1:3, 1:3); title('Results'); xlabel('time (s)');");
    assert!(plain.contains(r#"font-weight="600">Results</text>"#) && plain.contains(">time (s)</text>"), "{plain}");
    assert!(!plain.contains("tspan"));
}

#[test]
fn bold_italic_size_and_colour() {
    let svg = svg_of(r#"plot(1:3, 1:3); title('\bf Bold \rm and \it slanted'); xlabel('\color{red}hot \color[rgb]{0 0.5 0}cool \fontsize{20}big');"#);
    assert!(svg.contains(r#"<tspan font-weight="bold">Bold </tspan><tspan>and </tspan><tspan font-style="italic">slanted</tspan>"#), "{svg}");
    assert!(svg.contains(r##"<tspan fill="#dc2626">hot </tspan><tspan fill="#008000">cool </tspan><tspan font-size="22.00" fill="#008000">big</tspan>"##), "{svg}");
    // escapes and unknown commands
    let svg = svg_of(r#"plot(1:3, 1:3); xlabel('a\_b \{c\} \nosuch x');"#);
    assert!(svg.contains("a_b {c} \\nosuch x"), "{svg}");
}

#[test]
fn interpreter_none_and_latex() {
    let svg = svg_of("plot(1:3, 1:3, 'DisplayName', 'run_2'); title('data_2024.csv', 'Interpreter', 'none'); xlabel('x_1 $y^2$', 'Interpreter', 'latex'); legend('Interpreter', 'none');");
    assert!(svg.contains(">data_2024.csv</text>"), "{svg}");
    assert!(svg.contains(">run_2</text>"), "{svg}");
    // latex: only the $…$ is typeset, x_1 stays as typed
    assert!(svg.contains(">x_1</text>") && svg.contains("font-style=\"italic\">y</text>"), "{svg}");
    assert!(!svg.contains('\u{E000}') && !svg.contains('\u{E001}'));
    assert!(err("plot(1:3, 1:3); title('a', 'Interpreter', 'html')").contains("\"tex\", \"latex\" or \"none\""));
}

#[test]
fn every_text_reads_tex_and_takes_an_interpreter() {
    let svg = svg_of(
        r#"plot(1:3, 1:3); legend('v_{max}'); subtitle('k_B T'); text(2, 2, 'x_0'); text(1, 1, 'a_b', 'Interpreter', 'none');
           annotation('textbox', [0.2 0.2 0.3 0.1], 'String', '\beta_1'); xticks([1 2 3]); xticklabels(["t_0", "t_1", "t_2"]);"#,
    );
    for (s, why) in [
        ("<tspan>v</tspan><tspan dy=\"2.40\" font-size=\"8.64\">max</tspan>", "legend"),
        ("<tspan>k</tspan><tspan dy=\"2.40\" font-size=\"8.64\">B</tspan>", "subtitle"),
        ("<tspan>β</tspan>", "annotation"),
        (">a_b</text>", "text with Interpreter none"),
        ("<tspan>t</tspan><tspan dy=\"2.40\" font-size=\"8.64\">2</tspan>", "tick label"),
    ] {
        assert!(svg.contains(s), "{why}: {svg}");
    }
    let svg = svg_of("[x, y] = meshgrid(1:3); contourf(x, y, x + y); colorbar('Label', 'T_{air} (^\\circC)');");
    assert!(svg.contains("air") && svg.contains("∘") && !svg.contains("T_{air}"), "{svg}");
    let svg = svg_of("subplot(1, 2, 1); plot(1:3, 1:3); sgtitle('\\Delta t = 1');");
    assert!(svg.contains("Δ t = 1"), "{svg}");
}

#[test]
fn readouts_and_widths_use_the_text_as_shown() {
    let it = it_after("plot(1:3, [1 2 3], 'DisplayName', '\\alpha_{1}');");
    let p = it.figures[0].pick("", 2.0, 2.0, 2.0, 2.0, 0.1).expect("a point");
    assert_eq!(p.label.as_deref(), Some("α1"));
    assert_eq!(numera_core::tex::plain_text("v_{max} \\pm 2"), "vmax ± 2");
    assert_eq!(numera_core::tex::visible_len("\\alpha"), 1);
}

#[test]
fn text_with_math_and_tex_together() {
    let svg = svg_of("plot(1:3, 1:3); title('gain $K_p$ of x_1');");
    // one typeset group; the tex part's 1 is lowered
    assert!(svg.contains("<g transform=") && svg.contains(">of x</text>") && svg.contains(">1</text>"), "{svg}");
}

// ---------------------------------------------------------------- yyaxis

const TWO: &str = "t = 0:10; yyaxis left; plot(t, t, 'DisplayName', 'a'); ylabel('left'); yyaxis right; plot(t, 100 * t, 'DisplayName', 'b'); ylabel('right'); ylim([0 2000]);";

#[test]
fn yyaxis_keeps_a_side_each() {
    let it = it_after(TWO);
    assert_eq!(it.figures.len(), 1);
    let f = &it.figures[0];
    assert!(f.right_active());
    assert_eq!(f.ylabel.as_deref(), Some("right"));
    assert_eq!(f.ylim, Some((0.0, 2000.0)));
    let svg = f.to_svg();
    // the right ticks reach 2000 in the right side's colour, the left ones 10 in the left's
    assert!(svg.contains(r##"fill="#dc2626">2000</text>"##), "{svg}");
    assert!(svg.contains(r##"fill="#2563eb">10</text>"##), "{svg}");
    assert!(svg.contains(">left</text>") && svg.contains(">right</text>"));
    // the legend lists both sides
    assert!(svg.contains(">a</text>") && svg.contains(">b</text>"));
    // back on the left, ylim changes the left side only
    let it = it_after(&format!("{TWO} yyaxis left; ylim([-5 15]);"));
    let f = &it.figures[0];
    assert!(!f.right_active());
    assert_eq!(f.ylim, Some((-5.0, 15.0)));
    assert!(f.to_svg().contains(r##"fill="#dc2626">2000</text>"##));
}

#[test]
fn legend_names_the_left_side_then_the_right() {
    let plots = "t = 0:10; yyaxis left; plot(t, t); hold on; plot(t, 2 * t); yyaxis right; plot(t, 100 * t);";
    for active in ["", "yyaxis left;"] {
        let it = it_after(&format!("{plots} {active} legend('one', 'two', 'three');"));
        let f = &it.figures[0];
        assert_eq!(f.right_active(), active.is_empty());
        let labels = |f: &numera_core::plot::Figure| f.series.iter().map(|s| s.label.clone().unwrap_or_default()).collect::<Vec<_>>();
        let (here, there) = (labels(f), labels(f.yy.as_ref().unwrap().other.as_ref().unwrap()));
        let (left, right) = if f.right_active() { (there, here) } else { (here, there) };
        assert_eq!(left, ["one", "two"], "{active}");
        assert_eq!(right, ["three"], "{active}");
        let svg = f.to_svg();
        assert!(["one", "two", "three"].iter().all(|n| svg.contains(&format!(">{n}</text>"))), "{svg}");
    }
}

#[test]
fn a_plot_without_hold_replaces_its_side_only() {
    let it = it_after(&format!("{TWO} plot(0:10, 5 * (0:10), 'DisplayName', 'c');"));
    let f = &it.figures[0];
    assert_eq!(f.series.len(), 1);
    assert_eq!(f.series[0].label.as_deref(), Some("c"));
    let svg = f.to_svg();
    assert!(svg.contains(">a</text>") && svg.contains(">c</text>") && !svg.contains(">b</text>"), "{svg}");
    // under hold on it adds; lines of one side take turns of line style in its colour
    let it = it_after(&format!("{TWO} hold on; plot(0:10, 5 * (0:10));"));
    let f = &it.figures[0];
    assert_eq!(f.series.len(), 2);
    assert_eq!(f.series_color(1), "#dc2626");
    assert_eq!(f.style(1).dash, Some(numera_core::plot::Dash::Dashed));
    // a colour given stays
    let it = it_after("yyaxis right; plot(1:3, 1:3, 'g');");
    assert_eq!(it.figures[0].series_color(0), "#16a34a");
}

#[test]
fn yyaxis_in_subplots_with_datetimes_and_units() {
    let it = it_after(
        "d = datetime(2024, 1, 1:5); subplot(2, 1, 2); yyaxis left; plot(d, [1 2 3 4 5] * unit('kW')); yyaxis right; plot(d, [20 21 23 22 20] * unit('degC')); yticks([20 22 24]);",
    );
    let f = &it.figures[0].panels[1];
    assert!(f.yy.is_some() && f.xtime.is_some());
    assert_eq!(f.yticklabels.iter().map(|t| t.0).collect::<Vec<_>>(), vec![20.0, 22.0, 24.0]);
    let svg = it.figures[0].to_svg();
    assert!(svg.contains("(kW)") && svg.contains("(degC)"), "{svg}");
    assert!(svg.contains(r##"fill="#dc2626">22</text>"##) && !svg.contains(">21</text>"), "{svg}");
    assert!(svg.contains("Jan"), "datetime ticks: {svg}");
    // the other subplot has one y axis
    assert!(it.figures[0].panels[0].yy.is_none());
}

#[test]
fn zoom_pan_and_pick_on_two_axes() {
    let it = it_after("yyaxis left; plot(0:10, 0:10); ylim([0 10]); yyaxis right; plot(0:10, 100 * (0:10)); ylim([0 1000]); yyaxis left;");
    let mut f = it.figures[0].clone();
    let orig = f.view_state();
    assert_eq!((orig.ylim, orig.y2lim), (Some((0.0, 10.0)), Some((0.0, 1000.0))));
    // zooming the left axis to its lower half zooms the right one alike
    assert!(f.set_view(&orig, "", None, Some((0.0, 5.0))));
    let v = f.view_state();
    assert_eq!(v.ylim, Some((0.0, 5.0)));
    let (lo, hi) = v.y2lim.unwrap();
    assert!(lo.abs() < 1e-9 && (hi - 500.0).abs() < 1e-9, "{lo} {hi}");
    f.restore_view(&orig);
    assert_eq!(f.view_state(), orig);
    // a point on the right line, at the height of its value on the left axis
    let p = f.pick("", 4.0, 4.0, 10.0, 10.0, 0.05).expect("a point");
    assert_eq!((p.series, p.y), (0, 4.0));
    let p = f.pick("", 3.0, 3.1, 10.0, 10.0, 0.05).expect("a point");
    assert_eq!(p.x, 3.0);
    let p = f.pick("", 7.0, 2.0, 10.0, 10.0, 0.05);
    assert!(p.is_none());
    let p = f.pick("", 2.0, 2.0, 10.0, 10.0, 0.05).unwrap();
    assert!(p.at_y.is_none());
    let it = it_after("yyaxis left; plot(0:10, zeros(1, 11)); ylim([0 10]); yyaxis right; plot(0:10, 100 * (0:10)); ylim([0 1000]);");
    let p = it.figures[0].pick("", 6.0, 6.0, 10.0, 10.0, 0.05).expect("the right line");
    assert_eq!((p.series, p.y, p.at_y), (1, 600.0, Some(6.0)));
}

#[test]
fn plotyy_puts_two_lines_on_two_axes() {
    let it = it_after("x = 0:0.1:5; plotyy(x, sin(x), x, exp(x)); ylabel('exp');");
    let f = &it.figures[0];
    assert!(!f.right_active());
    assert_eq!(f.series.len(), 1);
    assert_eq!(f.ylabel.as_deref(), Some("exp"));
    let it = it_after("x = 1:10; plotyy(x, x, x, 10.^x, 'plot', 'semilogy');");
    let f = &it.figures[0];
    assert!(f.side_ylog(true) && !f.ylog);
    assert!(err("plotyy(1:3, 1:3)").contains("plotyy(x1, y1, x2, y2)"));
    assert!(err("yyaxis up").contains("left or right"));
}

#[test]
fn ticks_commands() {
    let it = it_after("plot(1:10, 1:10); xticks([2 4 8]); yticks([]);");
    let f = &it.figures[0];
    let svg = f.to_svg();
    assert!(svg.contains(">8</text>") && !svg.contains(">6</text>"), "{svg}");
    assert_eq!(f.tick_values(true).iter().map(|t| t.0).collect::<Vec<_>>(), vec![2.0, 4.0, 8.0]);
    assert!(f.tick_values(false).is_empty());
    let it = it_after(r#"plot(1:3, 1:3); xticklabels(["one", "two", "three"]); t = xticks; L = xticklabels;"#);
    assert!(it.figures[0].to_svg().contains(">two</text>"));
    let it = it_after("plot(1:10, 1:10); xticks([2 4]); xticks('auto');");
    assert!(it.figures[0].xticklabels.is_empty());
}

#[test]
fn ylines_and_bands_belong_to_their_side() {
    // a yline at 1500 made on the right is drawn on the right axis (0–2000), not off the left one (0–10)
    let it = it_after(&format!("{TWO} yline(1500, 'Label', 'limit'); yregion(200, 400); xline(5); yyaxis left; yline(5, 'Label', 'half');"));
    let f = &it.figures[0];
    assert_eq!(f.refs.iter().filter(|r| !r.vertical).count(), 1, "only the left yline is active now");
    let svg = f.to_svg();
    assert!(svg.contains(">limit<") && svg.contains(">half<"), "{svg}");
    // both horizontal lines are inside the plot area (y between its top and bottom)
    let ys: Vec<f64> = svg
        .match_indices("<line x1=\"")
        .filter_map(|(i, _)| {
            let t = &svg[i..i + 120];
            let y1: f64 = t.split("y1=\"").nth(1)?.split('"').next()?.parse().ok()?;
            let y2: f64 = t.split("y2=\"").nth(1)?.split('"').next()?.parse().ok()?;
            (y1 == y2 && t.contains("stroke-width=\"1.20\"")).then_some(y1)
        })
        .collect();
    assert_eq!(ys.len(), 2, "{svg}");
    // 5 of 0–10 on the left is half way up, 1500 of 0–2000 on the right three quarters
    assert_eq!(ys, vec![184.0, 102.0]);
}

#[test]
fn line_handles_follow_their_side() {
    let it = it_after("yyaxis left; h1 = plot(1:3, 1:3); yyaxis right; h2 = plot(1:3, [10 30 20]); set(h1, 'Color', 'g'); c = get(h1, 'Color'); y = get(h2, 'YData'); yyaxis left; set(h2, 'LineWidth', 4);");
    let f = &it.figures[0];
    assert!(!f.right_active());
    assert_eq!(f.series_color(0), "#16a34a");
    let other = f.yy.as_ref().unwrap().other.as_ref().unwrap();
    assert_eq!(other.styles[0].width, Some(4.0));
    assert_eq!(it.get_var("y").unwrap().to_matrix().unwrap().data, vec![10.0, 30.0, 20.0]);
}
