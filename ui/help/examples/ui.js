// Function examples for the help's function pages: structs & cells, workspaces & evaluation, maps & argument parsing, type checks & validators, and functions in no group (Other).
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<pre class="ex" data-fn="struct">p = struct("name", "pump", "power", 1.5, "on", true)</pre>
<pre class="out">p =
  struct with fields:
     name: "pump"
    power: 1.5000
       on: 1</pre>
<pre class="ex" data-fn="struct">% a cell value makes a struct array, one element per cell
s = struct("x", {1, 2, 3});
size(s)
s(2).x</pre>
<pre class="out">ans =

   1   3

ans = 2</pre>
<pre class="ex" data-fn="fieldnames">p = struct("name", "pump", "power", 1.5);
fieldnames(p)</pre>
<pre class="out">ans =
  2×1 cell array
    {'name'}
    {'power'}</pre>
<pre class="ex" data-fn="isfield">p = struct("name", "pump", "power", 1.5);
isfield(p, "power")
isfield(p, {"name", "speed"})</pre>
<pre class="out">ans = 1
ans =

   1   0</pre>
<pre class="ex" data-fn="rmfield">p = struct("name", "pump", "power", 1.5, "note", "old");
p = rmfield(p, "note")</pre>
<pre class="out">p =
  struct with fields:
     name: "pump"
    power: 1.5000</pre>
<pre class="ex" data-fn="getfield">p = struct("name", "pump", "power", 1.5);
f = "power";
getfield(p, f)          % the same as p.(f)</pre>
<pre class="out">ans = 1.5000</pre>
<pre class="ex" data-fn="setfield">p = struct("name", "pump");
p = setfield(p, "power", 2.2)</pre>
<pre class="out">p =
  struct with fields:
     name: "pump"
    power: 2.2000</pre>
<pre class="ex" data-fn="isstruct">isstruct(struct("a", 1))
isstruct({1, 2})</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="struct2cell">p = struct("name", "pump", "power", 1.5);
struct2cell(p)</pre>
<pre class="out">ans =
  2×1 cell array
    {"pump"}
    {1.5000}</pre>
<pre class="ex" data-fn="cell">c = cell(2, 3);        % 2×3, every cell empty
c{1, 2} = "text";
c{2, 3} = magic(3);
size(c)</pre>
<pre class="out">ans =

   2   3</pre>
<pre class="ex" data-fn="iscell">iscell({1, "a"})
iscell([1 2])</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="iscellstr">iscellstr({'red', 'green'})
iscellstr({'red', 3})</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="cellfun">words = {'sun', 'moon', 'stars'};
n = cellfun(@numel, words)
up = cellfun(@upper, words, "UniformOutput", false)</pre>
<pre class="out">n =

   3   4   5

up =
  1×3 cell array
    {'SUN'}    {'MOON'}    {'STARS'}</pre>
<pre class="ex" data-fn="arrayfun">sq = arrayfun(@(k) k^2 + 1, 1:5)
parts = arrayfun(@(k) 1:k, 1:3, "UniformOutput", false)</pre>
<pre class="out">sq =

    2    5   10   17   26

parts =
  1×3 cell array
    {1}    {[1 2]}    {[1 2 3]}</pre>
<pre class="ex" data-fn="num2cell">c = num2cell([10 20 30])</pre>
<pre class="out">c =
  1×3 cell array
    {10}    {20}    {30}</pre>
<pre class="ex" data-fn="cell2mat">c = {[1 2], [3]; [4 5], [6]};
cell2mat(c)</pre>
<pre class="out">ans =

   1   2   3
   4   5   6</pre>
<pre class="ex" data-fn="deal">[a, b] = deal(0)          % the same value to both
[lo, hi] = deal(-1, 1)</pre>
<pre class="out">a = 0
b = 0
lo = -1
hi = 1</pre>
<pre class="ex" data-fn="global">% a function sees a global variable once it declares it too
d = tempdir;
f = fopen(fullfile(d, "add_one.m"), "w");
fprintf(f, "function add_one()\\n  global counter\\n  counter = counter + 1;\\nend\\n");
fclose(f); addpath(d);
global counter
counter = 5;
add_one(); add_one();
counter</pre>
<pre class="out">counter = 7</pre>
<pre class="ex" data-fn="persistent">% in a function file, a persistent variable keeps its value between calls:
%   function n = tick()
%     persistent count
%     if isempty(count), count = 0; end
%     count = count + 1; n = count;
%   end
d = tempdir;
f = fopen(fullfile(d, "tick.m"), "w");
fprintf(f, "function n = tick()\\n  persistent count\\n  if isempty(count), count = 0; end\\n  count = count + 1; n = count;\\nend\\n");
fclose(f); addpath(d);
tick(); tick();
tick()</pre>
<pre class="out">ans = 3</pre>
<pre class="ex" data-fn="eval">for k = 1:3
  eval(sprintf("x%d = %d;", k, k^2));
