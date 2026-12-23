// Function examples for the help's function pages: workspace & output, constants, strings, sets, regular expressions & padding, classes.
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<pre class="ex" data-fn="help">help sqrt</pre>
<pre class="ex" data-fn="disp">x = [1 2 3];
disp(x)
disp("total: " + sum(x))</pre>
<pre class="out">   1   2   3
total: 6</pre>
<pre class="ex" data-fn="printf">printf("%d squared is %d\\n", [1:4; (1:4).^2])</pre>
<pre class="out">1 squared is 1
2 squared is 4
3 squared is 9
4 squared is 16</pre>
<pre class="ex" data-fn="fprintf">T = [20.5 21.3 19.8];
fprintf("Day %d: %.1f °C\\n", [1:3; T])</pre>
<pre class="out">Day 1: 20.5 °C
Day 2: 21.3 °C
Day 3: 19.8 °C</pre>
<pre class="ex" data-fn="fprintf">fid = fopen("log.txt", "w");
fprintf(fid, "run %d ok\\n", 1:3);
fclose(fid);
disp(fileread("log.txt"))</pre>
<pre class="out">run 1 ok
run 2 ok
run 3 ok</pre>
<pre class="ex" data-fn="sprintf">name = "pump";
s = sprintf("%s: %6.2f bar", name, 3.14159)</pre>
<pre class="out">s = pump:   3.14 bar</pre>
<pre class="ex" data-fn="num2str">msg = ['pi is about ' num2str(pi, 4)]
num2str([1 2 3])</pre>
<pre class="out">msg = pi is about 3.142
ans = 1  2  3</pre>
<pre class="ex" data-fn="str2num">v = str2num('[1 2 3] * 2')</pre>
<pre class="out">v =

   2   4   6</pre>
<pre class="ex" data-fn="mat2str">A = [1 2; 3 4.5];
s = mat2str(A)</pre>
<pre class="out">s = [1 2;3 4.5]</pre>
<pre class="ex" data-fn="class">class(42)
class("text")
class({1, 'a'})
class(@sin)</pre>
<pre class="out">ans = double
ans = string
ans = cell
ans = function_handle</pre>
<pre class="ex" data-fn="exist">x = 5;
exist("x")
exist("sin")
exist("no_such_thing")</pre>
<pre class="out">ans = 1
ans = 5
ans = 0</pre>
<pre class="ex" data-fn="who">a = 1; b = [1 2 3]; name = "pump";
who</pre>
<pre class="out">  a                1×1 double
  b                1×3 double
  name             1×1 string</pre>
<pre class="ex" data-fn="whos">a = 1; b = [1 2 3]; name = "pump";
whos</pre>
<pre class="out">  a                1×1 double
  b                1×3 double
  name             1×1 string</pre>
<pre class="ex" data-fn="clear">a = 1; b = 2;
clear a
exist("a"), exist("b")</pre>
<pre class="out">ans = 0
ans = 1</pre>
<pre class="ex" data-fn="clc">disp("this line is cleared")
clc</pre>
<pre class="ex" data-fn="tic">tic
s = sum(sqrt(1:1e6));
t = toc;
fprintf("took %.3f s\\n", t)</pre>
<pre class="ex" data-fn="toc">t0 = tic;
A = rand(200);
B = A * A;
elapsed = toc(t0);
elapsed &gt; 0</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="error">function r = safe_sqrt(x)
  if x &lt; 0
    error("safe_sqrt:negative", "x must be at least 0, not %g", x);
  end
  r = sqrt(x);
end
try
  safe_sqrt(-4)
catch err
  disp(err.identifier)
  disp(err.message)
end</pre>
<pre class="out">safe_sqrt:negative
x must be at least 0, not -4</pre>
<pre class="ex" data-fn="rethrow">try
  try
    error("inner:fail", "the inner step failed");
  catch err
    disp("cleaning up")
    rethrow(err)
  end
catch outer
  disp(outer.message)
