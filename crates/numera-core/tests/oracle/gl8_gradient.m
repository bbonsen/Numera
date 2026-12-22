% GL-8: the numeric gradient (Octave core has it)
% check: a b c d e f g h
a = gradient([1 4 9 16]);
b = gradient([1 4 9 16]', 2);
c = gradient([1 4 9 16], [0 1 3 4]);
[d, e] = gradient(magic(3));
[f, g] = gradient([1 2 4; 3 5 9], 2, [0; 4]);
[~, ~, h] = gradient(cat(3, [1 2; 3 4], [5 7; 9 11]));