end
x3
eval("y = undefined_name + 1", "disp('could not evaluate it')")</pre>
<pre class="out">x3 = 9
could not evaluate it</pre>
<pre class="ex" data-fn="evalin">a = 7;
evalin("base", "a * 2")</pre>
<pre class="out">ans = 14</pre>
<pre class="ex" data-fn="assignin">assignin("base", "result", 42);
result</pre>
<pre class="out">result = 42</pre>
<pre class="ex" data-fn="narginchk">d = tempdir;
f = fopen(fullfile(d, "area.m"), "w");
fprintf(f, "function a = area(w, h)\\n  narginchk(1, 2);\\n  if nargin &lt; 2, h = w; end\\n  a = w * h;\\nend\\n");
fclose(f); addpath(d);
area(3)
area(3, 4)
try, area(), catch e, disp(e.message), end</pre>
<pre class="out">ans = 9
ans = 12
Not enough input arguments.</pre>
<pre class="ex" data-fn="nargoutchk">d = tempdir;
f = fopen(fullfile(d, "minmax.m"), "w");
fprintf(f, "function [lo, hi] = minmax(v)\\n  nargoutchk(0, 2);\\n  lo = min(v); hi = max(v);\\nend\\n");
fclose(f); addpath(d);
[lo, hi] = minmax([4 1 9])</pre>
<pre class="out">lo = 1
hi = 9</pre>
<pre class="ex" data-fn="nargin">d = tempdir;
f = fopen(fullfile(d, "greet.m"), "w");
fprintf(f, "function greet(name, greeting)\\n  if nargin &lt; 2, greeting = \\"Hello\\"; end\\n  disp(greeting + \\", \\" + name + \\"!\\");\\nend\\n");
fclose(f); addpath(d);
greet("Ada")
greet("Ada", "Good morning")
nargin("greet")          % how many inputs it declares</pre>
<pre class="out">Hello, Ada!
Good morning, Ada!
ans = 2</pre>
<pre class="ex" data-fn="nargout">d = tempdir;
f = fopen(fullfile(d, "stats.m"), "w");
fprintf(f, "function [m, s] = stats(v)\\n  m = mean(v);\\n  if nargout &gt; 1, s = std(v); end   %% only when asked for\\nend\\n");
fclose(f); addpath(d);
m = stats([2 4 6])
[m, s] = stats([2 4 6])</pre>
<pre class="out">m = 4
m = 4
s = 2</pre>
<pre class="ex" data-fn="containers.Map">prices = containers.Map();
prices("apple") = 0.5;
prices("pear") = 0.8;
prices("pear")
prices.Count</pre>
<pre class="out">ans = 0.8000
ans = 2</pre>
<pre class="ex" data-fn="containers.Map">% keys and values given together; numbers as keys too
m = containers.Map({'Mon', 'Tue', 'Wed'}, [8 6 7]);
m('Tue')
ids = containers.Map("KeyType", "double", "ValueType", "any");
ids(42) = "answer";
ids(42)</pre>
<pre class="out">ans = 6
ans = answer</pre>
<pre class="ex" data-fn="keys">m = containers.Map({'b', 'a', 'c'}, [2 1 3]);
keys(m)                  % sorted</pre>
<pre class="out">ans =
  1×3 cell array
    {'a'}    {'b'}    {'c'}</pre>
<pre class="ex" data-fn="values">m = containers.Map({'b', 'a', 'c'}, [2 1 3]);
values(m)
values(m, {'c', 'a'})</pre>
<pre class="out">ans =
  1×3 cell array
    {1}    {2}    {3}
ans =
  1×2 cell array
    {3}    {1}</pre>
<pre class="ex" data-fn="isKey">m = containers.Map({'red', 'green'}, [1 2]);
isKey(m, "red")
isKey(m, {'green', 'blue'})</pre>
<pre class="out">ans = 1
ans =

   1   0</pre>
<pre class="ex" data-fn="remove">m = containers.Map({'red', 'green', 'blue'}, [1 2 3]);
remove(m, "green");
keys(m)</pre>
<pre class="out">ans =
  1×2 cell array
    {'blue'}    {'red'}</pre>
<pre class="ex" data-fn="inputParser">p = inputParser;
addRequired(p, "width", @isnumeric);
addOptional(p, "height", 1);
addParameter(p, "Color", "blue", @(s) ischar(s) || isstring(s));
parse(p, 4, 2, "Color", "red");
p.Results</pre>
<pre class="out">ans =
  struct with fields:
     Color: "red"
    height: 2
     width: 4</pre>
<pre class="ex" data-fn="addRequired">p = inputParser;
addRequired(p, "n", @(x) isnumeric(x) &amp;&amp; x &gt; 0);
parse(p, 3);
p.Results.n
try, parse(p, -1), catch e, disp(e.message), end</pre>
<pre class="out">ans = 3
The value of 'n' is invalid. It must satisfy the function: @(x) &lt;anonymous&gt;.</pre>
<pre class="ex" data-fn="addOptional">p = inputParser;
addRequired(p, "x");
addOptional(p, "scale", 1);     % may be left out
parse(p, 10);
p.Results.scale
parse(p, 10, 5);
p.Results.scale</pre>
<pre class="out">ans = 1
ans = 5</pre>
<pre class="ex" data-fn="addParameter">p = inputParser;
addParameter(p, "Tolerance", 1e-6);
addParameter(p, "Display", "off");
parse(p, "Display", "iter");
p.Results</pre>
<pre class="out">ans =
  struct with fields:
      Display: "iter"
    Tolerance: 1.0000e-6</pre>