end</pre>
<pre class="out">cleaning up
the inner step failed</pre>
<pre class="ex" data-fn="lasterr">try
  [1 2] * [3 4];
catch
end
msg = lasterr()</pre>
<pre class="out">msg = Inner matrix dimensions must agree: 1×2 * 1×2</pre>
<pre class="ex" data-fn="feval">feval(@max, [3 9 4])
f = "cos";
feval(f, 0)</pre>
<pre class="out">ans = 9
ans = 1</pre>
<pre class="ex" data-fn="run">fid = fopen("setup.m", "w");
fprintf(fid, "g = 9.81;\\n");
fclose(fid);
run("setup.m")
g</pre>
<pre class="out">g = 9.8100</pre>
<pre class="ex" data-fn="cd">old = pwd;
cd(tempdir)
strcmp(pwd, old)
cd(old)
strcmp(pwd, old)</pre>
<pre class="out">ans = 0
ans = 1</pre>
<pre class="ex" data-fn="pwd">here = pwd;
ischar(here)</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="addpath">file = fullfile(tempdir, "twice.m");
fid = fopen(file, "w");
fprintf(fid, "function y = twice(x)\\n  y = 2 * x;\\nend\\n");
fclose(fid);
addpath(tempdir)
twice(21)</pre>
<pre class="out">ans = 42</pre>
<pre class="ex" data-fn="rmpath">addpath(tempdir)
contains(path, tempdir)
rmpath(tempdir)
contains(path, tempdir)</pre>
<pre class="out">ans = 1
ans = 1</pre>
<pre class="ex" data-fn="path">p = path;
class(p)</pre>
<pre class="out">ans = char</pre>
<pre class="ex" data-fn="which">which sin</pre>
<pre class="out">sin is a built-in function</pre>
<pre class="ex" data-fn="pi">r = 2;
area = pi * r^2</pre>
<pre class="out">area = 12.5664</pre>
<pre class="ex" data-fn="e">e
log(e)</pre>
<pre class="out">ans = 2.7183
ans = 1</pre>
<pre class="ex" data-fn="eps">eps
0.1 + 0.2 == 0.3
abs((0.1 + 0.2) - 0.3) &lt; 10 * eps</pre>
<pre class="out">ans = 2.2204e-16
ans = 0
ans = 1</pre>
<pre class="ex" data-fn="Inf">1 / 0
min([4 Inf 2])
isinf(-Inf)</pre>
<pre class="out">ans = Inf
ans = 2
ans = 1</pre>
<pre class="ex" data-fn="inf">x = [3 inf 1];
max(x)</pre>
<pre class="out">ans = Inf</pre>
<pre class="ex" data-fn="NaN">x = [1 NaN 3];
mean(x)
mean(x(~isnan(x)))</pre>
<pre class="out">ans = NaN
ans = 2</pre>
<pre class="ex" data-fn="nan">A = nan(2, 3)</pre>
<pre class="out">A =

   NaN   NaN   NaN
   NaN   NaN   NaN</pre>
<pre class="ex" data-fn="true">flags = true(1, 3)
if true, disp("always"), end</pre>
<pre class="out">flags =

   1   1   1

always</pre>
<pre class="ex" data-fn="false">done = false;
k = 0;
while ~done
  k = k + 1;
  done = k &gt;= 3;
end
k</pre>
<pre class="out">k = 3</pre>
<pre class="ex" data-fn="strcmp">strcmp("abc", "abc")
strcmp({'red', 'green', 'red'}, 'red')</pre>
<pre class="out">ans = 1
ans =

   1   0   1</pre>
<pre class="ex" data-fn="strcat">strcat('file', '_', 'v2', '.txt')
strcat({'a', 'b'}, '.m')</pre>
<pre class="out">ans = file_v2.txt
ans =
  1×2 cell array
    {'a.m'}    {'b.m'}</pre>
