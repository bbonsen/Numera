% GL-6: data analysis added in round 5 that Octave lacks or defines differently
% (findpeaks is in Octave's signal package with other options; smoothdata, isoutlier,
% filloutliers and histcounts2 may be missing). The values are MATLAB's, worked out by hand.
% octave-pkg: signal
% check: a b c d e f g h k
% matlab: a b c d e f g h k   (see above)
[pk, lc] = findpeaks([1 3 2 5 4]); a = [pk lc];
[pk, lc, w, p] = findpeaks([0 4 1 3 0 5 2], 'MinPeakProminence', 2.5); b = [lc w p];
c = smoothdata([1 5 NaN 3 9], 'movmedian', 3);
d = smoothdata([1 4 9 16 25 36], 'loess', 5);
[tf, lo, up, ce] = isoutlier([1 2 3 2 50]); e = [tf lo up ce];
f = isoutlier([1 2 3 4 50 6 7 8 9], 'movmedian', 5);
g = filloutliers([1 2 3 2 50], 'linear');
h = histcounts2([1 2 2], [1 1 2], [0 1.5 3], [0 1.5 3]);
k = isoutlier([1 2 3 2 50 2 3 1], 'grubbs');
