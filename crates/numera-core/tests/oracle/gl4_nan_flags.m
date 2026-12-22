% GL-4: "omitnan" on mean, median, std and var (Octave 8 has these)
% check: b c d
x = [1 NaN 3];
b = mean(x, 'omitnan');
c = median(x, 'omitnan');
d = [std(x, 'omitnan') var(x, 'omitnan')];
