% GL-9: del2, coordinate conversions, polygons and signal helpers that Octave core has
% check: a b c d e f g h k m n p q
a = del2([1 4 9 16 25]);
[X, Y] = meshgrid(-2:2, -1:2);
b = del2(X.^3 + Y.^2);
c = del2([1 4 9 16 25], [0 1 3 4 6]);
[t, r] = cart2pol([1 0 -1], [1 2 0]);
d = [t r];
[x, y, z] = sph2cart(pi/4, pi/6, 2);
e = [x y z];
f = polyarea([0 0; 2 1; 2 1; 0 0], [0 0; 0 0; 2 3; 2 3]);
g = double(inpolygon([0.5 2 0.25], [0.5 2 0.75], [0 1 1 0], [0 0 1 1]));
xs = [0 1 0 1 0.5 0.3]; ys = [0 0 1 1 0.5 0.2];
k = convhull(xs, ys);
h = polyarea(xs(k), ys(k));
m = dsearchn([0 0; 1 1; 2 0], [0.9 0.8; 2 2])';
n = unwrap([0 3 -3 -0.5 2.5]);
p = interpft([1 2 3 4 5 6]', 4)';
q = [quadl(@(t) t.^2, 0, 1) dblquad(@(u, v) u.*v, 0, 1, 0, 2)];
