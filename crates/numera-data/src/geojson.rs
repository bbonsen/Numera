//! `readgeojson`: the features of a GeoJSON file (RFC 7946) as a struct array, one
//! element per feature, for `geoplot(S)`.
//!
//! Fields: `Type` (the geometry type, e.g. "Polygon"), `Lat` and `Lon` (row vectors in
//! degrees; NaN between the parts of a multi-part shape and between polygon rings),
//! and `Properties` (a struct of the feature's properties, in alphabetical order: numbers, text, logicals,
//! numeric arrays; anything else as its JSON text). A GeometryCollection's geometries
//! are joined like the parts of a multi-part shape (Type "GeometryCollection").

use numera_core::containers::{struct_val, StructArray};
use numera_core::error::{Error, Result};
use numera_core::interp::Interpreter;
use numera_core::matrix::Matrix;
use numera_core::value::Value;
use serde_json::Value as Json;
use std::path::Path;

/// The parts of a geometry as lists of (lon, lat).
fn parts(g: &Json, out: &mut Vec<Vec<(f64, f64)>>) -> std::result::Result<(), String> {
    let ty = g.get("type").and_then(Json::as_str).ok_or("a geometry without a type")?;
    if ty == "GeometryCollection" {
        for g in g.get("geometries").and_then(Json::as_array).ok_or("a GeometryCollection without geometries")? {
            parts(g, out)?;
        }
        return Ok(());
    }
    let c = g.get("coordinates").ok_or_else(|| format!("a {ty} without coordinates"))?;
    let point = |p: &Json| -> std::result::Result<(f64, f64), String> {
        match p.as_array().map(|a| a.as_slice()) {
            Some([x, y, ..]) => Ok((x.as_f64().ok_or("a coordinate that is not a number")?, y.as_f64().ok_or("a coordinate that is not a number")?)),
            _ => Err("a position needs longitude and latitude".into()),
        }
    };
    let line = |l: &Json| -> std::result::Result<Vec<(f64, f64)>, String> { l.as_array().ok_or("a line that is not a list of positions")?.iter().map(point).collect() };
    let list = |v: &Json| v.as_array().cloned().ok_or_else(|| format!("bad coordinates in a {ty}"));
    match ty {
        "Point" => out.push(vec![point(c)?]),
        "MultiPoint" => out.extend(list(c)?.iter().map(|p| point(p).map(|q| vec![q])).collect::<std::result::Result<Vec<_>, _>>()?),
        "LineString" => out.push(line(c)?),
        "MultiLineString" | "Polygon" => {
            for l in list(c)? {
                out.push(line(&l)?);
            }
        }
        "MultiPolygon" => {
            for poly in list(c)? {
                for l in poly.as_array().ok_or("bad MultiPolygon coordinates")? {
                    out.push(line(l)?);
                }
            }
        }
        other => return Err(format!("unknown geometry type \"{other}\"")),
    }
    Ok(())
}

fn json_value(v: &Json) -> Value {
    match v {
        Json::Null => Value::Num(Matrix::empty()),
        Json::Bool(b) => Value::boolean(*b),
        Json::Number(n) => Value::Num(Matrix::scalar(n.as_f64().unwrap_or(f64::NAN))),
        Json::String(s) => Value::Str(s.clone()),
        Json::Array(a) if a.iter().all(Json::is_number) => Value::Num(Matrix::row_vec(a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect())),
        other => Value::Str(other.to_string()),
    }
}

/// A valid field name from a property name (letters, digits, underscores; starting with
/// a letter), as MATLAB's `matlab.lang.makeValidName`.
fn field_name(s: &str) -> String {
    let mut n: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if !n.starts_with(|c: char| c.is_ascii_alphabetic()) {
        n.insert(0, 'x');
    }
    n
}

pub fn read(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path).map_err(|e| Error::msg(format!("cannot read \"{}\": {e}", path.display())))?;
    parse(&text).map_err(|e| Error::msg(format!("cannot read the GeoJSON file \"{}\": {e}", path.display())))
}

