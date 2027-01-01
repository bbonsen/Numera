//! The `pde2d` block: a 2-D PDE model reduced by `pdeReduce` and simulated as the
//! `state_space` block it becomes; its steady state, the same run as that `state_space` block,
//! its size without evaluation, and its errors.

use numera_core::interp::Interpreter;
use numera_sim::model::BlockKind;

/// A unit square plate (edges 1 bottom, 2 right, 3 top, 4 left), d u' = Δu, built by init:
/// the left edge held at w1, a flux w2 into the right edge; outputs u(0.5, 0.5) and the mean
/// of u over the right edge. Steady state u = w1 + w2·x.
const INIT: &str = r#"pm = createpde(); geometryFromEdges(pm, decsg([3 4 0 1 1 0 0 0 1 1]')); generateMesh(pm, \"Hmax\", 0.1, \"GeometricOrder\", \"linear\"); specifyCoefficients(pm, \"m\", 0, \"d\", 1, \"c\", 1, \"a\", 0, \"f\", 0);"#;

fn model(plate: &str) -> serde_json::Value {
    let src = format!(
        r#"{{"name":"plate","dt":0.05,"t_end":6,"solver":"dopri45","rtol":1e-8,"atol":1e-10,"init":"{INIT}",
  "blocks":[{{"id":"w","type":"constant","value":[1,2]}},{plate},{{"id":"y","type":"scope"}}],
  "connections":[["w","plate"],["plate","y"]]}}"#
    );
    serde_json::from_str(&src).unwrap_or_else(|e| panic!("{e}\n{src}"))
}

const PLATE: &str = r#"{"id":"plate","type":"pde2d","pde":"pm","value_inputs":[4],"flux_inputs":[2],"output_points":[[0.5,0.5]],"output_edges":[[2]],"modes":12}"#;

fn interp() -> Interpreter {
    let mut it = Interpreter::new();
    numera_sim::register(&mut it);
    it
}

fn last(r: &numera_sim::engine::SimResult, name: &str) -> f64 {
    *r.signals[name].last().unwrap()
}

#[test]
fn a_heated_plate_reaches_its_steady_state() {
    let mut it = interp();
    let m = numera_sim::prepare_model(&model(PLATE), Some(&mut it), None).unwrap();
    let b = m.blocks.iter().find(|b| b.id == "plate").unwrap();
    let BlockKind::StateSpace { a, .. } = &b.kind else { panic!("pde2d becomes a state_space block, not {:?}", b.kind) };
    assert_eq!(a.len(), 12);
    let r = numera_sim::simulate(&m).unwrap();
    // the static correction makes the steady state exact; the slowest mode, exp(−π²/4·t), is
    // below 1e-6 at t = 6
    assert!((last(&r, "y[1]") - 2.0).abs() < 1e-4, "middle {}", last(&r, "y[1]"));
    assert!((last(&r, "y[2]") - 3.0).abs() < 1e-4, "right edge {}", last(&r, "y[2]"));
}

#[test]
fn the_block_runs_as_the_state_space_block_of_pde_reduce() {
    let mut it = interp();
    let r1 = numera_sim::simulate(&numera_sim::prepare_model(&model(PLATE), Some(&mut it), None).unwrap()).unwrap();
    // the same model reduced in init, in a state_space block
    let mut it = interp();
    let ss = r#"{"id":"plate","type":"state_space","a":"A","b":"B","c":"C","d":"D"}"#;
    let mut v = model(ss);
    let init = v["init"].as_str().unwrap().to_string()
        + r#" [A, B, C, D] = ssdata(pdeReduce(pm, "ValueInputs", 4, "FluxInputs", 2, "OutputPoints", [0.5; 0.5], "OutputEdges", 2, "Modes", 12));"#;
    v["init"] = init.into();
    let r2 = numera_sim::simulate(&numera_sim::prepare_model(&v, Some(&mut it), None).unwrap()).unwrap();
    assert_eq!(r1.t, r2.t);
    assert_eq!(r1.signals, r2.signals);
}

