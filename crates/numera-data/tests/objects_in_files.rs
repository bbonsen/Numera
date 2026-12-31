//! Objects of classdef classes in MAT v5, MAT v7.3 and HDF5 files: value objects,
//! handle objects, arrays of them, enumeration members and objects inside cells come back
//! as objects of their class; `saveobj` and `loadobj` methods are called.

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
    ("Conn.m", r#"classdef Conn < handle
  properties
    host = ''
    socket = []
  end
  methods
    function obj = Conn(h)
      if nargin > 0
        obj.host = h;
        obj.socket = 99;
      end
    end
    function s = saveobj(obj)
      s.host = obj.host;
    end
  end
  methods (Static)
    function obj = loadobj(s)
      obj = Conn(s.host);
      obj.socket = 7;
    end
  end
end
"#),
    ("Stamp.m", r#"classdef Stamp
  properties
    v = 0
    loaded = false
  end
  methods
    function obj = Stamp(v)
      if nargin > 0
        obj.v = v;
      end
    end
    function obj = saveobj(obj)
      obj.v = obj.v * 10;
    end
  end
  methods (Static)
    function obj = loadobj(obj)
      obj.loaded = true;
    end
  end
end
"#),
    ("Only.m", r#"classdef Only
  properties
    a = 1
  end
  methods
    function s = saveobj(obj)
      s = struct('a', obj.a);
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
fn objects_round_trip_through_files() {
    let (_, dir) = with_classes("objfiles");
    for (file, flag) in [("v5.mat", ""), ("v73.mat", ", '-v7.3'"), ("plain.h5", "")] {
        let path = dir.join(file).to_string_lossy().replace('\\', "/");
        let mut it = Interpreter::new();
        numera_data::register(&mut it);
        run_in(&mut it, &format!("addpath('{}');", dir.display()));
        run_in(
            &mut it,
            &format!(
                "p = Point(3, 4); q = [Point(1, 1), Point(2, 2)]; a = Sensor('x'); a.value = 7; h = [a, Sensor('y')];\n\
                 d = Day.Wed; t = Temp(10); c = {{p, Day.Mon}}; bx = Box('b', 2);\n\
                 save('{path}', 'p', 'q', 'a', 'h', 'd', 't', 'c', 'bx'{flag}); clear p q a h d t c bx; load('{path}');\n\
                 r1 = [p.norm() size(q) q(2).x a.value size(h) d == Day.Wed t.fahrenheit c{{2}} == Day.Mon];\n\
                 r2 = [class(p) class(q) class(a) class(h) class(d) class(c{{1}}) class(h(2).name)]; r3 = bx.describe();"
            ),
        );
        assert_eq!(num(&it, "r1"), [5.0, 1.0, 2.0, 2.0, 7.0, 1.0, 2.0, 1.0, 50.0, 1.0], "{file}");
        assert_eq!(text(&it, "r2"), "PointPointSensorSensorDayPointchar", "{file}");
        assert_eq!(text(&it, "r3"), "named b of area 4", "{file}");
        // a handle object comes back as a handle: a copy shares it
        run_in(&mut it, "a2 = a; a2.value = 1; r4 = a.value;");
        assert_eq!(num(&it, "r4"), [1.0], "{file}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn saveobj_and_loadobj() {
    let (_, dir) = with_classes("saveobj");
    for (file, flag) in [("v5.mat", ""), ("v73.mat", ", '-v7.3'"), ("plain.h5", "")] {
        let path = dir.join(file).to_string_lossy().replace('\\', "/");
        let mut it = Interpreter::new();
        numera_data::register(&mut it);
        run_in(&mut it, &format!("addpath('{}');", dir.display()));
        run_in(
            &mut it,
            &format!(
                "c = Conn('db'); cs = [Conn('x'), Conn('y')]; s = Stamp(2); ss = [Stamp(1), Stamp(3)]; o = Only(); w = {{Conn('in')}};\n\
                 save('{path}', 'c', 'cs', 's', 'ss', 'o', 'w'{flag}); clear c cs s ss o w; load('{path}');\n\
                 r1 = [c.socket size(cs) cs(2).socket s.v s.loaded ss.v w{{1}}.socket]; r2 = [class(c) class(cs) class(o) cs(2).host];"
            ),
        );
        // loadobj makes Conn again (socket 7); Stamp's saveobj gives the object, its loadobj marks it
        assert_eq!(num(&it, "r1"), [7.0, 1.0, 2.0, 7.0, 20.0, 1.0, 10.0, 30.0, 7.0], "{file}");
        // a struct from saveobj with no loadobj comes back as that struct
        assert_eq!(text(&it, "r2"), "ConnConnstructy", "{file}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
