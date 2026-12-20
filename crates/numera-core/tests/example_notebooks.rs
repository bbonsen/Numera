//! The data example notebook runs without errors. In its own test binary because it
//! changes the working directory (notebooks read files relative to their folder).

#[test]
fn data_notebook_runs() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let src = std::fs::read_to_string(dir.join("data.nmd")).unwrap();
    std::env::set_current_dir(&dir).unwrap();
    let figs = std::env::temp_dir().join(format!("numera-data-nb-{}", std::process::id()));
    std::fs::create_dir_all(&figs).unwrap();
    let mut it = numera_core::Interpreter::new();
    let report = numera_core::notebook::run(&src, &mut it, &figs, "figs").unwrap();
    assert_eq!(report.failed, None, "{}", report.markdown);
    assert!(report.cells >= 10);
    assert!(report.markdown.contains("Netherlands"));
    assert!(report.markdown.contains("span = 165:00:00"), "dates section");
    let svgs = std::fs::read_dir(&figs).unwrap().count();
    assert_eq!(svgs, 10, "one figure per plotting cell");
}
