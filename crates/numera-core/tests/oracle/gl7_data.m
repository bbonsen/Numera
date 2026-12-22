% GL-7: data analysis added in round 6 (Octave core and its statistics package)
% octave-pkg: statistics
% check: a b c d e f g h
% matlab: f   (multcompare after kruskalwallis: Octave's statistics package may scale the ranks its own way)
a = sortrows(sort(delaunay([0 1 0 1 0.4], [0 0 1 1 0.6]), 2));
pd = fitdist([0.8 1.9 2.4 3.1 4.7 1.2 2.2]', 'Normal'); b = [pd.mu pd.sigma];
ci = paramci(pd); c = ci(:)';
pg = fitdist([0.8 1.9 2.4 3.1 4.7 1.2 2.2]', 'Gamma'); d = round(pg.ParameterValues * 1e6) / 1e6;
pp = makedist('Poisson', 'lambda', 3); e = [pdf(pp, 2) cdf(pp, 2) icdf(pp, 0.5) mean(pp)];
[~, ~, st] = kruskalwallis(1:9, [1 1 1 2 2 2 3 3 3], 'off'); f = multcompare(st, 'Display', 'off', 'CriticalValueType', 'bonferroni');
g = [pdf('Normal', 0, 0, 1) cdf('Exponential', 1, 2) icdf('Normal', 0.975, 0, 1)];
pw = fitdist([0.8 1.9 2.4 3.1 4.7 1.2 2.2]', 'Weibull'); h = round(pw.ParameterValues * 1e5) / 1e5;
