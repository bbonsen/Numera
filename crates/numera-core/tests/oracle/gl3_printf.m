% GL-3: printf conversions
% check: a b c d e f g
% matlab: f   (Octave prints a non-integer %d as 1.5, MATLAB as 1.500000e+00)
a = sprintf('%x', 255);
b = sprintf('%X|%o', 255, 8);
c = sprintf('%*d|', 5, 42);
d = sprintf('%.*f', 2, pi);
e = sprintf('%+d', 5);
f = sprintf('%d', 1.5);
g = sprintf('%s', 65);