<pre class="ex" data-fn="upper">upper("Numera")</pre>
<pre class="out">ans = NUMERA</pre>
<pre class="ex" data-fn="lower">lower('MixedCase')</pre>
<pre class="out">ans = mixedcase</pre>
<pre class="ex" data-fn="string">s = string(42)
names = string({'a', 'bc'})
"total: " + string(3.5)</pre>
<pre class="out">s = 42
names = 1×2 string array

    "a"    "bc"

ans = total: 3.5</pre>
<pre class="ex" data-fn="strings">s = strings(1, 3)</pre>
<pre class="out">s = 1×3 string array

    ""    ""    ""</pre>
<pre class="ex" data-fn="isstring">isstring("abc")
isstring('abc')</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="contains">files = ["data.csv" "notes.txt" "more.csv"];
contains(files, ".csv")</pre>
<pre class="out">ans =

   1   0   1</pre>
<pre class="ex" data-fn="startsWith">startsWith(["test_one" "main" "test_two"], "test_")</pre>
<pre class="out">ans =

   1   0   1</pre>
<pre class="ex" data-fn="endsWith">endsWith("report.pdf", [".pdf" ".docx"])</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="replace">replace("the cat sat", "cat", "dog")</pre>
<pre class="out">ans = the dog sat</pre>
<pre class="ex" data-fn="split">parts = split("a,b,c", ",")</pre>
<pre class="out">parts = 3×1 string array

    "a"
    "b"
    "c"</pre>
<pre class="ex" data-fn="join">join(["x" "y" "z"], " + ")</pre>
<pre class="out">ans = x + y + z</pre>
<pre class="ex" data-fn="strjoin">strjoin({'red', 'green', 'blue'}, ', ')</pre>
<pre class="out">ans = red, green, blue</pre>
<pre class="ex" data-fn="strlength">strlength(["a" "abc" ""])</pre>
<pre class="out">ans =

   1   3   0</pre>
<pre class="ex" data-fn="strrep">strrep('1,5;2,5', ',', '.')</pre>
<pre class="out">ans = 1.5;2.5</pre>
<pre class="ex" data-fn="strsplit">words = strsplit('one two  three')</pre>
<pre class="out">words = 1×3 string array

    "one"    "two"    "three"</pre>
<pre class="ex" data-fn="strtrim">strtrim("   padded   ")</pre>
<pre class="out">ans = padded</pre>
<pre class="ex" data-fn="str2double">str2double("3.25")
str2double({'1e3', 'abc'})</pre>
<pre class="out">ans = 3.2500
ans =

   1000    NaN</pre>
<pre class="ex" data-fn="char">char(72, 105)
char(["ab" "cde"])
char("text")</pre>
<pre class="out">ans =

H
i

ans =

ab 
cde

ans = text</pre>
<pre class="ex" data-fn="ischar">ischar('abc')
ischar("abc")</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="cellstr">c = cellstr(["one" "two"])</pre>
<pre class="out">c =
  1×2 cell array
    {'one'}    {'two'}</pre>
<pre class="ex" data-fn="compose">compose("x = %d", [1 2 3])</pre>
<pre class="out">ans = 1×3 string array

    "x = 1"    "x = 2"    "x = 3"</pre>
<pre class="ex" data-fn="textscan">c = textscan("3 apples\\n5 pears", "%d %s");
c{1}
c{2}</pre>
<pre class="out">ans =

  3
  5

ans =
  2×1 cell array
    {'apples'}
    {'pears'}</pre>
<pre class="ex" data-fn="unique">[u, i, j] = unique([3 1 3 2 1])</pre>
<pre class="out">u =

   1   2   3

i =

   2
   4
   1

j =

   3
   1
   3
   2
   1</pre>
<pre class="ex" data-fn="ismember">[tf, loc] = ismember([2 7 4], [4 5 2])
ismember("b", ["a" "b"])</pre>
<pre class="out">tf =

   1   0   1

loc =

   3   0   1

ans = 1</pre>
<pre class="ex" data-fn="union">union([1 3 5], [2 3 4])</pre>
<pre class="out">ans =

   1   2   3   4   5</pre>
