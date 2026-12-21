//! Block libraries: masked library blocks, linking, the embedded copy, expansion into
//! subsystems for the simulator and the C code generator.

use numera_sim::library::{self, Libraries};
use numera_sim::*;
use serde_json::{json, Value as Json};
use std::path::{Path, PathBuf};

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn example_libs() -> Libraries {
    Libraries::discover(&[examples().join(library::PROJECT_FOLDER)])
}

fn msd_def() -> Json {
    library::read_document(examples().join("blocks/mechatronics/msd.nblock").to_str().unwrap()).unwrap()
}

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("numera_lib_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Two mass-spring-damper instances with different parameters, next to the transfer
/// functions 1/(m s² + c s + k) they stand for.
fn two_springs(copy: Option<&Json>) -> Json {
    let inst = |id: &str, params: Json| {
        let mut b = json!({ "id": id, "type": "library_block", "library": "mechatronics", "block": "msd", "params": params });
        if let Some(c) = copy {
            b["copy"] = c.clone();
        }
        b
    };
    json!({
        "name": "springs", "dt": 0.01, "t_end": 5, "init": "kk = 20;",
        "blocks": [
            { "id": "f", "type": "step", "time": 0.2, "after": 2 },
            inst("soft", json!({ "m": 2, "k": 3, "c": 0.4 })),
            inst("stiff", json!({ "k": "kk", "c": "kk / 50" })),
            { "id": "tf_soft", "type": "transfer_fn", "num": [1], "den": [2, 0.4, 3] },
            { "id": "tf_stiff", "type": "transfer_fn", "num": [1], "den": [1, 0.4, 20] },
            { "id": "x_soft", "type": "outport" }, { "id": "v_soft", "type": "outport" },
            { "id": "x_stiff", "type": "outport" },
            { "id": "ref_soft", "type": "outport" }, { "id": "ref_stiff", "type": "outport" }
        ],
        "connections": [
            ["f", "soft:1"], ["f", "stiff:1"], ["f", "tf_soft:1"], ["f", "tf_stiff:1"],
            ["soft:1", "x_soft:1"], ["soft:2", "v_soft:1"], ["stiff:1", "x_stiff:1"],
            ["tf_soft", "ref_soft:1"], ["tf_stiff", "ref_stiff:1"]
        ]
    })
}

fn max_diff(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max)
}

#[test]
fn the_example_library_is_found_with_its_blocks() {
    let libs = example_libs();
    assert!(libs.errors.is_empty(), "{:?}", libs.errors);
    let lib = libs.get("mechatronics").expect("example library");
    assert_eq!(lib.name, "Mechatronics");
    let names: Vec<&str> = lib.blocks.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["msd", "pi_aw"]);
    let v = libs.to_json();
    assert_eq!(v["libraries"][0]["blocks"][1]["title"], "PI controller (anti-windup)");
}

#[test]
fn instances_with_different_parameters_simulate_like_the_systems_they_stand_for() {
    let m = prepare_model_with(&two_springs(None), None, None, &example_libs()).unwrap();
    // expanded into subsystems
    assert!(matches!(m.blocks[1].kind, BlockKind::Subsystem { .. }));
    let r = simulate(&m).unwrap();
    // RK4 gives the same numbers for any realization of a linear system
    assert!(max_diff(&r.signals["x_soft"], &r.signals["ref_soft"]) < 1e-9);
    assert!(max_diff(&r.signals["x_stiff"], &r.signals["ref_stiff"]) < 1e-9);
    assert!(max_diff(&r.signals["x_soft"], &r.signals["x_stiff"]) > 0.05, "the two instances must differ");
    // the velocity output is the second port
    assert!(r.signals["v_soft"].iter().any(|v| *v > 0.1));
}

#[test]
fn a_missing_library_falls_back_to_the_copy_in_the_model() {
    let mut v = two_springs(Some(&msd_def()));
    let warnings = library::link(&mut v, &Libraries::default());
    assert_eq!(warnings.len(), 2);
    assert!(warnings[0].contains("library `mechatronics` was not found; using the copy saved in the model"), "{}", warnings[0]);
    let r = simulate(&prepare_model_with(&v, None, None, &Libraries::default()).unwrap()).unwrap();
    assert!(max_diff(&r.signals["x_soft"], &r.signals["ref_soft"]) < 1e-9);
}

#[test]
fn a_missing_library_without_a_copy_is_a_clear_error() {
    let mut v = two_springs(None);
    let warnings = library::link(&mut v, &Libraries::default());
    assert!(warnings[0].contains("holds no copy"), "{}", warnings[0]);
    let e = prepare_model_with(&v, None, None, &Libraries::default()).unwrap_err();
    assert!(e.contains("soft: library block mechatronics/msd is not available") && e.contains("Settings"), "{e}");
}

