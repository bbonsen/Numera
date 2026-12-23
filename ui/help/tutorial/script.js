// Tutorial part: Writing a script. Shown in the help's Tutorial page, in `order`.
//
// html is the part's text, as in the guides of ui/help.js: <p>, <h4>, <ul>, and <pre class="ex">
// for code the reader can run (data-fig="tut-…" when it draws, so the picture is shown). Sample
// files it uses belong in examples/tutorial/. A part with empty html is left out of the page.
(window.NUMERA_TUTORIAL ||= []).push({
  order: 2,
  id: "script",
  title: "Writing a script",
  html: `
<p>A script is a file of commands that runs from top to bottom, as if you typed them in the
console. Write one when a calculation has more than a few steps, when you want to run it again
with other numbers, or when you want to keep it. This part builds a small script that works out
how a cup of coffee cools, prints a table and draws a plot. The file is
<code>examples/tutorial/cooling.m</code>.</p>

<h4>1. Write the script</h4>
<p>Make a new script (File ▸ New Script) and save it as <code>cooling.m</code>. A script name follows
the rules of a variable name: letters, digits and <code>_</code>, starting with a letter. Type this
in it (Run tries it without a file):</p>
<pre class="ex" data-fig="tut-script-cooling">% cooling.m: how a cup of coffee cools in a room (Newton's law of cooling).
% Run it from the console: cd to this folder, then type  cooling

%% The data
room = 21;          % room temperature, °C
start = 90;         % coffee temperature at t = 0, °C
k = 0.045;          % cooling rate, 1/min
t = 0:5:60;         % minutes

%% The calculation
T = temperature(t, room, start, k);
ready = drinkable(room, start, k, 60);

%% The results
fprintf("%5s  %8s\\n", "min", "°C");
fprintf("%5d  %8.1f\\n", [t; T]);
fprintf("Drinkable (60 °C) after %.1f minutes\\n", ready);

plot(t, T, "-o")
hold on
plot([0 60], [60 60], "--")
xlabel("time (min)"); ylabel("temperature (°C)")
title("A cup of coffee cooling")
legend("coffee", "drinkable")

% Functions in a script come after its code.
function T = temperature(t, room, start, k)
  % The temperature at times t: it falls towards room temperature.
  T = room + (start - room) * exp(-k * t);
end

function t = drinkable(room, start, k, limit)
  % The time at which the temperature reaches limit.
  if limit &lt;= room || limit &gt;= start
    error("The limit must lie between %g and %g °C", room, start);
  end
  t = -log((limit - room) / (start - room)) / k;
end</pre>
<ul>
<li><code>%</code> starts a comment, and <code>%%</code> starts a section. In the app each section is a cell of its own that you can run by itself.</li>
<li>A semicolon at the end of a line stops it from printing its result.</li>
<li>The two functions at the end belong to the script. Its code calls them by name. They see only their
own arguments, not the script's variables, so <code>temperature</code> works for any room and any cup.</li>
<li><code>fprintf</code> with a matrix repeats its format for each column, so <code>[t; T]</code> prints one row of the table per time.</li>
</ul>

<h4>2. Run it from the console</h4>
<p>Go to the script's folder, then type its name without <code>.m</code>:</p>
<pre>cd examples/tutorial
cooling</pre>
<pre class="out">  min        °C
    0      90.0
    5      76.1
   10      65.0
   15      56.1
   20      49.1
   25      43.4
   30      38.9
   35      35.3
   40      32.4
   45      30.1
   50      28.3
   55      26.8
   60      25.6
Drinkable (60 °C) after 12.7 minutes</pre>
<p>The variables of the script (<code>t</code>, <code>T</code>, <code>ready</code> …) are now in the
workspace: type <code>whos</code> to see them, or <code>T(end)</code> to see the last temperature.
<code>run("examples/tutorial/cooling.m")</code> runs the script from any folder.</p>

<h4>3. Errors tell you where they are</h4>
<p><code>drinkable</code> checks its input and stops with <code>error</code> when the limit cannot be
reached. The message names the script and the line. To handle an error yourself, wrap the call in
<code>try</code>/<code>catch</code>:</p>
<pre class="ex">function t = drinkable(room, start, k, limit)
  if limit &lt;= room || limit &gt;= start
    error("The limit must lie between %g and %g °C", room, start);
  end
  t = -log((limit - room) / (start - room)) / k;
end
try
  drinkable(21, 90, 0.045, 95)
catch err
  disp(err.message)
end</pre>
<pre class="out">The limit must lie between 21 and 90 °C</pre>

<h4>4. Change it and run it again</h4>
<p>Try a lower <code>k</code> (a cup with a lid) or a colder room, save, and type <code>cooling</code>
again. The script always starts from its first line, so the result follows from the file alone.
Once a script grows, move a function into a file of its own, such as <code>temperature.m</code>
next to the script. Then other scripts can use it too; add its folder with <code>addpath</code> to
use it from anywhere.</p>
`,
});
