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
<pre class="ex" data-fn="mkdir">mkdir("results/run1")       % makes results too
isfolder("results/run1")
[ok, msg] = mkdir("results")</pre>
<pre class="out">ans = 1
ok = 1
msg = Directory already exists.</pre>
<pre class="ex" data-fn="rmdir">mkdir("scratch");
fid = fopen("scratch/tmp.txt", "w"); fclose(fid);
rmdir("scratch", "s")         % "s": with everything in it
isfolder("scratch")</pre>
<pre class="out">ans = 0</pre>
<pre class="ex" data-fn="isfolder">isfolder(tempdir)
isfolder({".", "nowhere"})</pre>
<pre class="out">ans = 1
ans =

   1   0</pre>
<pre class="ex" data-fn="isfile">fid = fopen("notes.txt", "w"); fclose(fid);
isfile("notes.txt")
isfile(pwd)                   % a folder is not a file</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="filesep">f = ['data' filesep 'run.csv']</pre>
<pre class="out">f = data/run.csv</pre>
<pre class="ex" data-fn="pathsep">mkdir("lib/a"); mkdir("lib/b");
p = genpath("lib");
folders = numel(strfind(p, pathsep))   % lib, lib/a, lib/b</pre>
<pre class="out">folders = 3</pre>
<pre class="ex" data-fn="genpath">mkdir("tools/io"); mkdir("tools/plots");
p = genpath("tools");
parts = strsplit(p, pathsep);
numel(parts) - 1               % the list ends with pathsep</pre>
<pre class="out">ans = 3</pre>
<pre class="ex" data-fn="mustBeFile">fid = fopen("input.csv", "w"); fclose(fid);
mustBeFile("input.csv")
try
  mustBeFile("missing.csv")
catch e
  disp(e.message)
end</pre>
<pre class="out">The following files do not exist: missing.csv</pre>
<pre class="ex" data-fn="mustBeFolder">mustBeFolder(pwd)
try
  mustBeFolder("no_such_folder")
catch e
  disp(e.message)
end</pre>
<pre class="out">The following folders do not exist: no_such_folder</pre>
<pre class="ex" data-fn="extractBefore">name = extractBefore("data_2024.csv", "_")
stem = extractBefore('report.pdf', 7)   % the 6 characters before position 7</pre>
<pre class="out">name = data
stem = report</pre>
<pre class="ex" data-fn="extractAfter">value = extractAfter("speed=42", "=")
units = extractAfter(["12 km" "7 m"], " ")</pre>
<pre class="out">value = 42
units = 1×2 string array

    "km"    "m"</pre>
<pre class="ex" data-fn="extractBetween">values = extractBetween("x=[1] y=[22] z=[333]", "[", "]")</pre>
<pre class="out">values = 3×1 string array

    "1"
    "22"
    "333"</pre>
<pre class="ex" data-fn="extractBetween">middle = extractBetween("abcdef", 2, 4)
withBrackets = extractBetween("x[10]", "[", "]", "Boundaries", "inclusive")</pre>
<pre class="out">middle = bcd
withBrackets = [10]</pre>
<pre class="ex" data-fn="eraseBetween">note = eraseBetween("Total (before tax): 120", "(", ")")
clean = eraseBetween("Total (before tax): 120", " (", ")", "Boundaries", "inclusive")
code = eraseBetween("AB-123-X", 3, 7)</pre>
<pre class="out">note = Total (): 120
clean = Total: 120
code = ABX</pre>
<pre class="ex" data-fn="replaceBetween">masked = replaceBetween("user=ann pass=secret;", "pass=", ";", "****")
fixed = replaceBetween(["v1.0" "v2.0"], 2, 2, ["3" "4"])</pre>
<pre class="out">masked = user=ann pass=****;
fixed = 1×2 string array

    "v3.0"    "v4.0"</pre>
<pre class="ex" data-fn="insertBefore">insertBefore("12345", 4, ",")
insertBefore("a+b", "+", " ")</pre>
<pre class="out">ans = 123,45
ans = a +b</pre>
<pre class="ex" data-fn="insertAfter">insertAfter("a,b,c", ",", " ")
insertAfter('file', 4, '.txt')</pre>
<pre class="out">ans = a, b, c
ans = file.txt</pre>
<pre class="ex" data-fn="splitlines">text = "first line" + newline + "second line";
lines = splitlines(text)</pre>
<pre class="out">lines = 2×1 string array

    "first line"
    "second line"</pre>
