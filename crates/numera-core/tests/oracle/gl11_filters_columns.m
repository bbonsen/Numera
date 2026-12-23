% GL-11: median and Savitzky-Golay filters on the columns or rows of a matrix (signal package)
% octave-pkg: signal
% check: a b c d
X = [2 5 3 8 7 4 9 1 6 3; 1 4 1 5 9 2 6 5 3 5]';
a = medfilt1(X);
b = medfilt1(X, 5);
c = medfilt1(X', 3, [], 2);
d = sgolayfilt(X, 2, 7);
