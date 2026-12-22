% LA-6: smaller differences from MATLAB
% check: m s r q eq A k t u
m = median([3 1 2 NaN]);
s = 1 / sum([]);
for k = 1:1e12
  if k == 3, break; end
end
q = 0:0.1:0.3;
eq = q(end) == 0.3;
r = numel(q);
A = magic(3);
A = A(logical([1 0 1]));
t = sprintf('%d', 'a');
u = sum([1 2 3], 1e308);
