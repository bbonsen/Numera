% GL-4: "omitnan"/"includenan" on sum, min and max
% check: a e
% matlab: a e   (Octave 8 does not take these flags on sum, min and max)
x = [1 NaN 3];
a = sum(x, 'omitnan');
e = max(x, [], 'includenan');
