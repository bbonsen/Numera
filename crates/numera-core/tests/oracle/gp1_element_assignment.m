% GP-1: element assignment into cell, struct and integer arrays
% check: a b x y n
c = cell(1, 3);
for k = 1:3
  c{k} = k * 10;
end
c{end + 1} = 7;
a = [c{:}];
s = struct('a', {1, 2});
s(2).a = 22;
b = [s.a];
x = int8([1 2 3]);
y = x;
x(2) = 300;
v = 1:10;
v(mod(v, 2) == 0) = [];
n = numel(v);
