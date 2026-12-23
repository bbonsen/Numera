// Function examples for the help's function pages: signal processing.
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<pre class="ex" data-fig="fn-fft">fs = 1000; t = (0:999)/fs;
x = sin(2*pi*50*t) + 0.5*sin(2*pi*120*t);
X = fft(x);
f = (0:499)*fs/1000;
plot(f, 2*abs(X(1:500))/1000)
xlabel("frequency [Hz]"); ylabel("amplitude")
title("fft of a 50 Hz and a 120 Hz sine")</pre>
<pre class="ex" data-fn="fft">X = fft([1 2 3 4])</pre>
<pre class="out">X =

        10 + 0i        -2 + 2i        -2 + 0i   -2.0000 - 2i</pre>
<pre class="ex" data-fn="ifft">x = [1 2 3 4];
y = real(ifft(fft(x)))</pre>
<pre class="out">y =

   1   2   3   4</pre>
<pre class="ex" data-fn="fft2">A = [1 2; 3 4];
F = fft2(A)</pre>
<pre class="out">F =

   10   -2
   -4    0</pre>
<pre class="ex" data-fn="ifft2">F = [10 -2; -4 0];   % fft2 of [1 2; 3 4]
A = real(ifft2(F))</pre>
<pre class="out">A =

   1   2
   3   4</pre>
<pre class="ex" data-fn="fftshift">f = fftshift(0:5)</pre>
<pre class="out">f =

   3   4   5   0   1   2</pre>
<pre class="ex" data-fn="ifftshift">x = fftshift(1:6)
y = ifftshift(x)</pre>
<pre class="out">x =

   4   5   6   1   2   3

y =

   1   2   3   4   5   6</pre>
<pre class="ex" data-fn="nextpow2">n = 1000;
p = nextpow2(n)
N = 2^p</pre>
<pre class="out">p = 10
N = 1024</pre>
<pre class="ex" data-fig="fn-hilbert">t = (0:0.001:1)';
x = (1 + 0.5*sin(2*pi*3*t)) .* cos(2*pi*40*t);
env = abs(hilbert(x));
plot(t, x, t, env)
legend("signal", "envelope")
title("envelope from the analytic signal")</pre>
<pre class="ex" data-fig="fn-interpft">x = sin(2*pi*(0:7)/8);
y = interpft(x, 32);
plot((0:31)/32, y, (0:7)/8, x, "o")
legend("interpft to 32 points", "8 samples")</pre>
<pre class="ex" data-fn="unwrap">p = [0 2 4 6 8 10];
w = angle(exp(1i*p))
u = unwrap(w)</pre>
<pre class="out">w =

         0         2   -2.2832   -0.2832    1.7168   -2.5664

u =

    0    2    4    6    8   10</pre>
<pre class="ex" data-fig="fn-medfilt1">t = 0:0.01:2;
x = sin(2*pi*t);
x(20:25:end) = 2;   % spikes
plot(t, x, t, medfilt1(x, 5))
legend("with spikes", "medfilt1(x, 5)")</pre>
<pre class="ex" data-fn="sgolay">b = sgolay(2, 5);
b(3, :)   % the smoothing filter of the middle point</pre>
<pre class="out">ans =

   -0.0857    0.3429    0.4857    0.3429   -0.0857</pre>
<pre class="ex" data-fig="fn-sgolayfilt">t = (0:0.01:2)';
x = sin(2*pi*t) + 0.1*sin(2*pi*40*t);
y = sgolayfilt(x, 3, 11);
plot(t, x, t, y)
legend("noisy", "sgolayfilt(x, 3, 11)")</pre>
<pre class="ex" data-fn="rms">t = 0:0.001:1;
r = rms(sin(2*pi*5*t))</pre>
<pre class="out">r = 0.7068</pre>
<pre class="ex" data-fn="peak2peak">x = [2 -1 4 0 -3];
d = peak2peak(x)</pre>
<pre class="out">d = 7</pre>
<pre class="ex" data-fn="peak2rms">x = [1 1 1 3];
c = peak2rms(x)</pre>
<pre class="out">c = 1.7321</pre>
<pre class="ex" data-fn="mag2db">dB = mag2db([1 10 0.5])</pre>
<pre class="out">dB =

         0        20   -6.0206</pre>
<pre class="ex" data-fn="db2mag">m = db2mag([0 20 -6])</pre>
<pre class="out">m =

        1       10   0.5012</pre>
<pre class="ex" data-fn="pow2db">dB = pow2db([1 100 0.5])</pre>
<pre class="out">dB =

         0        20   -3.0103</pre>
<pre class="ex" data-fn="db2pow">p = db2pow([0 3 -10])</pre>
<pre class="out">p =

        1   1.9953   0.1000</pre>
