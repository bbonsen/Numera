// Function examples for the help's function pages: optimization & root finding, polynomials & fitting, interpolation.
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<!-- Optimization & root finding -->
<pre class="ex" data-fn="fzero">f = @(x) cos(x) - x;
x = fzero(f, [0 1])
f(x)</pre>
<pre class="out">x = 0.7391
ans = 1.1102e-16</pre>
<pre class="ex" data-fn="fzero">% the depth at which a 2 m diameter tank holds 1 m^3 per metre of length
area = @(h) acos(1 - h) - (1 - h) .* sqrt(2*h - h.^2);
h = fzero(@(h) area(h) - 1, 1)</pre>
<pre class="out">h = 0.7105</pre>
<pre class="ex" data-fn="fminbnd">% the box of largest volume folded from a 1 x 1 sheet, cutting squares of side x
[x, negv] = fminbnd(@(x) -x .* (1 - 2*x).^2, 0, 0.5);
printf("cut %.4f, volume %.5f\\n", x, -negv)</pre>
<pre class="out">cut 0.1667, volume 0.07407</pre>
<pre class="ex" data-fn="fminsearch">rosen = @(x) 100*(x(2) - x(1)^2)^2 + (1 - x(1))^2;
[x, fval] = fminsearch(rosen, [-1.2 1]);
printf("x = [%.4f %.4f], f = %.2g\\n", x(1), x(2), fval)</pre>
<pre class="out">x = [1.0000 1.0000], f = 8.2e-10</pre>
<pre class="ex" data-fn="fminunc">f = @(x) (x(1) - 1)^2 + 3*(x(2) + 2)^2 + x(1)*x(2);
[x, fval] = fminunc(f, [0; 0])</pre>
<pre class="out">x =

    2.1818
   -2.3636

fval = -3.3636</pre>
<pre class="ex" data-fn="fsolve">% where the circle x^2 + y^2 = 4 meets the curve y = exp(x)
F = @(v) [v(1)^2 + v(2)^2 - 4; v(2) - exp(v(1))];
v = fsolve(F, [1; 1])
F(v)'</pre>
<pre class="out">v =

   0.6393
   1.8951

ans =

    3.5527e-15   -2.8866e-15</pre>
<pre class="ex" data-fn="lsqnonlin">% fit y = a exp(b t) to noise-free samples, minimizing the residuals
t = (0:0.5:3)';
y = 2.5 * exp(-0.7 * t);
p = lsqnonlin(@(p) p(1) * exp(p(2) * t) - y, [1; -1])</pre>
<pre class="out">p =

    2.5000
   -0.7000</pre>
<pre class="ex" data-fig="fn-lsqcurvefit">t = (0:0.25:4)';
y = 3 * (1 - exp(-1.3 * t)) + 0.05 * sin(7 * t);   % measured step response
model = @(p, t) p(1) * (1 - exp(-p(2) * t));
p = lsqcurvefit(model, [1; 1], t, y)
tt = linspace(0, 4, 200);
plot(t, y, "o", tt, model(p, tt), "-")
legend("data", "fit"); xlabel("t"); title("K (1 - e^{-a t}) fitted")</pre>
<pre class="out">p =

   3.0037
   1.2967</pre>
<pre class="ex" data-fn="linprog">% maximize 3x + 5y with x &lt;= 4, 2y &lt;= 12, 3x + 2y &lt;= 18, x, y &gt;= 0
f = [-3; -5];
A = [1 0; 0 2; 3 2];  b = [4; 12; 18];
[x, fval] = linprog(f, A, b, [], [], [0; 0], [])</pre>
<pre class="out">x =

   2
   6

fval = -36</pre>
<pre class="ex" data-fn="quadprog">% the point of the plane x + y + z = 1 nearest to (1, 2, 3)
H = 2 * eye(3);  f = -2 * [1; 2; 3];
x = quadprog(H, f, [], [], [1 1 1], 1)</pre>
<pre class="out">x =

   -0.6667
    0.3333
    1.3333</pre>
<pre class="ex" data-fn="fmincon">% the largest rectangle area x*y inside the ellipse x^2/4 + y^2 = 1 (one quarter)
nonlcon = @(v) deal(v(1)^2/4 + v(2)^2 - 1, []);
v = fmincon(@(v) -v(1) * v(2), [1; 0.5], [], [], [], [], [0; 0], [], nonlcon)</pre>
<pre class="out">v =

   1.4142
   0.7071</pre>
