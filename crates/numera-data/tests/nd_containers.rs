//! N-D cell arrays and struct arrays keep every dimension, and any contents, through MAT
//! v5, MAT v7.3 and HDF5 files.

use numera_core::Interpreter;

#[test]
fn nd_cells_and_struct_arrays_round_trip() {
    let dir = std::env::temp_dir().join(format!("numera-nd-containers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (file, flag) in [("v5.mat", ""), ("v73.mat", ", \"-v7.3\""), ("plain.h5", "")] {
        let path = dir.join(file).to_string_lossy().replace('\\', "/");
        let mut it = Interpreter::new();
        numera_data::register(&mut it);
        let src = format!(
            "c = cell(2, 3, 2); c{{2, 3, 2}} = 5; c{{1}} = 'hi'; c{{2, 1, 2}} = {{1, [2 3]}};\n\
             s(1, 2, 2).a = 1; s(1, 1, 2).b = 'x'; m = {{1, 'x'; [1 2], {{2}}}}; st.a = 1; st.b = [1 2];\n\
             C = c; S = s; M = m; ST = st;\n\
             save(\"{path}\", \"c\", \"s\", \"m\", \"st\"{flag}); clear c s m st; load(\"{path}\");\n\
             ok = [isequal(size(c), [2 3 2]) isequal(size(s), [1 2 2]) isequal(c, C) isequal(s, S) isequal(m, M) isequal(st, ST)];"
        );
        it.eval(&src).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(it.get_var("ok").unwrap().to_matrix().unwrap().data, [1.0; 6], "{file}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
