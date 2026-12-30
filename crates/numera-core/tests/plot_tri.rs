//! Triangle plots (`triplot`, `trisurf`, `trimesh`), `quiver3`, `contour3`, colour limits
//! (`clim`, `caxis`), the colorbar's label, `scatter3` with one RGB row per point, and plots of
//! solids (`tetramesh`, `pdeplot3D`, `pdegplot`/`pdemesh` of a 3-D model).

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

fn surfaces(it: &Interpreter) -> Vec<numera_core::plot::Surface> {
    let f = it.figures.last().expect("a figure");
    f.layers.iter().filter_map(|l| if let Layer::Surface(s) = l { Some(s.clone()) } else { None }).collect()
}

/// A unit cube from the PDE session's mesher, quadratic unless `order` says otherwise.
fn cube_model(order: &str) -> String {
    format!("model = createpde(); model.Geometry = multicuboid(1, 1, 1); generateMesh(model, \"Hmax\", 0.5, \"GeometricOrder\", \"{order}\");")
}

#[test]
fn tetramesh_takes_quadratic_elements() {
    // 10-node elements become eight linear ones each, so the midside nodes show on the outside
    let it = it_after(&format!("{} N = model.Mesh.Nodes'; E = model.Mesh.Elements'; tetramesh(E, N, N(:, 3));", cube_model("quadratic")));
    let s = &surfaces(&it)[0];
    let linear = it_after(&format!("{} N = model.Mesh.Nodes'; E = model.Mesh.Elements'; tetramesh(E, N);", cube_model("linear")));
    assert_eq!(s.tri.len(), 4 * surfaces(&linear)[0].tri.len());
    let used: std::collections::HashSet<usize> = s.tri.iter().flatten().copied().collect();
    let corners: std::collections::HashSet<usize> = surfaces(&linear)[0].tri.iter().flatten().copied().collect();
    assert!(used.len() > corners.len());
    assert!(err("tetramesh([1 2 3 4 5], [0 0 0; 1 0 0; 0 1 0; 0 0 1; 1 1 1])").contains("m×10"));
}