pub fn parse(text: &str) -> std::result::Result<Value, String> {
    let doc: Json = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let features: Vec<Json> = match doc.get("type").and_then(Json::as_str) {
        Some("FeatureCollection") => doc.get("features").and_then(Json::as_array).cloned().ok_or("a FeatureCollection without features")?,
        Some("Feature") => vec![doc.clone()],
        Some(_) => vec![serde_json::json!({ "type": "Feature", "geometry": doc, "properties": null })],
        None => return Err("not GeoJSON: no \"type\"".into()),
    };
    let fields = ["Type", "Lat", "Lon", "Properties"].map(String::from).to_vec();
    let mut elems = Vec::with_capacity(features.len());
    for f in &features {
        let geom = f.get("geometry").filter(|g| !g.is_null());
        let (ty, mut ps) = match geom {
            Some(g) => {
                let mut ps = Vec::new();
                parts(g, &mut ps)?;
                (g.get("type").and_then(Json::as_str).unwrap_or("").to_string(), ps)
            }
            None => (String::new(), Vec::new()),
        };
        let (mut lat, mut lon) = (Vec::new(), Vec::new());
        for (k, p) in ps.drain(..).enumerate() {
            if k > 0 {
                lat.push(f64::NAN);
                lon.push(f64::NAN);
            }
            for (x, y) in p {
                lon.push(x);
                lat.push(y);
            }
        }
        let props: Vec<(String, Value)> = match f.get("properties").and_then(Json::as_object) {
            Some(m) => m.iter().map(|(k, v)| (field_name(k), json_value(v))).collect(),
            None => Vec::new(),
        };
        elems.push(vec![Value::Str(ty), Value::Num(Matrix::row_vec(lat)), Value::Num(Matrix::row_vec(lon)), struct_val(StructArray::scalar(props))]);
    }
    Ok(struct_val(StructArray { nd: Vec::new(), class: None, rows: elems.len(), cols: 1, fields, elems }))
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "readgeojson",
        "S = readgeojson(\"file.geojson\") — the features of a GeoJSON file: a struct array with Type, Lat, Lon (NaN between parts)\n  and Properties; geoplot(S) draws them, S(k).Properties.name reads a property",
        |_, a, _| {
            let name = match a.first() {
                Some(Value::Str(s) | Value::Char(s)) => s.clone(),
                _ => return Err(Error::msg("give the file name: readgeojson(\"places.geojson\")")),
            };
            Ok(vec![read(Path::new(&name))?])
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_and_properties() {
        let src = r#"{"type": "FeatureCollection", "features": [
            {"type": "Feature", "geometry": {"type": "Point", "coordinates": [4.9, 52.37]}, "properties": {"name": "Amsterdam", "pop k": 921, "capital": true}},
            {"type": "Feature", "geometry": {"type": "MultiLineString", "coordinates": [[[0, 0], [1, 1]], [[2, 2], [3, 3]]]}, "properties": null},
            {"type": "Feature", "geometry": {"type": "Polygon", "coordinates": [[[0, 0], [10, 0], [10, 10], [0, 0]]]}, "properties": {"tags": [1, 2]}}]}"#;
        let Value::Struct(s) = parse(src).unwrap() else { panic!() };
        assert_eq!(s.numel(), 3);
        assert_eq!(s.get(0, "Type"), Some(&Value::Str("Point".into())));
        assert_eq!(s.get(0, "Lat").unwrap().to_matrix().unwrap().data, vec![52.37]);
        let lat = s.get(1, "Lat").unwrap().to_matrix().unwrap().data;
        assert_eq!(lat.len(), 5);
        assert!(lat[2].is_nan());
        assert_eq!(s.get(2, "Lon").unwrap().to_matrix().unwrap().data, vec![0.0, 10.0, 10.0, 0.0]);
        let Some(Value::Struct(p)) = s.get(0, "Properties") else { panic!() };
        assert_eq!(p.fields, ["capital", "name", "pop_k"], "in alphabetical order");
        assert!(parse(r#"{"type": "Feature", "geometry": {"type": "Circle", "coordinates": []}}"#).unwrap_err().contains("Circle"));
        assert!(parse("[1, 2]").unwrap_err().contains("GeoJSON"));
    }
}