#[test]
fn sets_and_points_can_be_expressions_and_the_size_is_known_without_evaluation() {
    // the sets as a cell and the points as a matrix, from expressions
    let plate = r#"{"id":"plate","type":"pde2d","pde":"pm","value_inputs":"{4}","flux_inputs":"2","output_points":"[0.5 0.25; 0.5 0.5]","modes":"6","static_correction":false,"x0":0}"#;
    let mut it = interp();
    let m = numera_sim::prepare_model(&model(plate), Some(&mut it), None).unwrap();
    let b = m.blocks.iter().find(|b| b.id == "plate").unwrap();
    let BlockKind::StateSpace { a, x0, .. } = &b.kind else { panic!() };
    assert_eq!((a.len(), x0.len()), (6, 6));
    let r = numera_sim::simulate(&m).unwrap();
    assert_eq!(r.signals.len(), 2);

    // structurally (nothing runs): a state_space of the right size
    let (m, guessed) = numera_sim::prepare_model_structure(&model(PLATE), None).unwrap();
    let b = m.blocks.iter().find(|b| b.id == "plate").unwrap();
    let BlockKind::StateSpace { a, .. } = &b.kind else { panic!() };
    assert_eq!(a.len(), 12);
    assert!(guessed.iter().any(|g| g == "plate: pde"), "{guessed:?}");
    let c = numera_sim::engine::Compiled::new(&m).unwrap();
    assert_eq!(c.n_states, 12);
}

