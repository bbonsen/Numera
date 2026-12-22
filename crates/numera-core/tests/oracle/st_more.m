% ST: kruskalwallis and distances (Octave's statistics package)
% octave-pkg: statistics
% check: a b c d
a = kruskalwallis([1 2 3 4 5 6], [1 1 2 2 3 3], 'off');
b = pdist([0 0; 3 4; 6 8]);
c = squareform([5 10 5]);
d = pdist2([0 0], [3 4; 6 8]);