<pre class="ex" data-fn="newline">msg = ['Line one' newline 'Line two'];
disp(msg)
double(newline)</pre>
<pre class="out">Line one
Line two
ans = 10</pre>
<pre class="ex" data-fn="isStringScalar">isStringScalar("abc")
isStringScalar('abc')          % characters, not a string
isStringScalar(["a" "b"])      % a string array</pre>
<pre class="out">ans = 1
ans = 0
ans = 0</pre>
<pre class="ex" data-fn="convertStringsToChars">[a, b] = convertStringsToChars("north", ["x" "y"])</pre>
<pre class="out">a = north
b =
  1×2 cell array
    {'x'}    {'y'}</pre>
<pre class="ex" data-fn="convertCharsToStrings">s = convertCharsToStrings('north')
c = convertCharsToStrings({'x', 'y'})</pre>
<pre class="out">s = north
c = 1×2 string array

    "x"    "y"</pre>
<pre class="ex" data-fn="mustBeText">mustBeText({'red', 'green'})   % a cell array of text is text too
try
  mustBeText({1, 2})
catch e
  disp(e.message)
end</pre>
<pre class="out">Value must be text.</pre>
<pre class="ex" data-fn="mustBeTextScalar">mustBeTextScalar("one")
try
  mustBeTextScalar(["one" "two"])
catch e
  disp(e.message)
end</pre>
<pre class="out">Value must be a character vector or string scalar.</pre>
<pre class="ex" data-fn="mustBeNonzeroLengthText">mustBeNonzeroLengthText("label")
try
  mustBeNonzeroLengthText({'a', ''})
catch e
  disp(e.message)
end</pre>
<pre class="out">Value must be text with one or more characters.</pre>
<pre class="ex" data-fn="display">speed = 12.5;
display(speed)            % shows the name, as speed without a semicolon does
display(speed, "v")</pre>
<pre class="out">speed = 12.5000
v = 12.5000</pre>
<pre class="ex" data-fn="findobj">% Numera takes a classdef in a script; in MATLAB put it in Node.m
classdef Node &lt; handle
  properties (SetObservable)
    name = ""
    level = 0
  end
  events
    Ping
  end
end
n = [Node, Node, Node];
n(1).name = "pump"; n(2).name = "valve"; n(3).name = "tank";
n(2).level = 3; n(3).level = 3;
high = findobj(n, "level", 3);
[high.name]
tank = findobj(n, "level", 3, "name", "tank");
tank.name</pre>
<pre class="out">ans = 1×2 string array

    "valve"    "tank"

ans = tank</pre>
<pre class="ex" data-fn="findprop">% Numera takes a classdef in a script; in MATLAB put it in Node.m
classdef Node &lt; handle
  properties (SetObservable)
    name = ""
    level = 0
  end
  events
    Ping
  end
end
p = findprop(Node, "level");
p.Name
p.SetObservable
isempty(findprop(Node, "colour"))</pre>
<pre class="out">ans = level
ans = 1
ans = 1</pre>
<pre class="ex" data-fn="metaclass">% Numera takes a classdef in a script; in MATLAB put it in Shape.m
classdef (Sealed) Shape
  properties
    sides = 3
  end
end
m = ?Shape;              % the same as metaclass("Shape")
m.Name
m.Sealed                 % no class may derive from Shape</pre>
<pre class="out">ans = Shape
ans = 1</pre>
<pre class="ex" data-fn="addlistener">% Numera takes a classdef in a script; in MATLAB put it in Node.m
classdef Node &lt; handle
  properties (SetObservable)
    name = ""
    level = 0
  end
  events
    Ping
  end
end
n = [Node, Node];
n(1).name = "left"; n(2).name = "right";
lh = addlistener(n, "Ping", @(src, evt) fprintf("ping from %s\\n", src.name));
notify(n(2), "Ping")
lp = addlistener(n(1), {'name', 'level'}, 'PostSet', @(src, evt) fprintf("%s changed\\n", src.Name));
n(1).level = 4;</pre>
<pre class="out">ping from right
level changed</pre>
<pre class="ex" data-fn="dir">mkdir("data");
for k = 1:3
  fid = fopen(sprintf("data/run%d.csv", k), "w"); fprintf(fid, "%d\\n", 1:k); fclose(fid);
