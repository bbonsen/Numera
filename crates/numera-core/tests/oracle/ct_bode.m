% CT: frequency response and scale (review CT-1, CT-3, CT-4)
% octave-pkg: control
% check: m m10 p10 e
% matlab: p10   (Octave may give the phase on another 360° branch)
[m, p] = bode(tf(1, [1 1]), [0.1 1 10]);
m = m(:);
S = ss(tf(1, poly(-(1:10))));
[m10, p10] = bode(S, [0.5 10 20]);
m10 = m10(:) ./ [1e-6; 1e-11; 1e-14];
p10 = p10(:);
e = max(abs(sort(real(pole(S))) + (10:-1:1)')) < 1e-6;
