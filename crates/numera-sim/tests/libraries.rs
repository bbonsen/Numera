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
    let path = examples().join("library_demo.nsim");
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
    let file = root.join("m.nsim");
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

// ------------------------------------------------------------ versions, locks, typed parameters, broken links

/// A library folder `lib` in `dir` with one block `amp` (y = g·u, g ≥ 0) at `version`.
fn amp_library(dir: &Path, manifest: Json, version: u64) -> Libraries {
    let lib = dir.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join(library::MANIFEST), manifest.to_string()).unwrap();
    let def = json!({
        "format": 1, "name": "amp",
        "mask": {
            "title": "Amplifier", "version": version,
            "changes": [ { "version": 2, "note": "gain may not be negative" }, { "version": 3, "note": "mode added" } ],
            "params": [
                { "name": "g", "default": 2, "min": 0, "max": 100, "unit": "V/V" },
                { "name": "n", "type": "integer", "default": 1, "min": 1, "max": 4 },
                { "name": "on", "type": "boolean", "default": 1 },
                { "name": "mode", "type": "choice", "default": 1, "options": [ { "value": 1, "label": "plain" }, { "value": 2, "label": "doubled" } ] }
            ]
        },
        "blocks": [
            { "id": "u", "type": "inport" },
            { "id": "k", "type": "gain", "k": "g * n * on * mode" },
            { "id": "y", "type": "outport" }
        ],
        "connections": [["u", "k"], ["k", "y"]]
    });
    std::fs::write(lib.join("amp.nblock"), def.to_string()).unwrap();
    Libraries::discover(&[dir.to_path_buf()])
}

fn amp_model(inst: Json) -> Json {
    let mut b = json!({ "id": "a", "type": "library_block", "library": "lib", "block": "amp" });
    for (k, v) in inst.as_object().unwrap() {
        b[k] = v.clone();
    }
    json!({ "name": "m", "dt": 0.1, "t_end": 0.2, "init": "big = 1000;",
        "blocks": [ { "id": "c", "type": "constant", "value": 1 }, b, { "id": "y", "type": "outport" } ],
        "connections": [["c", "a"], ["a", "y"]] })
}