end
files = dir("data/*.csv");
{files.name}
[files.bytes]</pre>
<pre class="out">ans =
  1×3 cell array
    {'run1.csv'}    {'run2.csv'}    {'run3.csv'}
ans =

   2   4   6</pre>
<pre class="ex" data-fn="dir">mkdir("data");
for k = 1:3
  fid = fopen(sprintf("data/run%d.csv", k), "w"); fprintf(fid, "%d\\n", 1:k); fclose(fid);
end
mkdir("data/old"); copyfile("data/run1.csv", "data/old");
all = dir("data/**/*.csv");    % ** looks in every folder below
numel(all)</pre>
<pre class="out">ans = 4</pre>
<pre class="ex" data-fn="ls">mkdir("data");
for k = 1:3
  fid = fopen(sprintf("data/run%d.csv", k), "w"); fprintf(fid, "%d\\n", 1:k); fclose(fid);
end
ls data
names = ls("data/*.csv")</pre>
<pre class="out">run1.csv  run2.csv  run3.csv
names = run1.csv
run2.csv
run3.csv</pre>
<pre class="ex" data-fn="copyfile">mkdir("data");
for k = 1:3
  fid = fopen(sprintf("data/run%d.csv", k), "w"); fprintf(fid, "%d\\n", 1:k); fclose(fid);
end
copyfile("data/run1.csv", "first.csv");
copyfile("data", "backup");      % a folder with everything in it
isfile("backup/run3.csv")</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="movefile">mkdir("data");
for k = 1:3
  fid = fopen(sprintf("data/run%d.csv", k), "w"); fprintf(fid, "%d\\n", 1:k); fclose(fid);
end
movefile("data/run1.csv", "data/start.csv");   % rename
movefile("data/*.csv", "archive");               % move several into a folder
ls archive</pre>
<pre class="out">run2.csv   run3.csv   start.csv</pre>
<pre class="ex" data-fn="delete">mkdir("data");
for k = 1:3
  fid = fopen(sprintf("data/run%d.csv", k), "w"); fprintf(fid, "%d\\n", 1:k); fclose(fid);
end
delete("data/*.csv")
numel(dir("data/*.csv"))
delete data/none.csv</pre>
<pre class="out">ans = 0
Warning: File 'data/none.csv' not found.</pre>
<pre class="ex" data-fn="type">lines = ["function greet(name)", "  disp(""Hello, "" + name)", "end"];
fid = fopen("greet.m", "w"); fprintf(fid, "%s\\n", lines); fclose(fid);
type greet
greet("Ada")</pre>
<pre class="out">
function greet(name)
  disp("Hello, " + name)
end

Hello, Ada</pre>
<pre class="ex" data-fn="tempname">f = tempname;
startsWith(f, tempdir)
isfile(f)                 % only a name: nothing is made</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="what">mkdir("data");
for k = 1:3
  fid = fopen(sprintf("data/run%d.csv", k), "w"); fprintf(fid, "%d\\n", 1:k); fclose(fid);
end
fid = fopen("data/plot_runs.m", "w"); fclose(fid);
w = what("data");
w.m</pre>
<pre class="out">ans =
  1×1 cell array
    {'plot_runs.m'}</pre>
<pre class="ex" data-fn="fileattrib">fid = fopen("notes.txt", "w"); fclose(fid);
[ok, a] = fileattrib("notes.txt");
a.UserWrite
fileattrib("notes.txt", "-w");     % read-only
[~, a] = fileattrib("notes.txt");
a.UserWrite</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="missing">names = ["Ann" "Bob"];
names(4) = "Dee"           % the gap is &lt;missing&gt;
ismissing(names)
names(2) = missing</pre>
<pre class="out">names = 1×4 string array

    "Ann"    "Bob"    &lt;missing&gt;    "Dee"

ans =

   0   0   1   0

names = 1×4 string array

    "Ann"    &lt;missing&gt;    &lt;missing&gt;    "Dee"</pre>
<pre class="ex" data-fn="ismissing">s = ["red" string(missing) "blue"];
ismissing(s)</pre>
<pre class="out">ans =

   0   1   0</pre>
