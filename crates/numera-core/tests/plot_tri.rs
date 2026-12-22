//! Triangle plots (`triplot`, `trisurf`, `trimesh`), `quiver3`, `contour3`, colour limits
//! (`clim`, `caxis`), the colorbar's label, and `scatter3` with one RGB row per point.

use numera_core::plot::{Colormap, Layer};
use numera_core::Interpreter;

fn it_after(src: &str) -> Interpreter {
    let mut it = Interpreter::new();
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    it
}

fn last_svg(it: &Interpreter) -> String {
    it.figures.last().expect("a figure").to_svg()
}

fn err(src: &str) -> String {
    let mut it = Interpreter::new();
    it.eval(src).expect_err(src).to_string()
}

fn count(svg: &str, what: &str) -> usize {
    svg.matches(what).count()
}

#[test]
fn triplot_draws_each_edge_once() {
    // two triangles sharing an edge: 5 edges, each two points and a break
    let it = it_after("x = [0 1 0 1]; y = [0 0 1 1]; h = triplot([1 2 3; 2 4 3], x, y, \"r\");");
    let f = it.figures.last().unwrap();
    assert_eq!(f.series.len(), 1);
    assert_eq!(f.series[0].x.len(), 15);
    assert_eq!(f.series[0].x.iter().filter(|v| v.is_nan()).count(), 5);
    assert!(f.styles[0].color.is_some());
    assert!(it.get_var("h").is_some());
    // delaunay's triangles go straight in
    let it = it_after("rng(2); x = rand(12, 1); y = rand(12, 1); triplot(delaunay(x, y), x, y)");
    assert!(it.figures.last().unwrap().series[0].x.len() > 30);
}