<pre class="ex" data-fn="intersect">[c, ia, ib] = intersect([1 2 3 4], [3 4 5])</pre>
<pre class="out">c =

   3   4

ia =

   3
   4

ib =

   1
   2</pre>
<pre class="ex" data-fn="setdiff">setdiff({'a', 'b', 'c'}, {'b'})</pre>
<pre class="out">ans =
  1×2 cell array
    {'a'}    {'c'}</pre>
<pre class="ex" data-fn="setxor">setxor([1 2 3], [3 4])</pre>
<pre class="out">ans =

   1   2   4</pre>
<pre class="ex" data-fn="regexp">s = "temp=21.5, rh=40";
nums = regexp(s, '\\d+(\\.\\d+)?', 'match')
[tok] = regexp(s, '(\\w+)=([\\d.]+)', 'tokens');
tok{1}</pre>
<pre class="out">nums = 1×2 string array

    "21.5"    "40"

ans = 1×2 string array

    "temp"    "21.5"</pre>
<pre class="ex" data-fn="regexpi">regexpi("Error: disk FULL", 'full', 'match')</pre>
<pre class="out">ans = FULL</pre>
<pre class="ex" data-fn="regexprep">regexprep("2026-12-23", '(\\d+)-(\\d+)-(\\d+)', '\$3.\$2.\$1')</pre>
<pre class="out">ans = 23.12.2026</pre>
<pre class="ex" data-fn="pad">pad(["a" "abc"], 5, "right", ".")
pad("7", 3, "left", "0")</pre>
<pre class="out">ans = 1×2 string array

    "a...."    "abc.."

ans = 007</pre>
<pre class="ex" data-fn="strip">strip("  both sides  ")
strip("--name--", "both", "-")</pre>
<pre class="out">ans = both sides
ans = name</pre>
<pre class="ex" data-fn="addlistener">% Numera takes a classdef in a script; in MATLAB put it in Sensor.m
classdef Sensor &lt; handle
  properties (SetObservable)
    value = 0
  end
  events
    Changed
  end
  methods
    function set(obj, v)
      obj.value = v;
      notify(obj, "Changed");
    end
  end
end
s = Sensor();
lh = addlistener(s, "Changed", @(src, evt) fprintf("now %g\\n", src.value));
s.set(4)
s.set(7)</pre>
<pre class="out">now 4
now 7</pre>
<pre class="ex" data-fn="addlistener">% Numera takes a classdef in a script; in MATLAB put it in Sensor.m
classdef Sensor &lt; handle
  properties (SetObservable)
    value = 0
  end
  events
    Changed
  end
  methods
    function set(obj, v)
      obj.value = v;
      notify(obj, "Changed");
    end
  end
end
s = Sensor();
addlistener(s, "value", "PostSet", @(src, evt) fprintf("%s set to %g\\n", src.Name, evt.AffectedObject.value));
s.value = 3;</pre>
<pre class="out">value set to 3</pre>
<pre class="ex" data-fn="listener">% Numera takes a classdef in a script; in MATLAB put it in Sensor.m
classdef Sensor &lt; handle
  properties (SetObservable)
    value = 0
  end
  events
    Changed
  end
  methods
    function set(obj, v)
      obj.value = v;
      notify(obj, "Changed");
    end
  end
end
s = Sensor();
lh = listener(s, "Changed", @(src, evt) disp(evt.EventName));
s.set(1)
lh.Enabled = false;
s.set(2)</pre>
<pre class="out">Changed</pre>
<pre class="ex" data-fn="notify">% Numera takes a classdef in a script; in MATLAB put it in Alarm.m
classdef Alarm &lt; handle
  events
    Ring
  end
end
a = Alarm();
addlistener(a, "Ring", @(src, evt) disp("ring!"));
notify(a, "Ring")</pre>
<pre class="out">ring!</pre>
<pre class="ex" data-fn="delete">% Numera takes a classdef in a script; in MATLAB put it in Sensor.m
classdef Sensor &lt; handle
  properties (SetObservable)
    value = 0
  end
  events
    Changed
  end
  methods
    function set(obj, v)
      obj.value = v;
      notify(obj, "Changed");
    end
  end
