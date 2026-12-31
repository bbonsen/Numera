//! Round 8 of the language work: `properties`/`fieldnames` show what the caller may
//! read, arrays of handle objects, events and listeners, and several user superclasses.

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
    ("Animal.m", r#"classdef Animal
  properties
    name = ''
    legs (1,1) double {mustBeNonnegative} = 4
  end
  properties (SetAccess = private)
    id = 0
  end
  properties (Access = private)
    secret = 42
  end
  methods
    function obj = Animal(name, legs)
      if nargin > 0, obj.name = name; end
      if nargin > 1, obj.legs = legs; end
      obj.id = 7;
    end
    function s = speak(obj)
      s = [obj.name ' makes a sound'];
    end
    function s = peek(obj)
      s = obj.secret;
    end
  end
  methods (Access = private)
    function s = hidden(obj)
      s = 1;
    end
  end
end
"#),
    ("Sensor.m", r#"classdef Sensor < handle
  properties
    value = 0
    name = 's'
  end
  events
    Changed
    Reset
  end
  methods
    function obj = Sensor(n)
      if nargin > 0, obj.name = n; end
    end
    function set(obj, v)
      obj.value = v;
      notify(obj, 'Changed');
    end
    function bump(obj)
      for k = 1:numel(obj), obj(k).value = obj(k).value + 1; end
    end
    function reset(obj)
      obj.value = 0;
      notify(obj, 'Reset', ResetData(42));
    end
  end
end
"#),
    ("ResetData.m", r#"classdef ResetData < event.EventData
  properties
    code = 0
  end
  methods
    function d = ResetData(c)
      d.code = c;
    end
  end
end
"#),
    ("Named.m", r#"classdef Named
  properties
    label = 'none'
  end
  methods
    function obj = Named(l)
      if nargin > 0, obj.label = l; end
    end
    function s = describe(obj)
      s = ['named ' obj.label];
    end
  end
end
"#),
    ("Sized.m", r#"classdef Sized
  properties
    n = 1
  end
  methods
    function obj = Sized(n)
      if nargin > 0, obj.n = n; end
    end
    function s = area(obj)
      s = obj.n^2;
    end
  end
end
"#),
    ("Box.m", r#"classdef Box < Named & Sized
  methods
    function obj = Box(l, n)
      obj = obj@Named(l);
      obj = obj@Sized(n);
    end
    function s = describe(obj)
      s = [describe@Named(obj) ' of area ' num2str(obj.area())];
    end
  end
end
"#),
    ("Plain2.m", r#"classdef Plain2 < Named & Sized
end
"#),
    ("Point.m", r#"classdef Point
  properties
    x = 0
    y = 0
  end
  methods
    function obj = Point(x, y)
      if nargin > 0, obj.x = x; obj.y = y; end
    end
    function d = norm(obj)
      d = arrayfun(@(p) hypot(p.x, p.y), obj);
    end
    function r = plus(a, b)
      r = Point(a.x + b.x, a.y + b.y);
    end
  end
end
"#),
    ("Day.m", r#"classdef Day
  enumeration
    Mon, Tue, Wed
  end
end
"#),
    ("Temp.m", r#"classdef Temp
  properties
    celsius (1,1) double = 0
  end
  properties (Dependent)
    fahrenheit
  end
  properties (SetAccess = immutable)
    made = 1
  end
  methods
    function obj = Temp(c)
      if nargin > 0, obj.celsius = c; end
      obj.made = 2;
    end
    function f = get.fahrenheit(obj)
      f = obj.celsius * 9/5 + 32;
    end
    function obj = set.fahrenheit(obj, f)
      obj.celsius = (f - 32) * 5/9;
    end
    function obj = set.celsius(obj, c)
      if c < -273.15, error('below absolute zero'); end
      obj.celsius = c;
    end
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
fn property_lists_hide_what_the_caller_cannot_read() {
    let (mut it, _) = with_classes("round8a");
    run_in(&mut it, "a = Animal('z'); p = properties(a); f = fieldnames(a); r1 = numel(p); r2 = [numel(f) isprop(a, 'secret') isprop(a, 'legs')]; r3 = numel(properties('Animal'));");
    assert_eq!(num(&it, "r1"), [3.0]);
    assert_eq!(num(&it, "r2"), [3.0, 0.0, 1.0]);
    assert_eq!(num(&it, "r3"), [3.0]);
}

#[test]
fn arrays_of_handle_objects() {
    let (mut it, _) = with_classes("round8b");
    run_in(
        &mut it,
        "a = Sensor('a'); b = Sensor('b'); h = [a, b]; r1 = [size(h) h(1) == a]; r2 = class(h);\n\
         h(2).value = 5; r3 = [b.value [h.value]]; h.bump(); r4 = [a.value b.value];\n\
         r5 = [h == b]; g(3) = Sensor('c'); r6 = [size(g) isa(g(1), 'Sensor')]; r7 = g(3).name;\n\
         c = repmat(a, 1, 2); c(2).value = 9; r8 = a.value; r9 = arrayfun(@(s) s.value * 2, h);\n\
         h(1) = []; r10 = [isobject(h) h == b];",
    );
    assert_eq!(num(&it, "r1"), [1.0, 2.0, 1.0]);
    assert_eq!(text(&it, "r2"), "Sensor");
    assert_eq!(num(&it, "r3"), [5.0, 0.0, 5.0]);
    assert_eq!(num(&it, "r4"), [1.0, 6.0]);
    assert_eq!(num(&it, "r5"), [0.0, 1.0]);
    assert_eq!(num(&it, "r6"), [1.0, 3.0, 1.0]);
    assert_eq!(text(&it, "r7"), "c");
    assert_eq!(num(&it, "r8"), [9.0]);
    assert_eq!(num(&it, "r9"), [18.0, 12.0]);
    assert_eq!(num(&it, "r10"), [1.0, 1.0]);
    let out = run_in(&mut it, "k = [a, b]");
    assert!(out.contains("1×2 Sensor array with properties") && out.contains("value"), "{out}");
    assert!(err_in(&mut it, "k.value = 1;").contains("all at once"));
}

#[test]
fn events_and_listeners() {
    let (mut it, _) = with_classes("round8c");
    let out = run_in(
        &mut it,
        "a = Sensor('a'); lh = addlistener(a, 'Changed', @(src, evt) fprintf('%s=%d %s|', src.name, src.value, evt.EventName));\n\
         a.set(3); lh.Enabled = false; a.set(4); lh.Enabled = true; a.set(5); delete(lh); a.set(6);\n\
         l2 = listener(a, 'Reset', @(src, evt) fprintf('code %d by %s|', evt.code, evt.Source.name)); a.reset();\n\
         r1 = class(l2); r2 = l2.EventName;",
    );
    assert_eq!(out, "a=3 Changed|a=5 Changed|code 42 by a|");
    assert_eq!(text(&it, "r1"), "event.listener");
    assert_eq!(text(&it, "r2"), "Reset");
    assert!(err_in(&mut it, "addlistener(a, 'Nope', @(s, e) 1);").contains("has no event `Nope`"));
    assert!(err_in(&mut it, "p = Point(); notify(p, 'Changed');").contains("handle class"));
}

#[test]
fn several_superclasses() {
    let (mut it, _) = with_classes("round8d");
    run_in(
        &mut it,
        "bx = Box('crate', 3); r1 = bx.describe(); r2 = [isa(bx, 'Sized') isa(bx, 'Named') bx.n bx.area()];\n\
         p = Plain2(); r3 = p.label; r4 = p.n; r5 = properties(p);",
    );
    assert_eq!(text(&it, "r1"), "named crate of area 9");
    assert_eq!(num(&it, "r2"), [1.0, 1.0, 3.0, 9.0]);
    assert_eq!(text(&it, "r3"), "none");
    assert_eq!(num(&it, "r4"), [1.0]);
    let Some(Value::Cell(c)) = it.get_var("r5") else { panic!() };
    assert_eq!(c.data, [Value::Char("label".into()), Value::Char("n".into())]);
    assert!(err_in(&mut it, "q = Plain2(1);").contains("needs its own constructor"));
}
