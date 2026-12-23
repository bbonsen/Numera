// Tutorial part: Plotting in 2-D. Shown in the help's Tutorial page, in `order`.
//
// html is the part's text, as in the guides of ui/help.js: <p>, <h4>, <ul>, and <pre class="ex">
// for code the reader can run (data-fig="tut-…" when it draws, so the picture is shown). Sample
// files it uses belong in examples/tutorial/. A part with empty html is left out of the page.
(window.NUMERA_TUTORIAL ||= []).push({
  order: 3,
  id: "plots-2d",
  title: "Plotting in 2-D",
  html: `
<p>This part follows one small task from start to finish: a cup of coffee cools down, you measured its
temperature every two minutes, and you want a clear figure of the measurements next to Newton's law of
cooling, T(t) = 20 + 70·e<sup>−t/12</sup>. Every block below runs on its own; paste it into the console or
a notebook cell.</p>

<h4>1. A first line</h4>
<p><code>plot(x, y)</code> joins the points (x, y) with a line. Make x with <code>linspace</code> (here 200
points from 0 to 40 minutes) and compute y element by element with <code>.*</code>, <code>./</code> and
<code>.^</code>.</p>
<pre class="ex" data-fig="tut-2d-line">t = linspace(0, 40, 200);
T = 20 + 70 * exp(-t / 12);
plot(t, T)</pre>

<h4>2. Markers for measurements</h4>
<p>Measurements are points, not a curve. A line spec such as <code>"o"</code> (circles only),
<code>"r--"</code> (red dashes) or <code>"ks-"</code> (black squares joined by a line) sets colour, line
and marker in one string; <code>"MarkerSize"</code> and <code>"LineWidth"</code> fine-tune them.</p>
<pre class="ex" data-fig="tut-2d-markers">rng(7);
tm = 0:2:40;                                      % every two minutes
Tm = 20 + 70 * exp(-tm / 12) + 1.5 * randn(size(tm));
plot(tm, Tm, "o", "MarkerSize", 6)</pre>

<h4>3. Several series, labels and a legend</h4>
<p>Give <code>plot</code> several x, y pairs, or draw one after another with <code>hold on</code>. Then name
the axes with <code>xlabel</code>/<code>ylabel</code>, add a <code>title</code>, a <code>legend</code> (in the
order the series were drawn) and a <code>grid</code>. <code>"DisplayName"</code> names a series where it is
drawn, which is handy in loops.</p>
<pre class="ex" data-fig="tut-2d-series">rng(7);
t = linspace(0, 40, 200);
tm = 0:2:40;
Tm = 20 + 70 * exp(-tm / 12) + 1.5 * randn(size(tm));
plot(t, 20 + 70 * exp(-t / 12), "LineWidth", 2)
hold on
plot(tm, Tm, "o")
plot(t, 20 + 70 * exp(-t / 8), "--")              % a cup with a lid off
hold off
xlabel("time (min)")
ylabel("temperature (°C)")
title("A cooling cup of coffee")
legend("Newton, τ = 12 min", "measured", "τ = 8 min")
grid on</pre>

<h4>4. Limits</h4>
<p>The axes fit the data by themselves. <code>xlim</code> and <code>ylim</code> show a part of it (here the
first quarter of an hour, and the range where coffee is drinkable); <code>axis([x0 x1 y0 y1])</code> sets
both at once, <code>xlim("auto")</code> goes back. In the app you can also zoom with Ctrl/⌘ + scroll or by
dragging a box, and set limits in the plot's Edit dialog (the pencil).</p>
<pre class="ex" data-fig="tut-2d-limits">t = linspace(0, 40, 200);
plot(t, 20 + 70 * exp(-t / 12), "LineWidth", 2)
hold on
plot([0 15], [60 60], "--")                       % drinkable below 60 °C
hold off
xlim([0 15])
ylim([50 90])
xlabel("time (min)"); ylabel("temperature (°C)")
title("When can I drink it?")</pre>

<h4>5. Subplots</h4>
<p><code>subplot(m, n, k)</code> divides the figure into an m×n grid and makes panel k (counted along the
rows) the current one: the next plot, labels and limits go there. Below, the measurements with the model
on top, and what is left over (the residuals) underneath.</p>
<pre class="ex" data-fig="tut-2d-subplot">rng(7);
tm = 0:2:40;
model = 20 + 70 * exp(-tm / 12);
Tm = model + 1.5 * randn(size(tm));
subplot(2, 1, 1)
plot(tm, Tm, "o", tm, model, "-")
ylabel("°C"); title("Measured and model"); legend("measured", "model")
subplot(2, 1, 2)
stem(tm, Tm - model)
ylabel("°C"); xlabel("time (min)"); title("Residuals")
ylim([-5 5])</pre>

<h4>6. Other kinds of 2-D plots, and saving</h4>
<p>The same labels, legends and limits work for <code>scatter</code>, <code>bar</code>,
<code>histogram</code>, <code>stairs</code>, <code>area</code>, <code>errorbar</code> and the rest (see the
function pages under Plotting). <code>saveas(gcf, "cooling.png")</code> saves the current figure as PNG, PDF
or SVG by its extension; in the app the figure window has a save button too.</p>
<pre class="ex" data-fig="tut-2d-more">rng(7);
tm = 0:2:40;
err = 1.5 * randn(size(tm));
subplot(1, 2, 1)
errorbar(tm, 20 + 70 * exp(-tm / 12) + err, 1.5 * ones(size(tm)))
title("errorbar")
subplot(1, 2, 2)
histogram(err, 8)
title("histogram of the noise")
saveas(gcf, "cooling.png")</pre>
`,
});
