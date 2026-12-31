//! Round 9 of the language work: property events (`SetObservable`, `PreSet`/`PostSet`,
//! `GetObservable`), `delete` and `isvalid` for handle objects, `copy` for
//! `matlab.mixin.Copyable`, `Hidden` properties, abstract classes, `dynamicprops` with
//! `addprop`, and `metaclass`.

use numera_core::{Interpreter, Value};

fn run_in(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_or_else(|e| panic!("{src}\n{e}"))
}
fn num(it: &Interpreter, n: &str) -> Vec<f64> {
    it.get_var(n).unwrap_or_else(|| panic!("no variable {n}")).to_matrix().unwrap().data.into_vec()
}
fn text(it: &Interpreter, n: &str) -> String {
    match it.get_var(n) {
        Some(Value::Str(s) | Value::Char(s)) => s.clone(),
        other => panic!("{n} is {other:?}"),
    }
}
fn err_in(it: &mut Interpreter, src: &str) -> String {
    it.eval(src).unwrap_err().message
}

/// The class files of these tests.
const FILES: &[(&str, &str)] = &[
    ("Tank.m", r#"classdef Tank < handle
  properties (SetObservable, GetObservable)
    level = 0
  end
  properties
    name = 'tank'
    log = {}
  end
  methods
    function obj = Tank(n)
      if nargin > 0
        obj.name = n;
      end
    end
    function fill(obj, v)
      obj.level = obj.level + v;
    end
    function delete(obj)
      fprintf('closing %s|', obj.name);
    end
  end
end
"#),
    ("Big.m", r#"classdef Big < Tank
  methods
    function delete(obj)
      fprintf('big %s|', obj.name);
    end
  end
end
"#),
    ("Cp.m", r#"classdef Cp < matlab.mixin.Copyable
  properties
    v = 1
  end
end
"#),
    ("Deep.m", r#"classdef Deep < matlab.mixin.Copyable
  properties
    inner
    tag = 'd'
  end
  methods
    function obj = Deep()
      obj.inner = Cp();
    end
  end
  methods (Access = protected)
    function cp = copyElement(obj)
      cp = copyElement@matlab.mixin.Copyable(obj);
      cp.inner = copy(obj.inner);
    end
  end
end
"#),
    ("Hid.m", r#"classdef Hid
  properties (Hidden)
    secret = 3
  end
  properties
    shown = 1
  end
end
"#),
    ("Ab.m", r#"classdef (Abstract) Ab
  methods (Abstract)
    r = area(obj)
  end
end
"#),
    ("Sq.m", r#"classdef Sq < Ab
  properties
    s = 2
  end
  methods
    function r = area(obj)
      r = obj.s^2;
    end
  end
end
"#),
    ("Half.m", r#"classdef Half < Ab
end
"#),
    ("Dyn.m", r#"classdef Dyn < dynamicprops
  properties
    a = 1
  end
end
"#),
];

/// An interpreter with the class files in a folder on its path, and that folder.
fn with_classes(tag: &str) -> (Interpreter, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("numera-{tag}-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, src) in FILES {
        std::fs::write(dir.join(name), src).unwrap();
    }
    let mut it = Interpreter::new();
    run_in(&mut it, &format!("addpath('{}');", dir.display()));
    (it, dir)
}

#[test]
fn property_events() {
    let (mut it, _) = with_classes("round9a");
    let out = run_in(
        &mut it,
        "t = Tank('a'); l1 = addlistener(t, 'level', 'PreSet', @(src, evt) fprintf('pre %s %d|', src.Name, evt.AffectedObject.level));\n\
         l2 = addlistener(t, 'level', 'PostSet', @(src, evt) fprintf('post %d %s|', evt.AffectedObject.level, evt.EventName));\n\
         t.level = 5; t.fill(2); t.name = 'b'; l2.Enabled = false; t.level = 1;\n\
         g = addlistener(t, 'level', 'PostGet', @(s, e) fprintf('read|')); x = t.level; delete(g); y = t.level;",
    );
    assert_eq!(out, "pre level 0|post 5 PostSet|pre level 5|post 7 PostSet|pre level 7|read|");
    assert!(err_in(&mut it, "addlistener(t, 'name', 'PostSet', @(s, e) 1);").contains("not SetObservable"));
    assert!(err_in(&mut it, "addlistener(t, 'level', 'Changed', @(s, e) 1);").contains("not a property event"));
}

#[test]
fn delete_and_isvalid() {
    let (mut it, _) = with_classes("round9b");
    let out = run_in(
        &mut it,
        "t = Tank('a'); d = addlistener(t, 'ObjectBeingDestroyed', @(s, e) fprintf('gone %s|', e.EventName)); u = t; delete(t); delete(u);\n\
         r1 = [isvalid(u) isvalid(t) isvalid(d)]; b = Big('B'); delete(b); h = [Tank('p'), Tank('q')]; delete(h(1)); r2 = isvalid(h);\n\
         k = Tank(); lk = addlistener(k, 'level', 'PostSet', @(s, e) 1); delete(lk); r3 = [isvalid(lk) isvalid(k)];",
    );
    assert_eq!(out, "closing a|gone ObjectBeingDestroyed|big B|closing B|closing p|");
    assert_eq!(num(&it, "r1"), [0.0, 0.0, 0.0]);
    assert_eq!(num(&it, "r2"), [0.0, 1.0]);
    assert_eq!(num(&it, "r3"), [0.0, 1.0]);
    for src in ["u.level", "u.fill(1)", "u.level = 3;", "addlistener(u, 'level', 'PostSet', @(s, e) 1)"] {
        assert!(err_in(&mut it, src).contains("Invalid or deleted object"), "{src}");
    }
    assert!(run_in(&mut it, "u").contains("handle to deleted Tank"));
}

#[test]
fn copy_hidden_abstract_dynamic_and_metaclass() {
    let (mut it, _) = with_classes("round9c");
    run_in(
        &mut it,
        "a = Cp(); b = copy(a); b.v = 5; r1 = [a.v b.v]; d = Deep(); e = copy(d); e.inner.v = 9; r2 = [d.inner.v e.inner.v];\n\
         x = [Cp(), Cp()]; y = copy(x); y(1).v = 3; r3 = [x.v y.v];\n\
         h = Hid(); r4 = [numel(properties(h)) numel(fieldnames(h)) h.secret isprop(h, 'secret')];\n\
         q = Sq(); r5 = q.area(); z = Dyn(); addprop(z, 'w'); z.w = 4; r6 = [z.w numel(properties(z)) isprop(z, 'w')];\n\
         m = metaclass(q); r7 = m.Name; r8 = m.SuperclassList{1}; r9 = [m.Abstract m.Handle numel(m.MethodList)];\n\
         ma = metaclass('Ab'); r10 = [ma.Abstract ma.MethodList(1).Abstract]; r11 = ma.MethodList(1).Name;",
    );
    assert_eq!(num(&it, "r1"), [1.0, 5.0]);
    assert_eq!(num(&it, "r2"), [1.0, 9.0]);
    assert_eq!(num(&it, "r3"), [1.0, 1.0, 3.0, 1.0]);
    assert_eq!(num(&it, "r4"), [1.0, 1.0, 3.0, 1.0]);
    assert_eq!(num(&it, "r5"), [4.0]);
    assert_eq!(num(&it, "r6"), [4.0, 2.0, 1.0]);
    assert_eq!(text(&it, "r7"), "Sq");
    assert_eq!(text(&it, "r8"), "Ab");
    assert_eq!(num(&it, "r9"), [0.0, 0.0, 1.0]);
    assert_eq!(num(&it, "r10"), [1.0, 1.0]);
    assert_eq!(text(&it, "r11"), "area");
    let out = run_in(&mut it, "h");
    assert!(out.contains("shown") && !out.contains("secret"), "{out}");
    assert!(err_in(&mut it, "Ab();").contains("abstract class `Ab`"));
    assert!(err_in(&mut it, "Half();").contains("does not define area"));
    assert!(err_in(&mut it, "copy(Hid());").contains("matlab.mixin.Copyable"));
    assert!(err_in(&mut it, "addprop(Tank(), 'w');").contains("dynamicprops"));
    assert!(err_in(&mut it, "addprop(z, 'w');").contains("already has"));
}

#[test]
fn fixes_found_by_the_help_examples() {
    let mut it = Interpreter::new();
    // a string plus a number joins the number as text
    run_in(&mut it, "a = \"total: \" + 6; b = 2 + \"x\"; c = \"v\" + [1 2]; d = \"n=\" + true; e = \"p\" + 2.5;");
    assert_eq!(text(&it, "a"), "total: 6");
    assert_eq!(text(&it, "b"), "2x");
    assert_eq!(text(&it, "d"), "n=true");
    assert_eq!(text(&it, "e"), "p2.5");
    assert!(matches!(it.get_var("c"), Some(Value::Strs(s)) if s.data == ["v1", "v2"]));
    // mat2str writes each number as it is, not with four decimals
    run_in(&mut it, "m = mat2str([1 2; 3 4.5]); m2 = mat2str([1/3 -0.1 1e-7]);");
    assert_eq!(text(&it, "m"), "[1 2;3 4.5]");
    assert_eq!(text(&it, "m2"), "[0.333333333333333 -0.1 1e-7]");
    // strcat with a cell array gives a cell array
    run_in(&mut it, "s = strcat({'a', 'b'}, '.m');");
    let Some(Value::Cell(c)) = it.get_var("s") else { panic!("strcat gave no cell") };
    assert_eq!(c.data, [Value::Char("a.m".into()), Value::Char("b.m".into())]);
    // a script's functions can come after the code that calls them
    run_in(&mut it, "r = twice(21);\nfunction y = twice(x)\n  y = 2 * x;\nend");
    assert_eq!(num(&it, "r"), [42.0]);
}
