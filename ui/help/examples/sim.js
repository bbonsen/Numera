// Function examples for the help's function pages: control systems, simulation.
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
// The examples of the Simulation group write a small model, lag.nsim (a first-order lag
// 2/(0.5 s + 1) between an inport and an outport), into the current folder first, so each runs as is.
// Functions whose figure a guide already shows (step, impulse, lsim, bode, nyquist, margin, rlocus,
// sigma, nichols, pzmap) have no example here.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<pre class="ex" data-fn="tf">G = tf([1 2], [1 3 2])
s = tf("s");
H = 10 / (s^2 + 2*s + 10)</pre>
<pre class="out">G(s) = (s + 2) / (s^2 + 3 s + 2)
H(s) = 10 / (s^2 + 2 s + 10)</pre>
<pre class="ex" data-fn="zpk">G = zpk(-2, [-1+2i, -1-2i], 5)</pre>
<pre class="out">G(s) = 5 (s + 2) / (s^2 + 2 s + 5)</pre>
<pre class="ex" data-fn="ss">A = [0 1; -2 -3]; B = [0; 1]; C = [1 0]; D = 0;
sys = ss(A, B, C, D)</pre>
<pre class="out">sys = state-space model: 2 states, 1 input, 1 output (continuous)

  A =
    0    1
   -2   -3

  B =
   0
   1

  C =
   1   0

  D =
   0</pre>
<pre class="ex" data-fn="tfdata">[num, den] = tfdata(tf([2 4], [2 6 4]))</pre>
<pre class="out">num =

   1   2

den =

   1   3   2</pre>
<pre class="ex" data-fn="zpkdata">[z, p, k] = zpkdata(tf([1 2], [1 4 3]))</pre>
<pre class="out">z = -2
p =

   -1
   -3

k = 1</pre>
<pre class="ex" data-fn="ssdata">[A, B, C, D] = ssdata(tf(1, [1 3 2]))</pre>
<pre class="out">A =

    0    1
   -2   -3

B =

   0
   1

C =

   1   0

D = 0</pre>
<pre class="ex" data-fn="series">motor = tf(1, [0.5 1]);
gear = tf(0.1, [1 0]);
G = series(motor, gear)</pre>
<pre class="out">G(s) = 0.2 / (s^2 + 2 s)</pre>
<pre class="ex" data-fn="parallel">G = parallel(tf(1, [1 1]), tf(2, [1 3]))</pre>
<pre class="out">G(s) = (3 s + 5) / (s^2 + 4 s + 3)</pre>
<pre class="ex" data-fn="feedback">G = tf(4, [1 2 0]);
T = feedback(G, 1)
dcgain(T)</pre>
<pre class="out">T(s) = 4 / (s^2 + 2 s + 4)
ans = 1</pre>
<pre class="ex" data-fn="minreal">G = tf([1 1], [1 3 2])
minreal(G)</pre>
<pre class="out">G(s) = (s + 1) / (s^2 + 3 s + 2)
ans(s) = 1 / (s + 2)</pre>
<pre class="ex" data-fn="cancel">syms x
cancel((x^2 - 1) / (x^2 + 3*x + 2))</pre>
<pre class="out">ans = (x - 1)/(x + 2)</pre>
<pre class="ex" data-fn="pole">pole(tf(1, [1 3 2]))</pre>
<pre class="out">ans =

   -1
   -2</pre>
<pre class="ex" data-fn="zero">zero(tf([1 3], [1 2 5]))</pre>
<pre class="out">ans = -3</pre>
<pre class="ex" data-fn="dcgain">dcgain(tf(10, [1 2 5]))</pre>
<pre class="out">ans = 2</pre>
<pre class="ex" data-fn="evalfr">G = tf(1, [1 1]);
evalfr(G, 1i)</pre>
<pre class="out">ans = 0.5000 - 0.5000i</pre>
<pre class="ex" data-fn="freqresp">G = tf(1, [1 1]);
H = freqresp(G, [0.1 1 10]);
abs(H(:))</pre>
<pre class="out">ans =

   0.9950
   0.7071
   0.0995</pre>
<pre class="ex" data-fn="isstable">isstable(tf(1, [1 1]))
isstable(tf(1, [1 -1]))</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fn="c2d">G = tf(1, [1 1]);
Gd = c2d(G, 0.1)
Gt = c2d(G, 0.1, "tustin")</pre>
<pre class="out">Gd(z) = 0.095163 / (z - 0.90484)
  Sample time: 0.1 s
Gt(z) = (0.047619 z + 0.047619) / (z - 0.90476)
  Sample time: 0.1 s</pre>
