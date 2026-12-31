//! imread / imwrite through the interpreter, every format.

use numera_core::value::Value;
use numera_core::Interpreter;

fn interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_data::register(&mut it);
    it
}

fn mat(it: &Interpreter, name: &str) -> Vec<f64> {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).to_matrix().unwrap().data.into_vec()
}

#[test]
fn round_trips() {
    let dir = std::env::temp_dir().join(format!("numera-images-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = |f: &str| dir.join(f).display().to_string().replace('\\', "/");
    let mut it = interp();
    it.eval("R = reshape(0:5:255, 4, 13); G = 255 - R; B = mod(R * 3, 256); C = uint8(cat(3, R, G, B)); A = R > 100;").unwrap();
    for ext in ["png", "tif", "bmp", "gif", "webp"] {
        let f = p(&format!("c.{ext}"));
        it.eval(&format!("imwrite(C, \"{f}\"); D = imread(\"{f}\"); dr = D(:, :, 1); db = D(:, :, 3); cls = class(D); sz = size(D);")).unwrap_or_else(|e| panic!("{ext}: {e:?}"));
        assert_eq!(mat(&it, "sz"), vec![4.0, 13.0, 3.0], "{ext}");
        assert!(matches!(it.get_var("cls"), Some(Value::Str(s)) | Some(Value::Char(s)) if s == "uint8"), "{ext}");
        if ext == "gif" {
            // GIF has a 256-colour palette: close, not exact
            assert!(mat(&it, "dr").iter().zip(mat(&it, "R")).all(|(a, b)| (a - b).abs() < 40.0), "{ext}");
        } else {
            assert_eq!(mat(&it, "dr"), mat(&it, "R"), "{ext}");
            assert_eq!(mat(&it, "db"), mat(&it, "B"), "{ext}");
        }
    }
    // grey, 0–1 doubles become 8 bits; 16-bit PNG and TIFF keep their range
    let (g8, g16p, g16t, j, al, f_old) = (p("g.png"), p("g16.png"), p("g16.tif"), p("c.jpg"), p("a.png"), p("old.png"));
    it.eval(&format!(
        "imwrite(R / 255, \"{g8}\"); g = imread(\"{g8}\");
         imwrite(uint16(R * 257), \"{g16p}\"); h = imread(\"{g16p}\"); imwrite(uint16(R * 257), \"{g16t}\"); t = imread(\"{g16t}\");
         hc = class(h); tc = class(t);
         imwrite(C, \"{j}\", \"Quality\", 95); J = imread(\"{j}\"); jr = J(:, :, 1);
         imwrite(C, \"{al}\", \"Alpha\", A); [Q, map, alpha] = imread(\"{al}\"); qs = size(Q);
         imwrite(R, [0 0 0; 1 0 0; 0 1 0], \"{g8}\"); X = imread(\"{g8}\"); xr = X(:, :, 1);
         imwrite({{R, G, B}}, \"{f_old}\"); O = imread(\"{f_old}\"); ob = O(:, :, 3);"
    ))
    .unwrap();
    assert_eq!(mat(&it, "g"), mat(&it, "R"));
    let r257: Vec<f64> = mat(&it, "R").iter().map(|v| v * 257.0).collect();
    assert_eq!(mat(&it, "h"), r257);
    assert_eq!(mat(&it, "t"), r257);
    assert!(mat(&it, "jr").iter().zip(mat(&it, "R")).all(|(a, b)| (a - b).abs() < 12.0), "JPEG is close");
    assert!(mat(&it, "map").is_empty());
    assert_eq!(mat(&it, "alpha"), mat(&it, "A").iter().map(|v| v * 255.0).collect::<Vec<_>>());
    assert_eq!(mat(&it, "qs"), vec![4.0, 13.0, 3.0]);
    for v in ["hc", "tc"] {
        assert!(matches!(it.get_var(v), Some(Value::Str(s)) | Some(Value::Char(s)) if s == "uint16"), "{v}");
    }
    assert_eq!(mat(&it, "ob"), mat(&it, "B"), "an old {{R, G, B}} cell still writes");
    // imfinfo
    it.eval(&format!("i1 = imfinfo(\"{al}\"); i2 = imfinfo(\"{g16p}\"); i3 = imfinfo(\"{j}\"); i4 = imfinfo(\"{}\");
        w = i1.Width; hh = i1.Height; bd = [i1.BitDepth i2.BitDepth i3.BitDepth i4.BitDepth]; ct = {{i1.ColorType, i2.ColorType, i3.ColorType, i4.ColorType}};
        fm = {{i1.Format, i3.Format}}; fs = i1.FileSize; ha = i1.HasAlpha;", p("c.gif"))).unwrap();
    assert_eq!((mat(&it, "w"), mat(&it, "hh")), (vec![13.0], vec![4.0]));
    assert_eq!(mat(&it, "bd"), vec![32.0, 16.0, 24.0, 8.0]);
    assert_eq!(mat(&it, "fs"), vec![std::fs::metadata(&al).unwrap().len() as f64]);
    assert_eq!(mat(&it, "ha"), vec![1.0]);
    let strs = |n: &str| match it.get_var(n) {
        Some(Value::Cell(c)) => c.data.iter().map(|v| match v { Value::Str(s) | Value::Char(s) => s.clone(), _ => panic!() }).collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    assert_eq!(strs("ct"), ["truecolor", "grayscale", "truecolor", "indexed"]);
    assert_eq!(strs("fm"), ["png", "jpg"]);
    assert!(it.eval(&format!("imfinfo(\"{}\")", p("missing.png"))).is_err());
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