<pre class="ex" data-fn="addParamValue">% the older name of addParameter
p = inputParser;
addParamValue(p, "Order", 2);
parse(p, "Order", 4);
p.Results.Order</pre>
<pre class="out">ans = 4</pre>
<pre class="ex" data-fn="parse">p = inputParser;
addRequired(p, "data");
addParameter(p, "Normalize", false);
parse(p, [3 4], "Normalize", true);
p.Results
p.UsingDefaults</pre>
<pre class="out">ans =
  struct with fields:
         data: [3 4]
    Normalize: 1
ans = {}(1×0)</pre>
<pre class="ex" data-fn="isnumeric">isnumeric(3.5)
isnumeric(int8(3))
isnumeric("3")
isnumeric(true)</pre>
<pre class="out">ans = 1
ans = 1
ans = 0
ans = 0</pre>
<pre class="ex" data-fn="islogical">islogical(true)
islogical([1 0] &gt; 0)
islogical(1)</pre>
<pre class="out">ans = 1
ans = 1
ans = 0</pre>
<pre class="ex" data-fn="isfloat">isfloat(pi)
isfloat(single(1))
isfloat(int16(1))</pre>
<pre class="out">ans = 1
ans = 1
ans = 0</pre>
<pre class="ex" data-fn="isinteger">isinteger(int32(5))
isinteger(5)            % a double, even though its value is whole</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="isscalar">isscalar(7)
isscalar([1 2])</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="isvector">isvector([1 2 3])
isvector([1; 2])
isvector(ones(2))</pre>
<pre class="out">ans = 1
ans = 1
ans = 0</pre>
<pre class="ex" data-fn="isrow">isrow([1 2 3])
isrow([1; 2; 3])</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="iscolumn">iscolumn([1; 2; 3])
iscolumn([1 2 3])</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="ismatrix">ismatrix(ones(2, 3))
ismatrix(ones(2, 2, 2))</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="isobject">d = tempdir;
f = fopen(fullfile(d, "Counter.m"), "w");
fprintf(f, "classdef Counter &lt; handle\\n  properties\\n    n = 0\\n  end\\n  events\\n    Changed\\n  end\\n");
fprintf(f, "  methods\\n    function bump(obj)\\n      obj.n = obj.n + 1;\\n      notify(obj, \\"Changed\\");\\n    end\\n  end\\nend\\n");
fclose(f); addpath(d);
c = Counter();
isobject(c)
isobject(struct("n", 0))</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="isa">isa(int8(3), "int8")
isa(int8(3), "integer")
isa(3, "numeric")
isa(single(1), "float")</pre>
<pre class="out">ans = 1
ans = 1
ans = 1
ans = 1</pre>
<pre class="ex" data-fn="mustBeNumeric">mustBeNumeric([1 2 3])        % passes: nothing happens
try, mustBeNumeric("abc"), catch e, disp(e.message), end</pre>
<pre class="out">Value must be numeric.</pre>
<pre class="ex" data-fn="mustBeNumericOrLogical">mustBeNumericOrLogical([true false])
try, mustBeNumericOrLogical({1}), catch e, disp(e.message), end</pre>
<pre class="out">Value must be numeric or logical.</pre>
<pre class="ex" data-fn="mustBePositive">mustBePositive([0.5 2])
try, mustBePositive([1 0 3]), catch e, disp(e.message), end</pre>
<pre class="out">Value must be positive.</pre>
<pre class="ex" data-fn="mustBeNonnegative">mustBeNonnegative([0 1 2])
try, mustBeNonnegative(-1), catch e, disp(e.message), end</pre>
<pre class="out">Value must be nonnegative.</pre>
<pre class="ex" data-fn="mustBeInteger">mustBeInteger([1 2 3])
try, mustBeInteger(2.5), catch e, disp(e.message), end</pre>
<pre class="out">Value must be integer.</pre>
<pre class="ex" data-fn="mustBeFinite">mustBeFinite([1 2 3])
try, mustBeFinite([1 Inf]), catch e, disp(e.message), end</pre>
<pre class="out">Value must be finite.</pre>
<pre class="ex" data-fn="mustBeNonempty">mustBeNonempty(0)
try, mustBeNonempty([]), catch e, disp(e.message), end</pre>
<pre class="out">Value must not be empty.</pre>
<pre class="ex" data-fn="mustBeText">mustBeText("label")
try, mustBeText(5), catch e, disp(e.message), end</pre>
<pre class="out">Value must be text.</pre>
<pre class="ex" data-fn="mustBeMember">mustBeMember("red", {'red', 'green', 'blue'})
try, mustBeMember(4, [1 2 3]), catch e, disp(e.message), end</pre>
<pre class="out">Value must be a member of the allowed values.</pre>
<pre class="ex" data-fn="acosh">acosh([1 2 10])</pre>
<pre class="out">ans =

        0   1.3170   2.9932</pre>
<pre class="ex" data-fn="asinh">asinh([0 1 -1])</pre>
<pre class="out">ans =

         0    0.8814   -0.8814</pre>
<pre class="ex" data-fn="atanh">atanh([0 0.5 -0.5])</pre>
<pre class="out">ans =

         0    0.5493   -0.5493</pre>