<pre class="ex" data-fn="inputname">lines = ["function describe(x)", "  disp(inputname(1) + "" has "" + numel(x) + "" elements"")", "end"];
fid = fopen("describe.m", "w"); fprintf(fid, "%s\\n", lines); fclose(fid);
speeds = [3 5 8];
describe(speeds)</pre>
<pre class="out">speeds has 3 elements</pre>
<pre class="ex" data-fn="mfilename">fid = fopen("whoami.m", "w"); fprintf(fid, "disp(""running "" + mfilename)\\n"); fclose(fid);
whoami</pre>
<pre class="out">running whoami</pre>
<pre class="ex" data-fn="evalc">out = evalc("disp(magic(3))");
lines = splitlines(string(strtrim(out)))</pre>
<pre class="out">lines = 3×1 string array

    "8   1   6"
    "   3   5   7"
    "   4   9   2"</pre>
<pre class="ex" data-fn="validatestring">method = validatestring("lin", ["linear" "cubic" "spline"])
try
  validatestring("quad", ["linear" "cubic" "spline"])
catch e
  disp(e.message)
end</pre>
<pre class="out">method = linear
validatestring: 'quad' does not match any of the valid values: 'linear', 'cubic', 'spline'</pre>
<pre class="ex" data-fn="count">count("banana", "an")
count(["a,b,c" "x"], ",")
count("Mississippi", "S", "IgnoreCase", true)</pre>
<pre class="out">ans = 2
ans =

   2   0

ans = 4</pre>
<pre class="ex" data-fn="reverse">reverse("stressed")
reverse({'abc', 'xy'})</pre>
<pre class="out">ans = desserts
ans =
  1×2 cell array
    {'cba'}    {'yx'}</pre>
<pre class="ex" data-fn="extractBefore">extractBefore(["k=v" "none"], "=")   % &lt;missing&gt; where there is no =</pre>
<pre class="out">ans = 1×2 string array

    "k"    &lt;missing&gt;</pre>
<pre class="ex" data-fn="findobj">% Numera takes a classdef in a script; in MATLAB put it in Part.m
classdef Part &lt; handle
  properties
    name = ""
    level = 0
  end
end
p = [Part, Part, Part];
p(1).name = "pump1"; p(2).name = "valve"; p(3).name = "pump2"; p(2).level = 5;
pumps = findobj(p, "-regexp", "name", "^pump");
[pumps.name]
findobj(p, "level", 5, "-or", "name", "pump2").name
quiet = findobj(p, "-not", "level", 5);
[quiet.name]</pre>
<pre class="out">ans = 1×2 string array

    "pump1"    "pump2"

ans = valve
ans = 1×2 string array

    "pump1"    "pump2"</pre>
<pre class="ex" data-fn="erase">erase("2026-12-31", "-")
erase({'a.txt', 'b.csv'}, [".txt" ".csv"])</pre>
<pre class="out">ans = 20261231
ans =
  1×2 cell array
    {'a'}    {'b'}</pre>
<pre class="ex" data-fn="deblank">name = deblank("pump   ");
"[" + name + "]"</pre>
<pre class="out">ans = [pump]</pre>
<pre class="ex" data-fn="strjust">strjust(['a  '; 'bb '], 'right')</pre>
<pre class="out">ans =

  a
 bb</pre>
<pre class="ex" data-fn="isstrprop">isstrprop('R2 d2', 'digit')
sum(isstrprop('Hello World', 'upper'))</pre>
<pre class="out">ans =

   0   1   0   0   1

ans = 2</pre>
<pre class="ex" data-fn="regexptranslate">files = {'a.m', 'b.txt', 'run.m'};
files(~cellfun(@isempty, regexp(files, ['^' regexptranslate('wildcard', '*.m') '\$'])))
regexptranslate('escape', '1+1=2?')</pre>
<pre class="out">ans =
  1×2 cell array
    {'a.m'}    {'run.m'}
ans = 1\\+1=2\\?</pre>
<pre class="ex" data-fn="isvarname">isvarname("speed_2"), isvarname("2speed")</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="matlab.lang.makeValidName">matlab.lang.makeValidName(["flow rate" "2nd" "end" "kg/s"])</pre>
<pre class="out">ans = 1×4 string array

    "flowRate"    "x2nd"    "xEnd"    "kg_s"</pre>
<pre class="ex" data-fn="matlab.lang.makeUniqueStrings">matlab.lang.makeUniqueStrings(["x" "y" "x" "x"])</pre>
<pre class="out">ans = 1×4 string array

    "x"    "y"    "x_1"    "x_2"</pre>
