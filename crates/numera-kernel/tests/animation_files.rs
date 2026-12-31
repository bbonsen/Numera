//! Animated GIFs written by exportgraphics(…, "Append", true), with the real PNG exporter
//! (numera-doc) and GIF encoder (numera-data) that the kernel installs.
use numera_kernel::Kernel;
use serde_json::json;


#[test]
fn append_grows_one_gif_a_frame_at_a_time() {
    let dir = std::env::temp_dir().join(format!("numera-gif-append-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("wave.gif");
    let _ = std::fs::remove_file(&path);
    let p = path.to_string_lossy().replace('\\', "/");
    let mut k = Kernel::new();
    let code = format!("x = linspace(0, 1, 30);\nfigure(1)\nfor k = 1:4\n  plot(x, sin(2*pi*(x + k/4))); ylim([-1 1]);\n  exportgraphics(gcf, \"{p}\", \"Append\", true, \"Resolution\", 48);\nend");
    let r = k.handle("eval", &json!({ "code": code })).unwrap();
    assert!(r["error"].is_null(), "{r}");
    let gif = std::fs::read(&path).unwrap();
    assert!(gif.starts_with(b"GIF89a"));
    assert_eq!(gif.windows(2).filter(|w| w == &[0x21, 0xF9]).count(), 4, "four frames");
    assert_eq!(gif.windows(11).filter(|w| w == b"NETSCAPE2.0").count(), 1, "loops, once");
    assert_eq!(*gif.last().unwrap(), 0x3B);
    // a different size is refused, and the file is left as it was
    let r = k.handle("eval", &json!({ "code": format!("plot(1:3, \"size\", [300 200]); exportgraphics(gcf, \"{p}\", \"Append\", true, \"Resolution\", 48)") })).unwrap();
    assert!(r["error"]["message"].as_str().unwrap_or("").contains("same size"), "{r}");
    assert_eq!(std::fs::read(&path).unwrap(), gif);
    let _ = std::fs::remove_dir_all(&dir);
}
