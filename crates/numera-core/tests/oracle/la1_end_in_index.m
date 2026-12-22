% LA-1: `end` inside brackets and parentheses of an index
% check: a b c d e
x = 1:5;
a = x([1 end]);
b = x((end + 1) / 2);
A = magic(4);
c = A(end, [1 end]);
d = x;
d([1 end]) = 0;
e = x(min(end, 10));
