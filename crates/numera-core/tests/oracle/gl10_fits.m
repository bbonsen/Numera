% GL-10: the older fit functions (Octave's statistics package)
% octave-pkg: statistics
% check: a b c d e f g h
% matlab: g   (Octave's wblfit stops its search near 1e-6; the likelihood equation gives 2.64013381792713 2.07894009065884)
x = [0.8 1.9 2.4 3.1 4.7 1.2 2.2];
[m, s, mc, sc] = normfit(x); a = [m s mc' sc'];
[mu, muci] = expfit(x); b = [mu muci'];
[l, lc] = poissfit([2 3 1 4 0 2]); c = [l lc'];
[p, pc] = binofit([7 0 20], 20); d = [p pc(:)'];
[pl, plc] = lognfit(x); e = [pl plc(:)'];
f = gamfit(x);
g = wblfit(x);
h = raylfit(x);