<pre class="ex" data-fn="cosd">cosd([0 60 90 180])      % degrees: exactly 0 at 90</pre>
<pre class="out">ans =

        1   0.5000        0       -1</pre>
<pre class="ex" data-fn="sind">sind([0 30 90 180])</pre>
<pre class="out">ans =

        0   0.5000        1        0</pre>
<pre class="ex" data-fn="tand">tand([0 45 135])</pre>
<pre class="out">ans =

    0    1   -1</pre>
<pre class="ex" data-fn="expm1">% exp(x) - 1 without losing digits for small x
expm1(1e-10)
exp(1e-10) - 1</pre>
<pre class="out">ans = 1.0000e-10
ans = 1.0000e-10</pre>
<pre class="ex" data-fn="log1p">log1p(1e-12)            % log(1 + x), accurate for small x
log(1 + 1e-12)</pre>
<pre class="out">ans = 1.0000e-12
ans = 1.0001e-12</pre>
<pre class="ex" data-fn="nthroot">nthroot(-27, 3)          % the real root
nthroot([16 81], 4)</pre>
<pre class="out">ans = -3
ans =

   2   3</pre>
<pre class="ex" data-fn="gcd">gcd(48, 18)
gcd([12 15 20], 6)</pre>
<pre class="out">ans = 6
ans =

   6   3   2</pre>
<pre class="ex" data-fn="lcm">lcm(4, 6)
lcm([3 4 5], 10)</pre>
<pre class="out">ans = 12
ans =

   30   20   10</pre>
<pre class="ex" data-fn="isprime">isprime(1:10)</pre>
<pre class="out">ans =

   0   1   1   0   1   0   1   0   0   0</pre>
<pre class="ex" data-fn="primes">primes(30)</pre>
<pre class="out">ans =

    2    3    5    7   11   13   17   19   23   29</pre>
<pre class="ex" data-fn="cumprod">cumprod([1 2 3 4])
cumprod([1 2; 3 4])       % down each column</pre>
<pre class="out">ans =

    1    2    6   24

ans =

   1   2
   3   8</pre>
<pre class="ex" data-fn="flintmax">flintmax              % the largest double below which every integer is exact
flintmax + 1 == flintmax</pre>
<pre class="out">ans = 9.0072e15
ans = 1</pre>
<pre class="ex" data-fn="realmax">realmax
realmax * 2</pre>
<pre class="out">ans = 1.7977e308
ans = Inf</pre>
<pre class="ex" data-fn="realmin">realmin               % the smallest normal double</pre>
<pre class="out">ans = 2.2251e-308</pre>
<pre class="ex" data-fn="intmax">intmax("int8")
intmax("uint16")
intmax                % int32</pre>
<pre class="out">ans = 127
ans = 65535
ans = 2147483647</pre>
<pre class="ex" data-fn="intmin">intmin("int8")
intmin("int32")</pre>
<pre class="out">ans = -128
ans = -2147483648</pre>
<pre class="ex" data-fn="idivide">idivide(int32(7), int32(2))               % rounds toward zero
idivide(int32(7), int32(2), "floor")
idivide(int32(-7), int32(2), "round")</pre>
<pre class="out">ans = 3
ans = 3
ans = -4</pre>
<pre class="ex" data-fn="isfinite">isfinite([1 Inf -Inf NaN])</pre>
<pre class="out">ans =

   1   0   0   0</pre>
<pre class="ex" data-fn="isinf">isinf([1 Inf -Inf NaN])</pre>
<pre class="out">ans =

   0   1   1   0</pre>
<pre class="ex" data-fn="plus">plus(2, 3)                 % the same as 2 + 3
plus([1 2], 10)</pre>
<pre class="out">ans = 5
ans =

   11   12</pre>
<pre class="ex" data-fn="minus">minus(10, [1 2 3])</pre>
<pre class="out">ans =

   9   8   7</pre>
<pre class="ex" data-fn="times">times([1 2 3], [4 5 6])   % element by element, .*</pre>
<pre class="out">ans =

    4   10   18</pre>
<pre class="ex" data-fn="mtimes">A = [1 2; 3 4];
mtimes(A, [1; 1])          % matrix product, A * b</pre>
<pre class="out">ans =

   3
   7</pre>
<pre class="ex" data-fn="rdivide">rdivide([6 8], [3 2])      % ./</pre>
<pre class="out">ans =

   2   4</pre>
<pre class="ex" data-fn="ldivide">ldivide([3 2], [6 8])      % .\\ : the second divided by the first</pre>
<pre class="out">ans =

   2   4</pre>
<pre class="ex" data-fn="mrdivide">A = [2 0; 0 4];
mrdivide([2 8], A)         % solves x * A = b, b / A</pre>
<pre class="out">ans =

   1   2</pre>
<pre class="ex" data-fn="mldivide">A = [2 1; 1 3];
b = [3; 5];
x = mldivide(A, b)         % solves A * x = b, A \\ b</pre>
<pre class="out">x =

   0.8000
   1.4000</pre>
<pre class="ex" data-fn="power">power([1 2 3], 2)          % .^</pre>
<pre class="out">ans =

   1   4   9</pre>
<pre class="ex" data-fn="mpower">A = [1 1; 0 1];
mpower(A, 3)               % A^3</pre>
<pre class="out">ans =

   1   3
   0   1</pre>