<pre class="ex" data-fn="dec2base">dec2base(255, 16)
dec2base([5 12], 3)</pre>
<pre class="out">ans = FF
ans =

012
110</pre>
<pre class="ex" data-fn="base2dec">base2dec("ff", 16)
base2dec(["101"; "111"], 2)</pre>
<pre class="out">ans = 255
ans =

   5
   7</pre>
<pre class="ex" data-fn="readlines">f = fullfile(tempdir, "notes.txt");
writelines(["first" "" "third"], f);
readlines(f)
readlines(f, "EmptyLineRule", "skip")</pre>
<pre class="out">ans = 3×1 string array

    "first"
    ""
    "third"

ans = 2×1 string array

    "first"
    "third"</pre>
<pre class="ex" data-fn="writelines">f = fullfile(tempdir, "log.txt");
writelines("started", f);
writelines(["step 1" "step 2"], f, "WriteMode", "append");
type(f)</pre>
<pre class="out">started
step 1
step 2</pre>
<pre class="ex" data-fn="MException">ME = MException("pump:speed", "speed %d is too high", 3200);
try
  throw(ME)
catch err
  disp(err.identifier)
  disp(err.message)
end</pre>
<pre class="out">pump:speed
speed 3200 is too high</pre>
<pre class="ex" data-fn="throw">try
  throw(MException("tool:empty", "no data"))
catch err
  err.identifier
end</pre>
<pre class="out">ans = tool:empty</pre>
<pre class="ex" data-fn="throwAsCaller">try
  throwAsCaller(MException("tool:arg", "bad argument"))
catch err
  err.message
end</pre>
<pre class="out">ans = bad argument</pre>
<pre class="ex" data-fn="getReport">try
  error("calc:zero", "division by zero")
catch err
  getReport(err)
end</pre>
<pre class="out">ans = division by zero</pre>
<pre class="ex" data-fn="lastwarn">warning("pump:hot", "temperature above %d C", 80);
[msg, id] = lastwarn</pre>
<pre class="out">Warning: temperature above 80 C
msg = temperature above 80 C
id = pump:hot</pre>
<pre class="ex" data-fn="builtin">builtin("max", [3 9 4])</pre>
<pre class="out">ans = 9</pre>
<pre class="ex" data-fn="nthargout">nthargout(2, @max, [3 9 4])          % where the maximum is
nthargout([1 2], @size, ones(2, 5))</pre>
<pre class="out">ans = 2
ans =
  1×2 cell array
    {2}    {5}</pre>
<pre class="ex" data-fn="getenv">setenv("PUMP_MODE", "test");
getenv("PUMP_MODE")</pre>
<pre class="out">ans = test</pre>
<pre class="ex" data-fn="setenv">setenv("RUN_ID", "42");
str2double(getenv("RUN_ID")) + 1</pre>
<pre class="out">ans = 43</pre>
<pre class="ex" data-fn="ispc">if ispc
  disp("Windows")
else
  disp("Linux or macOS")
end</pre>
<pre class="ex" data-fn="isunix">isunix</pre>
<pre class="ex" data-fn="ismac">ismac</pre>
<pre class="ex" data-fn="computer">computer</pre>
<pre class="ex" data-fn="version">version</pre>
<pre class="ex" data-fn="celldisp">parts = {'pump', [1 2 3]};
celldisp(parts)</pre>
<pre class="out">parts{1} = pump

parts{2} =

   1   2   3</pre>
<pre class="ex" data-fn="orderfields">s = struct("speed", 3, "area", 2, "flow", 1);
[t, p] = orderfields(s)</pre>
<pre class="out">t =
  struct with fields:
     area: 2
     flow: 1
    speed: 3
p =

   2
   3
   1</pre>
<pre class="ex" data-fn="validateattributes">n = 12;
validateattributes(n, {'numeric'}, {'positive', 'integer', '&lt;=', 100})
try
  validateattributes(-1, {'numeric'}, {'positive'}, 'setSpeed', 'speed')
catch err
  disp(err.message)
