//! Maps: geoplot, geoscatter, geodensityplot, geobasemap, geolimits (geo_cmds.rs, plot/geo.rs).

use numera_core::plot::geo::{Basemap, Projection};
use numera_core::plot::{Layer, PlotKind};
use numera_core::value::Value;
use numera_core::Interpreter;

fn eval(it: &mut Interpreter, src: &str) {
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

fn nums(it: &Interpreter, name: &str) -> Vec<f64> {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).to_matrix().unwrap().data.into_vec()
}

#[test]
fn geoplot_keeps_degrees_and_draws_a_map() {
    let mut it = Interpreter::new();
    eval(&mut it, "geoplot([52.37 48.86], [4.90 362.5], \"r-o\", \"LineWidth\", 2)");
    let figs = it.take_figures();
    let f = &figs[0];
    let g = f.geo.expect("a map");
    assert_eq!((g.projection, g.basemap), (Projection::Equirectangular, Basemap::Countries));
    // latitude first in, stored as x = lon (wrapped into -180..180), y = lat
    assert_eq!(f.series[0].x, vec![4.90, 2.5]);
    assert_eq!(f.series[0].y, vec![52.37, 48.86]);
    assert_eq!(f.styles[0].color.as_deref(), Some("#dc2626"));
    let svg = f.to_svg();
    assert!(svg.contains(r##"fill="#eef4fa""##), "sea colour");
    assert!(svg.contains("°N</text>") && svg.contains("°E</text>"), "degree ticks");
    assert!(svg.contains(r#"data-time="lon lat""#), "readout kinds for the app");
    assert!(!svg.contains("nm:"));
    // Mercator: the projected copy holds map y; the readout gets "mercator"
    eval(&mut it, "geoscatter([0 60], [0 10], \"Projection\", \"mercator\", \"Basemap\", \"none\")");
    let f = &it.take_figures()[0];
    assert_eq!(f.series[0].kind, PlotKind::Scatter);
    let p = f.projected();
    assert!((p.series[0].y[1] - (75f64.to_radians().tan().ln().to_degrees())).abs() < 1e-9, "y = ln(tan(45° + 30°))");
    let svg = f.to_svg();
    assert!(svg.contains(r#"data-time="lon mercator""#));
    assert!(!svg.contains("geo-land"), "no basemap");
}

#[test]
fn limits_basemap_and_hold() {
    let mut it = Interpreter::new();
    eval(&mut it, "geoplot([40 50], [0 10]); geolimits([35 60], [-12 30]); [la, lo] = geolimits(); b = geobasemap(); geobasemap coastlines; hold on; geoplot([45 46], [5 6], \"k\"); hold off");
    assert_eq!(nums(&it, "la"), vec![35.0, 60.0]);
    assert_eq!(nums(&it, "lo"), vec![-12.0, 30.0]);
    assert!(matches!(it.get_var("b"), Some(Value::Str(s)) if s == "countries"));
    let figs = it.take_figures();
    assert_eq!(figs.len(), 1, "hold on draws on the same map");
    let f = &figs[0];
    assert_eq!(f.series.len(), 2);
    assert_eq!(f.geo.unwrap().basemap, Basemap::Coastlines);
    assert_eq!((f.xlim, f.ylim), (Some((-12.0, 30.0)), Some((35.0, 60.0))));
    // automatic limits: the data with room around it
    eval(&mut it, "geoplot([10 20], [30 50]); [la, lo] = geolimits();");
    assert_eq!(nums(&it, "la"), vec![9.0, 21.0]);
    assert_eq!(nums(&it, "lo"), vec![28.0, 52.0]);
    // zooming in the app sends map units; a map keeps latitude
    let mut f = it.take_figures().remove(0);
    eval(&mut it, "geoscatter(0, 0, \"Projection\", \"mercator\")");
    let mut m = it.take_figures().remove(0);
    let y = Projection::Mercator.y(45.0);
    let v = m.view_state();
    assert!(m.set_view(&v, "", Some((-5.0, 5.0)), Some((0.0, y))));
    let (a, b) = m.ylim.unwrap();
    assert!(a.abs() < 1e-12 && (b - 45.0).abs() < 1e-9);
    let v = f.view_state();
    assert!(f.set_view(&v, "", None, Some((10.0, 12.0))));
    assert_eq!(f.ylim, Some((10.0, 12.0)));
}

#[test]
fn density_and_errors() {
    let mut it = Interpreter::new();
    eval(&mut it, "lat = [50 50.1 50.2 51 52]; lon = [5 5.1 5 6 7]; geodensityplot(lat, lon, \"Radius\", 50); colorbar");
    let f = &it.take_figures()[0];
    let Layer::Raster(r) = &f.layers[0] else { panic!("a raster") };
    assert!(r.colorbar);
    // the surface covers the points with the reach of the kernel (1.5 × radius) around them
    let [x0, x1, y0, y1] = r.edges();
    assert!(x0 < 5.0 - 1.0 && x1 > 7.0 + 1.0 && y0 < 50.0 - 0.6 && y1 > 52.0 + 0.6);
    let svg = f.to_svg();
    assert!(svg.contains(r#"class="colorbar""#) && svg.contains(r#"<image class="raster""#));
    // Mercator resamples the rows
    eval(&mut it, "geodensity(lat, lon, [1 1 1 1 5], \"Projection\", \"mercator\")");
    let f = &it.take_figures()[0];
    let Layer::Raster(r) = &f.projected().layers[0] else { panic!() };
    assert!(r.height > 2 && (r.y.1 - Projection::Mercator.y(52.0)).abs() > 0.1);
    for (src, hint) in [
        ("geoplot([1 2], [3 4], [5 6])", "pairs"),
        ("geoplot([100 0], [0 0])", "latitude first"),
        ("geoplot([1 2], [3 4], \"Projection\", \"robinson\")", "mercator"),
        ("geoplot([1 2], [3 4], \"Basemap\", \"satellite\")", "coastlines"),
        ("plot(1:3); geobasemap none", "not a map"),
        ("geodensityplot([1 2], [3 4], \"Radius\", -1)", ""),
    ] {
        let e = it.eval(src).unwrap_err();
        let text = format!("{} {}", e.message, e.hint.clone().unwrap_or_default());
        assert!(text.contains(hint), "{src}: {e:?}");
    }
}

#[test]
fn nan_breaks_lines() {
    let mut it = Interpreter::new();
    eval(&mut it, "plot([1 2 NaN 3 4], [1 2 NaN 3 1])");
    let svg = it.take_figures()[0].to_svg();
    let d = svg.split(r#"<path d=""#).nth(1).unwrap().split('"').next().unwrap();
    assert_eq!(d.matches('M').count(), 2, "two pieces: {d}");
}

#[test]
fn scatter_sizes_and_colours() {
    use numera_core::plot::BubbleColors;
    let mut it = Interpreter::new();
    // values through the colormap, one size per point, solid
    eval(&mut it, "scatter([1 2 3], [4 5 6], [10 40 90], [0 5 10], \"filled\"); colorbar");
    let f = &it.take_figures()[0];
    let Layer::Bubbles(b) = &f.layers[0] else { panic!("bubbles") };
    assert_eq!(b.sizes, vec![10.0, 40.0, 90.0]);
    assert_eq!(b.colors, BubbleColors::Values(vec![0.0, 5.0, 10.0]));
    assert!(b.filled && b.colorbar);
    let svg = f.to_svg();
    // area 90 points² → radius √90 / 2
    assert!(svg.contains(&format!(r#"r="{:.2}""#, 90f64.sqrt() / 2.0)), "sized markers");
    // RGB rows, one colour, a marker and outlines
    eval(&mut it, "scatter([1 2], [3 4], 50, [1 0 0; 0 0 1])");
    let f = &it.take_figures()[0];
    let Layer::Bubbles(b) = &f.layers[0] else { panic!("bubbles") };
    assert_eq!(b.colors, BubbleColors::Rgb(vec!["#ff0000".into(), "#0000ff".into()]));
    assert!(f.to_svg().contains(r##"fill="none" stroke="#ff0000""##), "outlined");
    eval(&mut it, "scatter([1 2], [3 4], [], \"r\", \"s\", \"filled\", \"DisplayName\", \"sites\")");
    let f = &it.take_figures()[0];
    let Layer::Bubbles(b) = &f.layers[0] else { panic!("bubbles") };
    assert_eq!((b.sizes.clone(), b.label.as_deref()), (vec![36.0], Some("sites")));
    assert_eq!(f.layer_styles[0].color.as_deref(), Some("#dc2626"));
    // wrong counts are explained
    let e = it.eval("scatter([1 2 3], [1 2 3], [1 2])").unwrap_err();
    assert!(format!("{e:?}").contains("2 marker sizes for 3 points"));
    // geoscatter: latitude first, longitudes wrapped, Mercator projects the markers too
    eval(&mut it, "geoscatter([0 60], [10 370], [20 80], [1 2], \"Projection\", \"mercator\")");
    let f = &it.take_figures()[0];
    let Layer::Bubbles(b) = &f.layers[0] else { panic!("bubbles") };
    assert_eq!((b.x.clone(), b.y.clone()), (vec![10.0, 10.0], vec![0.0, 60.0]));
    let Layer::Bubbles(p) = &f.projected().layers[0] else { panic!("bubbles") };
    assert!((p.y[1] - 75f64.to_radians().tan().ln().to_degrees()).abs() < 1e-9);
    // a plain geoscatter ignores "filled" (its markers are solid)
    eval(&mut it, "geoscatter([50 51], [4 5], \"filled\")");
    assert_eq!(it.take_figures()[0].series.len(), 1);
}

#[test]
fn filled_polygons() {
    use numera_core::plot::Polygons;
    let mut it = Interpreter::new();
    // two polygons (one with a hole) and a line, as readgeojson gives them
    eval(
        &mut it,
        "S(1).Type = \"Polygon\"; S(1).Lat = [45 45 52 52 45 NaN 47 47 49 49 47]; S(1).Lon = [0 6 6 0 0 NaN 2 4 4 2 2]; S(1).Properties.pop = 12;
         S(2).Type = \"MultiPolygon\"; S(2).Lat = [46 46 48 46]; S(2).Lon = [13 15 14 373]; S(2).Properties.pop = 5;
         S(3).Type = \"LineString\"; S(3).Lat = [44 48]; S(3).Lon = [1 5]; S(3).Properties.pop = NaN;",
    );
    eval(&mut it, "geoplot(S)");
    let f = &it.take_figures()[0];
    let Layer::Polygons(p) = &f.layers[0] else { panic!("polygons") };
    assert_eq!(p.shapes.len(), 2);
    assert_eq!(p.shapes[1].0, vec![13.0, 15.0, 14.0, 13.0], "longitudes wrapped");
    assert!(p.values.is_none() && (p.face_alpha - 0.35).abs() < 1e-12);
    assert_eq!(f.series.len(), 1, "the line stays a line");
    let svg = f.to_svg();
    assert!(svg.contains(r#"fill-rule="evenodd""#) && svg.matches(r#"class="polygon""#).count() == 2);
    // the polygons are drawn under the line
    let line = svg.find(r#"stroke-width="1.8" stroke-linejoin="round""#).expect("the line");
    assert!(svg.find(r#"class="polygon""#).unwrap() < line);
    // colour by a property, with a colorbar
    eval(&mut it, "geoplot(S, \"ColorData\", \"pop\"); colorbar");
    let f = &it.take_figures()[0];
    let Layer::Polygons(Polygons { values: Some(v), colorbar: true, .. }) = &f.layers[0] else { panic!("values") };
    assert_eq!(v, &vec![12.0, 5.0]);
    assert!(f.to_svg().contains(r#"class="colorbar""#));
    eval(&mut it, "geoplot(S, \"FaceColor\", [0 1 0], \"FaceAlpha\", 1, \"EdgeColor\", \"none\")");
    let f = &it.take_figures()[0];
    let Layer::Polygons(p) = &f.layers[0] else { panic!() };
    assert_eq!((p.face_alpha, p.edge.as_deref()), (1.0, Some("none")));
    assert_eq!(f.layer_styles[0].color.as_deref(), Some("#00ff00"));
    for (src, hint) in [("geoplot(S, \"ColorData\", \"area\")", "no shape has a numeric property"), ("geoplot(S, \"ColorData\", [1 2])", "2 values for 3 shapes"), ("geoplot(S, \"FaceAlpha\", 2)", "between 0")] {
        let e = it.eval(src).unwrap_err();
        assert!(format!("{e:?}").contains(hint), "{src}: {e:?}");
    }
    // fill: one polygon per column
    eval(&mut it, "fill([0 1 0.5; 2 3 2.5]', [0 0 1; 0 0 1]', \"r\", \"DisplayName\", \"tri\"); legend show");
    let f = &it.take_figures()[0];
    let Layer::Polygons(p) = &f.layers[0] else { panic!() };
    assert_eq!((p.shapes.len(), p.face_alpha, p.label.as_deref()), (2, 1.0, Some("tri")));
    assert_eq!(f.layer_styles[0].color.as_deref(), Some("#dc2626"));
}

#[test]
fn tiles_from_a_folder() {
    use numera_core::plot::geo::tiles;
    // tiles whose pixels say which tile they are: (z, x, y) and the pixel column
    tiles::set_decoder(|p| {
        let parts: Vec<u8> = p.with_extension("").iter().rev().take(3).map(|s| s.to_string_lossy().parse().unwrap()).collect();
        let (y, x, z) = (parts[0], parts[1], parts[2]);
        Some((256, 256, (0..256 * 256).flat_map(|k| [z, x, y, (k % 256) as u8]).collect()))
    });
    let dir = std::env::temp_dir().join(format!("numera-tiles-{}", std::process::id()));
    for z in 0..=2u32 {
        for x in 0..1u32 << z {
            std::fs::create_dir_all(dir.join(format!("{z}/{x}"))).unwrap();
            for y in 0..1u32 << z {
                std::fs::write(dir.join(format!("{z}/{x}/{y}.png")), b"").unwrap();
            }
        }
    }
    let template = format!("{}/{{z}}/{{x}}/{{y}}.png", dir.display().to_string().replace('\\', "/"));
    let mut it = Interpreter::new();
    eval(&mut it, &format!("addCustomBasemap(\"test\", \"{template}\", \"Attribution\", \"Test tiles\")"));
    let k = match Basemap::parse("TEST") {
        Some(Basemap::Tiles(k)) => k,
        b => panic!("{b:?}"),
    };
    let set = tiles::get(k).unwrap();
    // the eastern half, north of the equator, at a size that wants zoom 3: only 0..2 exist
    let m = Projection::Mercator;
    let img = tiles::compose(&set, m, (0.0, 180.0), (m.y(0.0), m.y(80.0)), 600, 300).unwrap();
    let px = |c: usize, r: usize| &img[(r * 600 + c) * 4..(r * 600 + c) * 4 + 4];
    // zoom 2: 0–90°E is tile x 2, 90–180°E tile x 3; north of the equator rows 0 and 1
    assert_eq!(&px(10, 299)[..3], &[2, 2, 1]);
    assert_eq!(&px(590, 0)[..3], &[2, 3, 0]);
    // 45°E is the middle of tile 2: pixel column 128
    assert_eq!(px(150, 150)[3], 128);
    // 66.51°N is the edge between rows 0 and 1 (y = 1 at zoom 2)
    let edge = (m.y(80.0) - m.y(66.513)) / (m.y(80.0) - m.y(0.0)) * 300.0;
    assert_eq!(px(10, edge as usize - 1)[2], 0);
    assert_eq!(px(10, edge as usize + 1)[2], 1);
    // a map with the basemap embeds the image and credits the tiles
    eval(&mut it, "geoplot([10 20], [10 20], \"Basemap\", \"test\")");
    let svg = it.take_figures()[0].to_svg();
    assert!(svg.contains(r#"<image class="raster""#) && svg.contains("Test tiles"));
    eval(&mut it, "removeCustomBasemap(\"test\")");
    assert!(Basemap::parse("test").is_none());
    for (src, hint) in [
        ("addCustomBasemap(\"osm\", \"https://tile.example.org/{z}/{x}/{y}.png\")", "does not download"),
        ("addCustomBasemap(\"osm\", \"no-such-folder/{z}/{x}/{y}.png\")", "no folder"),
        ("addCustomBasemap(\"osm\", \"tiles/{x}/{y}.png\")", "{z}"),
        ("addCustomBasemap(\"countries\", \"tiles/{z}/{x}/{y}.png\")", "built-in"),
    ] {
        let e = it.eval(src).unwrap_err();
        assert!(format!("{e:?}").contains(hint), "{src}: {e:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
