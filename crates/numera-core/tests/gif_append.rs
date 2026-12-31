//! exportgraphics(…, "Append", true): an animated GIF grown one frame per call. Needs the GIF
//! encoder of numera-data, so here only the parts that numera-core decides are checked; the
//! frames themselves are checked in numera-cli's tests.
use numera_core::Interpreter;

#[test]
fn append_options_are_checked() {
    let mut it = Interpreter::new();
    let e = |it: &mut Interpreter, code: &str| it.eval(code).unwrap_err().to_string();
    it.eval("plot(1:3)").unwrap();
    assert!(e(&mut it, "exportgraphics(gcf, \"a.png\", \"Append\", true)").contains("GIF"));
    assert!(e(&mut it, "exportgraphics(gcf, \"a.gif\", \"Wobble\", 1)").contains("unknown exportgraphics option"));
    assert!(e(&mut it, "exportgraphics(gcf, \"a.gif\", \"Append\")").contains("name/value"));
}
