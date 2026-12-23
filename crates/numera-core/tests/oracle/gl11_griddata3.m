% GL-11: griddata in 3-D, at points inside the convex hull
% check: a b
% matlab: a b   (the values agree; Octave returns a column, MATLAB gives vq the size of xq, here a row)
i = (1:30)';
x = mod(i*0.618034, 1); y = mod(i*0.414214, 1); z = mod(i*0.732051, 1);
v = sin(3*x) + y.^2 - z;
xq = [0.5 0.3 0.7 0.2]; yq = [0.5 0.6 0.2 0.4]; zq = [0.5 0.4 0.6 0.3];
a = griddata(x, y, z, v, xq, yq, zq);
b = griddata(x, y, z, v, xq, yq, zq, "nearest");
