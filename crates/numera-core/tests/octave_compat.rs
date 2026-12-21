//! Octave/MATLAB compatibility: small programs with the results Octave and MATLAB give,
//! checked by hand against their documented behaviour (Octave is not run here).
//!
//! Each case is `(code, variable, expected)`. A failing case names the code, so the
//! table doubles as a list of the semantics Numera promises to share with m-script.
//!
//! Known, deliberate differences (not tested here): there are no integer types or N-d
//! arrays; `disp` and matrix display use Numera's own number format; `k++` and `+=`
//! (Octave-only syntax) are not supported.

use numera_core::{Interpreter, Value};

enum Want {
    /// Values in column-major order, compared to 1e-9 (NaN matches NaN).
    N(&'static [f64]),
    /// Size, then values.
    S((usize, usize), &'static [f64]),
    T(&'static str),
    /// Logical with these values.
    B(&'static [f64]),
    /// Real and imaginary parts.
    C(&'static [f64], &'static [f64]),
}
use Want::*;

const CASES: &[(&str, &str, Want)] = &[
    // ---- arithmetic and precedence ----
    ("x = -2^2;", "x", N(&[-4.0])),
    ("x = 2^3^2;", "x", N(&[64.0])), // ^ is left-associative
    ("x = 2^-1;", "x", N(&[0.5])),
    ("x = 7/2;", "x", N(&[3.5])),
    ("x = 1 - 2 - 3;", "x", N(&[-4.0])),
    ("x = -3:-1;", "x", N(&[-3.0, -2.0, -1.0])),
    ("x = ~0 + 1;", "x", N(&[2.0])),
    ("x = 1/0;", "x", N(&[f64::INFINITY])),
    ("x = -1/0;", "x", N(&[f64::NEG_INFINITY])),
    ("x = 0/0;", "x", N(&[f64::NAN])),
    ("x = Inf - Inf;", "x", N(&[f64::NAN])),
    ("x = NaN == NaN;", "x", B(&[0.0])),
    ("x = 0.1 + 0.2 == 0.3;", "x", B(&[0.0])),
    ("x = true + true;", "x", N(&[2.0])),
    ("x = class(true + true);", "x", T("double")),
    ("x = class(1 == 1);", "x", T("logical")),
    ("x = [1 2 3] .* [4 5 6];", "x", N(&[4.0, 10.0, 18.0])),
    ("x = [1 2; 3 4] * [5; 6];", "x", N(&[17.0, 39.0])),
    ("x = [2 4] ./ [1 2];", "x", N(&[2.0, 2.0])),
    ("x = 2 .\\ [4 6];", "x", N(&[2.0, 3.0])),
    ("x = [1 2 3] + [10; 20];", "x", S((2, 3), &[11.0, 21.0, 12.0, 22.0, 13.0, 23.0])), // broadcasting
    ("x = [] + 1;", "x", S((0, 0), &[])),
    ("x = zeros(0, 3) .* [1 2 3];", "x", S((0, 3), &[])),
    ("x = zeros(2, 0) == 1;", "x", S((2, 0), &[])),
    ("x = max(5, []);", "x", S((0, 0), &[])),
    ("x = size([] + 2i);", "x", N(&[0.0, 0.0])),
    ("x = NaN(2, 3);", "x", S((2, 3), &[f64::NAN; 6])),
    ("x = Inf(2);", "x", S((2, 2), &[f64::INFINITY; 4])),
    ("x = -inf([1 2]);", "x", S((1, 2), &[f64::NEG_INFINITY; 2])),
    ("x = nan;", "x", S((1, 1), &[f64::NAN])),
    ("x = true(2, 2);", "x", B(&[1.0; 4])),
    ("x = size(false(3, 1));", "x", N(&[3.0, 1.0])),
    ("x = max([1 5; 7 2], [], 1);", "x", S((1, 2), &[7.0, 5.0])),
    ("x = max([1 5; 7 2], [], 2);", "x", S((2, 1), &[5.0, 7.0])),
    ("x = min([1 5; 7 2], [], 2);", "x", S((2, 1), &[1.0, 2.0])),
    ("[m, x] = max([1 5; 7 2], [], 2);", "x", S((2, 1), &[2.0, 1.0])),
    ("x = max([1 5 3], [], 1);", "x", S((1, 3), &[1.0, 5.0, 3.0])),
    ("x = max([1 5; 7 2], [], \"all\");", "x", S((1, 1), &[7.0])),
    ("x = max([NaN 1; 2 NaN], [], 1);", "x", S((1, 2), &[2.0, 1.0])),
    ("x = max(zeros(3, 0), [], 1);", "x", S((1, 0), &[])),
    ("x = [1 2; 3 4]^2;", "x", N(&[7.0, 15.0, 10.0, 22.0])),
    ("x = [1 2; 3 4] .^ 2;", "x", N(&[1.0, 9.0, 4.0, 16.0])),
    ("x = [4 -2; 1 1] \\ [2; 3];", "x", N(&[4.0 / 3.0, 5.0 / 3.0])),
    ("x = [1 2] / [1 2; 3 4];", "x", N(&[1.0, 0.0])),
    ("x = xor(true, false);", "x", B(&[1.0])),
    // ---- matrix literals and whitespace ----
    ("x = [1 -2];", "x", N(&[1.0, -2.0])),
    ("x = [1 - 2];", "x", N(&[-1.0])),
    ("x = [1 , 2\n3 , 4];", "x", S((2, 2), &[1.0, 3.0, 2.0, 4.0])),
    ("a = [1 2]; x = [a' a'];", "x", S((2, 2), &[1.0, 2.0, 1.0, 2.0])),
    ("x = [[] 1 [] 2];", "x", N(&[1.0, 2.0])),
    ("x = size([]);", "x", N(&[0.0, 0.0])),
    ("x = size(zeros(3, 0));", "x", N(&[3.0, 0.0])),
    // ---- ranges ----
    ("x = size(1:0);", "x", N(&[1.0, 0.0])),
    ("x = numel(0:0.1:0.3);", "x", N(&[4.0])),
    ("x = 10:-3:1;", "x", N(&[10.0, 7.0, 4.0, 1.0])),
    ("x = linspace(0, 1, 5);", "x", N(&[0.0, 0.25, 0.5, 0.75, 1.0])),
    // ---- rounding and remainders ----
    ("x = round([-2.5 2.5 -0.5]);", "x", N(&[-3.0, 3.0, -1.0])),
    ("x = fix([-2.7 2.7]);", "x", N(&[-2.0, 2.0])),
    ("x = floor(-2.5);", "x", N(&[-3.0])),
    ("x = ceil(-2.5);", "x", N(&[-2.0])),
    ("x = mod(-1, 3);", "x", N(&[2.0])),
    ("x = mod(7, -3);", "x", N(&[-2.0])),
    ("x = mod(5, 0);", "x", N(&[5.0])),
    ("x = rem(-7, 3);", "x", N(&[-1.0])),
    ("x = rem(10, 4);", "x", N(&[2.0])),
    ("x = sign([-2 0 3]);", "x", N(&[-1.0, 0.0, 1.0])),
    ("x = hypot(3, 4);", "x", N(&[5.0])),
    // ---- indexing ----
    ("A = [1 2 3; 4 5 6]; x = A(:)';", "x", N(&[1.0, 4.0, 2.0, 5.0, 3.0, 6.0])),
    ("A = [1 2 3; 4 5 6]; x = A(end, end);", "x", N(&[6.0])),
    ("A = [1 2 3; 4 5 6]; x = A(end);", "x", N(&[6.0])),
    ("A = [1 2 3; 4 5 6]; x = A(2, :);", "x", N(&[4.0, 5.0, 6.0])),
    ("A = [1 2 3; 4 5 6]; x = A(:, [1 3]);", "x", S((2, 2), &[1.0, 4.0, 3.0, 6.0])),
    ("A = [1 2 3; 4 5 6]; A(2, :) = []; x = A;", "x", S((1, 3), &[1.0, 2.0, 3.0])),
    ("A = [1 2 3; 4 5 6]; A(:, 2) = []; x = A;", "x", S((2, 2), &[1.0, 4.0, 3.0, 6.0])),
    ("v = 1:5; x = v(v > 2 & v < 5);", "x", N(&[3.0, 4.0])),
    ("v = 1:5; v(v > 3) = 0; x = v;", "x", N(&[1.0, 2.0, 3.0, 0.0, 0.0])),
    ("x = []; x(3) = 1;", "x", S((1, 3), &[0.0, 0.0, 1.0])),
    ("A = eye(2); A(3, 3) = 9; x = A;", "x", S((3, 3), &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 9.0])),
    ("A = [1 2; 3 4]; A(:, end + 1) = [5; 6]; x = size(A);", "x", N(&[2.0, 3.0])),
    ("v = [5 6 7]; x = v([true false true]);", "x", N(&[5.0, 7.0])),
    ("v = 10:10:50; x = v(end - 1:end);", "x", N(&[40.0, 50.0])),
    // ---- shape functions ----
    ("x = reshape(1:6, 2, 3);", "x", S((2, 3), &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0])),
    ("x = repmat([1 2], 2, 2);", "x", S((2, 4), &[1.0, 1.0, 2.0, 2.0, 1.0, 1.0, 2.0, 2.0])),
    ("x = length(zeros(3, 7));", "x", N(&[7.0])),
    ("x = numel(zeros(3, 7));", "x", N(&[21.0])),
    ("x = isempty(zeros(0, 3));", "x", B(&[1.0])),
    ("x = diag([1 2]);", "x", S((2, 2), &[1.0, 0.0, 0.0, 2.0])),
    ("x = diag([1 2; 3 4]);", "x", N(&[1.0, 4.0])),
    ("x = size(ones(2, 3));", "x", N(&[2.0, 3.0])),
    // ---- reductions ----
    ("x = sum([1 2; 3 4]);", "x", N(&[4.0, 6.0])),
    ("x = sum([1 2; 3 4], 2);", "x", S((2, 1), &[3.0, 7.0])),
    ("x = sum([1 2 3]);", "x", N(&[6.0])),
    ("x = prod([1 2 3 4]);", "x", N(&[24.0])),
    ("x = mean([1 2; 3 4]);", "x", N(&[2.0, 3.0])),
    ("x = cumsum([1 2 3]);", "x", N(&[1.0, 3.0, 6.0])),
    ("x = cumsum([1 2; 3 4]);", "x", S((2, 2), &[1.0, 4.0, 2.0, 6.0])),
    ("x = diff([1 4 9 16]);", "x", N(&[3.0, 5.0, 7.0])),
    ("x = max([3 1 4 1 5]);", "x", N(&[5.0])),
    ("[m, k] = max([3 1 4 1 5]); x = k;", "x", N(&[5.0])),
    ("[m, k] = min([3 1 4 1 5]); x = k;", "x", N(&[2.0])), // first of equal minima
    ("x = max([1 5; 7 2]);", "x", N(&[7.0, 5.0])),
    ("x = max([1 5 2], 3);", "x", N(&[3.0, 5.0, 3.0])),
    ("x = sort([3 1 2], \"descend\");", "x", N(&[3.0, 2.0, 1.0])),
    ("[s, k] = sort([3 1 2]); x = k;", "x", N(&[2.0, 3.0, 1.0])),
    ("x = find([0 1 0 1]);", "x", N(&[2.0, 4.0])),
    ("x = any([0 0 1]);", "x", B(&[1.0])),
    ("x = all([1 1 0]);", "x", B(&[0.0])),
    ("x = all([]);", "x", B(&[1.0])),
    ("x = any([]);", "x", B(&[0.0])),
    ("x = median([1 3 2 4]);", "x", N(&[2.5])),
    ("x = var([2 4 4 4 5 5 7 9]);", "x", N(&[32.0 / 7.0])), // normalised by N - 1
    ("x = trapz([1 2 3]);", "x", N(&[4.0])),
    // ---- linear algebra and polynomials ----
    ("x = det([1 2; 3 4]);", "x", N(&[-2.0])),
    ("x = inv([2 0; 0 4]);", "x", N(&[0.5, 0.0, 0.0, 0.25])),
    ("x = trace([1 2; 3 4]);", "x", N(&[5.0])),
    ("x = norm([3 4]);", "x", N(&[5.0])),
    ("x = dot([1 2 3], [4 5 6]);", "x", N(&[32.0])),
    ("x = cross([1 0 0], [0 1 0]);", "x", N(&[0.0, 0.0, 1.0])),
    ("x = rank([1 2; 2 4]);", "x", N(&[1.0])),
    ("x = polyval([1 2 3], 2);", "x", N(&[11.0])),
    ("x = conv([1 1], [1 -1]);", "x", N(&[1.0, 0.0, -1.0])),
    ("x = sort(roots([1 -3 2]));", "x", S((2, 1), &[1.0, 2.0])),
    ("x = poly([2 3]);", "x", N(&[1.0, -5.0, 6.0])),
    // ---- strings ----
    ("x = 'it''s';", "x", T("it's")),
    ("x = ['ab', 'cd'];", "x", T("abcd")),
    ("x = numel('hello');", "x", N(&[5.0])),
    ("x = upper('abc');", "x", T("ABC")),
    ("x = strcat('a', 'b', 'c');", "x", T("abc")),
    ("x = strcmp('a', 'a');", "x", B(&[1.0])),
    ("x = strcmp('a', 'ab');", "x", B(&[0.0])),
    ("x = num2str(pi);", "x", T("3.1416")),
    ("x = num2str(42);", "x", T("42")),
    ("x = sprintf('%d', 3);", "x", T("3")),
    ("x = sprintf('%5.2f|', pi);", "x", T(" 3.14|")),
    ("x = sprintf('%d,', [1 2 3]);", "x", T("1,2,3,")),
    ("x = sprintf('%s=%d', 'n', 4);", "x", T("n=4")),
    ("x = mat2str([1 2; 3 4]);", "x", T("[1 2;3 4]")),
    ("x = str2num('[1 2 3]');", "x", N(&[1.0, 2.0, 3.0])),
    ("x = double('A');", "x", N(&[65.0])),
    ("x = 'a' + 1;", "x", N(&[98.0])),
    ("x = isempty('');", "x", B(&[1.0])),
    // ---- root finding and optimization (MATLAB's documented results, rounded) ----
    ("x = round(fzero(@(x) x.^3 - 2*x - 5, 2) * 1e9) / 1e9;", "x", N(&[2.094551482])),
    ("x = round(fzero(@cos, [1 2]) * 1e12) / 1e12;", "x", N(&[1.570796326795])),
    ("[x, fv, flag] = fzero(@(x) x - 1, 1);", "flag", N(&[1.0])),
    ("x = round(fminbnd(@cos, 3, 4) * 1e4) / 1e4;", "x", N(&[3.1416])),
    ("[x, fv] = fminsearch(@(x) 100*(x(2) - x(1)^2)^2 + (1 - x(1))^2, [-1.2 1]); x = round(x * 1e3) / 1e3;", "x", S((1, 2), &[1.0, 1.0])),
    ("[x, fv, e, o] = fminsearch(@(x) 100*(x(2) - x(1)^2)^2 + (1 - x(1))^2, [-1.2 1]); x = [o.iterations o.funcCount];", "x", N(&[85.0, 159.0])),
    ("x = round(fminunc(@(x) 100*(x(2) - x(1)^2)^2 + (1 - x(1))^2, [-1.2; 1]) * 1e4) / 1e4;", "x", S((2, 1), &[1.0, 1.0])),
    ("x = round(fsolve(@(x) [2*x(1) - x(2) - exp(-x(1)); -x(1) + 2*x(2) - exp(-x(2))], [-5; -5]) * 1e4) / 1e4;", "x", N(&[0.5671, 0.5671])),
    ("x = round(linprog([-1 -1/3], [1 1; 1 1/4; 1 -1; -1/4 -1; -1 -1; -1 1], [2 1 2 1 -1 2]) * 1e4) / 1e4;", "x", S((2, 1), &[0.6667, 1.3333])),
    ("[x, fv, flag] = linprog(-1, [], [], [], [], 0, []);", "flag", N(&[-3.0])),
    ("[x, fv, flag] = linprog(1, -1, -1, [], [], [], 0);", "flag", N(&[-2.0])),
    ("[x, fv] = quadprog([1 -1; -1 2], [-2; -6], [1 1; -1 2; 2 1], [2; 2; 3]); x = round(fv * 1e4) / 1e4;", "x", N(&[-8.2222])),
    ("x = round(fmincon(@(x) 100*(x(2) - x(1)^2)^2 + (1 - x(1))^2, [-1 2], [1 2], 1) * 1e4) / 1e4;", "x", S((1, 2), &[0.5022, 0.2489])),
    ("o = optimset('TolX', 1e-8); x = optimget(o, 'TolX');", "x", N(&[1e-8])),
    ("x = optimget(optimset(), 'MaxIter', 50);", "x", N(&[50.0])),
    // ---- control flow and functions ----
    ("x = 0; for k = 1:4, x = x + k; end", "x", N(&[10.0])),
    ("x = 0; for c = [1 2; 3 4], x = x + c(1); end", "x", N(&[3.0])), // loops over columns
    ("x = 0; for k = [], x = 1; end", "x", N(&[0.0])),
    ("x = 0; while true, x = x + 1; if x >= 3, break; end, end", "x", N(&[3.0])),
    ("x = 0; k = 0; while k < 5, k = k + 1; if mod(k, 2), continue; end, x = x + k; end", "x", N(&[6.0])),
    ("if [], x = 1; else, x = 2; end", "x", N(&[2.0])), // empty is false
    ("if [1 1 0], x = 1; else, x = 2; end", "x", N(&[2.0])), // all elements must be true
    ("x = 0; if 1 || error('never'), x = 1; end", "x", N(&[1.0])), // short-circuit
    ("function r = f(a, b)\n  if nargin < 2, b = 10; end\n  r = a + b;\nend\nx = f(1);", "x", N(&[11.0])),
    ("function varargout_test = g()\n  varargout_test = nargout;\nend\nx = g();", "x", N(&[1.0])),
    ("function [s, p] = sp(a, b)\n  s = a + b; p = a * b;\nend\n[~, x] = sp(3, 4);", "x", N(&[12.0])),
    ("function r = va(a, varargin)\n  r = nargin + numel(varargin);\nend\nx = va(1, 2, 3);", "x", N(&[5.0])),
    ("function varargout = vo()\n  varargout = {1, 2, 3};\nend\n[a, b] = vo(); x = a + b;", "x", N(&[3.0])),
    ("function r = vs(varargin)\n  r = class(varargin);\nend\nx = vs();", "x", T("cell")),
    ("f = @(x, y) x .* y + 1; x = f([1 2], 3);", "x", N(&[4.0, 7.0])),
    ("a = 2; f = @(x) a * x; a = 100; x = f(3);", "x", N(&[6.0])), // captured at creation
    ("f = @sin; x = f(0);", "x", N(&[0.0])),
    ("x = feval(@plus_one_missing_ok, 1);", "x", N(&[2.0])),
    ("switch 'abc', case {'x', 'abc'}, x = 1; otherwise, x = 2; end", "x", N(&[1.0])),
    ("switch 3, case 1, x = 1; case {2, 3}, x = 23; end", "x", N(&[23.0])),
    ("try, error('Octave:some-id', 'bad %d', 5); catch e, x = e.message; end", "x", T("bad 5")),
    ("try, error('Octave:some-id', 'bad'); catch e, x = e.identifier; end", "x", T("Octave:some-id")),
    ("try, x = 1; catch, x = 2; end", "x", N(&[1.0])),
    // ---- structs and cells ----
    ("s.a = 1; s.b = 'x'; x = numel(fieldnames(s));", "x", N(&[2.0])),
    ("s = struct('a', {1, 2, 3}); x = size(s);", "x", N(&[1.0, 3.0])),
    ("s = struct('a', {1, 2, 3}); x = [s.a];", "x", N(&[1.0, 2.0, 3.0])),
    ("s.a.b = 5; x = s.a.b;", "x", N(&[5.0])),
    ("s = struct(); x = isstruct(s);", "x", B(&[1.0])),
    ("c = {1, 'two', [3 4]}; x = c{2};", "x", T("two")),
    ("c = {1, 'two', [3 4]}; x = c{3}(2);", "x", N(&[4.0])),
    ("c = cell(2, 3); x = size(c);", "x", N(&[2.0, 3.0])),
    ("c = {}; c{end + 1} = 1; c{end + 1} = 2; x = numel(c);", "x", N(&[2.0])),
    ("c = {[1 2], [], 'abc'}; x = cellfun(@isempty, c);", "x", B(&[0.0, 1.0, 0.0])),
    ("c = {[1 2], [], 'abc'}; x = cellfun('length', c);", "x", N(&[2.0, 0.0, 3.0])),
    ("c = {1, 2}; [a, b] = c{:}; x = a + b;", "x", N(&[3.0])),
    ("x = iscellstr({'a', 'b'});", "x", B(&[1.0])),
    ("x = isequal({1, 'a'}, {1, 'a'});", "x", B(&[1.0])),
    // ---- complex numbers ----
    ("x = abs(3 + 4i);", "x", N(&[5.0])),
    ("x = (1 + 2i)';", "x", C(&[1.0], &[-2.0])),
    ("x = (1 + 2i).';", "x", C(&[1.0], &[2.0])),
    ("x = sqrt(-1);", "x", C(&[0.0], &[1.0])),
    ("x = (1 + 2i) * (3 - 1i);", "x", C(&[5.0], &[5.0])),
    ("x = 1i^2;", "x", N(&[-1.0])),
    ("x = real([1+2i, 3-4i]);", "x", N(&[1.0, 3.0])),
    ("x = imag([1+2i, 3-4i]);", "x", N(&[2.0, -4.0])),
    ("x = isreal(1 + 0i);", "x", B(&[1.0])),
    ("x = angle(-1);", "x", N(&[std::f64::consts::PI])),
    ("x = exp(1i * pi / 2);", "x", C(&[0.0], &[1.0])),
    ("x = [1+1i 2] == [1+1i 2];", "x", B(&[1.0, 1.0])),
    // ---- containers.Map ----
    ("m = containers.Map(); m('b') = 2; m('a') = 1; x = m.Count;", "x", N(&[2.0])),
    ("m = containers.Map({'b', 'a'}, {2, 1}); k = keys(m); x = k{1};", "x", T("a")), // keys are sorted
    ("m = containers.Map({'a', 'b'}, {1, 2}); x = cell2mat(values(m, {'b', 'a'}));", "x", N(&[2.0, 1.0])),
    ("m = containers.Map({'a'}, {1}); x = isKey(m, {'a', 'z'});", "x", B(&[1.0, 0.0])),
    ("m = containers.Map(); n = m; n('k') = 5; x = m('k');", "x", N(&[5.0])), // a handle: copies share the map
    ("m = containers.Map({'a', 'b'}, {1, 2}); remove(m, 'a'); x = length(m);", "x", N(&[1.0])),
    ("m = containers.Map([3 1], {'c', 'a'}); x = cell2mat(keys(m));", "x", N(&[1.0, 3.0])),
    ("m = containers.Map('KeyType', 'double', 'ValueType', 'any'); x = m.KeyType;", "x", T("double")),
    ("m = containers.Map(); x = class(m);", "x", T("containers.Map")),
    ("x = isempty(containers.Map());", "x", B(&[1.0])),
    ("m = containers.Map({'a'}, {1}); x = size(m);", "x", N(&[1.0, 1.0])),
    ("m = containers.Map('one', 1); x = m('one');", "x", N(&[1.0])),
    // ---- inputParser ----
    ("p = inputParser; addRequired(p, 'w'); addOptional(p, 'h', 1); parse(p, 2); x = p.Results.h;", "x", N(&[1.0])),
    ("p = inputParser; addRequired(p, 'w'); addOptional(p, 'h', 1); parse(p, 2, 5); x = p.Results.h;", "x", N(&[5.0])),
    ("p = inputParser; addParameter(p, 'Tol', 1e-3); parse(p, 'tol', 0.1); x = p.Results.Tol;", "x", N(&[0.1])),
    ("p = inputParser; addParameter(p, 'Tolerance', 1); parse(p, 'Tol', 2); x = p.Results.Tolerance;", "x", N(&[2.0])), // partial matching
    ("p = inputParser; addParameter(p, 'a', 1); addParameter(p, 'b', 2); parse(p, 'b', 3); u = p.UsingDefaults; x = u{1};", "x", T("a")),
    ("p = inputParser; addParameter(p, 'b', 1); addParameter(p, 'a', 2); parse(p); x = fieldnames(p.Results); x = x{1};", "x", T("a")), // sorted fields
    ("p = inputParser; addParameter(p, 'n', 1); s.n = 4; parse(p, s); x = p.Results.n;", "x", N(&[4.0])), // StructExpand
    ("p = inputParser; p.KeepUnmatched = true; parse(p, 'z', 9); x = p.Unmatched.z;", "x", N(&[9.0])),
    ("p = inputParser; addParameter(p, 'n', 1, @isnumeric); try, parse(p, 'n', 'x'); x = 0; catch, x = 1; end", "x", N(&[1.0])),
    ("p = inputParser; addParameter(p, 'n', 1); try, parse(p, 'm', 2); x = 0; catch, x = 1; end", "x", N(&[1.0])),
    ("p = inputParser; x = p.PartialMatching;", "x", B(&[1.0])),
    // ---- type checks and validators ----
    ("x = [isnumeric(1), isnumeric(true), isnumeric('a'), isnumeric(1i)];", "x", B(&[1.0, 0.0, 0.0, 1.0])),
    ("x = [isscalar(5), isscalar([1 2]), isvector([1 2]), isvector(5), isvector(zeros(2))];", "x", B(&[1.0, 0.0, 1.0, 1.0, 0.0])),
    ("x = [isrow([1 2]), iscolumn([1 2]), isrow('abc')];", "x", B(&[1.0, 0.0, 1.0])),
    ("x = [isa(1, 'double'), isa(1, 'numeric'), isa(1, 'float'), isa(true, 'numeric'), isa('a', 'char')];", "x", B(&[1.0, 1.0, 1.0, 0.0, 1.0])),
    ("x = [islogical(true), islogical(1), isfloat(2), isobject(containers.Map), isobject(1)];", "x", B(&[1.0, 0.0, 1.0, 1.0, 0.0])),
    ("try, mustBePositive([1 -1]); x = 0; catch e, x = e.message; end", "x", T("Value must be positive.")),
    ("try, mustBeMember('c', {'a', 'b'}); x = 0; catch, x = 1; end", "x", N(&[1.0])),
    ("mustBeInteger(3); mustBeFinite(1); mustBeNumeric(2); x = 1;", "x", N(&[1.0])),
    // ---- name-value options of builtins ----
    ("x = class(cellfun(@(v) v, {1, 2}, 'UniformOutput', false));", "x", T("cell")),
    ("x = class(arrayfun(@(v) v, [1 2], 'uniformoutput', false));", "x", T("cell")),
    // ---- signal processing ----
    ("x = fft([1 0 0 0]);", "x", S((1, 4), &[1.0, 1.0, 1.0, 1.0])),
    ("x = fft([1 2 3 4]);", "x", C(&[10.0, -2.0, -2.0, -2.0], &[0.0, 2.0, 0.0, -2.0])),
    ("x = real(ifft([10 -2+2i -2 -2-2i]));", "x", N(&[1.0, 2.0, 3.0, 4.0])),
    ("x = size(fft(ones(3, 2)));", "x", N(&[3.0, 2.0])),
    ("x = fft([1; 1], 4);", "x", C(&[2.0, 1.0, 0.0, 1.0], &[0.0, -1.0, 0.0, 1.0])),
    ("x = fftshift([1 2 3 4 5]);", "x", N(&[4.0, 5.0, 1.0, 2.0, 3.0])),
    ("x = ifftshift([1 2 3 4 5]);", "x", N(&[3.0, 4.0, 5.0, 1.0, 2.0])),
    ("x = nextpow2([1 2 3 1000 1024]);", "x", N(&[0.0, 1.0, 2.0, 10.0, 10.0])),
    ("x = filter(1, [1 -0.5], [1 0 0 0]);", "x", N(&[1.0, 0.5, 0.25, 0.125])),
    ("x = filter([1 1]/2, 1, [2 4 6]);", "x", N(&[1.0, 3.0, 5.0])),
    ("[y, zf] = filter([1 1], 1, [1 2 3]); x = zf;", "x", N(&[3.0])),
    ("x = size(filter(1, [1 -0.5], [1; 2; 3]));", "x", N(&[3.0, 1.0])),
    ("x = conv([1 2], [1 3]);", "x", N(&[1.0, 5.0, 6.0])),
    ("x = conv([1 2 3 4], [1 1 1], 'same');", "x", N(&[3.0, 6.0, 9.0, 7.0])),
    ("x = conv([1 2 3 4], [1 1 1], 'valid');", "x", N(&[6.0, 9.0])),
    ("x = size(conv([1; 2; 3], [1; 1]));", "x", N(&[4.0, 1.0])),
    ("[q, r] = deconv([1 5 6], [1 2]); x = q;", "x", N(&[1.0, 3.0])),
    ("[q, r] = deconv([1 5 7], [1 2]); x = r;", "x", N(&[0.0, 0.0, 1.0])),
    ("[r, lags] = xcorr([1 2 3]); x = lags;", "x", N(&[-2.0, -1.0, 0.0, 1.0, 2.0])),
    ("x = xcorr([1 2 3], [1 1 1]);", "x", N(&[1.0, 3.0, 6.0, 5.0, 3.0])),
    ("x = hamming(3)';", "x", N(&[0.08, 1.0, 0.08])),
    ("x = hann(3)';", "x", N(&[0.0, 1.0, 0.0])),
    ("x = hann(4, 'periodic')';", "x", N(&[0.0, 0.5, 1.0, 0.5])),
    ("x = size(blackman(7));", "x", N(&[7.0, 1.0])),
    ("[b, a] = butter(1, 0.5); x = [b a];", "x", N(&[0.5, 0.5, 1.0, 0.0])),
    ("[b, a] = butter(2, 1, 's'); x = b;", "x", N(&[0.0, 0.0, 1.0])),
    ("[z, p, k] = butter(3, 0.4); x = size(z);", "x", N(&[3.0, 1.0])),
    ("[b, a] = butter(2, [0.2 0.6]); x = numel(a);", "x", N(&[5.0])),
    ("x = sum(fir1(10, 0.3));", "x", N(&[1.0])),
    ("x = numel(fir1(9, 0.3, 'high'));", "x", N(&[11.0])), // odd order raised to 10
    ("[bd, ad] = bilinear([1], [1 1], 0.5); x = [bd ad];", "x", N(&[0.5, 0.5, 1.0, 0.0])),
    ("[h, w] = freqz([1 1], 1, 2); x = w';", "x", N(&[0.0, std::f64::consts::FRAC_PI_2])),
    ("x = size(periodogram(randn(100, 1)));", "x", N(&[129.0, 1.0])),
    ("x = size(spectrogram(randn(1, 1000)));", "x", N(&[129.0, 8.0])),
    // ---- do…until and unwind_protect (Octave) ----
    ("k = 0; do k = k + 1; until k == 3", "k", N(&[3.0])),
    ("k = 10; do k = k + 1; until true", "k", N(&[11.0])), // the body runs at least once
    ("k = 0; c = 0; do k = k + 1; if mod(k, 2), continue, end, c = c + 1; until k >= 6", "c", N(&[3.0])),
    ("x = 0; unwind_protect, x = 1; unwind_protect_cleanup, x = x + 10; end_unwind_protect", "x", N(&[11.0])),
    ("x = 0; try, unwind_protect, error('e'); unwind_protect_cleanup, x = 5; end_unwind_protect, catch, x = x * 2; end", "x", N(&[10.0])),
    ("x = 0; for k = 1:5, unwind_protect, if k == 3, break; end, unwind_protect_cleanup, x = x + 1; end_unwind_protect, end", "x", N(&[3.0])),
    // ---- global and persistent ----
    ("global g; g = 4; x = g;", "x", N(&[4.0])),
    ("global h; x = isempty(h);", "x", B(&[1.0])), // a new global is []
    ("function r = cnt()\n persistent n\n if isempty(n), n = 0; end\n n = n + 1; r = n;\nend\ncnt(); cnt(); x = cnt();", "x", N(&[3.0])),
    ("function setg()\n global q\n q = 9;\nend\nglobal q; setg(); x = q;", "x", N(&[9.0])),
    // ---- eval, evalin, assignin, narginchk ----
    ("x = eval('1 + 2');", "x", N(&[3.0])),
    ("eval('x = 7;');", "x", N(&[7.0])),
    ("eval('error(\"no\")', 'x = 1;');", "x", N(&[1.0])),
    ("function f()\n assignin('base', 'x', 5);\nend\nf();", "x", N(&[5.0])),
    ("function r = f()\n r = evalin('caller', 'v') * 2;\nend\nv = 4; x = f();", "x", N(&[8.0])),
    ("function f(a, b)\n narginchk(2, 2);\nend\ntry, f(1), x = 0; catch e, x = e.message; end", "x", T("Not enough input arguments.")),
    ("function varargout = f(varargin)\n varargout = varargin;\nend\nx = [nargin('f'), nargout('f')];", "x", N(&[-1.0, -1.0])),
    ("x = nargin(@(a, b, c) a);", "x", N(&[3.0])),
    // ---- character matrices ----
    ("x = size(['ab'; 'cd']);", "x", N(&[2.0, 2.0])),
    ("x = size(char('a', 'bcd'));", "x", N(&[2.0, 3.0])), // padded with spaces
    ("c = char('a', 'bcd'); x = double(c(1, :));", "x", N(&[97.0, 32.0, 32.0])),
    ("s = ['ab'; 'cd']; x = s(2, :);", "x", T("cd")),
    ("s = ['ab'; 'cd']; x = s(:)';", "x", T("acbd")), // column-major
    ("s = ['ab'; 'cd']; x = class(s');", "x", T("char")),
    ("c = cellstr(char('a', 'bcd')); x = c{1};", "x", T("a")), // trailing blanks removed
    ("x = size(char({'one', 'three'}));", "x", N(&[2.0, 5.0])),
    ("x = ischar(['ab'; 'cd']);", "x", B(&[1.0])),
    ("s = ['ab'; 'cd']; s(1, 2) = 'X'; x = s(1, :);", "x", T("aX")),
    ("u = upper(['ab'; 'cd']); x = u(2, :);", "x", T("CD")),
    ("x = numel(['abc'; 'def']);", "x", N(&[6.0])),
    // ---- complex values in symbolic expressions ----
    ("syms t; x = double(subs(t^2, t, 1i));", "x", N(&[-1.0])),
    ("syms t; x = double(subs(t + 2i, t, 1));", "x", C(&[1.0], &[2.0])),
    // ---- linear algebra (phase 1b) ----
    ("x = triu(magic(3), 1);", "x", S((3, 3), &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 6.0, 7.0, 0.0])),
    ("x = tril([1 2 3; 4 5 6], -1);", "x", S((2, 3), &[0.0, 4.0, 0.0, 0.0, 0.0, 0.0])),
    ("x = kron(eye(2), [1 2]);", "x", S((2, 4), &[1.0, 0.0, 2.0, 0.0, 0.0, 1.0, 0.0, 2.0])),
    ("x = size(blkdiag(1, [2 3], [4; 5]));", "x", N(&[4.0, 4.0])),
    ("x = rref([1 2; 3 4]);", "x", N(&[1.0, 0.0, 0.0, 1.0])),
    ("[~, p] = rref([1 2 3; 2 4 6]); x = p;", "x", N(&[1.0])),
    ("x = size(null([1 2 3]));", "x", N(&[3.0, 2.0])),
    ("x = size(orth([1 1; 1 1]));", "x", N(&[2.0, 1.0])),
    ("x = null([1 1], 'r');", "x", N(&[-1.0, 1.0])),
    ("[Q, R] = qr([3 0; 4 1]); x = abs(R(1, 1));", "x", N(&[5.0])),
    ("[Q, R] = qr(ones(3, 2)); x = [size(Q) size(R)];", "x", N(&[3.0, 3.0, 3.0, 2.0])),
    ("[Q, R] = qr(ones(3, 2), 0); x = [size(Q) size(R)];", "x", N(&[3.0, 2.0, 2.0, 2.0])),
    ("[Q, R, P] = qr([1 3; 2 4]); x = P;", "x", N(&[0.0, 1.0, 1.0, 0.0])),
    ("[Q, R, p] = qr([1 3; 2 4], 0); x = p;", "x", N(&[2.0, 1.0])),
    ("x = schur([1 2; 0 3]);", "x", N(&[1.0, 0.0, 2.0, 3.0])),
    ("x = hess([1 2; 3 4]);", "x", N(&[1.0, 3.0, 2.0, 4.0])),
    ("x = sqrtm([4 0; 0 9]);", "x", N(&[2.0, 0.0, 0.0, 3.0])),
    ("x = sqrtm(-4);", "x", C(&[0.0], &[2.0])),
    ("x = logm(eye(2));", "x", N(&[0.0, 0.0, 0.0, 0.0])),
    ("x = logm([1 1; 0 1]);", "x", N(&[0.0, 0.0, 1.0, 0.0])),
    ("x = funm(zeros(2), @cos);", "x", N(&[1.0, 0.0, 0.0, 1.0])),
    ("x = givens(1, 1) * sqrt(2);", "x", N(&[1.0, -1.0, 1.0, 1.0])),
    ("x = subspace([1; 0], [1; 1]);", "x", N(&[std::f64::consts::FRAC_PI_4])),
    ("[L, D] = ldl([2 1; 1 2]); x = [L(2, 1) D(2, 2)];", "x", N(&[0.5, 1.5])),
    ("x = balance([1 0; 0 2]);", "x", N(&[1.0, 0.0, 0.0, 2.0])),
    ("x = sylvester(1, 2, 6);", "x", N(&[2.0])),
    ("x = lsqnonneg([1 0; 0 1], [2; -3]);", "x", N(&[2.0, 0.0])),
    ("x = toeplitz([1 2], [1 3]);", "x", N(&[1.0, 2.0, 3.0, 1.0])),
    ("x = hankel([1 2]);", "x", N(&[1.0, 2.0, 2.0, 0.0])),
    ("x = vander([1 2 3]);", "x", N(&[1.0, 4.0, 9.0, 1.0, 2.0, 3.0, 1.0, 1.0, 1.0])),
    ("x = compan([1 2 3]);", "x", N(&[-2.0, 1.0, -3.0, 0.0])),
    ("x = magic(4)(1, :);", "x", N(&[16.0, 2.0, 3.0, 13.0])),
    ("x = circshift([1 2 3], -1);", "x", N(&[2.0, 3.0, 1.0])),
    ("x = circshift((1:3)', 1);", "x", N(&[3.0, 1.0, 2.0])),
];

fn check(code: &str, var: &str, want: &Want) -> Result<(), String> {
    let mut it = Interpreter::new();
    it.eval("function y = plus_one_missing_ok(x)\n  y = x + 1;\nend").unwrap();
    it.eval(code).map_err(|e| e.to_string())?;
    let v = it.get_var(var).ok_or_else(|| format!("`{var}` was not set"))?;
    let close = |a: &[f64], b: &[f64]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.is_nan() && y.is_nan()) || x == y || (x - y).abs() < 1e-9);
    let ok = match (want, v) {
        (N(w), Value::Num(m) | Value::Bool(m)) => close(&m.data, w),
        (S(shape, w), Value::Num(m) | Value::Bool(m)) => (m.rows, m.cols) == *shape && close(&m.data, w),
        (B(w), Value::Bool(m)) => close(&m.data, w),
        (T(w), Value::Str(s) | Value::Char(s)) => s == w,
        (C(re, im), Value::Complex(z)) => close(&z.re.data, re) && close(&z.im.data, im),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("got {}", v.display(var).trim_end()))
    }
}

#[test]
fn octave_compatibility() {
    let failures: Vec<String> = CASES
        .iter()
        .filter_map(|(code, var, want)| check(code, var, want).err().map(|e| format!("  {code:?}\n    {e}")))
        .collect();
    assert!(failures.is_empty(), "{} of {} cases differ from Octave:\n{}", failures.len(), CASES.len(), failures.join("\n"));
}