<pre class="ex" data-fn="uminus">uminus([1 -2 3])</pre>
<pre class="out">ans =

   -1    2   -3</pre>
<pre class="ex" data-fn="uplus">uplus(-4)</pre>
<pre class="out">ans = -4</pre>
<pre class="ex" data-fn="eq">eq([1 2 3], 2)             % ==
eq("abc", "abc")</pre>
<pre class="out">ans =

   0   1   0

ans = 1</pre>
<pre class="ex" data-fn="ne">ne([1 2 3], 2)             % ~=</pre>
<pre class="out">ans =

   1   0   1</pre>
<pre class="ex" data-fn="lt">lt([1 2 3], 2)             % &lt;</pre>
<pre class="out">ans =

   1   0   0</pre>
<pre class="ex" data-fn="le">le([1 2 3], 2)             % &lt;=</pre>
<pre class="out">ans =

   1   1   0</pre>
<pre class="ex" data-fn="gt">gt([1 2 3], 2)             % &gt;</pre>
<pre class="out">ans =

   0   0   1</pre>
<pre class="ex" data-fn="ge">ge([1 2 3], 2)             % &gt;=</pre>
<pre class="out">ans =

   0   1   1</pre>
<pre class="ex" data-fn="and">and([1 1 0], [1 0 0])      % &amp;</pre>
<pre class="out">ans =

   1   0   0</pre>
<pre class="ex" data-fn="or">or([1 1 0], [1 0 0])       % |</pre>
<pre class="out">ans =

   1   1   0</pre>
<pre class="ex" data-fn="not">not([1 0 2])               % ~</pre>
<pre class="out">ans =

   0   1   0</pre>
<pre class="ex" data-fn="ctranspose">z = [1+2i, 3-1i];
ctranspose(z)              % z', conjugated</pre>
<pre class="out">ans =

   1 - 2i
   3 + 1i</pre>
<pre class="ex" data-fn="vertcat">vertcat([1 2], [3 4], [5 6])</pre>
<pre class="out">ans =

   1   2
   3   4
   5   6</pre>
<pre class="ex" data-fn="cat">cat(1, [1 2], [3 4])      % stack rows
cat(2, [1 2], [3 4])      % side by side
size(cat(3, ones(2), zeros(2)))</pre>
<pre class="out">ans =

   1   2
   3   4

ans =

   1   2   3   4

ans =

   2   2   2</pre>
<pre class="ex" data-fn="bitand">bitand(12, 10)             % 1100 &amp; 1010 = 1000</pre>
<pre class="out">ans = 8</pre>
<pre class="ex" data-fn="bitor">bitor(12, 10)</pre>
<pre class="out">ans = 14</pre>
<pre class="ex" data-fn="bitxor">bitxor(12, 10)</pre>
<pre class="out">ans = 6</pre>
<pre class="ex" data-fn="bitshift">bitshift(1, 4)             % 1 shifted left 4 places
bitshift(256, -2)          % right</pre>
<pre class="out">ans = 16
ans = 64</pre>
<pre class="ex" data-fn="dec2bin">dec2bin(10)
dec2bin(5, 8)              % at least 8 digits</pre>
<pre class="out">ans = 1010
ans = 00000101</pre>
<pre class="ex" data-fn="bin2dec">bin2dec("1010")</pre>
<pre class="out">ans = 10</pre>
<pre class="ex" data-fn="dec2hex">dec2hex(255)
dec2hex(4096)</pre>
<pre class="out">ans = FF
ans = 1000</pre>
<pre class="ex" data-fn="hex2dec">hex2dec("FF")
hex2dec({'10', '1A'})</pre>
<pre class="out">ans = 255
ans =

   16
   26</pre>
<pre class="ex" data-fn="int2str">int2str(3.7)
int2str([1.2 2.5 -0.5])</pre>
<pre class="out">ans = 4
ans = 1  3  -1</pre>
<pre class="ex" data-fn="sscanf">sscanf("3 4 5", "%d")'
sscanf("x=1.5", "x=%f")</pre>
<pre class="out">ans =

   3   4   5

ans = 1.5000</pre>
<pre class="ex" data-fn="int8">int8([100 200 -200 2.5])   % rounds and saturates</pre>
<pre class="out">ans =

   100   127  -128     3</pre>
<pre class="ex" data-fn="int16">int16(40000)
int16(-3.5)</pre>
<pre class="out">ans = 32767
ans = -4</pre>
<pre class="ex" data-fn="int32">a = int32(7);
a / 2                      % integer arithmetic rounds</pre>
<pre class="out">ans = 4</pre>
<pre class="ex" data-fn="int64">int64(2)^62</pre>
<pre class="out">ans = 4611686018427387904</pre>
<pre class="ex" data-fn="uint8">uint8([-5 100 300])
class(uint8(1))</pre>
<pre class="out">ans =

    0  100  255