end
s = Sensor();
lh = addlistener(s, "Changed", @(src, evt) disp("heard"));
s.set(1)
delete(lh)
s.set(2)</pre>
<pre class="out">heard</pre>
<pre class="ex" data-fn="delete">% Numera takes a classdef in a script; in MATLAB put it in Conn.m
classdef Conn &lt; handle
  methods
    function delete(obj)
      disp("connection closed")
    end
  end
end
c = Conn();
delete(c)
isvalid(c)</pre>
<pre class="out">connection closed
ans = 0</pre>
<pre class="ex" data-fn="isvalid">% Numera takes a classdef in a script; in MATLAB put it in Node.m
classdef Node &lt; handle
  properties
    id = 0
  end
end
n = [Node(), Node()];
delete(n(1))
isvalid(n)</pre>
<pre class="out">ans =

   0   1</pre>
<pre class="ex" data-fn="metaclass">% Numera takes a classdef in a script; in MATLAB put it in Point.m
classdef Point
  properties
    x = 0
    y = 0
  end
  methods
    function d = norm(p)
      d = hypot(p.x, p.y);
    end
  end
end
m = metaclass(Point());
m.Name
{m.PropertyList.Name}
{m.MethodList.Name}</pre>
<pre class="out">ans = Point
ans =
  1×2 cell array
    {'x'}    {'y'}
ans =
  1×1 cell array
    {'norm'}</pre>
<pre class="ex" data-fn="copy">% Numera takes a classdef in a script; in MATLAB put it in Settings.m
classdef Settings &lt; matlab.mixin.Copyable
  properties
    gain = 1
  end
end
a = Settings();
b = copy(a);
b.gain = 5;
[a.gain b.gain]</pre>
<pre class="out">ans =

   1   5</pre>
<pre class="ex" data-fn="addprop">% Numera takes a classdef in a script; in MATLAB put it in Bag.m
classdef Bag &lt; dynamicprops
end
b = Bag();
addprop(b, "color");
b.color = "red";
b.color
properties(b)</pre>
<pre class="out">ans = red
ans =
  1×1 cell array
    {'color'}</pre>
<pre class="ex" data-fn="properties">% Numera takes a classdef in a script; in MATLAB put it in Motor.m
classdef Motor
  properties
    speed = 0
    torque = 0
  end
  properties (Access = private)
    serial = 'X1'
  end
end
properties(Motor())</pre>
<pre class="out">ans =
  2×1 cell array
    {'speed'}
    {'torque'}</pre>
<pre class="ex" data-fn="methods">% Numera takes a classdef in a script; in MATLAB put it in Counter.m
classdef Counter &lt; handle
  properties
    n = 0
  end
  methods
    function up(obj)
      obj.n = obj.n + 1;
    end
    function reset(obj)
      obj.n = 0;
    end
  end
end
methods("Counter")</pre>
<pre class="out">ans =
  2×1 cell array
    {'up'}
    {'reset'}</pre>
<pre class="ex" data-fn="ismethod">% Numera takes a classdef in a script; in MATLAB put it in Counter.m
classdef Counter &lt; handle
  properties
    n = 0
  end
  methods
    function up(obj)
      obj.n = obj.n + 1;
    end
  end
end
c = Counter();
ismethod(c, "up"), ismethod(c, "down")</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="isprop">% Numera takes a classdef in a script; in MATLAB put it in Motor.m
classdef Motor
  properties
    speed = 0
  end
end
m = Motor();
isprop(m, "speed"), isprop(m, "mass")</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="enumeration">% Numera takes a classdef in a script; in MATLAB put it in Level.m
classdef Level
  enumeration
    Low, Medium, High
  end
end
[m, names] = enumeration("Level");
names</pre>
<pre class="out">names =
  3×1 cell array
    {'Low'}
    {'Medium'}
    {'High'}</pre>
`);
