% GL-11: fit functions on the columns of a matrix, and binofit's shapes (statistics package)
% octave-pkg: statistics
% check: a b c d e f
X = [0.8 2.1; 1.9 3.3; 2.4 1.7; 3.1 2.9; 4.7 4.2; 1.2 0.6];
[m, s, mc, sc] = normfit(X); a = [m; s; mc; sc];
[mu, muci] = expfit(X); b = [mu; muci];
[l, lc] = poissfit([2 3; 1 4; 0 2; 5 1]); c = [l; lc];
[p, pc] = binofit([7; 0; 20], 20); d = [p pc];
q = binofit(3, [10 20 30]); e = q;
f = raylfit(X(:, 1));
