// Tutorial part: Tables, typeset math and export. Shown in the help's Tutorial page, in `order`.
//
// html is the part's text, as in the guides of ui/help.js: <p>, <h4>, <ul>, and <pre class="ex">
// for code the reader can run (data-fig="tut-…" when it draws, so the picture is shown). Sample
// files it uses belong in examples/tutorial/. A part with empty html is left out of the page.
(window.NUMERA_TUTORIAL ||= []).push({
  order: 7,
  id: "typesetting",
  title: "Tables, typeset math and export",
  html: `<p>This part follows one small data set from start to finish: read a CSV file a logger wrote,
clean it, group it, work with its dates, show the results as typeset math, and put it all in a notebook
that exports to PDF, ODT, HTML or LaTeX.</p>
<p>The file is <code>examples/tutorial/weather.csv</code> in the Numera folder: a week of temperature and wind
readings every three hours at two stations. To follow along in any folder, run this first: it writes the same
file into the working folder (<code>pwd</code> shows which).</p>
<pre class="ex">% the sample: a week of readings every 3 hours at two stations, as a logger writes them
t = datetime(2024, 3, 4) + hours(0:3:165)';
h = hours(t - t(1));
oslo = round(2 + 4 * sin(2*pi*(h - 9)/24) + h/40, 1);
rome = round(12 + 5 * sin(2*pi*(h - 9)/24) - h/80, 1);
wind = round(3 + 2 * cos(h/17), 1);
s = ["Oslo"; "Rome"];
station = [s(ones(56, 1)); s(2*ones(56, 1))];
T = table("time", [t; t], "station", station, "temp", [oslo; rome] * unit("°C"), "wind", [wind; wind + 1] * unit("m/s"));
% what goes wrong in real files: stray spaces and case, a missing value, a sensor code, a row twice
T.station([5 23]) = [" oslo"; "OSLO "];
T.temp(17) = NaN * unit("°C");
T.temp(80) = -99 * unit("°C");
T = [T(1:40, :); T(40, :); T(41:end, :)];
writetable(T, "weather.csv");</pre>

<h4>1. Read it and look</h4>
<p><code>readtable</code> reads the header and guesses each column: dates become datetimes, numbers numbers, the rest
text. A unit in the header, <code>temp (°C)</code>, gives the column that unit.</p>
<pre class="ex">T = readtable("weather.csv");
size(T)
head(T, 4)
summary(T)
unique(T.station)'</pre>
<p><code>summary</code> already shows what needs cleaning: four ways of writing two station names, a missing
temperature, and a minimum of −99 °C, the logger's code for a failed reading.</p>

<h4>2. Clean it</h4>
<pre class="ex">T.station = strip(T.station);                       % " oslo" → "oslo"
T.station(lower(T.station) == "oslo") = "Oslo";      % one spelling
T.temp(double(T.temp) &lt; -50) = NaN * unit("°C");     % the error code is a missing value
T = unique(T, "stable");                             % the row that is there twice
T = T(~isnan(double(T.temp)), :);                    % no readings without a temperature
height(T)
unique(T.station)'</pre>
<p>Values in a column with a unit are quantities, so a missing one is <code>NaN * unit("°C")</code> and a comparison
with a plain number goes through <code>double</code>. <code>unique</code> on a table compares whole rows.</p>

<h4>3. Group it</h4>
<p><code>groupsummary</code> gives one row per group. Grouping a datetime column by <code>"day"</code> (or
<code>"hour"</code>, <code>"week"</code>, <code>"month"</code>, …) bins it first. The results keep the unit.</p>
<pre class="ex">S = groupsummary(T, "station", "mean, min, max", "temp")
O = removevars(T(T.station == "Oslo", :), "station");
R = removevars(T(T.station == "Rome", :), "station");
D = groupsummary(O, "time", "day", "mean, max", "temp")</pre>

<h4>4. Work with the dates</h4>
<p>Subtracting datetimes gives a duration; <code>hour</code>, <code>weekday</code> and <code>datestr</code> take them apart.</p>
<pre class="ex">first = min(T.time)
span = max(T.time) - first
datestr(first, "eee d MMM yyyy")
noon = T(hour(T.time) == 12, :);
height(noon)</pre>
<p><code>retime</code> puts one table on new times, and <code>synchronize</code> puts several side by side on common
times. Each step can interpolate, take the previous value, or aggregate (<code>mean</code>, <code>max</code>, …):</p>
<pre class="ex">H = retime(O, "hourly", "linear");          % every hour, between the readings
height(H)
B = synchronize(O, R, "regular", "mean", "TimeStep", hours(6));
head(B, 3)</pre>
<pre class="ex">plot(O.time, O.temp, ".-", R.time, R.temp, ".-")
legend("Oslo", "Rome")
ylabel("temperature (°C)")
title("A week of readings")</pre>

<h4>5. Typeset math</h4>
<p><code>show</code> typesets LaTeX math, or a value with a name and a number format; <code>latex</code> gives the
LaTeX of any value, a table too. <code>typeset on</code> shows every result typeset.</p>
<pre class="ex">show('\\bar{T} = \\frac{1}{n} \\sum_{i=1}^{n} T_i')
m = mean(O.temp)
show('\\bar{T}_{\\mathrm{Oslo}}', m, ".1f")
latex(D(1:2, :))</pre>
<pre class="ex">typeset on
S
typeset off</pre>

<h4>6. A notebook</h4>
<p>A notebook (<code>.nmd</code>) is Markdown with code cells: text, math between <code>\$…\$</code> or
<code>\$\$…\$\$</code>, and <code>{{name}}</code> for a value computed in a cell, here with one decimal. Front matter at the
top gives the title block of the export. This is <code>examples/tutorial/weather.nmd</code>; open it with
<b>File ▸ Open…</b> and run all its cells:</p>
<pre>---
title: A week of weather in Oslo and Rome
author: [Numera tutorial]
date: March 2024
abstract: |
  Readings every three hours at two stations, cleaned, grouped by day and compared.
---

The logger writes \`weather.csv\` next to this notebook. Its station names are not written the
same way every time, one reading is missing, one is the sensor's error code \$-99\$, and one row
is there twice.

\`\`\`numera
T = readtable("weather.csv");
T.station = strip(T.station);
T.station(lower(T.station) == "oslo") = "Oslo";
T.temp(double(T.temp) &lt; -50) = NaN * unit("°C");
T = unique(T, "stable");
T = T(~isnan(double(T.temp)), :);
S = groupsummary(T, "station", "mean, min, max", "temp")
\`\`\`

## Daily means

The mean of the \$n\$ readings of a day is

\$\$
\\bar{T} = \\frac{1}{n} \\sum_{i=1}^{n} T_i .
\$\$

\`\`\`numera
O = removevars(T(T.station == "Oslo", :), "station");
R = removevars(T(T.station == "Rome", :), "station");
D = groupsummary(O, "time", "day", "mean", "temp");
m = mean(O.temp);
warmest = max(D.mean_temp);
plot(O.time, O.temp, ".-", R.time, R.temp, ".-")
legend("Oslo", "Rome"); ylabel("temperature (°C)")
\`\`\`

Over the week Oslo averaged {{m:.1f}}, and its warmest day had a mean of {{warmest:.1f}}.</pre>

<h4>7. Export it</h4>
<p><b>File ▸ Export…</b> asks for the format (PDF, ODT for LibreOffice and Word, a web page, or LaTeX with its
figures as a .zip for Overleaf), whether to include the code, and the layout: article, report or two columns.
From a terminal, the format follows the file name:</p>
<pre>numera notebook export weather.nmd -o weather.pdf
numera notebook export weather.nmd -o weather.odt --no-code
numera notebook export weather.nmd -o weather.tex --template report</pre>
<p>The PDF is typeset by Numera itself, so no LaTeX installation is needed. Help ▸ Export has the details:
captions, cross-references, bibliographies and citation styles.</p>

<h4>The whole analysis as one script</h4>
<p>Put together, with the daily means drawn over the readings:</p>
<pre class="ex" data-fig="tut-weather">% the sample: a week of readings every 3 hours at two stations, as a logger writes them
t = datetime(2024, 3, 4) + hours(0:3:165)';
h = hours(t - t(1));
oslo = round(2 + 4 * sin(2*pi*(h - 9)/24) + h/40, 1);
rome = round(12 + 5 * sin(2*pi*(h - 9)/24) - h/80, 1);
wind = round(3 + 2 * cos(h/17), 1);
s = ["Oslo"; "Rome"];
station = [s(ones(56, 1)); s(2*ones(56, 1))];
T = table("time", [t; t], "station", station, "temp", [oslo; rome] * unit("°C"), "wind", [wind; wind + 1] * unit("m/s"));
% what goes wrong in real files: stray spaces and case, a missing value, a sensor code, a row twice
T.station([5 23]) = [" oslo"; "OSLO "];
T.temp(17) = NaN * unit("°C");
T.temp(80) = -99 * unit("°C");
T = [T(1:40, :); T(40, :); T(41:end, :)];
writetable(T, "weather.csv");

T = readtable("weather.csv");
T.station = strip(T.station);
T.station(lower(T.station) == "oslo") = "Oslo";
T.temp(double(T.temp) &lt; -50) = NaN * unit("°C");
T = unique(T, "stable");
T = T(~isnan(double(T.temp)), :);
O = removevars(T(T.station == "Oslo", :), "station");
R = removevars(T(T.station == "Rome", :), "station");
D = groupsummary(O, "time", "day", "mean", "temp");
plot(O.time, O.temp, ".-", R.time, R.temp, ".-"); hold on
stairs(D.day_time, D.mean_temp, "k", "LineWidth", 2)
legend("Oslo", "Rome", "Oslo, daily mean")
ylabel("temperature (°C)")
title("A week of weather")</pre>
`,
});