#[test]
fn one_slice_plane_saves() {
    // a single SliceX has no width in x; the ticks of such a span used to never end
    let it = it_after("rng(1); P = rand(60, 3); T = delaunayn(P); tetramesh(T, P, P(:, 3), \"SliceX\", 0.5)");
    let s = &surfaces(&it)[0];
    assert!(s.x.iter().all(|&x| x == 0.5));
    assert!(count(&last_svg(&it), r#"class="face""#) > 10);
}

#[test]
fn pdeplot3d_colours_the_outside_and_cuts_slices() {
    let solve = format!(
        "{} applyBoundaryCondition(model, \"dirichlet\", \"Face\", 1:6, \"u\", 0); specifyCoefficients(model, \"m\", 0, \"d\", 0, \"c\", 1, \"a\", 0, \"f\", 1); r = solvepde(model);",
        cube_model("quadratic")
    );
    let it = it_after(&format!("{solve} pdeplot3D(model, \"ColorMapData\", r.NodalSolution)"));
    let s = &surfaces(&it)[0];
    assert_eq!(s.cdata.len(), s.x.len());
    assert!(s.smooth && s.fill.is_none());
    // the results' mesh, and nodes and elements, the same way; slices carry the solution inside
    let it = it_after(&format!("{solve} pdeplot3D(r.Mesh, \"ColorMapData\", r.NodalSolution, \"SliceZ\", 0.5, \"Mesh\", \"on\")"));
    let s = &surfaces(&it)[0];
    assert!(s.z.iter().all(|&z| z == 0.5));
    assert!(s.cdata.iter().cloned().fold(0.0, f64::max) > 0.04);
    let it = it_after(&format!("{solve} pdeplot3D(r.Mesh.Nodes, r.Mesh.Elements, \"ColorMapData\", r.NodalSolution)"));
    assert!(!surfaces(&it)[0].tri.is_empty());
    assert!(err(&format!("{solve} pdeplot3D(model, \"ColorMapData\", [1 2 3])")).contains("one value per node"));
    assert!(err(&format!("{solve} pdeplot3D(model, \"SliceX\", 0)")).contains("slices show values"));
    assert!(err("model = createpde(); model.Geometry = multicuboid(1, 1, 1); pdeplot3D(model)").contains("no mesh"));
}

#[test]
fn pdegplot_and_pdemesh_draw_a_solid() {
    let it = it_after(&format!("{} pdegplot(model, \"FaceLabels\", \"on\")", cube_model("linear")));
    let s = &surfaces(&it)[0];
    assert!(s.fill.is_some() && s.cdata.is_empty());
    let mut names: Vec<&str> = s.labels.iter().map(|l| l.2.as_str()).collect();
    names.sort();
    assert_eq!(names, ["F1", "F2", "F3", "F4", "F5", "F6"]);
    let svg = last_svg(&it);
    // the three faces toward the default view keep their labels; the edges of the cube are dark
    assert_eq!(count(&svg, r#"class="label3""#), 3);
    assert!(count(&svg, r#"class="edge3""#) > 0);
    assert!(!svg.contains("<svg class=\"colorbar\"") && !it.figures.last().unwrap().has_colour_scale());
    let it = it_after(&format!("{} pdemesh(model)", cube_model("linear")));
    let s = &surfaces(&it)[0];
    assert!(s.fill.is_some() && !s.smooth && s.labels.is_empty());
    // 2-D models still go to the 2-D drawings
    let it = it_after("model = createpde(); geometryFromEdges(model, decsg([3 4 0 1 1 0 0 0 1 1]', \"R1\", 'R1')); generateMesh(model); pdegplot(model); pdemesh(model)");
    assert!(surfaces(&it).is_empty());
}

#[test]
fn axis_equal_gives_a_3d_box_its_proportions() {
    // a line along x, 2 long, in a box 2 × 1 × 1: with axis equal the x axis is drawn longer
    let src = "plot3([0 2 2 0], [0 0 1 1], [0 0 1 1]);";
    let width = |svg: &str| {
        let xs: Vec<f64> = svg.split("<text x=\"").skip(1).filter_map(|t| t.split('"').next()?.parse().ok()).collect();
        xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - xs.iter().cloned().fold(f64::INFINITY, f64::min)
    };
    let plain = last_svg(&it_after(src));
    let equal = last_svg(&it_after(&format!("{src} axis equal")));
    assert_ne!(plain, equal);
    assert!(width(&equal) > 0.0 && width(&plain) > 0.0);
    // solids are drawn with equal axes
    let it = it_after("model = createpde(); model.Geometry = multicuboid(2, 1, 1); generateMesh(model, \"Hmax\", 0.5); pdegplot(model)");
    assert!(it.figures.last().unwrap().axis_equal);
}

#[test]
fn legend_keeps_commas_when_given_several_strings() {
    let names = |src: &str| it_after(src).figures.last().unwrap().series.iter().map(|s| s.label.clone().unwrap_or_default()).collect::<Vec<_>>();
    assert_eq!(names("plot(1:3, 1:3, 1:3, 3:-1:1); legend(\"Newton, τ = 12\", \"measured\")"), ["Newton, τ = 12", "measured"]);
    assert_eq!(names("plot(1:3, 1:3, 1:3, 3:-1:1); legend(\"a, b\")"), ["a", "b"]);
    assert_eq!(names("plot(1:3, 1:3, 1:3, 3:-1:1); legend(\"a, b\", \"Location\", \"northwest\")"), ["a", "b"]);
}

#[test]
fn tetramesh_colours_each_tetrahedron_flat_by_its_value() {
    // two tetrahedra sharing the face 2-3-4: six outside faces, three from each
    let src = "X = [0 0 0; 1 0 0; 0 1 0; 0 0 1; 1 1 1]; T = [1 2 3 4; 2 3 4 5];";
    let it = it_after(&format!("{src} tetramesh(T, X, [10 20])"));
    let Layer::Surface(s) = &it.figures[0].layers[0] else { panic!("a surface") };
    assert_eq!(s.tri.len(), 6);
    for t in &s.tri {
        let v: Vec<f64> = t.iter().map(|&k| s.cdata[k]).collect();
        assert!(v[0] == v[1] && v[1] == v[2] && (v[0] == 10.0 || v[0] == 20.0), "{v:?}");
    }
    assert_eq!(s.cdata.iter().filter(|&&v| v == 10.0).count(), 9);
    // a slice: each piece in the value of the tetrahedron it cuts
    let it = it_after(&format!("{src} tetramesh(T, X, [10 20], \"SliceZ\", 0.3)"));
    let Layer::Surface(s) = &it.figures[0].layers[0] else { panic!("a surface") };
    assert!(!s.tri.is_empty() && s.cdata.iter().all(|&v| v == 10.0 || v == 20.0));
    assert!(s.cdata.contains(&10.0) && s.cdata.contains(&20.0));
    // one value per point still interpolates
    let it = it_after(&format!("{src} tetramesh(T, X, [1 2 3 4 5])"));
    let Layer::Surface(s) = &it.figures[0].layers[0] else { panic!("a surface") };
    assert_eq!(s.cdata.len(), 5);
    assert!(err(&format!("{src} tetramesh(T, X, [1 2 3])")).contains("per tetrahedron (2)"));
}

#[test]
fn pdeplot3d_takes_one_value_per_element() {
    let src = "N = [0 0 0; 1 0 0; 0 1 0; 0 0 1; 1 1 1]'; E = [1 2 3 4; 2 3 4 5]';";
    let it = it_after(&format!("{src} pdeplot3D(N, E, \"ColorMapData\", [3 7])"));
    let Layer::Surface(s) = &it.figures[0].layers[0] else { panic!("a surface") };
    assert!(s.cdata.iter().all(|&v| v == 3.0 || v == 7.0));
    assert!(err(&format!("{src} pdeplot3D(N, E, \"ColorMapData\", [1 2 3])")).contains("per element (2)"));
}

#[test]
fn faces_of_layers_that_cross_are_cut_where_they_cross() {
    // a tilted plane through a bowl: faces of each that pass through the other are cut in two
    let one = it_after("[X, Y] = meshgrid(linspace(-1, 1, 9)); surf(X, Y, X.^2 + Y.^2)");
    let alone = count(&last_svg(&one), "class=\"face\"");
    assert_eq!(alone, 64);
    assert_eq!(count(&last_svg(&one), "face-edge"), 0);
    let both = it_after("[X, Y] = meshgrid(linspace(-1, 1, 9)); surf(X, Y, X.^2 + Y.^2); hold on; surf(X, Y, 0.3 + 0.4 * X); hold off");
    let svg = last_svg(&both);
    let faces = count(&svg, "class=\"face\"");
    assert!(faces > 128, "{faces}");
    // the pieces are outlined only along the faces' own edges, one outline path each
    assert!(count(&svg, "face-edge") > 0 && count(&svg, "face-edge") <= faces);
    // two slices through a mesh cross along a line
    let src = "X = [0 0 0; 1 0 0; 0 1 0; 1 1 0; 0 0 1; 1 0 1; 0 1 1; 1 1 1]; T = [1 2 4 8; 1 2 6 8; 1 3 4 8; 1 3 7 8; 1 5 6 8; 1 5 7 8];";
    let it = it_after(&format!("{src} tetramesh(T, X, X(:, 3), \"SliceX\", 0.4, \"SliceZ\", 0.7)"));
    let parts: usize = it.figures[0].layers.iter().map(|l| if let Layer::Surface(s) = l { s.tri.len() } else { 0 }).sum();
    assert!(count(&last_svg(&it), "class=\"face\"") > parts);
}

#[test]
fn pdegplot_draws_a_3d_model_before_it_is_meshed() {
    for g in ["multicuboid(2, 1, 1)", "multicylinder(1, 2)", "multisphere(1)"] {
        let src = format!("model = createpde(); model.Geometry = {g}; pdegplot(model, \"FaceLabels\", \"on\")");
        let it = it_after(&src);
        let f = it.figures.last().unwrap();
        let Layer::Surface(s) = &f.layers[0] else { panic!("a surface") };
        assert!(!s.tri.is_empty() && s.fill.is_some(), "{g}");
        assert!(!s.labels.is_empty() && s.labels.iter().any(|l| l.2 == "F1"), "{g}");
        // the model is still without a mesh
        assert!(err(&format!("{src}; pdeplot3D(model)")).contains("no mesh"), "{g}");
    }
    let it = it_after("model = createpde(); model.Geometry = multicuboid(2, 1, 1); pdegplot(model, \"FaceLabels\", \"on\")");
    let Layer::Surface(s) = &it.figures[0].layers[0] else { panic!() };
    assert_eq!(s.labels.len(), 6);
    assert!(err("model = createpde(); model.Geometry = multicuboid(1, 1, 1); pdemesh(model)").contains("no mesh"));
}

#[test]
fn patch_draws_polygons_in_2d_and_faces_in_3d() {
    // 2-D: as fill draws them, one polygon per column
    let it = it_after("patch([0 1 0.5; 1 2 1.5]', [0 0 1; 0 0 1]', \"r\", \"FaceAlpha\", 0.5)");
    let Layer::Polygons(p) = &it.figures[0].layers[0] else { panic!("polygons") };
    assert_eq!(p.shapes.len(), 2);
    assert_eq!(p.face_alpha, 0.5);
    let it = it_after("patch([0 1 1 0; 1 2 2 1]', [0 0 1 1; 0 0 1 1]', [1 2])");
    let Layer::Polygons(p) = &it.figures[0].layers[0] else { panic!("polygons") };
    assert_eq!(p.values.as_deref(), Some(&[1.0, 2.0][..]));
    // 3-D: a cube from Faces and Vertices, each face cut into two triangles
    let cube = "V = [0 0 0; 1 0 0; 1 1 0; 0 1 0; 0 0 1; 1 0 1; 1 1 1; 0 1 1]; F = [1 2 3 4; 5 6 7 8; 1 2 6 5; 2 3 7 6; 3 4 8 7; 4 1 5 8];";
    let it = it_after(&format!("{cube} patch(\"Faces\", F, \"Vertices\", V, \"FaceColor\", \"c\", \"FaceAlpha\", 0.3)"));
    let f = &it.figures[0];
    let Layer::Surface(s) = &f.layers[0] else { panic!("a surface") };
    assert_eq!(s.tri.len(), 12);
    assert_eq!(s.alpha, Some(0.3));
    let svg = f.to_svg();
    assert_eq!(svg.matches("fill-opacity=\"0.300\"").count(), 12, "every face see-through");
    // a value per face: each face keeps its own corners, so it is drawn in one colour
    let it = it_after(&format!("{cube} patch(\"Faces\", F, \"Vertices\", V, \"FaceVertexCData\", (1:6)', \"FaceColor\", \"flat\")"));
    let Layer::Surface(s) = &it.figures[0].layers[0] else { panic!() };
    assert_eq!(s.x.len(), 24);
    assert_eq!(s.cdata.len(), 24);
    // patch(X, Y, Z, C)
    let it = it_after("patch([0 1 0]', [0 0 1]', [0 0 1]', \"g\")");
    let Layer::Surface(s) = &it.figures[0].layers[0] else { panic!() };
    assert_eq!(s.tri, vec![[0, 1, 2]]);
    assert!(err(&format!("{cube} patch(\"Faces\", F, \"Vertices\", V(1:7, :))")).contains("names vertex 8"));
    assert!(err("patch(\"Faces\", [1 2 3])").contains("both"));
    assert!(err("patch([0 1 0]', [0 0 1]', [0 0 1]', [1 2])").contains("one per face"));
    assert!(err(&format!("{cube} patch(\"Faces\", F, \"Vertices\", V, \"FaceAlpha\", 2)")).contains("between 0 and 1"));
}

#[test]
fn face_alpha_on_solids_draws_every_face_see_through_back_to_front() {
    let src = "model = createpde(); model.Geometry = multicuboid(1, 1, 1); generateMesh(model, \"Hmax\", 0.5);";
    for call in ["pdegplot(model, \"FaceAlpha\", 0.4)", "pdeplot3D(model, \"FaceAlpha\", 0.4)", "pdemesh(model, \"FaceAlpha\", 0.4)"] {
        let it = it_after(&format!("{src} {call}"));
        let f = it.figures.last().unwrap();
        let Layer::Surface(s) = &f.layers[0] else { panic!("a surface") };
        assert_eq!(s.alpha, Some(0.4), "{call}");
        let svg = f.to_svg();
        let faces = svg.matches("class=\"face\"").count();
        assert!(faces > 0 && svg.matches("fill-opacity=\"0.400\"").count() == faces, "{call}");
    }
    let it = it_after("X = [0 0 0; 1 0 0; 0 1 0; 0 0 1]; tetramesh([1 2 3 4], X, \"FaceAlpha\", 0.5)");
    let Layer::Surface(s) = &it.figures[0].layers[0] else { panic!() };
    assert_eq!(s.alpha, Some(0.5));
    let it = it_after("[X, Y] = meshgrid(0:0.25:1); surf(X, Y, X.*Y, \"FaceAlpha\", 0.6)");
    let Layer::Surface(s) = &it.figures[0].layers[0] else { panic!() };
    assert_eq!(s.alpha, Some(0.6));
    assert!(err(&format!("{src} pdegplot(model, \"FaceAlpha\", -1)")).contains("between 0 and 1"));
}

#[test]
fn faces_of_one_patch_that_cross_are_cut_where_they_meet() {
    // two squares through each other at right angles, one patch: each is cut in two
    let src = "X = [0 1 1 0; 0.5 0.5 0.5 0.5]'; Y = [0.5 0.5 0.5 0.5; 0 1 1 0]'; Z = [0 0 1 1; 0 0 1 1]';";
    let svg = |extra: &str| it_after(&format!("{src} patch(X, Y, Z, [1 2]{extra})")).figures[0].to_svg();
    let crossing = svg("");
    assert_eq!(crossing.matches("class=\"face\"").count(), 8, "four triangles, each cut in two");
    // neighbours in one mesh only meet: a grid surface and a closed solid are not cut
    let it = it_after("[X, Y] = meshgrid(0:0.25:1); surf(X, Y, X.*Y)");
    assert_eq!(it.figures[0].to_svg().matches("class=\"face\"").count(), 16);
    let it = it_after("X = [0 0 0; 1 0 0; 0 1 0; 0 0 1]; tetramesh([1 2 3 4], X)");
    assert_eq!(it.figures[0].to_svg().matches("class=\"face\"").count(), 4);
}

#[test]
fn see_through_solids_show_the_labels_of_faces_behind() {
    let src = "model = createpde(); model.Geometry = multicuboid(1, 1, 1); pdegplot(model, \"FaceLabels\", \"on\"";
    let count = |extra: &str| it_after(&format!("{src}{extra})")).figures[0].to_svg().matches("class=\"label3\"").count();
    assert_eq!(count(""), 3);
    assert_eq!(count(", \"FaceAlpha\", 0.5"), 6);
}

#[test]
fn parametric_surfaces_sphere_cylinder_ellipsoid() {
    // sphere(n): (n+1)×(n+1) points on the unit sphere, poles exact
    let it = it_after("[X, Y, Z] = sphere(8); r = max(abs(X(:).^2 + Y(:).^2 + Z(:).^2 - 1)); s = size(X); z1 = Z(1, 1); x9 = X(9, 3);");
    let v = |n: &str| it.get_var(n).unwrap().to_matrix().unwrap().data.clone();
    assert!(v("r")[0] < 1e-12);
    assert_eq!(v("s"), vec![9.0, 9.0]);
    assert_eq!((v("z1")[0], v("x9")[0]), (-1.0, 0.0));
    // surf of X, Y, Z that are not a meshgrid draws every face of the parametric grid
    let it = it_after("[X, Y, Z] = sphere(8); surf(X, Y, Z)");
    let svg = last_svg(&it);
    assert!(count(&svg, r#"class="face""#) >= 56, "{}", count(&svg, r#"class="face""#));
    // without outputs each one draws itself
    for src in ["sphere", "sphere(6)", "cylinder", "cylinder([1 2 1], 12)", "ellipsoid(1, 2, 3, 3, 2, 1, 10)"] {
        let it = it_after(src);
        assert!(count(&last_svg(&it), r#"class="face""#) > 10, "{src}");
    }
    let it = it_after("[X, Y, Z] = cylinder([2 1], 4); h = Z(:, 1)'; r = X(1, 1); x2 = X(2, 1); s = size(X);");
    let v = |n: &str| it.get_var(n).unwrap().to_matrix().unwrap().data.clone();
    assert_eq!(v("h"), vec![0.0, 1.0]);
    assert_eq!((v("r")[0], v("x2")[0]), (2.0, 1.0));
    assert_eq!(v("s"), vec![2.0, 5.0]);
    let it = it_after("[X, Y, Z] = ellipsoid(1, 0, 0, 3, 2, 1); a = [min(X(:)) max(X(:)) max(Y(:)) max(Z(:))];");
    let a = it.get_var("a").unwrap().to_matrix().unwrap().data.clone();
    assert!((a[0] + 2.0).abs() < 1e-9 && (a[1] - 4.0).abs() < 1e-9 && (a[2] - 2.0).abs() < 0.02 && (a[3] - 1.0).abs() < 1e-9, "{a:?}");
    assert!(err("sphere(2)").contains("from 3 to 1000"));
    assert!(err("ellipsoid(0, 0, 0)").contains("ellipsoid(xc, yc, zc, xr, yr, zr)"));
    // a meshgrid still makes a height field
    let it = it_after("[X, Y] = meshgrid(1:3, 1:4); surf(X, Y, X + Y)");
    let Some(Layer::Surface(sf)) = it.figures[0].layers.first() else { panic!() };
    assert!(sf.pgrid.is_none() && sf.x.len() == 3 && sf.y.len() == 4);
}

#[test]
fn time_axes_in_3d() {
    // datetimes and durations on any axis of plot3, scatter3 and surf get calendar ticks
    let svg = last_svg(&it_after("t = datetime(2026, 1, 1) + days(0:9); plot3(t, 1:10, (1:10).^2)"));
    for d in ["Jan 01", "Jan 05", "Jan 09"] {
        assert!(svg.contains(&format!(">{d}<")), "{d}: {svg}");
    }
    let svg = last_svg(&it_after("scatter3(1:10, (1:10).^2, hours(0:9))"));
    assert!(svg.contains(">5 h<"), "{svg}");
    let it = it_after("surf(hours([1 2; 3 4]))");
    assert!(it.figures[0].ztime.is_some() && it.figures[0].xtime.is_none());
}
