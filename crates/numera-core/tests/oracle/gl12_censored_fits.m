% GL-12: fits of right-censored data with frequencies (statistics package)
% octave-pkg: statistics
% check: a b c d e f
% matlab: e   (Octave's censored normfit, which lognfit calls on log(x), lets fminsearch take sigma below 0, where erfc gives the cdf instead of the survival function: here it returns 1.176 -0.301; the maximum likelihood fit is 1.405 0.505, checked with SciPy)
% (normfit and lognfit get columns: Octave's ecdf makes the data a column and then needs the
% censoring and frequencies to have that same size; the iterative fits are rounded to 3 decimals: Octave's searches stop earlier than Numera's)
x = [2.1 3.4 1.7 5.6 4.2 6.8 3.9 2.8 7.5 4.6];
cens = [0 0 0 1 0 1 0 0 1 0];
freq = [1 2 1 1 1 1 3 1 1 1];
[mu, muci] = expfit(x, 0.05, cens, freq); a = [mu muci'];
[m, s] = normfit(x(:), 0.05, cens(:), freq(:)); b = round([m s] * 1e3) / 1e3;
c = round(wblfit(x, 0.05, cens, freq) * 1e3) / 1e3;
d = round(gamfit(x, 0.05, cens, freq) * 1e3) / 1e3;
e = round(lognfit(x(:), 0.05, cens(:), freq(:)) * 1e3) / 1e3;
[m2, s2] = normfit([1 2 4], 0.05, [], [2 1 3]); f = [m2 s2];
