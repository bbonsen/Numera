% IP: interpolation and fitting
% check: a b c d e f g h k pp q r s t u
% matlab: k   (Octave's interp2 "cubic" is pchip; MATLAB's is cubic convolution)
x = 0:4; y = [0 1 4 9 16];
a = interp1(x, y, [0.5 2.5 3.75]);
b = interp1(x, y, [0.5 2.5], 'nearest');
c = interp1(x, y, [0.5 2.5 3.75], 'spline');
d = interp1(x, y, [0.5 2.5 3.75], 'pchip');
e = interp1(x, y, [-1 5]);
f = interp1(x, y, [-1 5], 'linear', 'extrap');
g = interp1(x, y, 7, 'linear', 0);
[X, Y] = meshgrid(0:3, 0:2); Z = X.^2 + Y;
h = interp2(X, Y, Z, [0.5 2.5], [1.5 0.5]);
k = interp2(X, Y, Z, 1.5, 1.5, 'cubic');
pp = ppval(spline(x, y), [0.25 3.5]);
q = round(polyfit(x, y, 2) * 1e9) / 1e9;   % exact fit: round-off near 0 differs
r = polyval([1 2 3], [0 1 2]);
[X3, Y3, Z3] = ndgrid(0:2, 0:2, 0:2); V = X3 + 2*Y3 + 3*Z3;
s = interpn(X3, Y3, Z3, V, 0.5, 1.5, 1);
t = pchip(x, y, 1.5);
u = interp1([1 2 3], [10 20 30; 1 2 3]', 2.5);