ans = uint8</pre>
<pre class="ex" data-fn="uint16">uint16(70000)</pre>
<pre class="out">ans = 65535</pre>
<pre class="ex" data-fn="uint32">uint32(2)^31</pre>
<pre class="out">ans = 2147483648</pre>
<pre class="ex" data-fn="uint64">uint64(18446744073709551615)</pre>
<pre class="out">ans = 18446744073709551615</pre>
<pre class="ex" data-fn="single">x = single(1) / 3
class(x)
eps("single")</pre>
<pre class="out">x = 0.3333
ans = single
ans = 1.1921e-7</pre>
<pre class="ex" data-fn="logical">logical([2 0 -1])
class(logical(1))</pre>
<pre class="out">ans =

   1   0   1

ans = logical</pre>
<pre class="ex" data-fn="cast">cast(3.7, "int8")
cast(int8(-5), "double")</pre>
<pre class="out">ans = 4
ans = -5</pre>
<pre class="ex" data-fn="flip">flip([1 2 3])
flip([1 2; 3 4], 2)</pre>
<pre class="out">ans =

   3   2   1

ans =

   2   1
   4   3</pre>
<pre class="ex" data-fn="fliplr">fliplr([1 2 3; 4 5 6])</pre>
<pre class="out">ans =

   3   2   1
   6   5   4</pre>
<pre class="ex" data-fn="flipud">flipud([1 2 3; 4 5 6])</pre>
<pre class="out">ans =

   4   5   6
   1   2   3</pre>
<pre class="ex" data-fn="rot90">rot90([1 2; 3 4])          % 90° counterclockwise
rot90([1 2; 3 4], 2)</pre>
<pre class="out">ans =

   2   4
   1   3

ans =

   4   3
   2   1</pre>
<pre class="ex" data-fn="permute">A = rand(2, 3, 4);
size(permute(A, [3 1 2]))</pre>
<pre class="out">ans =

   4   2   3</pre>
<pre class="ex" data-fn="ipermute">A = rand(2, 3, 4);
B = permute(A, [3 1 2]);
isequal(ipermute(B, [3 1 2]), A)</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="squeeze">A = ones(1, 1, 4);
size(squeeze(A))</pre>
<pre class="out">ans =

   4   1</pre>
<pre class="ex" data-fn="ndims">ndims(ones(2, 3))
ndims(ones(2, 3, 4))</pre>
<pre class="out">ans = 2
ans = 3</pre>
<pre class="ex" data-fn="ind2sub">[r, c] = ind2sub([3 4], 8)    % the 8th element of a 3×4 matrix</pre>
<pre class="out">r = 2
c = 3</pre>
<pre class="ex" data-fn="sub2ind">sub2ind([3 4], 2, 3)          % row 2, column 3</pre>
<pre class="out">ans = 8</pre>
<pre class="ex" data-fn="mat2cell">c = mat2cell(magic(4), [2 2], [3 1])
c{2, 1}</pre>
<pre class="out">c =
  2×2 cell array
    {[2×3 double]}    {[2×1 double]}
    {[2×3 double]}    {[2×1 double]}
ans =

    9    7    6
    4   14   15</pre>
<pre class="ex" data-fn="cell2struct">c = {"pump"; 1.5};
s = cell2struct(c, {'name'; 'power'}, 1)</pre>
<pre class="out">s =
  struct with fields:
     name: "pump"
    power: 1.5000</pre>
<pre class="ex" data-fn="structfun">s = struct("a", [1 2 3], "b", [4 5], "c", 6);
structfun(@numel, s)</pre>
<pre class="out">ans =

   3
   2
   1</pre>
<pre class="ex" data-fn="blanks">['[' blanks(4) ']']</pre>
<pre class="out">ans = [    ]</pre>
<pre class="ex" data-fn="isletter">isletter("a1 b2")</pre>
<pre class="out">ans =

   1   0   0   1   0</pre>
<pre class="ex" data-fn="isspace">isspace("a b	c")</pre>
<pre class="out">ans =

   0   1   0   1   0</pre>
<pre class="ex" data-fn="strcmpi">strcmpi("Hello", "HELLO")
strcmpi({'yes', 'No'}, "no")</pre>
<pre class="out">ans = 1
ans =

   0   1</pre>
<pre class="ex" data-fn="strncmp">strncmp("numera", "number", 3)     % "num" and "num"
strncmp("numera", "number", 4)     % "nume" and "numb"</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="strncmpi">strncmpi("NUMera", "number", 3)</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="strfind">strfind("abracadabra", "abra")</pre>
<pre class="out">ans =

   1   8</pre>
<pre class="ex" data-fn="strtok">[tok, rest] = strtok("  first second third")
strtok("a,b,c", ",")</pre>
<pre class="out">tok = first
rest =  second third
ans = a</pre>
<pre class="ex" data-fn="fileread">f = fullfile(tempdir, "numera_note.txt");
fid = fopen(f, "w"); fprintf(fid, "line one\\nline two\\n"); fclose(fid);
txt = fileread(f);
strsplit(strtrim(txt), sprintf("\\n"))</pre>
<pre class="out">ans = 1×2 string array

    "line one"    "line two"</pre>
