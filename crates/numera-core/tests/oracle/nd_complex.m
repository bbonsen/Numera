% N-D complex arrays
% check: s w p c
w = reshape(1:8, 2, 2, 2) * 1i + 1;
s = size(w);
w = w(:, :, 2) .* [1 2; 3 4];
p = permute(reshape(1:8, 2, 2, 2) * 1i, [3 1 2]);
c = cat(3, [1i 2], [3 4i]);
