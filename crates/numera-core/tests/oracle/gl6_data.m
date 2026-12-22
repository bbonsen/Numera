% GL-6: data analysis added in round 5 (Octave's statistics package)
% octave-pkg: statistics
% check: a b c d e f g h k l
% matlab: l   (Tukey-Kramer p-values: Octave's statistics package computes the studentized range its own way)
[~, ~, l1] = pca([1 2; 2 4; 3 6.5; 4 7]); a = l1;
[~, ~, ~, t2, ex] = pca([1 2; 2 4; 3 6.5; 4 7]); b = [t2; ex];
c = abs(pca([1 2 0; 2 4 1; 3 6.5 1; 4 7 3]));
d = mvnpdf([0 0; 1 2], [1 1], [2 0.5; 0.5 1]);
[idx, C] = kmeans([0; 0.1; 10; 10.2], 2, 'Start', [0; 10]); e = [idx; C];
f = griddata([0 1 0.1 0.9 0.5], [0 0.1 1 0.9 0.4], [0 1.1 1.01 1.71 0.65], [0.5 0.6 0.3], [0.4 0.5 0.2]);
g = griddata([0 1 0 1], [0 0 1 1], [1 2 3 4], [0.2 0.9], [0.1 0.8], 'nearest');
h = griddata([0 1 0 1 0.5], [0 0 1 1 0.5], [0 1 1 2 1], [0.25 0.7], [0.75 0.1], 'v4');
[~, ~, st] = anova1([1 2 3; 2 3 4; 3 4 6], [], 'off');
k = multcompare(st, 'CriticalValueType', 'bonferroni', 'Display', 'off');
k = k(:, 1:6);   % newer Octave statistics packages add two columns (t statistic, df); MATLAB has six
l = multcompare(st, 'Display', 'off');