<pre class="ex" data-fn="c2dOptions">G = tf(100, [1 2 100]);
opts = c2dOptions("Method", "tustin", "PrewarpFrequency", 10);
Gd = c2d(G, 0.05, opts)</pre>
<pre class="out">Gd(z) = (0.058408 z^2 + 0.11682 z + 0.058408) / (z^2 - 1.6749 z + 0.9085)
  Sample time: 0.05 s</pre>
<pre class="ex" data-fn="d2c">Gd = c2d(tf(1, [1 1]), 0.1);
d2c(Gd)</pre>
<pre class="out">ans(s) = 1 / (s + 1)</pre>
<pre class="ex" data-fn="stepinfo">G = tf(1, [1 0.6 1]);
S = stepinfo(G)
% settled within 5 % instead of 2 %, rise from 5 % to 95 %
S5 = stepinfo(G, "SettlingTimeThreshold", 0.05, "RiseTimeLimits", [0.05 0.95]);
[S5.SettlingTime S5.RiseTime]</pre>
<pre class="out">S =
  struct with fields:
         RiseTime: 1.3214
    TransientTime: 11.2301
     SettlingTime: 11.2301
      SettlingMin: 0.8614
      SettlingMax: 1.3723
        Overshoot: 37.2324
       Undershoot: 0
             Peak: 1.3723
         PeakTime: 3.2933
ans =

   10.1371    1.5501</pre>
<pre class="ex" data-fn="stepinfo">% a measured response, from 0 to its final value 1
t = 0:0.01:10;
y = 1 - exp(-t) .* cos(2*t);
S = stepinfo(y, t, 1);
[S.RiseTime S.SettlingTime S.Overshoot]</pre>
<pre class="out">ans =

    0.5962    3.5445   23.4442</pre>
<pre class="ex" data-fn="lqr">A = [0 1; 0 0]; B = [0; 1];
[K, S, e] = lqr(A, B, eye(2), 1)</pre>
<pre class="out">K =

        1   1.7321

S =

   1.7321        1
        1   1.7321

e =

   -0.8660 + 0.5000i
   -0.8660 - 0.5000i</pre>
<pre class="ex" data-fn="dlqr">A = [1 0.1; 0 1]; B = [0.005; 0.1];
K = dlqr(A, B, eye(2), 1)</pre>
<pre class="out">K =

   0.9171   1.6356</pre>
<pre class="ex" data-fn="care">X = care([0 1; 0 0], [0; 1], eye(2), 1)</pre>
<pre class="out">X =

   1.7321        1
        1   1.7321</pre>
<pre class="ex" data-fn="dare">X = dare([1 0.1; 0 1], [0.005; 0.1], eye(2), 1)</pre>
<pre class="out">X =

   17.8349   10.0125
   10.0125   17.8566</pre>