#[test]
fn errors_name_the_block_and_the_parameter() {
    let mut it = interp();
    let bad = PLATE.replace(r#""pde":"pm""#, r#""pde":"nosuch""#);
    let e = numera_sim::prepare_model(&model(&bad), Some(&mut it), None).unwrap_err();
    assert!(e.contains("plate (pde2d)") && e.contains("`pde` = \"nosuch\""), "{e}");
    let mut it = interp();
    let bad = PLATE.replace(r#""value_inputs":[4]"#, r#""value_inputs":[9]"#);
    let e = numera_sim::prepare_model(&model(&bad), Some(&mut it), None).unwrap_err();
    assert!(e.contains("plate (pde2d)") && e.contains("edge 9 does not exist"), "{e}");
    let mut it = interp();
    let bad = PLATE.replace(r#""modes":12"#, r#""modes":12,"x0":[1,2]"#);
    let e = numera_sim::prepare_model(&model(&bad), Some(&mut it), None).unwrap_err();
    assert!(e.contains("12 states"), "{e}");
}

#[test]
fn the_generated_c_runs_the_reduced_model() {
    use std::process::Command;
    let cc = ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok());
    let Some(cc) = cc else {
        assert!(std::env::var_os("NUMERA_REQUIRE_CC").is_none(), "NUMERA_REQUIRE_CC is set, but there is no C compiler");
        return;
    };
    let mut v = model(PLATE);
    v["solver"] = "rk4".into();
    v["dt"] = 0.001.into();
    v["t_end"] = 0.5.into();
    v["blocks"][2] = serde_json::json!({"id": "y", "type": "outport"});
    let mut it = interp();
    let m = numera_sim::prepare_model(&v, Some(&mut it), None).unwrap();
    let sim = numera_sim::simulate(&m).unwrap();
    let code = numera_sim::generate_c(&m).unwrap();
    let dir = std::env::temp_dir().join(format!("numera_pde2d_c_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, body) in &code.files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    let src = code.files.iter().find(|(n, _)| n.ends_with(".c") && n != "main.c").unwrap().0.clone();
    let exe = dir.join("model_test");
    let st = Command::new(cc).args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-O2", "-o"]).arg(&exe).arg(dir.join("main.c")).arg(dir.join(&src)).arg("-lm").output().unwrap();
    assert!(st.status.success(), "C compile failed:\n{}", String::from_utf8_lossy(&st.stderr));
    let csv = String::from_utf8(Command::new(&exe).output().unwrap().stdout).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let header: Vec<&str> = csv.lines().next().unwrap().split(',').skip(1).collect();
    let rows: Vec<Vec<f64>> = csv.lines().skip(1).map(|l| l.split(',').map(|x| x.parse().unwrap()).collect()).collect();
    assert_eq!(header.len(), 2, "{header:?}");
    assert_eq!(rows.len(), sim.t.len() - 1);
    for (k, row) in rows.iter().enumerate() {
        for (c, name) in header.iter().enumerate() {
            let s = sim.signals[*name][k];
            assert!((row[c + 1] - s).abs() < 1e-9 * s.abs().max(1.0), "step {k} `{name}`: C {} vs sim {s}", row[c + 1]);
        }
    }
}

#[test]
fn the_heated_plate_example_runs() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/heated_plate.nsim")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut it = interp();
    let r = numera_sim::simulate(&numera_sim::prepare_model(&v, Some(&mut it), None).unwrap()).unwrap();
    // the plate starts at 0 and warms towards 1 (the held edge) by the time the flux comes on;
    // at the end close to 1 + 2·x
    let k3 = r.t.iter().position(|&t| t >= 2.99).unwrap();
    assert!((r.signals["u[1]"][k3] - 1.0).abs() < 0.01, "{}", r.signals["u[1]"][k3]);
    assert!((last(&r, "u[1]") - 2.0).abs() < 0.01 && (last(&r, "u[2]") - 3.0).abs() < 0.01, "{} {}", last(&r, "u[1]"), last(&r, "u[2]"));
}

/// A unit cube (centred on the z axis, z from 0 to 1), its bottom (face 1) held at 0: a flux into
/// the top (face 2) gives the steady state u = w·z.
const CUBE: &str = r#"cube = createpde(); cube.Geometry = multicuboid(1, 1, 1); generateMesh(cube, \"Hmax\", 0.5, \"GeometricOrder\", \"linear\"); specifyCoefficients(cube, \"m\", 0, \"d\", 1, \"c\", 1, \"a\", 0, \"f\", 0); applyBoundaryCondition(cube, \"dirichlet\", \"Face\", 1, \"u\", 0);"#;

/// Two temperatures exchanging heat, both 0 on the boundary: a source into equation 1 only.
const PAIR: &str = r#"pair = createpde(2); geometryFromEdges(pair, decsg([3 4 0 1 1 0 0 0 1 1]')); generateMesh(pair, \"Hmax\", 0.2, \"GeometricOrder\", \"linear\"); specifyCoefficients(pair, \"m\", 0, \"d\", 1, \"c\", 1, \"a\", [1; -1; -1; 1], \"f\", [0; 0]); applyBoundaryCondition(pair, \"dirichlet\", \"Edge\", 1:4, \"u\", [0 0]);"#;

fn model_of(init: &str, w: &str, block: &str) -> serde_json::Value {
    let src = format!(
        r#"{{"name":"pde","dt":0.05,"t_end":6,"solver":"dopri45","rtol":1e-8,"atol":1e-10,"init":"{init}",
  "blocks":[{{"id":"w","type":"constant","value":{w}}},{block},{{"id":"y","type":"scope"}}],
  "connections":[["w","plate"],["plate","y"]]}}"#
    );
    serde_json::from_str(&src).unwrap_or_else(|e| panic!("{e}\n{src}"))
}

/// The same run with the model reduced by pdeReduce in init, in a state_space block.
fn by_pde_reduce(init: &str, w: &str, call: &str) -> numera_sim::engine::SimResult {
    let mut v = model_of(init, w, r#"{"id":"plate","type":"state_space","a":"A","b":"B","c":"C","d":"D"}"#);
    v["init"] = format!("{} [A, B, C, D] = ssdata({call});", v["init"].as_str().unwrap()).into();
    numera_sim::simulate(&numera_sim::prepare_model(&v, Some(&mut interp()), None).unwrap()).unwrap()
}

#[test]
fn a_3d_block_reaches_its_steady_state_as_pde_reduce_gives_it() {
    let block = r#"{"id":"plate","type":"pde2d","pde":"cube","flux_inputs":[[2]],"output_points":[[0,0,0.5]],"output_faces":[[2]],"output_cells":[[1]],"modes":10}"#;
    let mut it = interp();
    let m = numera_sim::prepare_model(&model_of(CUBE, "1", block), Some(&mut it), None).unwrap();
    let r = numera_sim::simulate(&m).unwrap();
    // linear elements reproduce u = z: the centre 0.5, the top 1, the mean over the cube 0.5
    for (name, want) in [("y[1]", 0.5), ("y[2]", 1.0), ("y[3]", 0.5)] {
        assert!((last(&r, name) - want).abs() < 1e-4, "{name} {} (want {want})", last(&r, name));
    }
    let r2 = by_pde_reduce(CUBE, "1", r#"pdeReduce(cube, "FluxInputs", 2, "OutputPoints", [0; 0; 0.5], "OutputFaces", 2, "OutputCells", 1, "Modes", 10)"#);
    assert_eq!((&r.t, &r.signals), (&r2.t, &r2.signals));
}

#[test]
fn equation_numbers_pick_the_equations_of_a_system() {
    let block = r#"{"id":"plate","type":"pde2d","pde":"pair","source_inputs":[[1]],"input_equations":1,"output_points":[[0.5,0.5],[0.5,0.5]],"output_equations":[1,2],"modes":10}"#;
    let mut it = interp();
    let r = numera_sim::simulate(&numera_sim::prepare_model(&model_of(PAIR, "1", block), Some(&mut it), None).unwrap()).unwrap();
    // equation 2 is heated only through the exchange: it lags equation 1
    let (y1, y2) = (last(&r, "y[1]"), last(&r, "y[2]"));
    assert!(y2 > 0.0 && y2 < y1, "{y1} {y2}");
    let r2 = by_pde_reduce(PAIR, "1", r#"pdeReduce(pair, "SourceInputs", 1, "OutputPoints", [0.5 0.5; 0.5 0.5], "OutputEquations", [1 2], "Modes", 10)"#);
    assert_eq!((&r.t, &r.signals), (&r2.t, &r2.signals));
    // an expression for the equations gives the same
    let block = block.replace(r#""output_equations":[1,2]"#, r#""output_equations":"1:2""#);
    let r3 = numera_sim::simulate(&numera_sim::prepare_model(&model_of(PAIR, "1", &block), Some(&mut interp()), None).unwrap()).unwrap();
    assert_eq!(r3.signals, r2.signals);
}

#[test]
fn errors_of_systems_and_3d_name_the_key() {
    let cases = [
        (CUBE, r#"{"id":"plate","type":"pde2d","pde":"cube","flux_inputs":[2],"output_edges":[1]}"#, "a 3-D model has no edges"),
        (CUBE, r#"{"id":"plate","type":"pde2d","pde":"cube","flux_inputs":[2],"output_points":[[0.5,0.5]]}"#, "list of [x, y, z] points"),
        (CUBE, r#"{"id":"plate","type":"pde2d","pde":"cube","flux_inputs":[7],"output_cells":[1]}"#, "face 7 does not exist (the geometry has 6)"),
        (CUBE, r#"{"id":"plate","type":"pde2d","pde":"cube","flux_inputs":[2],"output_cells":[2]}"#, "cell 2 does not exist"),
        (INIT, r#"{"id":"plate","type":"pde2d","pde":"pm","flux_inputs":[2],"output_cells":[1]}"#, "a 2-D model has no cells"),
        (PAIR, r#"{"id":"plate","type":"pde2d","pde":"pair","flux_inputs":[1],"output_points":[[0.5,0.5]],"input_equations":3}"#, "`input_equations`: equation 3 does not exist (the model has 2)"),
        (PAIR, r#"{"id":"plate","type":"pde2d","pde":"pair","flux_inputs":[[1],[2]],"output_points":[[0.5,0.5]],"input_equations":[1,2,1]}"#, "3 equation numbers for 2 inputs"),
    ];
    for (init, block, want) in cases {
        let e = numera_sim::prepare_model(&model_of(init, "1", block), Some(&mut interp()), None).unwrap_err();
        assert!(e.contains("plate (pde2d)") && e.contains(want), "{block}: {e}");
    }
}

#[test]
fn the_block_picture_shows_the_mesh_and_gives_the_sizes() {
    let mut it = interp();
    let m = model(PLATE);
    let b: serde_json::Value = serde_json::from_str(PLATE).unwrap();
    let p = numera_sim::pde2d_picture(&m, &b, &mut it).unwrap();
    assert!(p["svg"].as_str().unwrap().starts_with("<svg"), "{p}");
    assert_eq!((p["inputs"].as_u64(), p["outputs"].as_u64(), p["states"].as_u64(), p["three"].as_bool()), (Some(2), Some(2), Some(12), Some(false)));
    let block = r#"{"id":"plate","type":"pde2d","pde":"cube","flux_inputs":[[2]],"output_points":[[0,0,0.5]],"modes":10}"#;
    let b: serde_json::Value = serde_json::from_str(block).unwrap();
    let p = numera_sim::pde2d_picture(&model_of(CUBE, "1", block), &b, &mut interp()).unwrap();
    assert_eq!((p["inputs"].as_u64(), p["outputs"].as_u64(), p["three"].as_bool()), (Some(1), Some(1), Some(true)));
    // an error names the key, as the simulation would
    let b: serde_json::Value = serde_json::from_str(&PLATE.replace("[4]", "[9]")).unwrap();
    let e = numera_sim::pde2d_picture(&m, &b, &mut interp()).unwrap_err();
    assert!(e.contains("edge 9 does not exist"), "{e}");
}