<pre class="ex" data-fn="str2func">f = str2func("@(x) x.^2 + 1");
f(3)
g = str2func("sqrt");
g(16)</pre>
<pre class="out">ans = 10
ans = 4</pre>
<pre class="ex" data-fn="func2str">f = @(t) sin(2*pi*t);
func2str(f)
func2str(@cos)</pre>
<pre class="out">ans = @(t)sin(2*pi*t)
ans = cos</pre>
<pre class="ex" data-fn="assert">x = 4;
assert(x &gt; 0)                             % passes: nothing happens
try, assert(x &lt; 3, "x is %d, more than 3", x), catch e, disp(e.message), end</pre>
<pre class="out">x is 4, more than 3</pre>
<pre class="ex" data-fn="warning">warning("the step %g is large; results may be rough", 0.5)
disp("still running")</pre>
<pre class="out">Warning: the step 0.5 is large; results may be rough
still running</pre>
<pre class="ex" data-fn="display">v = [1 2 3];
display(v)</pre>
<pre class="ex" data-fn="format">format long
pi
format short
pi</pre>
<pre class="out">ans = 3.141592653589793
ans = 3.1416</pre>
<pre class="ex" data-fn="pause">tic; pause(0.2); toc &gt;= 0.2</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="doc">doc linspace          % in the app: the help window; in a terminal: its help text</pre>
<pre class="out">linspace(a, b, n=100) — n evenly spaced points from a to b</pre>
<pre class="ex" data-fn="tempdir">f = fullfile(tempdir, "numera_scratch.txt")
exist(tempdir, "dir")         % 7: a folder</pre>
<pre class="ex" data-fn="userpath">userpath              % function files here can be called from anywhere</pre>
<pre class="ex" data-fn="genpath">addpath(genpath(pwd));    % this folder and all its subfolders, on the path
contains(path, pwd)</pre>
<pre class="out">ans = 1</pre>
<pre class="ex" data-fn="pkg">pkg list</pre>
<pre class="ex" data-fn="methods">d = tempdir;
f = fopen(fullfile(d, "Counter.m"), "w");
fprintf(f, "classdef Counter &lt; handle\\n  properties\\n    n = 0\\n  end\\n  events\\n    Changed\\n  end\\n");
fprintf(f, "  methods\\n    function bump(obj)\\n      obj.n = obj.n + 1;\\n      notify(obj, \\"Changed\\");\\n    end\\n  end\\nend\\n");
fclose(f); addpath(d);
c = Counter();
methods(c)</pre>
<pre class="out">ans =
  1×1 cell array
    {'bump'}</pre>
<pre class="ex" data-fn="properties">d = tempdir;
f = fopen(fullfile(d, "Counter.m"), "w");
fprintf(f, "classdef Counter &lt; handle\\n  properties\\n    n = 0\\n  end\\n  events\\n    Changed\\n  end\\n");
fprintf(f, "  methods\\n    function bump(obj)\\n      obj.n = obj.n + 1;\\n      notify(obj, \\"Changed\\");\\n    end\\n  end\\nend\\n");
fclose(f); addpath(d);
c = Counter();
properties(c)</pre>
<pre class="out">ans =
  1×1 cell array
    {'n'}</pre>
<pre class="ex" data-fn="ismethod">d = tempdir;
f = fopen(fullfile(d, "Counter.m"), "w");
fprintf(f, "classdef Counter &lt; handle\\n  properties\\n    n = 0\\n  end\\n  events\\n    Changed\\n  end\\n");
fprintf(f, "  methods\\n    function bump(obj)\\n      obj.n = obj.n + 1;\\n      notify(obj, \\"Changed\\");\\n    end\\n  end\\nend\\n");
fclose(f); addpath(d);
c = Counter();
ismethod(c, "bump")
ismethod(c, "reset")</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="isprop">d = tempdir;
f = fopen(fullfile(d, "Counter.m"), "w");
fprintf(f, "classdef Counter &lt; handle\\n  properties\\n    n = 0\\n  end\\n  events\\n    Changed\\n  end\\n");
fprintf(f, "  methods\\n    function bump(obj)\\n      obj.n = obj.n + 1;\\n      notify(obj, \\"Changed\\");\\n    end\\n  end\\nend\\n");
fclose(f); addpath(d);
c = Counter();
isprop(c, "n")
isprop(c, "total")</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="addlistener">d = tempdir;
f = fopen(fullfile(d, "Counter.m"), "w");
fprintf(f, "classdef Counter &lt; handle\\n  properties\\n    n = 0\\n  end\\n  events\\n    Changed\\n  end\\n");
fprintf(f, "  methods\\n    function bump(obj)\\n      obj.n = obj.n + 1;\\n      notify(obj, \\"Changed\\");\\n    end\\n  end\\nend\\n");
fclose(f); addpath(d);
c = Counter();
lh = addlistener(c, "Changed", @(src, evt) fprintf("n is now %d\\n", src.n));
c.bump();
c.bump();</pre>
<pre class="out">n is now 1
n is now 2</pre>
<pre class="ex" data-fn="listener">d = tempdir;
f = fopen(fullfile(d, "Counter.m"), "w");
fprintf(f, "classdef Counter &lt; handle\\n  properties\\n    n = 0\\n  end\\n  events\\n    Changed\\n  end\\n");
fprintf(f, "  methods\\n    function bump(obj)\\n      obj.n = obj.n + 1;\\n      notify(obj, \\"Changed\\");\\n    end\\n  end\\nend\\n");
fclose(f); addpath(d);
c = Counter();
lh = listener(c, "Changed", @(src, evt) disp("changed"));
c.bump();</pre>
<pre class="out">changed</pre>
<pre class="ex" data-fn="notify">d = tempdir;
f = fopen(fullfile(d, "Counter.m"), "w");
fprintf(f, "classdef Counter &lt; handle\\n  properties\\n    n = 0\\n  end\\n  events\\n    Changed\\n  end\\n");
fprintf(f, "  methods\\n    function bump(obj)\\n      obj.n = obj.n + 1;\\n      notify(obj, \\"Changed\\");\\n    end\\n  end\\nend\\n");
fclose(f); addpath(d);
c = Counter();
lh = addlistener(c, "Changed", @(src, evt) disp("heard it"));
notify(c, "Changed")          % calls the listeners without changing n
c.n</pre>
<pre class="out">heard it
ans = 0</pre>
<pre class="ex" data-fn="delete">d = tempdir;
f = fopen(fullfile(d, "Counter.m"), "w");
fprintf(f, "classdef Counter &lt; handle\\n  properties\\n    n = 0\\n  end\\n  events\\n    Changed\\n  end\\n");
fprintf(f, "  methods\\n    function bump(obj)\\n      obj.n = obj.n + 1;\\n      notify(obj, \\"Changed\\");\\n    end\\n  end\\nend\\n");
fclose(f); addpath(d);
c = Counter();
lh = addlistener(c, "Changed", @(src, evt) disp("changed"));
c.bump();
delete(lh)                    % no more messages
c.bump();
c.n</pre>
<pre class="out">changed
ans = 2</pre>
<pre class="ex" data-fn="enumeration">d = tempdir;
f = fopen(fullfile(d, "Level.m"), "w");
fprintf(f, "classdef Level\\n  enumeration\\n    Low, Medium, High\\n  end\\nend\\n");
fclose(f); addpath(d);
[m, names] = enumeration("Level");
names</pre>
<pre class="out">names =
  3×1 cell array
    {'Low'}
    {'Medium'}
    {'High'}</pre>