<pre class="ex" data-fn="lyap">A = [-1 1; 0 -2];
X = lyap(A, eye(2))
norm(A*X + X*A' + eye(2))</pre>
<pre class="out">X =

   0.5833   0.0833
   0.0833   0.2500

ans = 1.1757e-16</pre>
<pre class="ex" data-fn="place">A = [0 1; 0 0]; B = [0; 1];
K = place(A, B, [-2+1i, -2-1i])
eig(A - B*K)</pre>
<pre class="out">K =

   5   4

ans =

   -2 + 1i
   -2 - 1i</pre>
<pre class="ex" data-fn="acker">K = acker([0 1; 0 0], [0; 1], [-2 -3])</pre>
<pre class="out">K =

   6   5</pre>
<pre class="ex" data-fn="ctrb">A = [0 1; -2 -3]; B = [0; 1];
Co = ctrb(A, B)
rank(Co)</pre>
<pre class="out">Co =

    0    1
    1   -3

ans = 2</pre>
<pre class="ex" data-fn="obsv">A = [0 1; -2 -3]; C = [1 0];
Ob = obsv(A, C)
rank(Ob)</pre>
<pre class="out">Ob =

   1   0
   0   1

ans = 2</pre>
<pre class="ex" data-fn="tzero">G = [tf(1, [1 1]) tf(2, [1 3]); tf(1, [1 2]) tf(1, [1 1])];
tzero(ss(G))</pre>
<pre class="out">ans =

    2.5616
   -1.5616</pre>
<pre class="ex" data-fn="lqe">A = [0 1; 0 0]; G = [0; 1]; C = [1 0];
[L, P, E] = lqe(A, G, C, 1, 0.1)</pre>
<pre class="out">L =

   2.5149
   3.1623

P =

   0.2515   0.3162
   0.3162   0.7953

E =

   -1.2574 + 1.2574i
   -1.2574 - 1.2574i</pre>
<pre class="ex" data-fn="kalman">% inputs: u, then the process noise w
sys = ss([0 1; 0 0], [0 0; 1 1], [1 0], [0 0]);
[kest, L] = kalman(sys, 1, 0.1);
L</pre>
<pre class="out">L =

   2.5149
   3.1623</pre>
<pre class="ex" data-fn="pid">C = pid(2, 1, 0.5, 0.01)</pre>
<pre class="out">C(s) = Kp + Ki 1/s + Kd s/(Tf s + 1)
  with Kp = 2, Ki = 1, Kd = 0.5, Tf = 0.01
  (parallel-form PID controller)</pre>
<pre class="ex" data-fn="pidstd">C = pidstd(2, 2, 0.25, 10)</pre>
<pre class="out">C(s) = Kp (1 + 1/(Ti s) + Td s/((Td/N) s + 1))
  with Kp = 2, Ti = 2, Td = 0.25, N = 10
  (standard-form PID controller)</pre>
<pre class="ex" data-fn="piddata">[Kp, Ki, Kd, Tf] = piddata(pid(2, 1, 0.5, 0.01))</pre>
<pre class="out">Kp = 2
Ki = 1
Kd = 0.5000
Tf = 0.0100</pre>
<pre class="ex" data-fn="pidstddata">[Kp, Ti, Td, N] = pidstddata(pidstd(2, 2, 0.25, 10))</pre>
<pre class="out">Kp = 2
Ti = 2
Td = 0.2500
N = 10</pre>
<pre class="ex" data-fn="pidtune">G = tf(1, [1 3 3 1]);
[C, wc, PM] = pidtune(G, "PID")</pre>
<pre class="out">C(s) = Kp + Ki 1/s + Kd s
  with Kp = 3.6928, Ki = 1.1172, Kd = 3.0516
  (parallel-form PID controller)
wc = 1.3953
PM = 60.0000</pre>
<pre class="ex" data-fn="pade">G = tf(1, [1 1], "InputDelay", 0.5);
Gp = pade(G, 2)</pre>
<pre class="out">Gp(s) = (s^2 - 12 s + 48) / (s^3 + 13 s^2 + 60 s + 48)</pre>
<pre class="ex" data-fn="allmargin">S = allmargin(tf(4, [1 3 3 1]))</pre>
<pre class="out">S =
  struct with fields:
     GainMargin: 2.0000
    GMFrequency: 1.7321
    PhaseMargin: 27.1416
    PMFrequency: 1.2328
    DelayMargin: 0.3843
    DMFrequency: 1.2328
         Stable: 1</pre>
<pre class="ex" data-fn="loopsens">P = tf(1, [1 1 0]);
C = pid(2, 0.5);
loops = loopsens(P, C);
loops.Stable
dcgain(loops.So)</pre>
<pre class="out">ans = 1
ans = 0</pre>
<pre class="ex" data-fig="fn-hsvd">sys = ss(tf(100, conv(conv([1 1], [1 10]), [1 100])));
hsvd(sys)</pre>
<pre class="ex" data-fig="fn-hankelsv">sys = ss(tf([1 5], conv([1 1 4], [1 20])));
h = hankelsv(sys)
hankelsv(sys)</pre>
<pre class="out">h =

   0.0805
   0.0485
   0.0008</pre>
<pre class="ex" data-fn="balred">sys = ss(tf(100, conv(conv([1 1], [1 10]), [1 100])));
rsys = balred(sys, 1)
[dcgain(sys) dcgain(rsys)]</pre>
<pre class="out">rsys = state-space model: 1 state, 1 input, 1 output (continuous)

  A =
   -0.9717

  B =
   0.3246

  C =
   0.3246

  D =
   -0.0084
ans =

   0.1000   0.1000</pre>
<pre class="ex" data-fn="arx">rng(1);
u = sign(sin(0.2*(1:300)'));
y = lsim(tf(0.2, [1 -0.8], 1), u, (0:299)') + 0.01*randn(300, 1);
[G, fit] = arx(y, u, 1, [1 1 1])</pre>
<pre class="out">G(z) = 0.19965 / (z - 0.8007)
  Sample time: 1 s
fit = 98.4775</pre>
<pre class="ex" data-fn="iddata">rng(2);
u = randn(400, 2);
z = tf("z", 0.1);
G = [0.4/(z - 0.6), 0.2/(z - 0.6); -0.3/(z - 0.5), 0.5/(z - 0.5)];
y = lsim(G, u, (0:399)'*0.1) + 0.01*randn(400, 2);
data = iddata(y, u, 0.1, "OutputName", {"speed", "temp"});
[M, fit] = arx(data, [1 1 1])</pre>
<pre class="out">M = 2×2 transfer function matrix (discrete, Ts = 0.1)
  M(1,1) = 0.40034 / (z - 0.60026)
  M(1,2) = 0.19988 / (z - 0.60026)
  M(2,1) = -0.29971 / (z - 0.49901)
  M(2,2) = 0.50006 / (z - 0.49901)
fit =

   98.2083
   98.4199</pre>
<pre class="ex" data-fn="tfest">t = (0:0.05:10)';
u = double(sin(t) &gt; 0);
y = lsim(tf(2, [1 3 2]), u, t);
[G, fit] = tfest(y, u, 0.05, 2, 0)</pre>
<pre class="out">G(s) = 2 / (s^2 + 3 s + 2)
fit = 100.0000</pre>
<pre class="ex" data-fn="oe">rng(4);
u = sign(randn(500, 1));
y = filter([0 0.4 0.2], [1 -1.2 0.5], u) + 0.05*randn(500, 1);
[G, fit] = oe(iddata(y, u, 1), [2 2 1])</pre>
<pre class="out">G(z) = (0.39703 z + 0.20255) / (z^2 - 1.2005 z + 0.50075)
  Sample time: 1 s
fit = 95.5659</pre>
<pre class="ex" data-fn="armax">rng(5);
u = sign(randn(500, 1));
e = 0.2*randn(500, 1);
y = filter([0 0.5], [1 -0.7], u) + filter([1 0.5], [1 -0.7], e);
[G, fit] = armax(iddata(y, u, 1), [1 1 1 1])</pre>
<pre class="out">G(z) = 0.4962 / (z - 0.71213)
  Noise model (y = G u + H e):
    H(z) = (z + 0.48325) / (z - 0.71213)
  Sample time: 1 s
fit = 49.3865</pre>
<pre class="ex" data-fn="bj">rng(5);
u = sign(randn(600, 1));
e = randn(600, 1);
y = filter([0 0.5 0.3], [1 -0.6], u) + filter([1 0.4], [1 -0.9], 0.3*e);
[G, fit] = bj(iddata(y, u, 1), [2 1 1 1 1])</pre>
<pre class="out">G(z) = (0.5109 z + 0.31777) / (z^2 - 0.64704 z)
  Noise model (y = G u + H e):
    H(z) = (z + 0.35466) / (z - 0.92327)
  Sample time: 1 s
fit = 24.9334</pre>
<pre class="ex" data-fn="ar">rng(2);
y = filter(1, [1 -1.5 0.7], randn(500, 1));
[m, fit] = ar(y, 2)
m2 = armax(iddata(y, [], 1), [2 1])   % ARMA: a time series with a moving average</pre>
<pre class="out">m = time-series model y = H e
  H(z) = z^2 / (z^2 - 1.5096 z + 0.70036)
  Sample time: 1 s
fit = 67.0358
m2 = time-series model y = H e
  H(z) = (z^2 + 0.045545 z) / (z^2 - 1.4872 z + 0.68032)
  Sample time: 1 s</pre>
<pre class="ex" data-fig="fn-step-mimo">s = tf("s");
G = [exp(-s)/(s + 1), 2/(s + 2); 0.5/(s + 3), exp(-0.5*s)*4/(s + 4)];
step(G)   % one panel per input and output, as in MATLAB</pre>
<pre class="ex" data-fn="robstab">rng(1);
k = ureal("k", 2, "Percentage", 40);
d = ultidyn("d", [1 1], "Bound", 0.3);
S = feedback(1, tf(k, [1 1 0]) * (1 + d));
Sf = frd(S, logspace(-1, 1, 100))
robstab(Sf)</pre>
<pre class="out">Sf = uncertain frequency-response data: 100 frequencies, 1 input, 1 output (continuous)
  Uncertain blocks:
    d: 1×1 LTI dynamics, gain ≤ 0.3, 1 occurrence
    k: real, nominal = 2, range [1.2, 2.8], 1 occurrence
  (Sf.NominalValue is the nominal model; usample(Sf) draws instances)
The system is robustly stable for the modeled uncertainty.
 -- It can tolerate up to 174% of the modeled uncertainty.
 -- There is a destabilizing perturbation amounting to 249.8% of the modeled uncertainty.
 -- This perturbation causes an instability at the frequency 1.485 rad/s.</pre>
<pre class="ex" data-fn="recursiveARX">rng(0);
u = randn(300, 1);
y = filter([0 0.5 0.3], [1 -0.6 0.2], u) + 0.01*randn(300, 1);
obj = recursiveARX([2 2 1]);
for t = 1:300
  [A, B, yhat] = obj(y(t), u(t));
end
A, B</pre>
<pre class="out">A =

         1   -0.6023    0.2007

B =

        0   0.5009   0.2977</pre>
<pre class="ex" data-fn="recursiveLS">rng(1);
H = [ones(40, 1), (1:40)'];        % a line: y = b0 + b1 t
y = H * [3; 0.5] + 0.1*randn(40, 1);
est = recursiveLS(2);
theta = est(y, H)</pre>
<pre class="out">theta =

   2.9922
   0.5018</pre>
<pre class="ex" data-fn="rarx">rng(0);
u = randn(200, 1);
y = filter([0 0.8], [1 -0.5], u);
thm = rarx([y u], [1 1 1], "ff", 0.98);
thm(end, :)</pre>
<pre class="out">ans =

   -0.5000    0.8000</pre>
<pre class="ex" data-fig="fn-nlarx">rng(0);
u = 2*randn(800, 1);
y = zeros(800, 1);
for t = 3:800
  y(t) = 0.5*y(t-1) + tanh(u(t-1)) + 0.1*u(t-2)*y(t-2);
end
ze = iddata(y(1:500), u(1:500), 0.1);
zv = iddata(y(501:end), u(501:end), 0.1);
nl = nlarx(ze, [2 2 1]);
lin = arx(ze, [2 2 1]);
compare(zv, nl, lin)   % the saturation is beyond a linear model</pre>
<pre class="ex" data-fig="fn-compare">rng(6);
t = (0:0.1:39.9)';
u = kron(sign(randn(40, 1)), ones(10, 1));
G = tf(2, [1 3 2]);
G.InputDelay = 0.3;
y = lsim(G, u, t) + 0.02*randn(400, 1);
data = iddata(y, u, 0.1);
G1 = tfest(data, 2, 0, NaN)   % the delay estimated too
G2 = tfest(data, 1, 0);
compare(data, G1, G2)</pre>
<pre class="out">G1(s) = exp(-0.29307 s) * 1.9667 / (s^2 + 2.9463 s + 1.964)</pre>
<pre class="ex" data-fig="fn-predict">rng(5);
u = sign(randn(300, 1));
e = 0.2*randn(300, 1);
y = filter([0 0.5], [1 -0.7], u) + filter([1 0.5], [1 -0.7], e);
data = iddata(y, u, 1);
G = armax(data, [1 1 1 1]);
predict(G, data(1:100), 2)</pre>
<pre class="ex" data-fig="fn-resid">rng(5);
u = sign(randn(500, 1));
e = 0.2*randn(500, 1);
y = filter([0 0.5], [1 -0.7], u) + filter([1 0.5], [1 -0.7], e);
data = iddata(y, u, 1);
resid(data, arx(data, [1 1 1]))   % ARX leaves the MA part: bars outside the bands</pre>
<pre class="ex" data-fn="tf">s = tf("s");
G = [exp(-1*s)/(s + 1), exp(-2*s)/(s + 2); exp(-0.5*s)/(s + 3), 1/(s + 4)]
G.IODelay</pre>
<pre class="out">G = 2×2 transfer function matrix (continuous)
  G(1,1) = exp(-1 s) * 1 / (s + 1)
  G(1,2) = exp(-2 s) * 1 / (s + 2)
  G(2,1) = exp(-0.5 s) * 1 / (s + 3)
  G(2,2) = 1 / (s + 4)
ans =

        1        2
   0.5000        0</pre>
<pre class="ex" data-fn="hinfnorm">[n, w] = hinfnorm(tf(1, [1 0.2 1]))</pre>
<pre class="out">n = 5.0252
w = 0.9899</pre>
<pre class="ex" data-fn="icare">[X, K, L] = icare([0 1; 0 0], [0; 1], eye(2), 1)</pre>
<pre class="out">X =

   1.7321        1
        1   1.7321

K =

        1   1.7321

L =

   -0.8660 + 0.5000i
   -0.8660 - 0.5000i</pre>
<pre class="ex" data-fn="idare">[X, K, L] = idare([1 0.1; 0 1], [0.005; 0.1], eye(2), 1)</pre>
<pre class="out">X =

   17.8349   10.0125
   10.0125   17.8566

K =

   0.9171   1.6356

L =

   0.9159 + 0.0459i
   0.9159 - 0.0459i</pre>
<pre class="ex" data-fn="lft">G = tf(1, [1 1]);
% inputs [r; u], outputs [y; e]: close e -&gt; u through the gain 4
P = [0 G; 1 -G];
T = tf(lft(P, 4))</pre>
<pre class="out">T(s) = 4 / (s + 5)</pre>
<pre class="ex" data-fn="hinfsyn">G = tf(1, [1 1]);
W = tf(1, [1 0.1]);
% inputs [r; u], outputs [W e; 0.1 u; e] with e = r - G u
P = [W -W*G; 0 0.1; 1 -G];
[K, CL, gamma] = hinfsyn(P, 1, 1);
gamma</pre>
<pre class="out">gamma = 0.3223</pre>
<pre class="ex" data-fn="h2syn">G = tf(1, [1 1]);
W = tf(1, [1 0.1]);
P = [W -W*G; 0 0.1; 1 -G];
[K, CL, normCL] = h2syn(P, 1, 1);
normCL</pre>
<pre class="out">normCL = 0.6617</pre>
<pre class="ex" data-fn="mixsyn">G = tf(1, [1 1]);
W1 = tf([1 10], [10 1]);
W3 = tf([1 1], [0.01 10]);
[K, CL, gamma] = mixsyn(G, W1, [], W3);
gamma</pre>
<pre class="out">gamma = 0.3295</pre>
<pre class="ex" data-fn="ncfsyn">G = tf(1, [1 1 0]);
[K, CL, gamma] = ncfsyn(G, tf([1 1], [1 0]));
1/gamma</pre>
<pre class="out">ans = 0.3479</pre>
<pre class="ex" data-fn="ureal">k = ureal("k", 2, "Percentage", 20)
G = tf(k, [1 k]);</pre>
<pre class="out">k = uncertain matrix: 1 input, 1 output (continuous)
  Uncertain blocks:
    k: real, nominal = 2, range [1.6, 2.4], 1 occurrence
  (k.NominalValue is the nominal model; usample(k) draws instances)</pre>
<pre class="ex" data-fn="ultidyn">D = ultidyn("D", [1 1]);
G = tf(1, [1 1]) * (1 + 0.2*D);
wcg = wcgain(G);
wcg.UpperBound</pre>
<pre class="out">ans = 1.2000</pre>
<pre class="ex" data-fn="uss">k = ureal("k", 2, "Range", [1 3]);
usys = uss([-k 1; 0 -2], [0; 1], [1 0], 0)</pre>
<pre class="out">usys = uncertain state-space model: 2 states, 1 input, 1 output (continuous)
  Uncertain blocks:
    k: real, nominal = 2, range [1, 3], 1 occurrence
  (usys.NominalValue is the nominal model; usample(usys) draws instances)</pre>
<pre class="ex" data-fn="usample">rng(1);
k = ureal("k", 2, "Percentage", 50);
G = tf(k, [1 1]);
[Gs, values] = usample(G);
values
dcgain(Gs)</pre>
<pre class="out">values =
  struct with fields:
    k: 1.1056
ans = 1.1056</pre>
<pre class="ex" data-fn="usubs">k = ureal("k", 2, "Percentage", 50);
G = tf(k, [1 1]);
dcgain(usubs(G, "k", 3))</pre>
<pre class="out">ans = 3</pre>
<pre class="ex" data-fn="robstab">k = ureal("k", 1, "Percentage", 60);
T = feedback(tf(4*k, [1 3 3 1]), 1);
robstab(T)</pre>
<pre class="out">The system is robustly stable for the modeled uncertainty.
 -- It can tolerate up to 166.7% of the modeled uncertainty.
 -- There is a destabilizing perturbation amounting to 166.7% of the modeled uncertainty.
 -- This perturbation causes an instability at the frequency 1.7321 rad/s.</pre>
<pre class="ex" data-fn="robgain">k = ureal("k", 1, "Percentage", 30);
T = feedback(tf(2*k, [1 3 3 1]), 1);
robgain(T, 1.5)</pre>
<pre class="out">The peak gain stays below 1.5 for up to 146.7% of the modeled uncertainty.
 -- A perturbation of 146.7% of the modeled uncertainty reaches it (near 1.2174 rad/s).</pre>
<pre class="ex" data-fn="wcgain">k = ureal("k", 1, "Percentage", 30);
T = feedback(tf(2*k, [1 3 3 1]), 1);
wcg = wcgain(T)</pre>
<pre class="out">wcg =
  struct with fields:
           LowerBound: 1.3261
           UpperBound: 1.3261
    CriticalFrequency: 1.1315</pre>
<pre class="ex" data-fn="mussv">M = [0.5 0.2; 0.1 0.4];
% two 1x1 complex blocks
bounds = mussv(M, [1 1; 1 1])</pre>
<pre class="out">bounds =

   0.6000   0.6000</pre>
<pre class="ex" data-fn="lqrfinite">A = [0 1; 0 0]; B = [0; 1];
[K, P, t] = lqrfinite(A, B, eye(2), 1, zeros(2), 10);
K{1}
lqr(A, B, eye(2), 1)</pre>
<pre class="out">ans =

   1.0000   1.7321

ans =

        1   1.7321</pre>
<pre class="ex" data-fn="dlqrfinite">A = [1 0.1; 0 1]; B = [0.005; 0.1];
[K, P] = dlqrfinite(A, B, eye(2), 1, eye(2), 200);
K{1}
dlqr(A, B, eye(2), 1)</pre>
<pre class="out">ans =

   0.9171   1.6356

ans =

   0.9171   1.6356</pre>
<pre class="ex" data-fn="wgn">rng(0);
n = wgn(10000, 1, -10);
var(n)</pre>
<pre class="out">ans = 0.0975</pre>
<pre class="ex" data-fn="awgn">rng(0);
t = 0:0.001:1;
x = sin(2*pi*5*t);
y = awgn(x, 20, "measured");
10*log10(var(x) / var(y - x))</pre>
<pre class="out">ans = 20.2489</pre>
<pre class="ex" data-fn="colorednoise">rng(0);
p = colorednoise(4096, "pink");
var(p)</pre>
<pre class="out">ans = 1.0000</pre>
<pre class="ex" data-fn="mvnrnd">rng(0);
X = mvnrnd([0 0], [1 0.8; 0.8 1], 5000);
corrcoef(X)</pre>
<pre class="out">ans =

        1   0.7954
   0.7954        1</pre>
<pre class="ex" data-fn="frd">w = logspace(-1, 2, 40);
H = frd(tf(5, [1 2 5]), w);
G = tfest(H, 2, 0)</pre>
<pre class="out">G(s) = 5 / (s^2 + 2 s + 5)</pre>
<pre class="ex" data-fn="frdata">H = frd(tf(1, [1 1]), [0.1 1 10]);
[resp, w] = frdata(H);
abs(resp)</pre>
<pre class="out">ans =

   0.9950
   0.7071
   0.0995</pre>
<pre class="ex" data-fn="logspace">logspace(0, 2, 5)</pre>
<pre class="out">ans =

         1    3.1623        10   31.6228       100</pre>
<pre class="ex" data-fn="diskmargin">L = tf(4, [1 3 3 1]);
DM = diskmargin(L)</pre>
<pre class="out">DM =
  struct with fields:
     GainMargin: [0.6823 1.4656]
    PhaseMargin: [-21.3864 21.3864]
     DiskMargin: 0.3777
     LowerBound: 0.3777
     UpperBound: 0.3777
      Frequency: 1.3897</pre>
<pre class="ex" data-fn="wcdiskmargin">k = ureal("k", 2, "Percentage", 30);
L = tf(k, [1 3 3 1]);
wcdm = wcdiskmargin(L)</pre>
<pre class="out">wcdm =
  struct with fields:
           GainMargin: [0.5141 1.9451]
          PhaseMargin: [-35.5834 35.5834]
           DiskMargin: 0.6418
           LowerBound: 0.6418
           UpperBound: 0.6418
            Frequency: 1.2364
    WorstPerturbation: [1×1 struct]</pre>
<pre class="ex" data-fn="musyn">k = ureal("k", 1, "Percentage", 30);
G = tf(k, [1 1]);
W = tf(1, [1 0.1]);
% inputs [d; u], outputs [W e; e] with e = d - G u
P = [W -W*G; 1 -G];
[K, CLperf] = musyn(P, 1, 1, "Display", "off");
CLperf</pre>
<pre class="out">CLperf = 0.3098</pre>
<pre class="ex" data-fig="fn-simulate">fid = fopen("lag.nsim", "w");
fprintf(fid, "%s", ['{"name":"lag","dt":0.01,"t_end":3,"solver":"rk4","blocks":[' ...
  '{"id":"u","type":"inport","value":1},' ...
  '{"id":"G","type":"transfer_fn","num":[2],"den":[0.5,1]},' ...
  '{"id":"y","type":"outport"}],"connections":[["u","G"],["G","y"]]}']);
fclose(fid);
[t, y] = simulate("lag.nsim");
plot(t, y); grid on
xlabel("t [s]"); title("A first-order lag: 2/(0.5 s + 1)")</pre>
<pre class="ex" data-fn="findop">fid = fopen("lag.nsim", "w");
fprintf(fid, "%s", ['{"name":"lag","dt":0.01,"t_end":3,"solver":"rk4","blocks":[' ...
  '{"id":"u","type":"inport","value":1},' ...
  '{"id":"G","type":"transfer_fn","num":[2],"den":[0.5,1]},' ...
  '{"id":"y","type":"outport"}],"connections":[["u","G"],["G","y"]]}']);
fclose(fid);
op = findop("lag.nsim")</pre>
<pre class="out">op =
  struct with fields:
           t: 0
           x: 0.5000
          xd: []
      inputs: [1×1 struct]
      delays: []
    residual: 9.9887e-13</pre>
<pre class="ex" data-fn="trim">fid = fopen("lag.nsim", "w");
fprintf(fid, "%s", ['{"name":"lag","dt":0.01,"t_end":3,"solver":"rk4","blocks":[' ...
  '{"id":"u","type":"inport","value":1},' ...
  '{"id":"G","type":"transfer_fn","num":[2],"den":[0.5,1]},' ...
  '{"id":"y","type":"outport"}],"connections":[["u","G"],["G","y"]]}']);
fclose(fid);
% the input that puts the output at 3
spec = struct("inputs", struct("u", NaN), "outputs", struct("y", 3));
op = trim("lag.nsim", spec);
op.inputs</pre>
<pre class="out">ans =
  struct with fields:
    u: 1.5000</pre>
<pre class="ex" data-fn="linearize">fid = fopen("lag.nsim", "w");
fprintf(fid, "%s", ['{"name":"lag","dt":0.01,"t_end":3,"solver":"rk4","blocks":[' ...
  '{"id":"u","type":"inport","value":1},' ...
  '{"id":"G","type":"transfer_fn","num":[2],"den":[0.5,1]},' ...
  '{"id":"y","type":"outport"}],"connections":[["u","G"],["G","y"]]}']);
fclose(fid);
sys = linearize("lag.nsim", "u", "G");
tf(sys)</pre>
<pre class="out">ans(s) = 4 / (s + 2)</pre>
<pre class="ex" data-fn="frestimate">fid = fopen("lag.nsim", "w");
fprintf(fid, "%s", ['{"name":"lag","dt":0.01,"t_end":3,"solver":"rk4","blocks":[' ...
  '{"id":"u","type":"inport","value":1},' ...
  '{"id":"G","type":"transfer_fn","num":[2],"den":[0.5,1]},' ...
  '{"id":"y","type":"outport"}],"connections":[["u","G"],["G","y"]]}']);
fclose(fid);
w = [0.5 2 8];
H = frestimate("lag.nsim", w, "u", "G");
G = freqresp(tf(2, [0.5 1]), w);
[abs(H) abs(G(:))]</pre>
<pre class="out">ans =

   1.9403   1.9403
   1.4139   1.4142
   0.4841   0.4851</pre>
<pre class="ex" data-fn="nrecread">fid = fopen("loop.nsim", "w");
fprintf(fid, "%s", ['{"name":"loop","dt":0.01,"t_end":1,"solver":"rk4","blocks":[' ...
  '{"id":"s","type":"sine","frequency":6},' ...
  '{"id":"tx","type":"live_out","connection":"loopback","topic":"a"},' ...
  '{"id":"rx","type":"live_in","connection":"loopback","topic":"a"},' ...
  '{"id":"y","type":"outport"}],"connections":[["s","tx"],["rx","y"]]}']);
fclose(fid);
simulate("loop.nsim", "RealTime", 100, "Duration", 1, "Record", "loop.nrec");
[rec, info] = nrecread("loop.nrec");
[numel(rec.t), info.events]</pre>
<pre class="ex" data-fn="simulate">% record a run, then replay a changed model on the same inputs and compare
model = @(k) ['{"name":"loop","dt":0.01,"t_end":1,"solver":"rk4","blocks":[' ...
  '{"id":"s","type":"sine","frequency":6},' ...
  '{"id":"tx","type":"live_out","connection":"loopback","topic":"a"},' ...
  '{"id":"rx","type":"live_in","connection":"loopback","topic":"a"},' ...
  '{"id":"g","type":"gain","k":' num2str(k) '},' ...
  '{"id":"y","type":"outport"}],"connections":[["s","tx"],["rx","g"],["g","y"]]}'];
fid = fopen("old.nsim", "w"); fprintf(fid, "%s", model(1)); fclose(fid);
fid = fopen("new.nsim", "w"); fprintf(fid, "%s", model(2)); fclose(fid);
simulate("old.nsim", "RealTime", 100, "Duration", 1, "Record", "run.nrec");
[t, y, names, info] = simulate("new.nsim", "Replay", "run.nrec", "Compare", true);
plot(t, info.recorded.y, t, y), legend("recorded", "changed gain")
info.difference</pre>
<pre class="ex" data-fn="simfit">fid = fopen("fitlag.nsim", "w");
fprintf(fid, "%s", ['{"name":"fitlag","dt":0.01,"t_end":3,"solver":"rk4","init":"K = 1; tau = 1;","blocks":[' ...
  '{"id":"u","type":"inport","value":1},' ...
  '{"id":"G","type":"transfer_fn","num":["K"],"den":"[tau 1]"},' ...
  '{"id":"y","type":"outport"}],"connections":[["u","G"],["G","y"]]}']);
fclose(fid);
t = (0:0.1:3)';
y = 2 * (1 - exp(-t / 0.5)) + 0.01 * sin(37 * t);   % "measured": K = 2, tau = 0.5, a little noise
[p, info] = simfit("fitlag.nsim", struct("t", t, "y", y), struct("K", [1 0 10], "tau", [1 0.01 10]));
[p.K p.tau; info.std.K info.std.tau]
info.fit.y</pre>
<pre class="out">ans =

   1.9996   0.4997
   0.0021   0.0022

ans = 98.6492</pre>
`);
