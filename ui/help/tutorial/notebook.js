// Tutorial part: A first notebook. Shown in the help's Tutorial page, in `order`.
//
// html is the part's text, as in the guides of ui/help.js: <p>, <h4>, <ul>, and <pre class="ex">
// for code the reader can run (data-fig="tut-…" when it draws, so the picture is shown). Sample
// files it uses belong in examples/tutorial/. A part with empty html is left out of the page.
//
// Each <pre class="ex"> is run on its own by scripts/help-figures.mjs, so it must not need
// variables from another block; code that does is shown as a plain <pre>.
(window.NUMERA_TUTORIAL ||= []).push({
  order: 1,
  id: "notebook",
  title: "A first notebook",
  html: `
<p>A notebook mixes text, math, code and the plots it draws in one document, like a lab journal that can
recompute itself. In this part you write one from start to finish: how fast a cup of coffee cools, and when
it is cool enough to drink. The finished notebook is <code>examples/tutorial/first-notebook.nmd</code>.</p>

<h4>1. A new notebook</h4>
<p>Press <b>Notebook</b> in the toolbar. A notebook is made of <b>cells</b>: text cells and code cells. Use the
<b>+ Text</b> and <b>+ Code</b> buttons between the cells to add one where you need it, and the bin in a cell's
toolbar (<b>Delete cell</b>) to remove it. A new notebook starts with an example of each; remove them, or type over them.</p>

<h4>2. Text and math</h4>
<p>Add a text cell and type the question and the model. Text cells are Markdown: <code>#</code> starts a heading,
<code>*…*</code> is italic and <code>**…**</code> bold. Math is LaTeX between dollar signs, inline as
<code>$T_0$</code> or on a line of its own between double dollar signs:</p>
<pre># How fast does coffee cool?

A cup of coffee at $T_0 = 90\\,°C$ stands in a room at $T_a = 20\\,°C$. Newton's law of cooling says
the difference to the room shrinks exponentially:

$$T(t) = T_a + (T_0 - T_a)\\,e^{-kt}$$

with a cooling rate $k$ of about 0.04 per minute for a mug.</pre>
<p>Press <kbd>Esc</kbd> (or click outside the cell) to see it typeset; double-click it to edit it again.</p>

<h4>3. Code and a plot</h4>
<p>Add a code cell below it, type the model in Numera code and press <kbd>Shift</kbd>+<kbd>Enter</kbd> to run it.
A line that ends in a semicolon prints nothing; the plot appears right under the cell.</p>
<pre class="ex" data-fig="tut-notebook-cooling">Ta = 20;      % room temperature [°C]
T0 = 90;      % coffee at the start [°C]
k = 0.04;     % cooling rate [1/min]
t = linspace(0, 60, 200);
T = Ta + (T0 - Ta) * exp(-k * t);
plot(t, T, "linewidth", 2)
hold on
plot([0 60], [60 60], "--")      % drinkable below this line
hold off
xlabel("time [min]"); ylabel("temperature [°C]")
title("A cooling cup of coffee")</pre>
<p>Change <code>k</code> to <code>0.08</code> (a thin cup) and run the cell again: the curve updates in place.</p>

<h4>4. The variables panel</h4>
<p>Open <b>Variables</b> in the sidebar (<b>Show or hide the sidebar</b> at the top left, or
<kbd>Ctrl</kbd>/<kbd>⌘</kbd>&nbsp;<kbd>B</kbd>). It lists what the code has computed so far: the scalars
<code>Ta</code>, <code>T0</code> and <code>k</code> with their values, and <code>t</code> and <code>T</code> as
1×200 vectors. All the cells of a notebook share these variables, and so does the console, so you can try
<code>max(T)</code> there without adding a cell. <b>Restart</b> clears them; <b>Run all</b> then computes them again
from the top.</p>

<h4>5. Use a result in the text</h4>
<p>The coffee is comfortable below 60 °C. Add a short text cell and a code cell that solves
<i>T</i>(<i>t</i>) = 60 for <i>t</i>:</p>
<pre>## When can I drink it?

Below 60 °C coffee is comfortable to drink. Solving $T(t) = 60$ for $t$ gives
$t = \\ln\\frac{T_0 - T_a}{60 - T_a} / k$.</pre>
<pre>t60 = log((T0 - Ta) / (60 - Ta)) / k</pre>
<pre class="out">t60 = 13.9904</pre>
<p>Then a last text cell that quotes the answer. <code>{{t60:.1f}}</code> is replaced by the value with one
decimal, and it follows when you change the model and run the notebook again:</p>
<pre>After {{t60:.1f}} minutes the coffee is at 60 °C.</pre>
<p>which reads “After 14.0 minutes the coffee is at 60 °C.”</p>

<h4>6. Save and export</h4>
<p><b>Save</b> (<kbd>Ctrl</kbd>/<kbd>⌘</kbd>&nbsp;<kbd>S</kbd>) writes a <code>.nmd</code> file. It is plain
Markdown with the code in <code>\`\`\`numera</code> blocks and the last results stored under them, so it reads
well on GitHub and in a diff. <b>Export</b> makes a PDF, an ODT document for a word processor or a web page
(HTML), with or without the code. From a terminal the same is</p>
<pre>numera notebook export first-notebook.nmd -o first-notebook.pdf
numera notebook export first-notebook.nmd -o report.odt --no-code</pre>
<p>Both run the notebook first, so the document always matches the code. More on text cells, values in text,
citations and export templates: <a href="#" data-goto="guide:notebooks">Notebooks &amp; scripts</a>.</p>
`,
});
