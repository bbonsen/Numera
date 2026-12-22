% LA-5: norm without overflow or underflow
% check: a b
a = norm([1e200 1e200]);
b = norm([1e-200 1e-200]);