#[test]
fn the_library_wins_over_a_stale_copy() {
    let mut stale = msd_def();
    stale["blocks"][2]["k"] = json!("10/m"); // a wrong gain
    let v = two_springs(Some(&stale));
    let r = simulate(&prepare_model_with(&v, None, None, &example_libs()).unwrap()).unwrap();
    assert!(max_diff(&r.signals["x_soft"], &r.signals["ref_soft"]) < 1e-9);
    // without the library the stale copy is what runs
    let r = simulate(&prepare_model_with(&v, None, None, &Libraries::default()).unwrap()).unwrap();
    assert!(max_diff(&r.signals["x_soft"], &r.signals["ref_soft"]) > 1e-3);
}

#[test]
fn parameters_take_defaults_and_default_expressions() {
    let pi = library::read_document(examples().join("blocks/mechatronics/pi_aw.nblock").to_str().unwrap()).unwrap();
    let model = json!({
        "name": "pi", "dt": 0.01, "t_end": 1,
        "blocks": [
            { "id": "e", "type": "constant", "value": 1 },
            { "id": "c", "type": "library_block", "library": "x", "block": "pi_aw", "params": { "Kp": 2, "Ki": 3 }, "copy": pi },
            { "id": "u", "type": "outport" }
        ],
        "connections": [["e", "c:1"], ["c", "u:1"]]
    });
    let m = prepare_model_with(&model, None, None, &Libraries::default()).unwrap();
    let BlockKind::Subsystem { blocks, .. } = &m.blocks[1].kind else { panic!() };
    let find = |id: &str| blocks.iter().find(|b| b.id == id).unwrap().kind.clone();
    assert!(matches!(find("kaw"), BlockKind::Gain { k } if k.get(0) == 1.5)); // Ki/Kp
    assert!(matches!(find("sat"), BlockKind::Saturation { lower, upper } if lower == -1.0 && upper == 1.0));
    // u = sat(2 + 3t): saturated at 1 from the start; the integrator is held back
    let r = simulate(&m).unwrap();
    assert!(r.signals["u"].iter().all(|u| *u <= 1.0 + 1e-12));
}

#[test]
fn unknown_parameters_and_outside_variables_are_refused() {
    let mut v = two_springs(Some(&msd_def()));
    v["blocks"][1]["params"]["mass"] = json!(3);
    let e = prepare_model_with(&v, None, None, &Libraries::default()).unwrap_err();
    assert!(e.contains("soft: the block has no parameter `mass` (its parameters: m, c, k, x0, v0)"), "{e}");
    // an inner block cannot see the model's workspace (`kk` lives there): blocks are self-contained
    let mut def = msd_def();
    def["blocks"][2]["k"] = json!("1/kk");
    let v = two_springs(Some(&def));
    let e = prepare_model_with(&v, None, None, &Libraries::default()).unwrap_err();
    assert!(e.contains("in soft (mechatronics/msd)") && e.contains("kk"), "{e}");
}

#[test]
fn mask_init_code_defines_derived_values() {
    let mut def = msd_def();
    def["init"] = json!("im = 1/m;");
    def["blocks"][2]["k"] = json!("im");
    let v = two_springs(Some(&def));
    let r = simulate(&prepare_model_with(&v, None, None, &Libraries::default()).unwrap()).unwrap();
    assert!(max_diff(&r.signals["x_soft"], &r.signals["ref_soft"]) < 1e-9);
}

#[test]
fn library_blocks_nest() {
    // a closed loop block made of the two example blocks
    let libs = example_libs();
    let lib = |n: &str| libs.find("mechatronics", n).unwrap().def.clone();
    let servo = json!({
        "name": "servo",
        "mask": { "title": "Position loop", "params": [{ "name": "stiffness", "default": 4 }, { "name": "gain", "default": 4 }] },
        "t_end": 5,
        "blocks": [
            { "id": "r", "type": "inport" },
            { "id": "e", "type": "sum", "signs": "+-" },
            { "id": "pi", "type": "library_block", "library": "mechatronics", "block": "pi_aw",
              "params": { "Kp": "gain", "Ki": "gain", "umin": -100, "umax": 100 }, "copy": lib("pi_aw") },
            { "id": "p", "type": "library_block", "library": "mechatronics", "block": "msd", "params": { "k": "stiffness", "c": 4 }, "copy": lib("msd") },
            { "id": "x", "type": "outport" }
        ],
        "connections": [["r", "e:1"], ["p:1", "e:2"], ["e", "pi:1"], ["pi", "p:1"], ["p:1", "x:1"]]
    });
    let model = json!({
        "name": "outer", "dt": 0.01, "t_end": 20,
        "blocks": [
            { "id": "one", "type": "constant", "value": 1 },
            { "id": "loop", "type": "library_block", "library": "mine", "block": "servo", "params": { "stiffness": 2 }, "copy": servo },
            { "id": "y", "type": "outport" }
        ],
        "connections": [["one", "loop:1"], ["loop", "y:1"]]
    });
    let m = prepare_model_with(&model, None, None, &libs).unwrap();
    let r = simulate(&m).unwrap();
    assert!((r.signals["y"].last().unwrap() - 1.0).abs() < 1e-3);
    let flat = flatten(&m).unwrap();
    assert!(flat.blocks.iter().any(|b| b.id == "loop__pi__integ"));
}