end</pre>
<pre class="out">Error using setSpeed
Expected speed to be positive.</pre>
<pre class="ex" data-fn="isequaln">isequal([1 NaN], [1 NaN])
isequaln([1 NaN], [1 NaN])</pre>
<pre class="out">ans = 0
ans = 1</pre>
<pre class="ex" data-fn="colon">colon(1, 4)
colon(10, -3, 1)</pre>
<pre class="out">ans =

   1   2   3   4

ans =

   10    7    4    1</pre>
<pre class="ex" data-fn="now">d = now;
d &gt; 739000              % days since year 0: 739252 is 1 January 2024</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="date">length(date)          % dd-mmm-yyyy, e.g. 31-Dec-2026</pre>
<pre class="out">ans = 11</pre>
<pre class="ex" data-fn="clock">t0 = clock;
numel(t0)             % year month day hour minute seconds</pre>
<pre class="out">ans = 6</pre>
<pre class="ex" data-fn="etime">etime([2026 12 31 10 0 30], [2026 12 31 9 58 0])</pre>
<pre class="out">ans = 150</pre>
<pre class="ex" data-fn="dictionary">d = dictionary(["pump" "valve"], [3 5]);
d("fan") = 2;
d
d("valve")</pre>
<pre class="out">d =

  dictionary (string ⟼ double) with 3 entries:

    "pump" ⟼ 3
    "valve" ⟼ 5
    "fan" ⟼ 2

ans = 5</pre>
<pre class="ex" data-fn="configureDictionary">d = configureDictionary("string", "cell");
d("limits") = {[0 10]};
d("name") = {"pump"};
d("name")</pre>
<pre class="out">ans =
  1×1 cell array
    {"pump"}</pre>
<pre class="ex" data-fn="numEntries">numEntries(dictionary(["a" "b" "c"], 1:3))</pre>
<pre class="out">ans = 3</pre>
<pre class="ex" data-fn="isConfigured">isConfigured(dictionary), isConfigured(dictionary("a", 1))</pre>
<pre class="out">ans = 0
ans = 1</pre>
<pre class="ex" data-fn="types">[kt, vt] = types(dictionary([1 2], ["one" "two"]))</pre>
<pre class="out">kt = double
vt = string</pre>
<pre class="ex" data-fn="entries">entries(dictionary(["x" "y"], [10 20]))</pre>
<pre class="out">ans = 2×2 table

    Key    Value
    ───    ─────
    x         10
    y         20</pre>
<pre class="ex" data-fn="insert">d = dictionary("a", 1);
d = insert(d, ["b" "c"], [2 3]);
keys(d)</pre>
<pre class="out">ans = 3×1 string array

    "a"
    "b"
    "c"</pre>
<pre class="ex" data-fn="lookup">d = dictionary(["a" "b"], [1 2]);
lookup(d, ["a" "z"], "FallbackValue", 0)</pre>
<pre class="out">ans =

   1   0</pre>
<pre class="ex" data-fn="onCleanup">function useFile()
  c = onCleanup(@() disp("cleaned up"));
  disp("working")
end
useFile()</pre>
<pre class="out">working
cleaned up</pre>
<pre class="ex" data-fn="addCause">outer = MException("app:load", "could not load the settings");
try
  error("io:missing", "file not found")
catch inner
  outer = addCause(outer, inner);
end
disp(getReport(outer))</pre>
<pre class="out">could not load the settings

Caused by:
    file not found</pre>
<pre class="ex" data-fn="fread">f = fullfile(tempdir, "values.bin");
fid = fopen(f, "w"); fwrite(fid, [1 -2 300], "int16"); fclose(fid);
fid = fopen(f); x = fread(fid, Inf, "int16")'
fclose(fid);</pre>
<pre class="out">x =

     1    -2   300</pre>
<pre class="ex" data-fn="fwrite">f = fullfile(tempdir, "bytes.bin");
fid = fopen(f, "w");
n = fwrite(fid, [72 105], "uint8")
fclose(fid);
fileread(f)</pre>
<pre class="out">n = 2
ans = Hi</pre>
<pre class="ex" data-fn="fscanf">f = fullfile(tempdir, "table.txt");
fid = fopen(f, "w"); fprintf(fid, "1 2 3\\n4 5 6\\n"); fclose(fid);
fid = fopen(f); A = fscanf(fid, "%d", [3 Inf])'
fclose(fid);</pre>
<pre class="out">A =

   1   2   3
   4   5   6</pre>
