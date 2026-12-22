% CT: control toolbox (Octave's control package)
% octave-pkg: control
% check: dc pl zr dcs pls fb wg gm pm wp ys K dd pd pt dt big small fr ev
% matlab: gm wg   (a gain margin at 0 rad/s: MATLAB reports Gm = 2 there, review CT-2)
% matlab: ev   (the control package has freqresp but no evalfr)
G = tf(1, [1 3 2]);
dc = dcgain(G);
pl = sort(pole(G));
zr = zero(tf([1 2], [1 4 3]));
S = ss(G);
dcs = dcgain(S);
pls = sort(real(pole(S)));
fb = dcgain(feedback(tf(10, [1 1]), 1));
[g4, p4, wg, wp] = margin(tf(4, [1 3 3 1]));
pm = p4;
gm = [g4 margin(tf(0.5, [1 -1]))];
ys = step(G, 0:0.5:2);
K = lqr([0 1; 0 0], [0; 1], eye(2), 1);
dd = dcgain(c2d(tf(1, [1 1]), 0.1));
pd = pole(c2d(tf(1, [1 1]), 0.1));
pt = pole(c2d(tf(1, [1 1]), 0.1, 'tustin'));
dt = dcgain(c2d(tf(2, [1 3]), 0.2, 'tustin'));
big = dcgain(ss(-1e9, 1, 1, 0));
small = dcgain(ss(tf(1e-8, [1 2 1])));
fr = freqresp(tf(1, [1 1]), 1);
fr = [real(fr) imag(fr)];
ev = evalfr(tf(1, [1 2]), 2);
