//! Round 7 of the language work: the rest of classdef. Superclass constructors and
//! methods (`obj@Super(args)`, `m@Super(obj)`), `get.`/`set.` methods, `Dependent`
//! properties, validation, access attributes, arrays of objects, `@Name` class folders
//! and enumerations.

use numera_core::{Interpreter, Value};

fn run_in(it: &mut Interpreter, src: &str) {
    if let Err(e) = it.eval(src) {
        panic!("{src}\n{e}");
    }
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

/// The class files, by their path in the folder on the search path.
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
    ("Dog.m", r#"classdef Dog < Animal
  properties
    breed = 'mutt'
  end
  methods
    function obj = Dog(name, breed)
      obj = obj@Animal(name, 4);
      obj.breed = breed;
    end
    function s = speak(obj)
      s = [speak@Animal(obj) ', woof'];
    end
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
    ("Account.m", r#"classdef Account < handle
  properties (SetAccess = protected)
    balance = 0
  end
  properties
    owner char = 'nobody'
  end
  methods
    function deposit(obj, x)
      obj.balance = obj.balance + x;
    end
  end
end
"#),
    ("Savings.m", r#"classdef Savings < Account
  methods
    function addInterest(obj, r)
      obj.balance = obj.balance * (1 + r);
    end
  end
end
"#),
    ("@Shape/Shape.m", r#"classdef Shape
  properties
    w = 1
    h = 2
  end
  methods
    r = area(obj)
    function obj = Shape(w, h)
      if nargin > 0, obj.w = w; obj.h = h; end
    end
  end
  methods (Static)
    s = unit()
  end
end
"#),
    ("@Shape/area.m", r#"function r = area(obj)
  r = obj.w * obj.h * helper();
end
function k = helper()
  k = 1;
end
"#),
    ("@Shape/unit.m", r#"function s = unit()
  s = Shape(1, 1);
end
"#),
    ("Color.m", r#"classdef Color
  properties
    r
    g
    b
  end
  methods
    function c = Color(r, g, b)
      c.r = r; c.g = g; c.b = b;
    end
    function t = isWarm(c)
      t = c.r > c.b;
    end
  end
  enumeration
    Red (1, 0, 0)
    Green (0, 1, 0)
    Blue (0, 0, 1)
  end
end
"#),
    ("Day.m", r#"classdef Day
  enumeration
    Mon, Tue, Wed
  end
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
];

/// An interpreter with the class files in a folder on its path.
fn with_classes() -> Interpreter {
    let dir = std::env::temp_dir().join(format!("numera-classdef7-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(dir.join("@Shape")).unwrap();
    for (name, src) in FILES {
        std::fs::write(dir.join(name), src).unwrap();
    }
    let mut it = Interpreter::new();
    run_in(&mut it, &format!("addpath('{}');", dir.display()));
    it
}

#[test]
fn superclass_constructors_and_methods() {
    let mut it = with_classes();
    run_in(
        &mut it,
        "d = Dog('rex', 'lab'); r1 = d.speak(); r2 = [d.legs d.id]; r3 = class(d); r4 = isa(d, 'Animal');\n\
         s = Savings(); s.deposit(100); s.addInterest(0.5); r5 = s.balance;",
    );
    assert_eq!(text(&it, "r1"), "rex makes a sound, woof");
    assert_eq!(num(&it, "r2"), [4.0, 7.0]);
    assert_eq!(text(&it, "r3"), "Dog");
    assert_eq!(num(&it, "r4"), [1.0]);
    assert_eq!(num(&it, "r5"), [150.0]);
    assert!(err_in(&mut it, "x = speak@Animal(d);").contains("can only be used in a method"));
}

#[test]
fn access_attributes_are_enforced() {
    let mut it = with_classes();
    run_in(&mut it, "a = Animal('cat'); r1 = a.id; r2 = a.peek();");
    assert_eq!(num(&it, "r1"), [7.0]);
    assert_eq!(num(&it, "r2"), [42.0]);
    assert!(err_in(&mut it, "a.id = 3;").contains("Cannot set the private property `id`"));
    assert!(err_in(&mut it, "x = a.secret;").contains("Cannot read the private property `secret`"));
    assert!(err_in(&mut it, "x = a.hidden();").contains("Cannot call the private method `hidden`"));
    assert!(err_in(&mut it, "s = Savings(); s.balance = 5;").contains("protected property `balance`"));
    assert!(err_in(&mut it, "t = Temp(1); t.made = 5;").contains("immutable"));
    run_in(&mut it, "t = Temp(1); r3 = t.made;");
    assert_eq!(num(&it, "r3"), [2.0]);
}

#[test]
fn property_methods_and_validation() {
    let mut it = with_classes();
    run_in(
        &mut it,
        "t = Temp(100); r1 = t.fahrenheit; t.fahrenheit = 32; r2 = t.celsius;\n\
         a = Animal('x'); a.legs = int8(3); r3 = class(a.legs); r4 = a.legs;\n\
         s = Savings(); s.owner = \"Ann\"; r5 = class(s.owner);",
    );
    assert_eq!(num(&it, "r1"), [212.0]);
    assert_eq!(num(&it, "r2"), [0.0]);
    assert_eq!(text(&it, "r3"), "double");
    assert_eq!(num(&it, "r4"), [3.0]);
    assert_eq!(text(&it, "r5"), "char");
    assert!(err_in(&mut it, "t.celsius = -300;").contains("below absolute zero"));
    assert!(err_in(&mut it, "a.legs = -1;").contains("Value must be nonnegative"));
    assert!(err_in(&mut it, "a.legs = [1 2];").contains("Value must be of size 1×1"));
    // shown: dependent properties computed, private ones left out
    let out = it.eval("t").unwrap();
    assert!(out.contains("fahrenheit: 32") && out.contains("celsius: 0"), "{out}");
    let out = it.eval("a").unwrap();
    assert!(!out.contains("secret"), "{out}");
}

#[test]
fn arrays_of_objects() {
    let mut it = with_classes();
    run_in(
        &mut it,
        "p(3) = Point(1, 2); r1 = size(p); r2 = class(p); r3 = [p.x]; p(2).x = 5; r4 = [p.x];\n\
         q = [Point(3, 4), Point(6, 8)]; r5 = norm(q); r6 = q.norm(); r = q(2) + q(1); r7 = r.x;\n\
         q(1) = []; r8 = size(q); z = repmat(Point(1, 1), 2, 2); r9 = [size(z) isa(z, 'Point')];",
    );
    assert_eq!(num(&it, "r1"), [1.0, 3.0]);
    assert_eq!(text(&it, "r2"), "Point");
    assert_eq!(num(&it, "r3"), [0.0, 0.0, 1.0]);
    assert_eq!(num(&it, "r4"), [0.0, 5.0, 1.0]);
    assert_eq!(num(&it, "r5"), [5.0, 10.0]);
    assert_eq!(num(&it, "r6"), [5.0, 10.0]);
    assert_eq!(num(&it, "r7"), [9.0]);
    assert_eq!(num(&it, "r8"), [1.0, 1.0]);
    assert_eq!(num(&it, "r9"), [2.0, 2.0, 1.0]);
    assert!(err_in(&mut it, "p(2) = 5;").contains("Cannot put a double into a struct array"));
    assert!(err_in(&mut it, "x = [Point(1, 1), struct('x', 1, 'y', 2)];").contains("Cannot concatenate a Point object with a struct"));
}

#[test]
fn class_folders_hold_methods_in_their_own_files() {
    let mut it = with_classes();
    run_in(&mut it, "sh = Shape(3, 4); r1 = [area(sh) sh.area()]; u = Shape.unit(); r2 = [u.w u.h]; r3 = numel(methods(sh));");
    assert_eq!(num(&it, "r1"), [12.0, 12.0]);
    assert_eq!(num(&it, "r2"), [1.0, 1.0]);
    assert_eq!(num(&it, "r3"), [3.0]);
}

#[test]
fn enumerations() {
    let mut it = with_classes();
    run_in(
        &mut it,
        "c = Color.Red; r1 = c.isWarm(); r2 = [c == Color.Red, c == Color.Blue, c ~= Color.Blue]; r3 = char(Color.Green);\n\
         d = Day.Tue; switch d, case Day.Mon, r4 = 1; case Day.Tue, r4 = 2; end\n\
         [m, n] = enumeration('Day'); r5 = [numel(m) (m == Day.Wed)']; r6 = n{3}; k = [Color.Red; Color.Blue]; r7 = [k.b];",
    );
    assert_eq!(num(&it, "r1"), [1.0]);
    assert_eq!(num(&it, "r2"), [1.0, 0.0, 1.0]);
    assert_eq!(text(&it, "r3"), "Green");
    assert_eq!(num(&it, "r4"), [2.0]);
    assert_eq!(num(&it, "r5"), [3.0, 0.0, 0.0, 1.0]);
    assert_eq!(text(&it, "r6"), "Wed");
    assert_eq!(num(&it, "r7"), [0.0, 1.0]);
    assert!(err_in(&mut it, "x = Day();").contains("is an enumeration"));
    let out = it.eval("d").unwrap();
    assert!(out.contains("Day enumeration") && out.contains("Tue"), "{out}");
}

#[test]
fn classes_in_the_running_code_call_their_superclass() {
    let mut it = Interpreter::new();
    run_in(
        &mut it,
        "classdef Base\n  properties\n    a = 1\n  end\n  methods\n    function obj = Base(a)\n      if nargin > 0, obj.a = a; end\n    end\n\
             function v = val(obj)\n      v = obj.a;\n    end\n  end\nend\n\
         classdef Sub < Base\n  properties\n    b = 2\n  end\n  methods\n    function obj = Sub(a, b)\n      obj = obj@Base(a);\n      obj.b = b;\n    end\n\
             function v = val(obj)\n      v = val@Base(obj) + obj.b;\n    end\n  end\nend\n\
         classdef Plain < Base\nend\n\
         s = Sub(10, 5); r1 = [s.a s.b s.val()]; p = Plain(4); r2 = p.a;",
    );
    assert_eq!(num(&it, "r1"), [10.0, 5.0, 15.0]);
    assert_eq!(num(&it, "r2"), [4.0]);
}