<pre class="ex" data-fn="typecast">typecast(single(1), "uint32")
typecast(uint32(1065353216), "single")</pre>
<pre class="out">ans = 1065353216
ans = 1</pre>
<pre class="ex" data-fn="extract">extract("order 12 of 345 units", digitsPattern)</pre>
<pre class="out">ans = 2×1 string array

    "12"
    "345"</pre>
<pre class="ex" data-fn="pattern">p = pattern("id") + digitsPattern(3);
extract("id123, id45, id678", p)</pre>
<pre class="out">ans = 2×1 string array

    "id123"
    "id678"</pre>
<pre class="ex" data-fn="digitsPattern">extract("call 555-1234", digitsPattern(3) + "-" + digitsPattern(4))</pre>
<pre class="out">ans = 555-1234</pre>
<pre class="ex" data-fn="lettersPattern">extract("x12 abc 7y", lettersPattern)</pre>
<pre class="out">ans = 3×1 string array

    "x"
    "abc"
    "y"</pre>
<pre class="ex" data-fn="alphanumericsPattern">extract("a1 b2, c3!", alphanumericsPattern)</pre>
<pre class="out">ans = 3×1 string array

    "a1"
    "b2"
    "c3"</pre>
<pre class="ex" data-fn="whitespacePattern">split("one  two	three", whitespacePattern)</pre>
<pre class="out">ans = 3×1 string array

    "one"
    "two"
    "three"</pre>
<pre class="ex" data-fn="wildcardPattern">extract("name: Ann; name: Bo;", "name: " + wildcardPattern + ";")</pre>
<pre class="out">ans = 2×1 string array

    "name: Ann;"
    "name: Bo;"</pre>
<pre class="ex" data-fn="characterListPattern">extract("2026-12-31", characterListPattern("0", "4"))</pre>
<pre class="out">ans = 7×1 string array

    "2"
    "0"
    "2"
    "1"
    "2"
    "3"
    "1"</pre>
<pre class="ex" data-fn="optionalPattern">matches(["color" "colour" "colr"], "colo" + optionalPattern("u") + "r")</pre>
<pre class="out">ans =

   1   1   0</pre>
<pre class="ex" data-fn="asManyOfPattern">extract("aaab ab b", asManyOfPattern("a", 1) + "b")</pre>
<pre class="out">ans = 2×1 string array

    "aaab"
    "ab"</pre>
<pre class="ex" data-fn="asFewOfPattern">extract("&lt;i&gt;x&lt;/i&gt;&lt;i&gt;y&lt;/i&gt;", "&lt;i&gt;" + asFewOfPattern(wildcardPattern(1)) + "&lt;/i&gt;")</pre>
<pre class="out">ans = 2×1 string array

    "&lt;i&gt;x&lt;/i&gt;"
    "&lt;i&gt;y&lt;/i&gt;"</pre>
<pre class="ex" data-fn="textBoundary">extract("start middle end", textBoundary("start") + lettersPattern)</pre>
<pre class="out">ans = start</pre>
<pre class="ex" data-fn="lineBoundary">extract("a=1" + newline + "b=2", lineBoundary("start") + lettersPattern)</pre>
<pre class="out">ans = 2×1 string array

    "a"
    "b"</pre>
<pre class="ex" data-fn="letterBoundary">count("cat concat cats", letterBoundary("start") + "cat")</pre>
<pre class="out">ans = 2</pre>
<pre class="ex" data-fn="lookAheadBoundary">extract("30 EUR, 4 USD", digitsPattern + lookAheadBoundary(" EUR"))</pre>
<pre class="out">ans = 30</pre>
<pre class="ex" data-fn="lookBehindBoundary">extract("price: \$42", lookBehindBoundary("\$") + digitsPattern)</pre>
<pre class="out">ans = 42</pre>
<pre class="ex" data-fn="regexpPattern">extract("x=1, y=22", regexpPattern("[a-z]=\\d+"))</pre>
<pre class="out">ans = 2×1 string array

    "x=1"
    "y=22"</pre>
<pre class="ex" data-fn="caseInsensitivePattern">contains(["HELLO" "world"], caseInsensitivePattern("hello"))</pre>
<pre class="out">ans =

   1   0</pre>
<pre class="ex" data-fn="caseSensitivePattern">contains(["Hello" "hello"], caseSensitivePattern("hello"))</pre>
<pre class="out">ans =

   0   1</pre>
`);
