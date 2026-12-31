//! GeoTIFF through the interpreter: geotiffwrite, readgeoraster, georasterinfo, geoshow.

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

fn text(it: &Interpreter, name: &str) -> String {
    match it.get_var(name) {
        Some(Value::Str(s)) | Some(Value::Char(s)) => s.clone(),
        v => panic!("{name} is {v:?}"),
    }
}

#[test]
fn geotiff_round_trips() {
    let dir = std::env::temp_dir().join(format!("numera-geotiff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = |f: &str| dir.join(f).display().to_string().replace('\\', "/");
    let (a, b, c) = (p("a.tif"), p("b.tif"), p("c.tif"));
    let mut it = interp();
    // doubles, row 1 at the south edge (georefcells' default): written north-up, read back north-up
    it.eval(&format!(
        "Z = reshape(1:12, 3, 4) * 1.5; R = georefcells([10 13], [20 28], size(Z));
         geotiffwrite(\"{a}\", Z, R); [A, Q] = readgeoraster(\"{a}\", \"OutputType\", \"double\");
         cls = class(A); first = Q.ColumnsStartFrom; lat = Q.LatitudeLimits; lon = Q.LongitudeLimits; ext = Q.CellExtentInLatitude;
         same = isequal(A(end:-1:1, :), Z); I = georasterinfo(\"{a}\"); crs = I.CoordinateReferenceSystem; nat = I.NativeFormat;"
    ))
    .unwrap();
    assert_eq!(text(&it, "cls"), "double");
    assert_eq!(text(&it, "first"), "north");
    assert_eq!(mat(&it, "lat"), vec![10.0, 13.0]);
    assert_eq!(mat(&it, "lon"), vec![20.0, 28.0]);
    assert_eq!(mat(&it, "ext"), vec![1.0]);
    assert_eq!(mat(&it, "same"), vec![1.0]);
    assert_eq!(text(&it, "crs"), "EPSG:4326");
    assert_eq!(text(&it, "nat"), "single");
    // uint8 RGB stays uint8; postings and planar references keep their kind
    it.eval(&format!(
        "C = uint8(cat(3, [0 50; 100 150], [1 2; 3 4], [9 8; 7 6]));
         R = georefpostings([40 41], [5 6], [2 2], \"ColumnsStartFrom\", \"north\");
         geotiffwrite(\"{b}\", C, R); [D, S] = readgeoraster(\"{b}\"); cls2 = class(D); ok2 = isequal(D, C); kind = S.RasterInterpretation;
         M = maprefcells([1000 3000], [500 1500], [2 4], \"ColumnsStartFrom\", \"north\");
         geotiffwrite(\"{c}\", uint16([1 2 3 4; 5 6 7 8]), M); [E, T] = readgeoraster(\"{c}\"); xw = T.XWorldLimits; cs = T.CoordinateSystemType;"
    ))
    .unwrap();
    assert_eq!(text(&it, "cls2"), "uint8");
    assert_eq!(mat(&it, "ok2"), vec![1.0]);
    assert_eq!(text(&it, "kind"), "postings");
    assert_eq!(mat(&it, "xw"), vec![1000.0, 3000.0]);
    assert_eq!(text(&it, "cs"), "planar");
    // a planar raster without EPSG:3857 is not placed on a map
    let e = it.eval("geoshow(E, T)").unwrap_err();
    assert!(format!("{e:?}").contains("mapshow"), "{e:?}");
    it.eval("mapshow(E, T); geoshow(A, Q)").unwrap();
    // a plain TIFF is not a GeoTIFF
    let plain = p("plain.tif");
    it.eval(&format!("imwrite(uint8(magic(4)), \"{plain}\")")).unwrap();
    let e = it.eval(&format!("readgeoraster(\"{plain}\")")).unwrap_err();
    assert!(format!("{e:?}").contains("no georeferencing"), "{e:?}");
    std::fs::remove_dir_all(&dir).ok();
}
