% GL-10: median and Savitzky-Golay filters (Octave's signal package)
% octave-pkg: signal
% check: a b c d e
x = [2 5 3 8 7 4 9 1 6 3 5 2];
a = medfilt1(x);
b = medfilt1(x, 5);
c = sgolayfilt(x, 2, 5);
d = sgolayfilt(x', 3, 7)';
B = sgolay(2, 5); e = B(3, :);
