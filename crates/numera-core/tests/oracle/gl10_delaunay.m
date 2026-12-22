% GL-10: 3-D Delaunay triangulations (the order of the tetrahedra can differ, so compare
% sorted rows of a unique triangulation and the volume of a grid's)
% check: a b c
a = sortrows(sort(delaunayn([0 0 0; 1 0 0; 0 1 0; 0 0 1; 0.8 0.8 0.9]), 2));
[X, Y, Z] = meshgrid(0:2, 0:1, 0:3);
P = [X(:) Y(:) Z(:)];
T = delaunay(X(:), Y(:), Z(:));
v = 0;
for k = 1:size(T, 1)
  v = v + abs(det(P(T(k, 2:4), :) - P(T(k, 1), :))) / 6;
end
b = v;
c = size(T, 2);
