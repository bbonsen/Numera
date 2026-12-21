//! imread / imwrite through the interpreter, every format.

use numera_core::value::Value;
use numera_core::Interpreter;

fn interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_data::register(&mut it);
    it
}

fn mat(it: &Interpreter, name: &str) -> Vec<f64> {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).to_matrix().unwrap().data
}

#[test]
fn round_trips() {
    let dir = std::env::temp_dir().join(format!("numera-images-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = |f: &str| dir.join(f).display().to_string().replace('\\', "/");
    let mut it = interp();
    it.eval("R = reshape(0:5:255, 4, 13); G = 255 - R; B = mod(R * 3, 256); C = {R, G, B}; A = R > 100;").unwrap();
    for ext in ["png", "tif", "bmp", "gif", "webp"] {
        let f = p(&format!("c.{ext}"));
        it.eval(&format!("imwrite(C, \"{f}\"); D = imread(\"{f}\"); dr = D{{1}}; db = D{{3}};")).unwrap_or_else(|e| panic!("{ext}: {e:?}"));
        if ext == "gif" {
            // GIF has a 256-colour palette: close, not exact
            assert!(mat(&it, "dr").iter().zip(mat(&it, "R")).all(|(a, b)| (a - b).abs() < 40.0), "{ext}");
        } else {
            assert_eq!(mat(&it, "dr"), mat(&it, "R"), "{ext}");
            assert_eq!(mat(&it, "db"), mat(&it, "B"), "{ext}");
        }
    }
    // grey, 0–1 doubles become 8 bits; 16-bit PNG and TIFF keep their range
    let (g8, g16p, g16t, j, al) = (p("g.png"), p("g16.png"), p("g16.tif"), p("c.jpg"), p("a.png"));
    it.eval(&format!(
        "imwrite(R / 255, \"{g8}\"); g = imread(\"{g8}\");
         imwrite(R * 257, \"{g16p}\"); h = imread(\"{g16p}\"); imwrite(R * 257, \"{g16t}\"); t = imread(\"{g16t}\");
         imwrite(C, \"{j}\", \"Quality\", 95); J = imread(\"{j}\"); jr = J{{1}};
         imwrite(C, \"{al}\", \"Alpha\", A); [Q, map, alpha] = imread(\"{al}\");
         imwrite(R, [0 0 0; 1 0 0; 0 1 0], \"{g8}\"); X = imread(\"{g8}\"); xr = X{{1}};"
    ))
    .unwrap();
    assert_eq!(mat(&it, "g"), mat(&it, "R"));
    let r257: Vec<f64> = mat(&it, "R").iter().map(|v| v * 257.0).collect();
    assert_eq!(mat(&it, "h"), r257);
    assert_eq!(mat(&it, "t"), r257);
    assert!(mat(&it, "jr").iter().zip(mat(&it, "R")).all(|(a, b)| (a - b).abs() < 12.0), "JPEG is close");
    assert!(mat(&it, "map").is_empty());
    assert_eq!(mat(&it, "alpha"), mat(&it, "A").iter().map(|v| v * 255.0).collect::<Vec<_>>());
    assert!(matches!(it.get_var("Q"), Some(Value::Cell(_))));
    // indexed: values ≥ 3 take row 3 (green) → red channel 0, index 2 → red 255
    let xr = mat(&it, "xr");
    assert_eq!((xr[0], xr[1]), (0.0, 0.0), "R(1,1)=0 → row 1 (black)");
    for (src, hint) in [
        (format!("imwrite(C, \"{}\")", p("x.xyz")), "PNG"),
        (format!("imwrite(C, \"{j}\", \"Alpha\", A)"), "PNG or TIFF"),
        (format!("imread(\"{}\")", p("missing.png")), "working directory"),
    ] {
        let e = it.eval(&src).unwrap_err();
        assert!(e.hint.as_deref().unwrap_or("").contains(hint), "{src}: {e:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
