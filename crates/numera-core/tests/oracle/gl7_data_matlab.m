% GL-7: data analysis added in round 6 that Octave lacks or defines differently
% (scatteredInterpolant and griddata "natural"/"cubic" are missing; Octave's resample designs
% its filter differently; isoutlier "gesd", smoothdata "rlowess" and fitlm on a rank-deficient
% design may be missing). The values are MATLAB's: SciPy's matching routines and hand work.
% octave-pkg: signal
% check: a b c d e f g h
% matlab: a b c d e f g h   (see above)
F = scatteredInterpolant([0 1 0 1 0.4]', [0 0 1 1 0.6]', [0 1 1 2 1.2]'); a = F([0.5 2], [0.5 0.5]);
F.Method = 'natural'; b = F(0.5, 0.5);
x0 = [0 1 0 1 0.3 0.7 0.45 0.2 0.85]; y0 = [0 0 1 1 0.4 0.2 0.75 0.9 0.6];
c = griddata(x0, y0, sin(3*x0) + y0.^2, [0.5 0.1], [0.5 0.8], 'cubic');
d = griddata([0 1 0 1], [0 0 1 1], [1 2 3 4], 0.5, 0.5, 'natural');
y = resample(sin(0.3*(1:20)) + 0.1*(1:20), 3, 2); e = y([1 2 7 30]);
f = isoutlier([2 3 2.5 2.8 30 2.9 3.1 -20 2.7 2.6 2.4 3.0], 'gesd');
g = round(smoothdata([1 2 3 50 5 6 7 8 9 10], 'rlowess', 5) * 1e9) / 1e9;
m = fitlm([1 2 3 4 5 6; 2 4 6 8 10 12; 1 0 1 0 1 1]', [1.1 2.3 2.9 4.2 5.1 5.8]'); h = [m.Coefficients.Estimate' m.DFE];
