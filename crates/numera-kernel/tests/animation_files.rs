//! Animated GIFs written by exportgraphics(…, "Append", true), with the real PNG exporter
//! (numera-doc) and GIF encoder (numera-data) that the kernel installs.
use numera_kernel::Kernel;
use serde_json::json;

/// The pictures in a GIF, block by block: the bytes that start one can also occur in the
/// compressed data of another.
fn gif_frames(b: &[u8]) -> usize {
    let table = |flags: u8| if flags & 0x80 != 0 { 3 << ((flags & 7) + 1) } else { 0 };
    let mut i = 13 + table(b[10]);
    let mut frames = 0;
    while b[i] != 0x3B {
        match b[i] {
            0x21 => i += 2,
            0x2C => {
                frames += 1;
                i += 10 + table(b[i + 9]) + 1;
            }
            other => panic!("byte {i} starts no block: {other:#x}"),
        }
        while b[i] != 0 {
            i += b[i] as usize + 1;
        }
        i += 1;
    }
    assert_eq!(i, b.len() - 1, "nothing follows the end mark");
    frames
}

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
    assert_eq!(gif_frames(&gif), 4, "four frames");
    assert_eq!(gif.windows(11).filter(|w| w == b"NETSCAPE2.0").count(), 1, "loops, once");
    assert_eq!(*gif.last().unwrap(), 0x3B);
    // a different size is refused, and the file is left as it was
    let r = k.handle("eval", &json!({ "code": format!("plot(1:3, \"size\", [300 200]); exportgraphics(gcf, \"{p}\", \"Append\", true, \"Resolution\", 48)") })).unwrap();
    assert!(r["error"]["message"].as_str().unwrap_or("").contains("same size"), "{r}");
    assert_eq!(std::fs::read(&path).unwrap(), gif);
    let _ = std::fs::remove_dir_all(&dir);
}