<pre class="ex" data-fn="intlinprog">% a knapsack: values 10, 13, 7, 8, weights 5, 7, 3, 4, capacity 12; take each item at most once
v = [10 13 7 8];  w = [5 7 3 4];
x = intlinprog(-v', 1:4, w, 12, [], [], zeros(4, 1), ones(4, 1));
printf("take %s: value %g, weight %g\\n", mat2str(x'), v * x, w * x)</pre>
<pre class="out">take [1 0 1 1]: value 25, weight 12</pre>
<pre class="ex" data-fn="fminimax">% the point whose largest distance to three points is smallest
P = [0 0; 4 0; 1 3];
d = @(x) sqrt(sum((P - x').^2, 2));
[x, fval, maxd] = fminimax(d, [1; 1]);
printf("x = [%.4f %.4f], largest distance %.4f\\n", x, maxd)</pre>
<pre class="out">x = [2.0000 1.0000], largest distance 2.2361</pre>
<pre class="ex" data-fn="fgoalattain">% two objectives, goals 1 and 1, weighted equally
fun = @(x) [x(1)^2 + x(2)^2; (x(1) - 2)^2 + x(2)^2];
[x, fval, gamma] = fgoalattain(fun, [0; 0], [1; 1], [1; 1]);
printf("x = [%.4f %.4f], objectives %.4f %.4f, gamma %.2g\\n", abs(x), fval, abs(gamma))</pre>
<pre class="out">x = [1.0000 0.0000], objectives 1.0000 1.0000, gamma 0</pre>
<pre class="ex" data-fn="optimset">opts = optimset("TolX", 1e-12, "Display", "off");
x = fzero(@(x) x^3 - 2, 1, opts);
printf("%.12f\\n", x)</pre>
<pre class="out">1.259921049895</pre>
<pre class="ex" data-fn="optimget">opts = optimset("TolX", 1e-10, "MaxIter", 50);
optimget(opts, "TolX")
optimget(opts, "TolFun", 1e-6)   % a default for an option not set</pre>
<pre class="out">ans = 1.0000e-10
ans = 1.0000e-6</pre>
<pre class="ex" data-fn="optimoptions">opts = optimoptions("fminunc", "OptimalityTolerance", 1e-10, "Display", "off");
x = fminunc(@(x) (x - 3)^4 + x^2, 1, opts);
printf("%.8f\\n", x)</pre>
<pre class="out">1.99999999</pre>

<!-- Polynomials & fitting -->
<pre class="ex" data-fn="poly">p = poly([1 2 3])          % (x - 1)(x - 2)(x - 3)
poly([2 1; 1 2])            % characteristic polynomial of a matrix</pre>
<pre class="out">p =

    1   -6   11   -6

ans =

    1   -4    3</pre>
<pre class="ex" data-fn="roots">r = roots([1 -6 11 -6])
roots([1 0 1])              % complex roots of x^2 + 1</pre>
<pre class="out">r =

        3
        2
   1.0000

ans =

   0 + 1i
   0 - 1i</pre>
<pre class="ex" data-fig="fn-polyval">p = [1 -3 0 2];             % x^3 - 3x^2 + 2
polyval(p, 2)
x = linspace(-1.5, 3, 200);
plot(x, polyval(p, x)); grid on
title("x^3 - 3x^2 + 2"); xlabel("x")</pre>
<pre class="out">ans = -2</pre>
<pre class="ex" data-fig="fn-polyfit">x = 0:0.5:5;
y = [1.0 1.8 3.1 4.2 5.4 6.1 7.4 8.0 9.3 9.9 11.2];
p = polyfit(x, y, 1)                    % slope and intercept
q = polyfit(x, y, 2);
xx = linspace(0, 5, 100);
plot(x, y, "o", xx, polyval(p, xx), "-", xx, polyval(q, xx), "--")
legend("data", "line", "parabola"); title("polyfit")</pre>
<pre class="out">p =

   2.0291   1.0545</pre>
<pre class="ex" data-fn="polyder">p = [1 -3 0 2];
polyder(p)                   % 3x^2 - 6x
polyder([1 1], [1 -1])       % derivative of the product (x + 1)(x - 1)</pre>
<pre class="out">ans =

    3   -6    0

ans =

   2   0</pre>
<pre class="ex" data-fn="polyint">p = [3 0 -2];                % 3x^2 - 2
P = polyint(p)
diff(polyval(P, [0 2]))      % the integral from 0 to 2</pre>
<pre class="out">P =

    1    0   -2    0

ans = 4</pre>
<pre class="ex" data-fn="conv">conv([1 1], [1 -1])          % (x + 1)(x - 1) = x^2 - 1
conv([1 2 1], [1 1])</pre>
<pre class="out">ans =

    1    0   -1

ans =

   1   3   3   1</pre>
<pre class="ex" data-fn="deconv">[q, r] = deconv([1 0 0 -1], [1 -1])   % (x^3 - 1) / (x - 1)</pre>
<pre class="out">q =

   1   1   1

r =

   0   0   0   0</pre>
<pre class="ex" data-fn="residue">% (s + 3) / (s^2 + 3 s + 2) = 2/(s + 1) - 1/(s + 2)
[r, p, k] = residue([1 3], [1 3 2])</pre>
<pre class="out">r =

   -1
    2

p =

   -2
   -1

k = [](0×0)</pre>

<!-- Interpolation -->
<pre class="ex" data-fig="fn-interp1">x = 0:5;
y = [0 0.8 0.9 0.1 -0.8 -1.0];
xq = 0:0.1:5;
plot(x, y, "o", xq, interp1(x, y, xq), "-", xq, interp1(x, y, xq, "spline"), "--", xq, interp1(x, y, xq, "previous"), ":")
legend("data", "linear", "spline", "previous"); title("interp1 methods")</pre>
<pre class="ex" data-fn="interp1">interp1([1 2 3], [10 20 40], 2.5)
interp1([1 2 3], [10 20 40], 4, "linear", "extrap")</pre>
<pre class="out">ans = 30
ans = 60</pre>
<pre class="ex" data-fig="fn-interp2">[X, Y] = meshgrid(0:3);
Z = [0 1 2 3; 1 2 3 2; 2 3 2 1; 3 2 1 0];
[Xq, Yq] = meshgrid(0:0.1:3);
Zq = interp2(X, Y, Z, Xq, Yq, "cubic");
surf(Xq, Yq, Zq)
title("interp2, cubic, from a 4 x 4 grid")
interp2(X, Y, Z, 1.5, 0.5)</pre>
<pre class="out">ans = 2</pre>
<pre class="ex" data-fn="interp3">[X, Y, Z] = meshgrid(0:2);
V = X.^2 + Y + 2*Z;
interp3(X, Y, Z, V, 0.5, 1, 1.5)     % linear between the samples
interp3(X, Y, Z, V, 0.5, 1, 1.5, "cubic")</pre>
<pre class="out">ans = 4.5000
ans = 4.2500</pre>
<pre class="ex" data-fn="interpn">[X1, X2] = ndgrid(0:4, 0:2);
V = X1 .* X2;
interpn(X1, X2, V, 2.5, 1.5)</pre>
<pre class="out">ans = 3.7500</pre>
<pre class="ex" data-fig="fn-spline">x = 0:pi/4:2*pi;
y = sin(x);
xx = linspace(0, 2*pi, 200);
plot(x, y, "o", xx, spline(x, y, xx), "-", xx, sin(xx), ":")
legend("samples", "spline", "sin"); title("spline through 9 samples")
max(abs(spline(x, y, xx) - sin(xx)))</pre>
<pre class="out">ans = 0.0077</pre>
<pre class="ex" data-fig="fn-pchip">x = [1 2 3 4 5 6];
y = [1 1 2 6 6 6];          % a step: pchip keeps it monotone
xx = linspace(1, 6, 200);
plot(x, y, "o", xx, pchip(x, y, xx), "-", xx, spline(x, y, xx), "--")
legend("data", "pchip", "spline"); title("pchip does not overshoot")</pre>
<pre class="ex" data-fig="fn-makima">x = [1 2 3 4 5 6 7];
y = [0 0 0 1 1 1 1];
xx = linspace(1, 7, 200);
plot(x, y, "o", xx, makima(x, y, xx), "-", xx, spline(x, y, xx), "--")
legend("data", "makima", "spline"); title("makima")</pre>
<pre class="ex" data-fn="ppval">pp = spline(0:3, [0 1 8 27]);   % samples of x^3
ppval(pp, [0.5 1.5 2.5])</pre>
<pre class="out">ans =

    0.1250    3.3750   15.6250</pre>
<pre class="ex" data-fn="mkpp">% |x| on [-1, 1] as two pieces: -x on [-1, 0] and x on [0, 1]
pp = mkpp([-1 0 1], [-1 1; 1 0]);
ppval(pp, [-0.5 0 0.25 1])</pre>
<pre class="out">ans =

   0.5000        0   0.2500        1</pre>
<pre class="ex" data-fn="unmkpp">pp = spline(0:2, [0 1 0]);
[breaks, coefs, pieces, order] = unmkpp(pp)</pre>
<pre class="out">breaks =

   0   1   2

coefs =

    0   -1    2    0
    0   -1    0    1

pieces = 2
order = 4</pre>
<pre class="ex" data-fn="griddedInterpolant">F = griddedInterpolant(0:4, [0 1 4 9 16], "spline");
F([0.5 2.5 3.75])</pre>
<pre class="out">ans =

    0.2500    6.2500   14.0625</pre>
<pre class="ex" data-fn="griddedInterpolant">[X, Y] = ndgrid(0:2, 0:3);
F = griddedInterpolant(X, Y, X + 10*Y);
F(1.5, 2.25)</pre>
<pre class="out">ans = 24</pre>
`);