#[test]
fn a_block_file_simulates_on_its_own_with_default_parameters() {
    let path = examples().join("blocks/mechatronics/msd.nblock");
    let m = load_model(path.to_str().unwrap()).unwrap();
    let r = simulate(&m).unwrap();
    // F = 1, k = 4: x settles near 0.25
    assert!((r.signals["x"].last().unwrap() - 0.25).abs() < 0.02);
}

#[test]
fn the_demo_model_finds_its_library_next_to_it() {
    let path = examples().join("library_demo.nmodel.json");
    let m = load_model(path.to_str().unwrap()).unwrap();
    let r = simulate(&m).unwrap();
    assert!((r.signals["y"].last().unwrap() - 1.0).abs() < 0.01);
    let code = generate_c(&m).unwrap();
    let c = &code.files.iter().find(|(n, _)| n == "library_demo.c").unwrap().1;
    assert!(c.contains("ctrl__integ") && c.contains("plant__pos"));
}

#[test]
fn saved_blocks_form_libraries_that_are_found_and_edited() {
    let root = temp_dir("save");
    let user = root.join("user");
    let mut def = msd_def();
    def["name"] = json!("spring");
    let p = library::save_block("My parts", &def, &Libraries::default(), &user).unwrap();
    assert!(p.ends_with("spring.nblock"));
    assert!(user.join("My parts").join(library::MANIFEST).is_file());
    let libs = Libraries::discover(std::slice::from_ref(&user));
    assert_eq!(libs.get("My parts").unwrap().blocks[0].name, "spring");
    // saved again into the same library, found by id
    def["name"] = json!("spring2");
    let p2 = library::save_block("My parts", &def, &libs, &user).unwrap();
    assert!(Path::new(&p2).is_file());
    assert!(library::save_block("../escape", &def, &libs, &user).is_err());

    // a single-file library: read, edited through `file.nlib#block`, found
    let nlib = root.join("shared.nlib");
    std::fs::write(&nlib, serde_json::to_string(&json!({ "format": 1, "name": "Shared", "blocks": [msd_def()] })).unwrap()).unwrap();
    let doc_path = format!("{}#msd", nlib.display());
    assert!(library::is_block_path(&doc_path));
    let mut doc = library::read_document(&doc_path).unwrap();
    doc["mask"]["title"] = json!("Spring (edited)");
    library::write_document(&doc_path, &doc).unwrap();
    let libs = Libraries::discover(std::slice::from_ref(&root));
    let shared = libs.get("shared").unwrap();
    assert!(shared.single_file);
    assert_eq!(shared.blocks[0].def["mask"]["title"], "Spring (edited)");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_library_dropped_next_to_a_model_is_used_by_it() {
    let root = temp_dir("project");
    let lib = root.join(library::PROJECT_FOLDER).join("mechatronics");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::copy(examples().join("blocks/mechatronics/msd.nblock"), lib.join("msd.nblock")).unwrap();
    let file = root.join("m.nmodel.json");
    std::fs::write(&file, serde_json::to_string(&two_springs(None)).unwrap()).unwrap();
    let r = simulate(&load_model(file.to_str().unwrap()).unwrap()).unwrap();
    assert!(max_diff(&r.signals["x_soft"], &r.signals["ref_soft"]) < 1e-9);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn invalid_definitions_are_reported() {
    assert!(library::normalize(json!({ "name": "a" }), "a").unwrap_err().contains("blocks"));
    let e = library::normalize(json!({ "blocks": [], "mask": { "params": [{ "name": "a" }, { "name": "a" }] } }), "b").unwrap_err();
    assert!(e.contains("twice"), "{e}");
    let root = temp_dir("bad");
    let lib = root.join("broken");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("x.nblock"), "{ not json").unwrap();
    let libs = Libraries::discover(std::slice::from_ref(&root));
    assert_eq!(libs.get("broken").unwrap().blocks.len(), 0);
    assert!(libs.errors[0].contains("x.nblock"), "{:?}", libs.errors);
    let _ = std::fs::remove_dir_all(&root);
}
