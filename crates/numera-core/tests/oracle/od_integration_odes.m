% OD: integration, ODE solvers and root finding (accuracy checked against closed forms)
% check: a b c d e f g h k l m
% matlab: h   (Octave's ode15s needs SUNDIALS, which the CI's Octave build lacks; the stiff solvers are checked in crates/numera-sim/tests/lang_ode.rs)
a = integral(@(x) exp(-x.^2), -Inf, Inf) - sqrt(pi);
a = abs(a) < 1e-9;
b = abs(quadgk(@(x) 1 ./ sqrt(x), 0, 1) - 2) < 1e-9;
c = abs(integral2(@(x, y) x .* y, 0, 1, 0, 2) - 1) < 1e-9;
d = trapz([1 2 3 4]);
e = cumtrapz([1 2 3 4]);
opts = odeset('RelTol', 1e-10, 'AbsTol', 1e-12);
[t, y] = ode45(@(t, y) -2 * y, [0 1], 1, opts);
f = abs(y(end) - exp(-2)) < 1e-7;
[t, y] = ode23(@(t, y) [y(2); -y(1)], [0 pi], [0; 1], opts);
g = max(abs(y(end, :) - [0 -1])) < 1e-6;
[t, y] = ode15s(@(t, y) [-1000 * (y(1) - cos(t)); 0], [0 1], [1; 0], odeset('RelTol', 1e-8, 'AbsTol', 1e-10));
h = abs(y(end, 1) - cos(1)) < 1e-3;
[t, y] = ode45(@(t, y) y, [0 0.5 1], 1, opts);
k = [numel(t) abs(y(end) - exp(1)) < 1e-7];
l = abs(fzero(@cos, 1) - pi / 2) < 1e-12;
m = abs(fminsearch(@(x) (x(1) - 1)^2 + (x(2) + 2)^2, [0 0]) - [1 -2]) < 1e-3;