<pre class="ex" data-fig="fn-filter">t = 0:0.01:3;
x = double(t &gt;= 0.5);            % a step at 0.5 s
b = 0.1; a = [1 -0.9];           % y(n) = 0.9 y(n-1) + 0.1 x(n)
y = filter(b, a, x);
plot(t, x, t, y)
legend("input", "filter(0.1, [1 -0.9], x)")</pre>
<pre class="ex" data-fn="filter">y = filter(1, [1 -0.5], [1 0 0 0])   % impulse response</pre>
<pre class="out">y =

        1   0.5000   0.2500   0.1250</pre>
<pre class="ex" data-fig="fn-filtfilt">t = (0:0.002:1)';
x = sin(2*pi*3*t) + 0.3*sin(2*pi*60*t);   % with 60 Hz hum
[b, a] = butter(4, 0.05);
plot(t, x, t, filter(b, a, x), t, filtfilt(b, a, x))
legend("with hum", "filter (delayed)", "filtfilt (no delay)")</pre>
<pre class="ex" data-fn="deconv">[q, r] = deconv([1 5 6], [1 2])   % (s^2 + 5s + 6) / (s + 2)</pre>
<pre class="out">q =

   1   3

r =

   0   0   0</pre>
<pre class="ex" data-fig="fn-xcorr">x = [zeros(1, 20) ones(1, 10) zeros(1, 30)];
y = [zeros(1, 35) ones(1, 10) zeros(1, 15)];
[r, lags] = xcorr(y, x);
stem(lags, r)
xlabel("lag"); title("y is x delayed by 15 samples")</pre>
<pre class="ex" data-fig="fn-resample">t = 0:0.1:2;                  % 10 samples a second
x = sin(pi*t);
y = resample(x, 4, 1);          % 40 samples a second
plot(t, x, "o", (0:numel(y)-1)*0.025, y, ".-")
legend("10 Hz", "resample(x, 4, 1)")</pre>
<pre class="ex" data-fig="fn-butter">[b, a] = butter(4, 0.2);         % 4th order, cutoff at 0.2 x Nyquist
[h, w] = freqz(b, a, 512);
plot(w/pi, mag2db(abs(h)))
ylim([-80 5]); grid on
xlabel("frequency / Nyquist"); ylabel("dB"); title("butter(4, 0.2)")</pre>
<pre class="ex" data-fig="fn-cheby1">[b, a] = cheby1(4, 1, 0.3);       % 1 dB of ripple in the passband
[h, w] = freqz(b, a, 512);
plot(w/pi, mag2db(abs(h)))
ylim([-80 5]); grid on
xlabel("frequency / Nyquist"); ylabel("dB"); title("cheby1(4, 1, 0.3)")</pre>
<pre class="ex" data-fig="fn-cheby2">[b, a] = cheby2(4, 40, 0.3);      % 40 dB down in the stopband
[h, w] = freqz(b, a, 512);
plot(w/pi, mag2db(abs(h)))
ylim([-80 5]); grid on
xlabel("frequency / Nyquist"); ylabel("dB"); title("cheby2(4, 40, 0.3)")</pre>
<pre class="ex" data-fig="fn-ellip">[b, a] = ellip(4, 1, 50, 0.3);    % 1 dB ripple, 50 dB stopband
[h, w] = freqz(b, a, 512);
plot(w/pi, mag2db(abs(h)))
ylim([-80 5]); grid on
xlabel("frequency / Nyquist"); ylabel("dB"); title("ellip(4, 1, 50, 0.3)")</pre>
<pre class="ex" data-fn="bilinear">% the analog low pass 1/(s + 1), sampled at 10 Hz
[bz, az] = bilinear(1, [1 1], 10)</pre>
<pre class="out">bz =

   0.0476   0.0476

az =

         1   -0.9048</pre>
<pre class="ex" data-fig="fn-fir1">b = fir1(40, 0.3);                 % 41 taps, low pass at 0.3 x Nyquist
[h, w] = freqz(b, 1, 512);
plot(w/pi, mag2db(abs(h)))
ylim([-90 5]); grid on
xlabel("frequency / Nyquist"); ylabel("dB"); title("fir1(40, 0.3)")</pre>
<pre class="ex" data-fig="fn-hann">plot(hann(64))
title("hann(64)")</pre>
<pre class="ex" data-fig="fn-hamming">plot(hamming(64))
title("hamming(64)")</pre>
<pre class="ex" data-fig="fn-blackman">plot(blackman(64))
title("blackman(64)")</pre>
<pre class="ex" data-fig="fn-kaiser">plot([kaiser(64, 2), kaiser(64, 6), kaiser(64, 12)])
legend("beta 2", "beta 6", "beta 12")
title("kaiser(64, beta)")</pre>
<pre class="ex" data-fig="fn-rectwin">n = 64; x = sin(2*pi*10.5*(0:n-1)'/n);
X1 = abs(fft(x .* rectwin(n))); X2 = abs(fft(x .* hann(n)));
plot(0:31, mag2db(X1(1:32)), "o-", 0:31, mag2db(X2(1:32)), "s-")
legend("rectwin: leakage", "hann")
xlabel("bin"); ylabel("dB")</pre>
`);