#[test]
fn an_instance_made_with_an_older_version_lists_the_change_notes() {
    let dir = temp_dir("versions");
    let libs = amp_library(&dir, json!({ "name": "Lib" }), 3);
    assert_eq!(libs.to_json()["libraries"][0]["blocks"][0]["version"], 3);
    // made with version 1: both notes since then
    let mut m = amp_model(json!({ "version": 1 }));
    let w = library::link(&mut m, &libs);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("now version 3") && w[0].contains("version 2: gain may not be negative") && w[0].contains("version 3: mode added"), "{}", w[0]);
    // the copy is the library's block all the same
    assert_eq!(m["blocks"][1]["copy"]["mask"]["version"], 3);
    // made with version 2: one note; reviewed (version 3) or with no version: none
    let mut m = amp_model(json!({ "version": 2 }));
    let w = library::link(&mut m, &libs);
    assert!(w[0].contains("version 3: mode added") && !w[0].contains("version 2:"), "{w:?}");
    for v in [json!({ "version": 3 }), json!({})] {
        let mut m = amp_model(v);
        assert!(library::link(&mut m, &libs).is_empty());
    }
    // a library older than the instance
    let mut m = amp_model(json!({ "version": 5 }));
    assert!(library::link(&mut m, &libs)[0].contains("library holds version 3"));
    // a new instance records the version
    assert_eq!(library::instance("x", "lib", &libs.find("lib", "amp").unwrap().def)["version"], 3);
    // versions and notes are checked
    for bad in [json!({ "version": 0 }), json!({ "version": "2" }), json!({ "changes": [{ "version": 2 }] })] {
        let mut def = json!({ "name": "b", "blocks": [], "mask": {} });
        for (k, v) in bad.as_object().unwrap() {
            def["mask"][k] = v.clone();
        }
        assert!(library::normalize(def, "b").is_err(), "{bad}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_locked_library_is_used_but_not_written() {
    let dir = temp_dir("locked");
    let libs = amp_library(&dir, json!({ "name": "Lib", "locked": true }), 1);
    let lib = libs.get("lib").unwrap();
    assert!(lib.locked);
    assert_eq!(libs.to_json()["libraries"][0]["locked"], true);
    // its blocks are used
    let m = prepare_model_with(&amp_model(json!({})), None, None, &libs).unwrap();
    assert_eq!(simulate(&m).unwrap().signals["y"][0], 2.0);
    // but not saved into, by block file or by library
    let file = dir.join("lib/amp.nblock");
    let file = file.to_str().unwrap();
    assert!(library::is_locked(file));
    let def = library::read_document(file).unwrap();
    let e = library::write_document(file, &def).unwrap_err();
    assert!(e.contains("locked"), "{e}");
    let e = library::save_block("lib", &def, &libs, &dir).unwrap_err();
    assert!(e.contains("locked"), "{e}");
    // a single-file library too
    let nlib = dir.join("team.nlib");
    std::fs::write(&nlib, json!({ "name": "Team", "locked": true, "blocks": [def] }).to_string()).unwrap();
    let path = format!("{}#amp", nlib.display());
    assert!(library::is_locked(&path));
    assert!(library::write_document(&path, &def).unwrap_err().contains("locked"));
    assert!(Libraries::discover(std::slice::from_ref(&dir)).get("team").unwrap().locked);
    // unlocked, the same block saves
    std::fs::write(dir.join("lib").join(library::MANIFEST), json!({ "name": "Lib" }).to_string()).unwrap();
    assert!(!library::is_locked(file));
    library::write_document(file, &def).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parameters_are_checked_against_their_type_and_range() {
    let dir = temp_dir("typed");
    let libs = amp_library(&dir, json!({ "name": "Lib" }), 3);
    let run = |params: Json| prepare_model_with(&amp_model(json!({ "params": params })), None, None, &libs).map(|m| simulate(&m).unwrap().signals["y"][0]);
    assert_eq!(run(json!({})).unwrap(), 2.0);
    assert_eq!(run(json!({ "g": 3, "n": 2, "on": 1, "mode": 2 })).unwrap(), 12.0);
    for (params, says) in [
        (json!({ "g": -1 }), "`g` must be at least 0, not -1"),
        (json!({ "g": "big" }), "`g` must be at most 100, not 1000"), // an expression of the workspace
        (json!({ "g": [1, 200] }), "must be at most 100, not 200"),
        (json!({ "n": 1.5 }), "`n` must be a whole number, not 1.5"),
        (json!({ "n": 5 }), "`n` must be at most 4"),
        (json!({ "on": 2 }), "`on` must be 0 (off) or 1 (on), not 2"),
        (json!({ "mode": 3 }), "`mode` must be one of 1 (plain), 2 (doubled), not 3"),
    ] {
        let e = run(params.clone()).unwrap_err();
        assert!(e.contains(says) && e.starts_with("a: "), "{params}: {e}");
    }
    // a definition whose default breaks its own range, or a bad range or type, is refused
    for p in [
        json!({ "name": "x", "default": -1, "min": 0 }),
        json!({ "name": "x", "default": 1, "min": 2, "max": 0 }),
        json!({ "name": "x", "type": "text" }),
        json!({ "name": "x", "type": "choice" }),
        json!({ "name": "x", "type": "boolean", "default": 3 }),
    ] {
        let def = json!({ "name": "b", "blocks": [], "mask": { "params": [p.clone()] } });
        assert!(library::normalize(def, "b").is_err(), "{p}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_broken_link_keeps_the_instances_own_copy() {
    let dir = temp_dir("broken");
    let libs = amp_library(&dir, json!({ "name": "Lib" }), 1);
    // the instance's own copy: gain 7 whatever the parameters
    let mut own = libs.find("lib", "amp").unwrap().def.clone();
    own["blocks"][1]["k"] = json!(7);
    let model = amp_model(json!({ "linked": false, "copy": own }));
    let mut linked = model.clone();
    assert!(library::link(&mut linked, &libs).is_empty());
    assert_eq!(linked["blocks"][1]["copy"]["blocks"][1]["k"], 7, "a broken link is not refreshed");
    let m = prepare_model_with(&model, None, None, &libs).unwrap();
    assert_eq!(simulate(&m).unwrap().signals["y"][0], 7.0);
    // restored (no `linked`), the library's block is used again
    let mut restored = model.clone();
    restored["blocks"][1].as_object_mut().unwrap().remove("linked");
    let m = prepare_model_with(&restored, None, None, &libs).unwrap();
    assert_eq!(simulate(&m).unwrap().signals["y"][0], 2.0);
    // a broken link without a copy cannot run
    let mut none = amp_model(json!({ "linked": false }));
    assert!(library::link(&mut none, &libs)[0].contains("broken"));
    assert!(prepare_model_with(&none, None, None, &libs).is_err());
    // the instance's own copy works without the library, in C as well
    let m = prepare_model_with(&model, None, None, &Libraries::default()).unwrap();
    assert!(codegen::generate(&m).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unknown_keys_of_library_blocks_and_physical_components_are_named() {
    let dir = temp_dir("unknown");
    let libs = amp_library(&dir, json!({ "name": "Lib" }), 1);
    let mut m = amp_model(json!({ "params": { "g": 1, "gg": 2 }, "colour": "red", "version": 1, "linked": true }));
    library::link(&mut m, &libs);
    // and a key inside the copy, as a library could hold it
    m["blocks"][1]["copy"]["blocks"][1]["kk"] = json!(1);
    m["blocks"].as_array_mut().unwrap().push(json!({ "id": "R1", "type": "Resistor", "R": 10, "Rr": 5, "pos": [0, 0], "rotation": 90 }));
    let mut w = unknown_keys(&m);
    w.sort();
    assert_eq!(w.len(), 4, "{w:#?}");
    assert!(w[0].starts_with("block R1: unknown key \"Rr\" (a Resistor has the parameters"), "{}", w[0]);
    assert_eq!(w[1], "block a/k: unknown key \"kk\"");
    assert!(w[2].starts_with("block a: lib/amp has no parameter \"gg\" (its parameters: g, n, on, mode)"), "{}", w[2]);
    assert_eq!(w[3], "block a: unknown key \"colour\"");
    // a block file's own keys (mask, init, format) are known
    let def = msd_def();
    assert_eq!(unknown_keys(&def), Vec::<String>::new());
    // the example models and blocks are clean
    for f in ["library_demo.nsim", "blocks/mechatronics/msd.nblock", "blocks/mechatronics/pi_aw.nblock"] {
        let p = examples().join(f);
        if p.exists() {
            let mut v: Json = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            library::link(&mut v, &example_libs());
            assert_eq!(unknown_keys(&v), Vec::<String>::new(), "{f}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