<pre class="ex" data-fn="unit">v = 90 * unit("km/h");
t = 2 * unit("min");
d = v * t
convert(d, "m")</pre>
<pre class="out">d = 3 km
ans = 3000 m</pre>
<pre class="ex" data-fn="unitof">R = 4.7 * unit("kΩ");
unitof(R)
unitof(3)</pre>
<pre class="out">ans = kΩ
ans =</pre>
<pre class="ex" data-fn="convert">v = 100 * unit("km/h");
convert(v, "m/s")
convert(1 * unit("bar"), "SI")</pre>
<pre class="out">ans = 27.7778 m/s
ans = 100000 kg/(m*s^2)</pre>
<pre class="ex" data-fn="isquantity">isquantity(5 * unit("m"))
isquantity(5)</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="symsum">syms k
symsum(k^2, k, 1, 10)
s = symsum(1/k^2, k, 1, Inf)      % kept as a sum
double(s)                          % pi^2/6</pre>
<pre class="out">ans = 385
s = symsum(1/k^2, k, 1, Inf)
ans = 1.6449</pre>
<pre class="ex" data-fig="fn-geodensity">lat = [52.37 + 0.05*randn(1, 200), 51.92 + 0.05*randn(1, 100)];
lon = [4.90 + 0.08*randn(1, 200), 4.48 + 0.08*randn(1, 100)];
geodensity(lat, lon)
title("Points around Amsterdam and Rotterdam")</pre>
<pre class="ex" data-fn="importmodelica">d = tempdir;
mo = fullfile(d, "rc.mo");
f = fopen(mo, "w");
fprintf(f, "model RC\\n  Modelica.Blocks.Sources.Step step(height = 5);\\n");
fprintf(f, "  Modelica.Electrical.Analog.Sources.SignalVoltage V;\\n");
fprintf(f, "  Modelica.Electrical.Analog.Basic.Resistor R(R = 1000);\\n");
fprintf(f, "  Modelica.Electrical.Analog.Basic.Capacitor C(C = 1e-3);\\n");
fprintf(f, "  Modelica.Electrical.Analog.Basic.Ground G;\\nequation\\n");
fprintf(f, "  connect(step.y, V.v); connect(V.p, R.p); connect(R.n, C.p);\\n");
fprintf(f, "  connect(C.n, G.p); connect(V.n, G.p);\\nend RC;\\n");
fclose(f);
importmodelica(mo, fullfile(d, "rc.nsim"));
exist(fullfile(d, "rc.nsim"), "file")      % 2: the model was written</pre>
<pre class="out">ans = 2</pre>
<pre class="ex" data-fn="fmuexport">% a gain of 2 between an inport and an outport, exported with its C sources only
% ("Binary", false: no C compiler needed)
model = fullfile(tempdir, "numera_gain.nsim");
f = fopen(model, "w");
fprintf(f, "%s", '{"name":"gain","dt":0.01,"t_end":1,"solver":"rk4","blocks":[{"id":"u","type":"inport"},{"id":"g","type":"gain","k":2},{"id":"y","type":"outport"}],"connections":[["u","g"],["g","y"]]}');
fclose(f);
fmuexport(model, fullfile(tempdir, "numera_gain.fmu"), "Binary", false);
exist(fullfile(tempdir, "numera_gain.fmu"), "file")</pre>
<pre class="out">ans = 2</pre>
`);
