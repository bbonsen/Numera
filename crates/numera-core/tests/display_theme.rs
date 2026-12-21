//! The display theme is process-wide, so it gets a test binary of its own.

use numera_core::plot::{set_display_theme, Theme};
use numera_core::Interpreter;

#[test]
fn screen_follows_the_app_and_files_stay_light() {
    let mut it = Interpreter::new();
    it.eval("plot(1:3); figure; plot(1:3); theme(\"light\")").unwrap();
    let figs = it.take_figures();
    set_display_theme(Theme::Dark);
    let bg = |svg: String, c: &str| svg.contains(&format!(r##"<rect width="100%" height="100%" fill="{c}"/>"##));
    assert!(bg(figs[0].to_svg(), "#111827"), "on screen: dark");
    assert!(bg(figs[0].to_svg_export(), "#ffffff"), "in files: light");
    assert!(bg(figs[1].to_svg(), "#ffffff"), "a figure that chose light stays light");
    set_display_theme(Theme::Light);
    assert!(bg(figs[0].to_svg(), "#ffffff"));
}
