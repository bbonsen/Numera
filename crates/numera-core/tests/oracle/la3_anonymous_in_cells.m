% LA-3: an anonymous function followed by a space inside {} or []
% check: a b n
c = {@(x) x + 1, 2};
a = c{1}(3);
f = {@(x) x.^2, @(x) sin(x)};
b = f{1}(3) + f{2}(0);
n = numel(c);
