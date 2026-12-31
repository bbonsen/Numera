//! Showing and processing images (imaging.rs).

use numera_core::plot::{Layer, Pixels};
use numera_core::value::Value;
use numera_core::Interpreter;

fn eval(it: &mut Interpreter, src: &str) {
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

fn num(it: &Interpreter, name: &str) -> (usize, usize, Vec<f64>) {
    match it.get_var(name) {
        Some(v) => {
            let m = v.to_matrix().unwrap();
            (m.rows, m.cols, m.data.into_vec())
        }
        None => panic!("no variable {name}"),
    }
}

fn close(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

#[test]
fn imshow_embeds_a_png() {
    let mut it = Interpreter::new();
    eval(&mut it, "R = uint8([0 255; 128 64]); C = cat(3, R, R', 255 - R); imshow(C); figure; imshow([0 0.5; 1 NaN]); figure; imshow([1 2; 3 4], [0 0 0; 1 1 1; 1 0 0; 0 1 0]);");
    let figs = it.take_figures();
    assert_eq!(figs.len(), 3);
    for f in &figs {
        assert!(f.axes_off && f.yreverse && f.axis_equal);
        let svg = f.to_svg();
        assert!(svg.contains(r#"<image class="raster""#) && svg.contains("data:image/png;base64,iVBORw0KGgo"), "embedded PNG");
        assert!(!svg.contains("nm:"));
    }
    assert!(matches!(&figs[0].layers[0], Layer::Raster(r) if matches!(r.pixels, Pixels::Rgba(_)) && (r.width, r.height) == (2, 2)));
    assert!(matches!(&figs[1].layers[0], Layer::Raster(r) if matches!(r.pixels, Pixels::Scaled { lo: 0.0, hi: 1.0, .. })));
    assert_eq!(figs[1].colormap.name(), "gray");
    assert_eq!(figs[2].colormap.name(), "custom");
}

#[test]
fn image_and_custom_colormaps() {
    let mut it = Interpreter::new();
    eval(&mut it, "image([1 2; 3 1]); colormap([1 0 0; 0 1 0; 0 0 1]); M = colormap(); J = jet(4); g = gray(3);");
    let (r, c, m) = num(&it, "M");
    assert_eq!((r, c), (3, 3));
    assert!(close(&m, &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]));
    assert_eq!(num(&it, "J").0, 4);
    assert!(close(&num(&it, "g").2, &[0.0, 0.5, 1.0, 0.0, 0.5, 1.0, 0.0, 0.5, 1.0].map(|v: f64| (v * 255.0).round() / 255.0)));
    let figs = it.take_figures();
    assert!(matches!(&figs[0].layers[0], Layer::Raster(r) if matches!(r.pixels, Pixels::Indexed(_))));
    assert!(!figs[0].axes_off, "image keeps its axes");
    // the "colormap" option and contour fields take a matrix too
    eval(&mut it, "surf([1 2; 3 4], \"colormap\", [0 0 0; 1 1 1]); axis off");
    let figs = it.take_figures();
    assert_eq!(figs[0].colormap.colors().map(<[_]>::len), Some(2));
    let e = it.eval("colormap([0 0 2])").unwrap_err();
    assert!(e.hint.unwrap().contains("255"));
    let e = it.eval("colormap([0 0; 1 1])").unwrap_err();
    assert!(e.message.contains("N×3"));
}

#[test]
fn resizing_and_rotating() {
    let mut it = Interpreter::new();
    eval(&mut it, "A = imresize(ones(4, 6), 0.5); B = imresize(magic4, [NaN 8]); C = imresize(uint8([0 255; 255 0]), 2, \"bilinear\"); D = imresize([1 2; 3 4], 2, \"nearest\");".replace("magic4", "reshape(1:16, 4, 4)").as_str());
    assert_eq!(num(&it, "A").0..num(&it, "A").1, 2..3);
    assert!(num(&it, "A").2.iter().all(|v| (v - 1.0).abs() < 1e-12));
    assert_eq!((num(&it, "B").0, num(&it, "B").1), (8, 8));
    let c = num(&it, "C").2;
    assert!(c.iter().all(|v| v.fract() == 0.0 && (0.0..=255.0).contains(v)), "8-bit images stay whole numbers: {c:?}");
    assert_eq!(it.get_var("C").unwrap().type_name(), "uint8");
    assert_eq!(num(&it, "D").2, vec![1.0, 1.0, 3.0, 3.0, 1.0, 1.0, 3.0, 3.0, 2.0, 2.0, 4.0, 4.0, 2.0, 2.0, 4.0, 4.0]);
    eval(&mut it, "R = imrotate([1 2 3; 4 5 6], 90); L = imrotate([1 2 3; 4 5 6], -90); H = imrotate([1 2 3; 4 5 6], 180); Q = imrotate(ones(10), 45); K = imrotate(ones(10, 20), 30, \"bicubic\", \"crop\");");
    assert_eq!(num(&it, "R"), (3, 2, vec![3.0, 2.0, 1.0, 6.0, 5.0, 4.0]));
    assert_eq!(num(&it, "L"), (3, 2, vec![4.0, 5.0, 6.0, 1.0, 2.0, 3.0]));
    assert_eq!(num(&it, "H").2, vec![6.0, 3.0, 5.0, 2.0, 4.0, 1.0]);
    assert_eq!((num(&it, "Q").0, num(&it, "Q").1), (15, 15));
    assert_eq!((num(&it, "K").0, num(&it, "K").1), (10, 20));
    // colour images go channel by channel
    eval(&mut it, "C3 = imresize(cat(3, ones(2), 2 * ones(2), 3 * ones(2)), 3); s3 = size(C3); b3 = C3(:, :, 3);");
    assert_eq!(num(&it, "s3").2, vec![6.0, 6.0, 3.0]);
    assert_eq!(num(&it, "b3").2, vec![3.0; 36]);
    // an old-style {R, G, B} cell of whole numbers is read as uint8 and comes back as H×W×3
    eval(&mut it, "L = imresize({zeros(2), 255 * ones(2), 7 * ones(2)}, 2, \"nearest\"); sl = size(L); l3 = L(:, :, 3);");
    assert_eq!(num(&it, "sl").2, vec![4.0, 4.0, 3.0]);
    assert_eq!(num(&it, "l3").2, vec![7.0; 16]);
    assert_eq!(it.get_var("L").unwrap().type_name(), "uint8");
    assert!(matches!(it.get_var("L"), Some(Value::Typed(_))));
    let e = it.eval("imresize(ones(3), -1)").unwrap_err();
    assert!(e.hint.unwrap().contains("[240 NaN]"));
    let e = it.eval("imrotate(ones(3), 10, \"spline\")").unwrap_err();
    assert!(e.hint.unwrap().contains("bicubic"));
}

#[test]
fn grey_filters_and_histograms() {
    let mut it = Interpreter::new();
    eval(
        &mut it,
        "R = [255 0; 0 255]; G = [0 255; 0 255]; B = [0 0; 255 255];
         g = rgb2gray(uint8(cat(3, R, G, B))); m = rgb2gray([1 0 0; 0 0 1]); d = im2double(uint8(R)); d1 = im2double([0 0.5]);
         d16 = im2double(uint16([0 65535])); di = im2double(int16([-32768 32767])); gd = rgb2gray(cat(3, R, G, B) / 255);
         c = conv2([1 2; 3 4], [1 1; 1 1]); cs = conv2([1 2; 3 4], [1 1; 1 1], \"same\"); cv = conv2(ones(4), ones(3), \"valid\");
         sep = conv2([1 2], [1; 1], ones(3)); sep2 = conv2(ones(3), [1 1; 2 2]);
         f0 = imfilter(ones(3), ones(3) / 9); fr = imfilter(ones(3), ones(3) / 9, \"replicate\"); fs = imfilter([1 2 3], [1 1 1], \"symmetric\");
         fc = imfilter([1 2 3], [1 1 1], \"circular\"); ff = imfilter([1 2], [1 2], \"full\"); fcv = imfilter([1 2 3], [1 2 3], \"conv\");
         k = fspecial(\"gaussian\", 5, 1); a = fspecial(\"average\", [2 3]); s = fspecial(\"sobel\"); lp = fspecial(\"laplacian\", 0);
         [n, x] = imhist([0 0 1 0.5]); [n8, x8] = imhist(uint8([0 255 255 128]), 4); nb = imhist([true false true]);
         fu = imfilter(uint8([10 20 30]), [1 1 1] / 3);",
    );
    assert_eq!(num(&it, "g").2, vec![76.0, 29.0, 150.0, 255.0]);
    assert_eq!(it.get_var("g").unwrap().type_name(), "uint8");
    assert!(close(&num(&it, "gd").2, &[0.298936021293775, 0.114020904255103, 0.587043074451121, 1.0]));
    assert_eq!(num(&it, "d16").2, vec![0.0, 1.0]);
    assert_eq!(num(&it, "di").2, vec![0.0, 1.0]);
    assert_eq!(num(&it, "fu").2, vec![10.0, 20.0, 17.0]);
    assert_eq!(it.get_var("fu").unwrap().type_name(), "uint8");
    assert!(close(&num(&it, "m").2, &[0.298936021293775, 0.114020904255103, 0.298936021293775, 0.114020904255103, 0.298936021293775, 0.114020904255103]));
    assert_eq!(num(&it, "d").2, vec![1.0, 0.0, 0.0, 1.0]);
    assert_eq!(num(&it, "d1").2, vec![0.0, 0.5]);
    assert_eq!(num(&it, "c"), (3, 3, vec![1.0, 4.0, 3.0, 3.0, 10.0, 7.0, 2.0, 6.0, 4.0]));
    assert_eq!(num(&it, "cs"), (2, 2, vec![10.0, 7.0, 6.0, 4.0]));
    assert_eq!(num(&it, "cv"), (2, 2, vec![9.0; 4]));
    assert_eq!(num(&it, "sep"), num(&it, "sep2"));
    assert!(close(&num(&it, "f0").2, &[4.0, 6.0, 4.0, 6.0, 9.0, 6.0, 4.0, 6.0, 4.0].map(|v| v / 9.0)));
    assert!(close(&num(&it, "fr").2, &[1.0; 9]));
    assert_eq!(num(&it, "fs").2, vec![4.0, 6.0, 8.0]);
    assert_eq!(num(&it, "fc").2, vec![6.0, 6.0, 6.0]);
    assert_eq!(num(&it, "ff").2, vec![2.0, 5.0, 2.0]);
    assert_eq!(num(&it, "fcv").2, vec![4.0, 10.0, 12.0], "same as conv2(..., \"same\")");
    let k = num(&it, "k").2;
    assert!((k.iter().sum::<f64>() - 1.0).abs() < 1e-12 && (k[0] - k[24]).abs() < 1e-15 && k[12] > k[11]);
    assert_eq!(num(&it, "a"), (2, 3, vec![1.0 / 6.0; 6]));
    assert_eq!(num(&it, "s").2, vec![1.0, 0.0, -1.0, 2.0, 0.0, -2.0, 1.0, 0.0, -1.0]);
    assert_eq!(num(&it, "lp").2, vec![0.0, 1.0, 0.0, 1.0, -4.0, 1.0, 0.0, 1.0, 0.0]);
    let (r, c, n) = num(&it, "n");
    assert_eq!((r, c, n.iter().sum::<f64>()), (256, 1, 4.0));
    assert_eq!((n[0], n[128], n[255]), (2.0, 1.0, 1.0));
    assert_eq!(num(&it, "x").2[255], 1.0);
    assert_eq!(num(&it, "n8").2, vec![1.0, 0.0, 1.0, 2.0]);
    assert_eq!(num(&it, "x8").2, vec![0.0, 85.0, 170.0, 255.0]);
    assert_eq!(num(&it, "nb").2, vec![1.0, 2.0]);
    // imhist without outputs plots
    eval(&mut it, "imhist([0 0.5 1])");
    assert!(matches!(it.take_figures()[0].layers[0], Layer::Hist(_)));
    for (src, hint) in [("rgb2gray([1 2; 3 4])", "already grey"), ("fspecial(\"disk\")", "gaussian"), ("imfilter(ones(3), ones(3), \"mirror\")", "replicate"), ("imhist(ones(2, 2, 3))", "rgb2gray"), ("imshow(ones(2, 2, 4))", "cat(3, R, G, B)")] {
        let e = it.eval(src).unwrap_err();
        assert!(e.hint.as_deref().unwrap_or("").contains(hint), "{src}: {e:?}");
    }
    assert!(it.eval("imhist(ones(2), 4, 5)").unwrap_err().message.contains("at most 2"));
}

#[test]
fn image_colorbars() {
    let mut it = Interpreter::new();
    eval(&mut it, "imshow(uint8([0 128; 200 255])); colorbar; figure; image([1 2; 3 1]); colormap([1 0 0; 0 1 0; 0 0 1]); colorbar; figure; imagesc(magic(3)); colorbar off; figure; imshow(rand(4)); colorbar; colorbar off");
    let figs = it.take_figures();
    let svgs: Vec<String> = figs.iter().map(|f| f.to_svg()).collect();
    assert!(svgs[0].contains(r#"class="colorbar""#), "grey image colorbar");
    // 0..255 range: ticks include 0 and 250
    assert!(svgs[0].contains(">0</text>") && svgs[0].contains(">250</text>"));
    // indexed with three colours: three bands, one per colour, ticks at 1, 2, 3
    assert!(svgs[1].contains(r##"fill="#ff0000""##) && svgs[1].contains(r##"fill="#00ff00""##) && svgs[1].contains(r##"fill="#0000ff""##));
    assert!(!svgs[2].contains(r#"class="colorbar""#), "colorbar off on imagesc");
    assert!(!svgs[3].contains(r#"class="colorbar""#));
    eval(&mut it, "imshow(uint8(ones(2, 2, 3)))");
    let e = it.eval("colorbar").unwrap_err();
    assert!(e.hint.unwrap().contains("true-colour"));
    assert!(it.eval("colorbar sideways").unwrap_err().hint.unwrap().contains("colorbar off"));
}
