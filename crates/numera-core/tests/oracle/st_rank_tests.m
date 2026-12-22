% ST: rank tests
% octave-pkg: statistics
% check: a b c d
% matlab: a b c d   (Octave's statistics package may pick the exact or the normal method differently)
a = ranksum([1 2 3], [4 5 6]);
b = ranksum([1 2 3 7 9 11 2.5 8 4 6 13], [4 5 6 10 12 14 15 16 17 18 3]);
c = signrank([1 2 3 4 5]);
d = signrank([5 7 3 9 6 8], [4 5 3 6 7 5]);
