% GL-5: everyday numeric functions added in round 4
% octave-pkg: statistics   (Octave has ismissing, rmmissing and fillmissing there)
% check: a b c d e f g h k l m n o p q r s
% matlab: h s   (Octave may lack islocalmax, and its bounds may differ)
a = rescale([2 4 6], -1, 1);
b = normalize([1 2; 3 6], 'range');
c = vecnorm([3 1; 4 1]);
d = issorted([1 2 2 5]);
e = perms([1 2 3]);
f = ismissing([1 NaN 3]);
g = rmmissing([1 2; NaN 3; 4 5]);
h = islocalmax([1 3 2 5 4]);
k = detrend([1 2 4]);
l = cbrt(-27);
m = sinc([0 0.5]);
n = polyvalm([1 0 -1], [1 2; 0 3]);
o = normalize([1 2 3]);
p = fillmissing([NaN 1 NaN NaN 4 NaN], 'linear');
q = fillmissing([NaN 1 NaN 4 NaN], 'previous');
r = mad([1 2 3 4 100], 1);
s = bounds([4 NaN 1 7]);