#[test]
fn trisurf_and_trimesh_draw_one_face_per_triangle() {
    let it = it_after("x = [0 1 0 1]; y = [0 0 1 1]; trisurf([1 2 3; 2 4 3], x, y, [0 1 1 2])");
    let svg = last_svg(&it);
    assert_eq!(count(&svg, r#"class="face""#), 2);
    assert_eq!(count(&svg, r#"class="colorbar""#), 1);
    // trimesh without z lies flat, a wire frame without a colour scale
    let it = it_after("x = [0 1 0 1]; y = [0 0 1 1]; trimesh([1 2 3; 2 4 3], x, y)");
    let svg = last_svg(&it);
    assert_eq!(count(&svg, r#"class="face""#), 2);
    assert_eq!(count(&svg, r#"class="colorbar""#), 0);
    // a triangle cut by zlim keeps its part inside the box
    let it = it_after("trisurf([1 2 3], [0 1 0], [0 0 1], [0 2 0]); zlim([0 1])");
    assert_eq!(count(&last_svg(&it), r#"class="face""#), 1);
    assert!(err("trisurf([1 2 5], [0 1 0], [0 0 1], [0 1 0])").contains("names point 5, but there are 3 points"));
    assert!(err("trisurf([1 2], [0 1 0], [0 0 1], [0 1 0])").contains("m×3"));
}

#[test]
fn quiver3_draws_arrows_with_barbs() {
    let it = it_after("h = quiver3([0 1], [0 0], [0 0], [0 0], [0 0], [1 1], 0);");
    let f = it.figures.last().unwrap();
    let Some(Layer::Surface(sf)) = f.layers.last() else { panic!("no 3-D layer") };
    let c = &sf.curves[0];
    // shaft, break, barb–tip–barb, break: 7 points an arrow; scale 0 keeps the lengths
    assert_eq!(c.x.len(), 14);
    assert_eq!(c.z[1], 1.0);
    assert!(c.z[3] < 1.0 && c.z[5] < 1.0);
    assert_eq!(count(&last_svg(&it), r#"class="line3""#), 1);
    // arrows of no length are left out
    let it = it_after("quiver3([0 1], [0 0], [0 0], [0 1], [0 0], [0 0])");
    let Some(Layer::Surface(sf)) = it.figures.last().unwrap().layers.last() else { panic!() };
    assert_eq!(sf.curves[0].x.len(), 7);
    assert!(err("quiver3([0 1], [0 0], [0 0], [0 0], [0 0])").contains("quiver3(x, y, z, u, v, w)"));
}

#[test]
fn contour3_draws_levels_at_their_heights() {
    let it = it_after("[X, Y] = meshgrid(linspace(-2, 2, 30)); contour3(X, Y, X.^2 + Y.^2, [1 2 3])");
    let f = it.figures.last().unwrap();
    let Some(Layer::Surface(sf)) = f.layers.last() else { panic!("no 3-D layer") };
    assert_eq!(sf.curves.len(), 3);
    for (c, level) in sf.curves.iter().zip([1.0, 2.0, 3.0]) {
        assert_eq!(c.values, vec![level]);
        assert!(c.z.iter().filter(|z| z.is_finite()).all(|z| (z - level).abs() < 1e-12));
    }
    let svg = last_svg(&it);
    assert_eq!(count(&svg, r#"class="line3""#), 3);
    assert_eq!(count(&svg, r#"class="colorbar""#), 1);
    // each level in its colour: the lowest the first of the colormap
    assert!(svg.contains(&format!(r#"stroke="{}""#, Colormap::default().hex(0.0))));
}

#[test]
fn clim_fixes_the_colour_scale() {
    let it = it_after("imagesc(magic(4)); clim([0 100]); L = clim;");
    assert_eq!(it.figures.last().unwrap().clim, Some((0.0, 100.0)));
    assert_eq!(it.get_var("L").unwrap().to_matrix().unwrap().data, vec![0.0, 100.0]);
    let svg = last_svg(&it);
    assert!(svg.contains(">100<"), "the colour scale runs to 100");
    // values above the limit take the last colour
    let top = Colormap::default().hex(1.0);
    let it = it_after("surf(5 * ones(3)); caxis([0 1])");
    let svg = last_svg(&it);
    assert_eq!(count(&svg, &format!(r#"fill="{top}""#)), 4);
    let it = it_after("surf(5 * ones(3)); caxis([0 1]); caxis(\"auto\")");
    assert_eq!(it.figures.last().unwrap().clim, None);
    // as an option
    let it = it_after("imagesc(magic(3), \"CLim\", [1 2])");
    assert_eq!(it.figures.last().unwrap().clim, Some((1.0, 2.0)));
}

#[test]
fn colorbar_label_and_off_in_3d() {
    let it = it_after("surf(magic(5)); colorbar(\"Label\", \"height (m)\")");
    let svg = last_svg(&it);
    assert!(svg.contains("height (m)"));
    assert_eq!(count(&svg, r#"class="colorbar""#), 1);
    let it = it_after("surf(magic(5)); colorbar off");
    assert_eq!(count(&last_svg(&it), r#"class="colorbar""#), 0);
    let it = it_after("imagesc(magic(3)); colorbar(\"Label\", \"count\")");
    assert!(last_svg(&it).contains("count"));
    let it = it_after("imagesc(magic(3), \"ColorbarLabel\", \"n\")");
    assert_eq!(it.figures.last().unwrap().clabel.as_deref(), Some("n"));
}

#[test]
fn scatter3_takes_one_rgb_row_per_point() {
    let it = it_after("scatter3([1 2 3], [1 2 3], [1 2 3], 40, [1 0 0; 0 1 0; 0 0 1], \"filled\")");
    let svg = last_svg(&it);
    for c in ["#ff0000", "#00ff00", "#0000ff"] {
        assert!(svg.contains(c), "{c}");
    }
    // three values for three points still go through the colormap
    let it = it_after("scatter3([1 2 3], [1 2 3], [1 2 3], 40, [1 2 3], \"filled\")");
    assert!(last_svg(&it).contains(&Colormap::default().hex(1.0)));
}

#[test]
fn time_bins_keep_units() {
    let dir = std::env::temp_dir().join(format!("numera-tri-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("p.csv");
    std::fs::write(&f, "t,P (kW)\n2024-01-01 00:00,1\n2024-01-01 05:00,3\n2024-01-02 01:00,5\n").unwrap();
    // forward slashes in single quotes: a Windows path keeps its separators (no escapes)
    let path = f.display().to_string().replace('\\', "/");
    let it = it_after(&format!("T = readtable('{path}'); G = groupsummary(T, \"t\", \"day\", \"mean\", \"P\");"));
    let g = it.get_var("G").unwrap();
    let numera_core::value::Value::Table(t) = g else { panic!("not a table") };
    let k = t.names.iter().position(|n| n == "mean_P").expect("mean_P");
    assert_eq!(t.heading(k), "mean_P (kW)");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn triangulation_objects_go_into_the_triangle_plots() {
    let it = it_after("DT = delaunayTriangulation([0 1 0 1], [0 0 1 1]); h = triplot(DT, \"r\");");
    let f = it.figures.last().unwrap();
    assert_eq!(f.series[0].x.iter().filter(|v| v.is_nan()).count(), 5);
    let it = it_after("DT = delaunayTriangulation([0 1 0 1], [0 0 1 1]); trisurf(DT, [0 1 1 2])");
    assert_eq!(count(&last_svg(&it), r#"class="face""#), 2);
    // a triangulation in space draws itself
    let it = it_after("TR = triangulation([1 2 3; 1 3 4], [0 0 0; 1 0 0; 1 1 1; 0 1 0]); trisurf(TR); P = TR.Points; C = TR.ConnectivityList;");
    assert_eq!(count(&last_svg(&it), r#"class="face""#), 2);
    assert_eq!(it.get_var("C").unwrap().to_matrix().unwrap().data.len(), 6);
    let it = it_after("TR = triangulation([1 2 3], [0 0 0; 1 0 0; 0 1 1]); triplot(TR); trimesh(TR)");
    assert_eq!(count(&last_svg(&it), r#"class="face""#), 1);
    assert!(err("triangulation([1 2 4], [0 0; 1 0; 0 1])").contains("names point 4"));
}

/// The unit cube in six tetrahedra around its diagonal.
const CUBE: &str = "X = [0 0 0; 1 0 0; 0 1 0; 1 1 0; 0 0 1; 1 0 1; 0 1 1; 1 1 1]; \
    T = [1 2 4 8; 1 2 6 8; 1 3 4 8; 1 3 7 8; 1 5 6 8; 1 5 7 8];";

#[test]
fn tetramesh_draws_the_outside_coloured_by_values() {
    let it = it_after(&format!("{CUBE} tetramesh(T, X, X(:, 1)); colorbar(\"Label\", \"u\")"));
    let svg = last_svg(&it);
    // six sides of two triangles each; the inner faces are not drawn
    assert_eq!(count(&svg, r#"class="face""#), 12);
    assert_eq!(count(&svg, r#"class="colorbar""#), 1);
    // the side x = 1 has the value 1: the last colour of the map
    assert!(svg.contains(&Colormap::default().hex(1.0)));
    // one value per tetrahedron is spread onto the points
    it_after(&format!("{CUBE} tetramesh(T, X, 1:6)"));
    assert!(err(&format!("{CUBE} tetramesh(T, X, 1:5)")).contains("one value per point (8) or per tetrahedron (6)"));
    assert!(err("tetramesh([1 2 3 9], [0 0 0; 1 0 0; 0 1 0; 0 0 1])").contains("names point 9"));
}

#[test]
fn tetramesh_slices_cut_through_the_mesh() {
    let it = it_after(&format!("{CUBE} tetramesh(T, X, X(:, 3), \"SliceX\", 0.5, \"SliceZ\", [0.25 0.75])"));
    let f = it.figures.last().unwrap();
    let slices: Vec<&numera_core::plot::Surface> = f.layers.iter().filter_map(|l| if let Layer::Surface(s) = l { Some(s) } else { None }).collect();
    assert_eq!(slices.len(), 3);
    // on z = 0.25 every point has the value 0.25
    assert!(slices[1].z.iter().all(|z| (z - 0.25).abs() < 1e-12));
    assert!(slices[1].cdata.iter().all(|v| (v - 0.25).abs() < 1e-12));
    let svg = last_svg(&it);
    assert!(count(&svg, r#"class="face""#) >= 6);
    assert!(err(&format!("{CUBE} tetramesh(T, X, \"SliceX\", 0.5)")).contains("slices show values"));
}
