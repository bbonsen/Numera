//! Files by identifier (fopen, fgetl, fgets, fclose, fprintf(fid, …), textscan(fid, …)),
//! and paths (fullfile, fileparts) (GL-1).

use numera_core::Interpreter;

fn eval(it: &mut Interpreter, src: &str) {
    it.eval(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
}

fn nums(it: &Interpreter, name: &str) -> Vec<f64> {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).to_matrix().unwrap().data.into_vec()
}

fn text(it: &Interpreter, name: &str) -> String {
    it.get_var(name).unwrap_or_else(|| panic!("no {name}")).as_str().unwrap().to_string()
}

fn temp(name: &str) -> String {
    let d = std::env::temp_dir().join(format!("numera-files-{}-{name}", std::process::id()));
    d.to_string_lossy().replace('\\', "/")
}

#[test]
fn write_then_read_lines() {
    let p = temp("lines.txt");
    let mut it = Interpreter::new();
    eval(&mut it, &format!("p = \"{p}\"; fid = fopen(p, \"w\"); n = fprintf(fid, \"%d,%s\\n\", 1, \"one\"); fprintf(fid, \"%d,%s\\n\", 2, \"two\"); fclose(fid);"));
    assert_eq!(nums(&it, "n"), vec![6.0]);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "1,one\n2,two\n");
    eval(&mut it, "fid = fopen(p); a = fgetl(fid); b = fgets(fid); c = fgetl(fid); e = feof(fid); fclose(fid);");
    assert_eq!(text(&it, "a"), "1,one");
    assert_eq!(text(&it, "b"), "2,two\n");
    assert_eq!(nums(&it, "c"), vec![-1.0]);
    assert_eq!(nums(&it, "e"), vec![1.0]);
    // the usual loop, appending, and reading again
    eval(&mut it, "fid = fopen(p, \"a\"); fprintf(fid, \"3,three\\n\"); fclose(fid); fid = fopen(p); k = 0; while true, s = fgetl(fid); if ~ischar(s), break; end; k = k + 1; end; fclose(fid);");
    assert_eq!(nums(&it, "k"), vec![3.0]);
    // textscan from where the file is, then on from where textscan stopped
    eval(&mut it, "fid = fopen(p); h = fgetl(fid); C = textscan(fid, \"%d %s\", 1, \"Delimiter\", \",\"); rest = fgetl(fid); frewind(fid); t = ftell(fid); fseek(fid, 2, \"bof\"); w = fgetl(fid); fclose(fid);");
    assert_eq!(text(&it, "h"), "1,one");
    assert_eq!(text(&it, "rest").trim(), "3,three");
    assert_eq!(nums(&it, "t"), vec![0.0]);
    assert_eq!(text(&it, "w"), "one");
    let _ = std::fs::remove_file(&p);
}

#[test]
fn errors_and_ids() {
    let mut it = Interpreter::new();
    eval(&mut it, "[fid, msg] = fopen(\"/no/such/folder/x.txt\");");
    assert_eq!(nums(&it, "fid"), vec![-1.0]);
    assert!(!text(&it, "msg").is_empty());
    assert!(it.eval("fgetl(77)").unwrap_err().message.contains("invalid file identifier"));
    let p = temp("ro.txt");
    std::fs::write(&p, "x\n").unwrap();
    eval(&mut it, &format!("fid = fopen(\"{p}\");"));
    assert!(it.eval("fprintf(fid, \"y\")").unwrap_err().message.contains("reading only"));
    eval(&mut it, "fclose(\"all\"); ids = fopen(\"all\");");
    assert!(nums(&it, "ids").is_empty());
    let _ = std::fs::remove_file(&p);
}

#[test]
fn paths() {
    let mut it = Interpreter::new();
    let s = std::path::MAIN_SEPARATOR;
    eval(&mut it, "f = fullfile(\"data\", \"2024/\", \"run.csv\"); [d, n, e] = fileparts(\"/home/u/run.tar.gz\");");
    assert_eq!(text(&it, "f"), format!("data{s}2024{s}run.csv"));
    assert_eq!((text(&it, "d"), text(&it, "n"), text(&it, "e")), ("/home/u".into(), "run.tar".into(), ".gz".into()));
}

#[test]
fn read_then_write_in_one_file() {
    // "r+": a write lands where reading stopped, not after what the reader had buffered
    let p = temp("rplus.txt");
    std::fs::write(&p, "aaa\nbbb\nccc\n").unwrap();
    let mut it = Interpreter::new();
    eval(&mut it, &format!("fid = fopen(\"{p}\", \"r+\"); l = fgetl(fid); fprintf(fid, \"XXX\"); m = fgetl(fid); fclose(fid);"));
    assert_eq!(text(&it, "l"), "aaa");
    assert_eq!(text(&it, "m"), "");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "aaa\nXXX\nccc\n");
    let _ = std::fs::remove_file(&p);
}
