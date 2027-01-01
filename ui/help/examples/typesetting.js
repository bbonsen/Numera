// Function examples for the help's function pages: typeset math, tables, dates & durations.
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<pre class="ex" data-fn="latex">A = [1 2; 3 4];
disp(latex(A))
G = tf([1 2], [1 3 2]);
disp(latex(G))</pre>
<pre class="out">\\begin{bmatrix} 1 &amp; 2 \\\\ 3 &amp; 4 \\end{bmatrix}
\\frac{s + 2}{s^{2} + 3 s + 2}</pre>

<pre class="ex" data-fn="latex">syms x
disp(latex(int(x^2 * exp(x), x)))
disp(latex(pi, ".3f"))</pre>
<pre class="out">e^{x} \\left(x^{2} - 2 x + 2\\right)
3.142</pre>

<pre class="ex" data-fig="fn-show">show('\\frac{d}{dt} x = A x + B u')
show('A', [1 2; 3 4])
show('g', 9.81, ".2f m/s^2")</pre>

<pre class="ex" data-fig="fn-typeset">typeset on
A = [1/2 0; 0 2]
s = struct("mass", 2, "name", "cart")
typeset off</pre>

<pre class="ex" data-fn="table">T = table("city", ["Oslo"; "Rome"; "Lima"], "temp", [3.5; 18; 19], "rain", [true; false; false])</pre>
<pre class="out">T = 3×3 table

    city    temp    rain
    ────    ────    ────
    Oslo     3.5       1
    Rome      18       0
    Lima      19       0</pre>

<pre class="ex" data-fn="table">% MATLAB's form: columns named after the variables
id = [1; 2; 3];
speed = [50; 90; 120] * unit("km/h");
T = table(id, speed)
T.speed(2)</pre>
<pre class="out">T = 3×2 table

    id    speed (km/h)
    ──    ────────────
     1              50
     2              90
     3             120
ans = 90 km/h</pre>

<pre class="ex" data-fn="readtable">% write a small CSV file first, then read it back
fid = fopen("cities.csv", "w");
fprintf(fid, "city,temp (°C),rain\\nOslo,3.5,12\\nRome,18,0\\nLima,19,1\\n");
fclose(fid);
T = readtable("cities.csv")
T.temp</pre>
<pre class="out">T = 3×3 table

    city    temp (°C)    rain
    ────    ─────────    ────
    Oslo          3.5      12
    Rome           18       0
    Lima           19       1
ans (°C) =

   3.5000
       18
       19</pre>

<pre class="ex" data-fn="writetable">T = table("t", seconds([0; 1; 2]), "v", [0; 4.9; 9.8] * unit("m/s"));
writetable(T, "fall.csv");
disp(fileread("fall.csv"))
writetable(T, "fall.xlsx");     % Excel, with a row of units under the header
writetable(T, "fall.parquet");  % Parquet keeps the units in the column metadata
B = readtable("fall.parquet");
B.v</pre>
<pre class="out">t,v (m/s)
00:00:00,0
00:00:01,4.9
00:00:02,9.8

ans (m/s) =

        0
   4.9000
   9.8000</pre>

<pre class="ex" data-fn="writetable">% row names go in a first column only when asked for, as in MATLAB
T = table("pop", [0.7; 2.8], "area", [454; 1285]);
T.Properties.RowNames = ["Oslo" "Rome"];
writetable(T, "cities.csv", "WriteRowNames", true);
disp(fileread("cities.csv"))
B = readtable("cities.csv", "ReadRowNames", true);
B("Rome", :)</pre>
<pre class="out">Row,pop,area
Oslo,0.7,454
Rome,2.8,1285

ans = 1×2 table

            pop    area
    ────    ───    ────
    Rome    2.8    1285</pre>

<pre class="ex" data-fn="array2table">M = [1 2 3; 4 5 6];
T = array2table(M, "a, b, c")</pre>
<pre class="out">T = 2×3 table

    a    b    c
    ─    ─    ─
    1    2    3
    4    5    6</pre>

<pre class="ex" data-fn="table2array">T = table("x", [1; 2; 3], "y", [10; 20; 30]);
M = table2array(T)
M = table2array(T(2:3, "y"))</pre>
<pre class="out">M =

    1   10
    2   20
    3   30

M =

   20
   30</pre>

<pre class="ex" data-fn="head">T = table("n", (1:10)', "square", ((1:10).^2)');
head(T, 3)</pre>
<pre class="out">ans = 3×2 table

    n    square
    ─    ──────
    1         1
    2         4
    3         9</pre>

<pre class="ex" data-fn="tail">T = table("n", (1:10)', "square", ((1:10).^2)');
tail(T, 2)</pre>
<pre class="out">ans = 2×2 table

    n     square
    ──    ──────
     9        81
    10       100</pre>

<pre class="ex" data-fn="height">T = table("x", (1:5)', "y", rand(5, 1));
height(T)
width(T)</pre>
<pre class="out">ans = 5
ans = 2</pre>

<pre class="ex" data-fn="width">T = table("a", 1, "b", 2, "c", 3);
width(T)</pre>
<pre class="out">ans = 3</pre>

<pre class="ex" data-fn="colnames">T = table("city", ["Oslo"; "Rome"], "temp", [3.5; 18]);
disp(colnames(T))</pre>
<pre class="out">city, temp</pre>

<pre class="ex" data-fn="summary">T = table("city", ["Oslo"; "Rome"; "Lima"; "Oslo"], "temp", [3.5; 18; NaN; 5]);
summary(T)</pre>
<pre class="out">4×2 table

  city  text     3 unique  most common "Oslo" (2)
  temp  numeric  min 3.5  median 5  max 18  mean 8.83333  missing 1</pre>

<pre class="ex" data-fn="sortrows">T = table("city", ["Oslo"; "Rome"; "Lima"], "temp", [3.5; 18; 19]);
sortrows(T, "temp", "descend")</pre>
<pre class="out">ans = 3×2 table

    city    temp
    ────    ────
    Lima      19
    Rome      18
    Oslo     3.5</pre>

<pre class="ex" data-fn="groupsummary">T = table("region", ["north"; "south"; "north"; "south"; "north"], "sales", [10; 25; 14; 30; 12]);
G = groupsummary(T, "region", "mean, max", "sales")</pre>
<pre class="out">G = 2×4 table

    region    GroupCount    mean_sales    max_sales
    ──────    ──────────    ──────────    ─────────
    north              3            12           14
    south              2          27.5           30</pre>

<pre class="ex" data-fn="groupsummary">% group by time bins: daily means of hourly readings
t = datetime(2024, 5, 1) + hours(0:47)';
T = table("t", t, "P", (1:48)' * unit("kW"));
G = groupsummary(T, "t", "day", "mean", "P")</pre>
<pre class="out">G = 2×3 table

      day_t       GroupCount    mean_P (kW)
    ──────────    ──────────    ───────────
    2024-05-01            24           12.5
    2024-05-02            24           36.5</pre>

<pre class="ex" data-fn="innerjoin">people = table("name", ["Ann"; "Bob"; "Cyd"], "city", ["Oslo"; "Rome"; "Paris"]);
cities = table("city", ["Oslo"; "Rome"], "country", ["Norway"; "Italy"]);
innerjoin(people, cities, "city")</pre>
<pre class="out">ans = 2×3 table

    name    city    country
    ────    ────    ───────
    Ann     Oslo    Norway
    Bob     Rome    Italy</pre>

<pre class="ex" data-fn="join">people = table("name", ["Ann"; "Bob"; "Cyd"], "city", ["Oslo"; "Rome"; "Paris"]);
cities = table("city", ["Oslo"; "Rome"], "country", ["Norway"; "Italy"]);
join(people, cities, "city")    % keeps Cyd, with a missing country</pre>
<pre class="out">ans = 3×3 table

    name    city     country
    ────    ─────    ───────
    Ann     Oslo     Norway
    Bob     Rome     Italy
    Cyd     Paris</pre>

<pre class="ex" data-fn="removevars">T = table("a", [1; 2], "b", [3; 4], "c", [5; 6]);
removevars(T, "b")</pre>
<pre class="out">ans = 2×2 table

    a    c
    ─    ─
    1    5
    2    6</pre>

<pre class="ex" data-fn="renamevars">T = table("v", [50; 90] * unit("km/h"), "t", [1; 2]);
T = renamevars(T, "v", "speed");
disp(colnames(T))
T.speed</pre>
<pre class="out">speed, t
ans (km/h) =

   50
   90</pre>

<pre class="ex" data-fn="addvars">T = table("t", [0; 1; 2], "v", [0; 2; 4]);
T = addvars(T, [0; 1; 4] * unit("m"), "NewVariableNames", "d", "After", "t")</pre>
<pre class="out">T = 3×3 table

    t    d (m)    v
    ─    ─────    ─
    0        0    0
    1        1    2
    2        4    4</pre>

<pre class="ex" data-fn="movevars">T = table("a", 1, "b", 2, "c", 3);
T = movevars(T, "c", "Before", "a");
disp(colnames(T))</pre>
<pre class="out">c, a, b</pre>

<pre class="ex" data-fn="stack">W = table("day", [1; 2], "Oslo", [3; 5], "Rome", [18; 20]);
L = stack(W, ["Oslo" "Rome"], "NewDataVariableName", "temp", "IndexVariableName", "city")</pre>
<pre class="out">L = 4×3 table

    day    city    temp
    ───    ────    ────
      1    Oslo       3
      1    Rome      18
      2    Oslo       5
      2    Rome      20</pre>

<pre class="ex" data-fn="unstack">L = table("day", [1; 1; 2; 2], "city", ["Oslo"; "Rome"; "Oslo"; "Rome"], "temp", [3; 18; 5; 20]);
W = unstack(L, "temp", "city")</pre>
<pre class="out">W = 2×3 table

    day    Oslo    Rome
    ───    ────    ────
      1       3      18
      2       5      20</pre>

<pre class="ex" data-fn="unstack">% several rows in one cell: combine them with a function
L = table("k", [1; 1; 1; 2], "what", ["x"; "x"; "y"; "x"], "n", [1; 2; 5; 7] * unit("kg"));
U = unstack(L, "n", "what", "AggregationFunction", @mean)</pre>
<pre class="out">U = 2×3 table

    k    x (kg)    y (kg)
    ─    ──────    ──────
    1       1.5         5
    2         7       NaN</pre>

<pre class="ex" data-fig="fn-retime">% readings every 10 minutes, as hourly means
t = datetime(2024, 5, 1, 8, 0, 0) + minutes(0:10:230)';
P = 2 + sin((0:23)' / 3) + 0.2 * cos((0:23)' * 2);
T = table("t", t, "P", P * unit("kW"));
H = retime(T, "hourly", "mean");
plot(T.t, T.P, ".-"); hold on
stairs(H.t, H.P, "LineWidth", 2)
legend("every 10 min", "hourly mean")
title("retime(T, ""hourly"", ""mean"")")</pre>

<pre class="ex" data-fn="retime">T = table("t", hours([0; 1; 3]), "x", [1; 2; 4]);
R = retime(T, hours(0:3)', "linear")
R = retime(T, "regular", "previous", "TimeStep", minutes(90))</pre>
<pre class="out">R = 4×2 table

       t        x
    ────────    ─
    00:00:00    1
    01:00:00    2
    02:00:00    3
    03:00:00    4
R = 3×2 table

       t        x
    ────────    ─
    00:00:00    1
    01:30:00    2
    03:00:00    4</pre>

<pre class="ex" data-fn="synchronize">indoor = table("t", datetime(2024, 1, 1, [0; 2], 0, 0), "T", [20; 22] * unit("°C"));
outdoor = table("t", datetime(2024, 1, 1, [1; 2], 0, 0), "T", [5; 7] * unit("°C"));
S = synchronize(indoor, outdoor)
S = synchronize(indoor, outdoor, "union", "linear")</pre>
<pre class="out">S = 3×3 table

           t            T_indoor (°C)    T_outdoor (°C)
    ────────────────    ─────────────    ──────────────
          2024-01-01               20               NaN
    2024-01-01 01:00              NaN                 5
    2024-01-01 02:00               22                 7
S = 3×3 table

           t            T_indoor (°C)    T_outdoor (°C)
    ────────────────    ─────────────    ──────────────
          2024-01-01               20                 3
    2024-01-01 01:00               21                 5
    2024-01-01 02:00               22                 7</pre>

<pre class="ex" data-fn="parquetread">T = table("id", (1:1000)', "price", mod((1:1000)' * 37, 250));
writetable(T, "sales.parquet");
% only some columns, only some rows
S = parquetread("sales.parquet", "SelectedVariableNames", "price", "RowFilter", @(T) T.price &gt; 245);
height(S)
head(S, 3)</pre>
<pre class="out">ans = 16
ans = 3×1 table

    price
    ─────
      249
      248
      247</pre>

<pre class="ex" data-fn="parquetinfo">T = table("id", (1:500)', "price", rand(500, 1));
writetable(T, "sales.parquet");
info = parquetinfo("sales.parquet");
info.NumRows
info.VariableNames</pre>
<pre class="out">ans = 500
ans = 1×2 string array

    "id"    "price"</pre>

<pre class="ex" data-fn="scantable">T = table("id", (1:5000)', "price", mod((1:5000)' * 37, 250));
writetable(T, "big.csv");
% one row of [rows, sum of prices] per chunk of 2000 rows, then add them up
R = scantable("big.csv", @(T) [height(T) sum(T.price)], "ReadSize", 2000)
sum(R)</pre>
<pre class="out">R =

     2000   249000
     2000   249000
     1000   124500

ans =

     5000   622500</pre>

<pre class="ex" data-fn="lazytable">regions = ["north"; "south"];
T = table("region", regions(mod(0:999, 2)' + 1), "price", mod((1:1000)' * 37, 250));
writetable(T, "sales.parquet");
L = lazytable("sales.parquet");
L = where(L, @(T) T.price &gt; 100);
G = gather(groupsummary(L, "region", "mean", "price"))</pre>
<pre class="out">G = 2×3 table

    region    GroupCount    mean_price
    ──────    ──────────    ──────────
    north            300           175
    south            296           175</pre>

<pre class="ex" data-fn="where">T = table("name", ["Ann"; "Bob"; "Cyd"], "age", [31; 25; 40]);
where(T, @(T) T.age &gt; 30)</pre>
<pre class="out">ans = 2×2 table

    name    age
    ────    ───
    Ann      31
    Cyd      40</pre>

<pre class="ex" data-fn="select">T = table("a", [1; 2], "b", [3; 4], "c", [5; 6]);
select(T, ["c" "a"])</pre>
<pre class="out">ans = 2×2 table

    c    a
    ─    ─
    5    1
    6    2</pre>

<pre class="ex" data-fn="gather">T = table("x", (1:100)', "y", ((1:100).^2)');
writetable(T, "xy.csv");
L = head(where(lazytable("xy.csv"), @(T) T.y &gt; 50), 3);   % nothing read yet
R = gather(L)</pre>
<pre class="out">R = 3×2 table

    x      y
    ──    ───
     8     64
     9     81
    10    100</pre>

<pre class="ex" data-fn="explain">T = table("id", (1:100)', "price", rand(100, 1), "note", repmat("x", 100, 1));
writetable(T, "sales.parquet");
L = select(where(lazytable("sales.parquet"), @(T) T.price &gt; 0.5), "id");
explain(L)</pre>

<pre class="ex" data-fn="save">x = linspace(0, 1, 5);
T = table("t", [1; 2], "v", [3; 4] * unit("m/s"));
save("data.mat", "x", "T");
clear x T
load("data.mat");
x
T.v</pre>
<pre class="out">x =

        0   0.2500   0.5000   0.7500        1

ans (m/s) =

   3
   4</pre>

<pre class="ex" data-fn="load">a = magic(3); note = "calibrated";
save("run1.mat", "a", "note");
S = load("run1.mat", "a")       % one variable
load("run1.mat");               % or all of them
disp(note)</pre>
<pre class="out">S =

   8   1   6
   3   5   7
   4   9   2

calibrated</pre>

<pre class="ex" data-fn="datetime">t = datetime(2024, 3, 1, 14, 30, 0)
t2 = datetime("2024-03-15 09:00")
d = t2 - t
t + hours(2)
z = datetime(2024, 7, 1, 12, 0, 0, "TimeZone", "Europe/Amsterdam")</pre>
<pre class="out">t = 2024-03-01 14:30
t2 = 2024-03-15 09:00
d = 330:30:00
ans = 2024-03-01 16:30
z = 2024-07-01 12:00 CEST</pre>

<pre class="ex" data-fig="fn-datetime">% a month of daily readings on a date axis
t = datetime(2024, 4, 1) + days(0:29);
temp = 12 + 4 * sin((0:29) / 5) + (0:29) / 10;
plot(t, temp, "o-")
ylabel("temperature (°C)")
title("April 2024")</pre>

<pre class="ex" data-fn="duration">d = duration(1, 30, 0)
d = duration("00:45:10")
hours(d)
d * 2</pre>
<pre class="out">d = 01:30:00
d = 00:45:10
ans = 0.7528
ans = 01:30:20</pre>

<pre class="ex" data-fn="NaT">t = [datetime(2024, 1, 1), NaT, datetime(2024, 1, 3)]
isnat(t)</pre>
<pre class="out">t = 1×3 datetime array

    2024-01-01           NaT    2024-01-03

ans =

   0   1   0</pre>

<pre class="ex" data-fn="milliseconds">d = milliseconds(1500)
milliseconds(seconds(2.25))</pre>
<pre class="out">d = 00:00:01.500
ans = 2250</pre>

<pre class="ex" data-fn="seconds">d = seconds(90)
seconds(minutes(2))</pre>
<pre class="out">d = 00:01:30
ans = 120</pre>

<pre class="ex" data-fn="minutes">d = minutes([15 30 45])
minutes(hours(1.5))</pre>
<pre class="out">d = 1×3 duration array

    00:15:00    00:30:00    00:45:00

ans = 90</pre>

<pre class="ex" data-fn="hours">t = datetime(2024, 5, 1) + hours(0:6:18)
hours(days(2))</pre>
<pre class="out">t = 1×4 datetime array

    2024-05-01 00:00    2024-05-01 06:00    2024-05-01 12:00    2024-05-01 18:00

ans = 48</pre>

<pre class="ex" data-fn="days">d = days(3) + hours(12)
days(d)</pre>
<pre class="out">d = 84:00:00
ans = 3.5000</pre>

<pre class="ex" data-fn="years">d = years(1)
days(d)</pre>
<pre class="out">d = 8765:49:12
ans = 365.2425</pre>

<pre class="ex" data-fn="year">t = datetime(2024, 3, 1, 14, 30, 5);
[year(t) month(t) day(t)]
[hour(t) minute(t) second(t)]</pre>
<pre class="out">ans =

   2024      3      1

ans =

   14   30    5</pre>

<pre class="ex" data-fn="month">t = datetime(2024, 1:3:12, 1);
month(t)</pre>
<pre class="out">ans =

    1    4    7   10</pre>

<pre class="ex" data-fn="day">t = datetime(2024, 2, 27) + days(0:3);
day(t)</pre>
<pre class="out">ans =

   27   28   29    1</pre>

<pre class="ex" data-fn="hour">t = datetime(2024, 5, 1, 0, 0, 0) + hours([1.5 13 23]);
hour(t)</pre>
<pre class="out">ans =

    1   13   23</pre>

<pre class="ex" data-fn="minute">t = datetime(2024, 5, 1, 10, 0, 0) + minutes([5 59 61]);
minute(t)</pre>
<pre class="out">ans =

    5   59    1</pre>

<pre class="ex" data-fn="second">t = datetime(2024, 5, 1, 10, 0, 12.5);
second(t)</pre>
<pre class="out">ans = 12.5000</pre>

<pre class="ex" data-fn="weekday">t = datetime(2024, 5, 1) + days(0:6);
weekday(t)      % 1 = Sunday … 7 = Saturday</pre>
<pre class="out">ans =

   4   5   6   7   1   2   3</pre>

<pre class="ex" data-fn="datestr">t = datetime(2024, 3, 1, 14, 30, 0);
datestr(t)
datestr(t, "dd MMM yyyy HH:mm")
datestr(t, "eee yyyy-MM-dd")</pre>
<pre class="out">ans = 2024-03-01 14:30
ans = 01 Mar 2024 14:30
ans = Fri 2024-03-01</pre>

<pre class="ex" data-fn="dateshift">t = datetime(2024, 5, 15, 14, 30, 0);
dateshift(t, "start", "month")
dateshift(t, "end", "day")
dateshift(t, "start", "hour")</pre>
<pre class="out">ans = 2024-05-01
ans = 2024-05-15 23:59:59.999
ans = 2024-05-15 14:00</pre>

<pre class="ex" data-fn="tzoffset">t = datetime(2024, [1 7], 1, 12, 0, 0, "TimeZone", "Europe/Amsterdam");
[off, dst] = tzoffset(t)</pre>
<pre class="out">off = 1×2 duration array

    01:00:00    02:00:00

dst = 1×2 duration array

    00:00:00    01:00:00</pre>

<pre class="ex" data-fn="timezones">z = timezones("Europe/Am")
t = datetime(2024, 7, 1, 12, 0, 0, "TimeZone", z(1));
t.TimeZone = "America/New_York"</pre>
<pre class="out">z = Europe/Amsterdam
t = 2024-07-01 06:00 EDT</pre>

<pre class="ex" data-fn="posixtime">t = datetime(2024, 1, 1, 0, 0, 0, "TimeZone", "UTC");
posixtime(t)
datetime(1704067200, "ConvertFrom", "posixtime")</pre>
<pre class="out">ans = 1704067200
ans = 2024-01-01</pre>

<pre class="ex" data-fn="datenum">t = datetime(2024, 1, 1);
n = datenum(t)
datetime(n, "ConvertFrom", "datenum")</pre>
<pre class="out">n = 739252
ans = 2024-01-01</pre>

<pre class="ex" data-fn="exceltime">t = datetime(2024, 1, 1);
e = exceltime(t)
datetime(e, "ConvertFrom", "excel")</pre>
<pre class="out">e = 45292
ans = 2024-01-01</pre>

<pre class="ex" data-fn="isdatetime">isdatetime(datetime(2024, 1, 1))
isdatetime(hours(1))
isdatetime(739252)</pre>
<pre class="out">ans = 1
ans = 0
ans = 0</pre>

<pre class="ex" data-fn="isduration">isduration(hours(1))
isduration(datetime(2024, 1, 1))</pre>
<pre class="out">ans = 1
ans = 0</pre>

<pre class="ex" data-fn="isnat">t = [datetime(2024, 1, 1), NaT, datetime(2024, 1, 3)];
isnat(t)
isnat(t - t(1))      % durations: NaN is missing too</pre>
<pre class="out">ans =

   0   1   0

ans =

   0   1   0</pre>

<pre class="ex" data-fn="timetable">Time = datetime(2024, 3, 1) + hours(0:3)';
temp = [3; 4; 6; 7] * unit("°C");
wind = [2; 3; 3; 4];
TT = timetable(Time, temp, wind)
width(TT)          % the row times are not a variable
TT(2:3, "wind")
TT{:, "wind"}'</pre>
<pre class="out">TT = 4×2 timetable

          Time          temp (°C)    wind
    ────────────────    ─────────    ────
          2024-03-01            3       2
    2024-03-01 01:00            4       3
    2024-03-01 02:00            6       3
    2024-03-01 03:00            7       4
ans = 2
ans = 2×1 timetable

          Time          wind
    ────────────────    ────
    2024-03-01 01:00       3
    2024-03-01 02:00       3
ans =

   2   3   3   4</pre>

<pre class="ex" data-fn="timetable">% regular times from a sample rate, or a step and a start
x = sin((0:5)' / 2);
A = timetable(x, "SampleRate", 2)
B = timetable(x, "TimeStep", minutes(10), "StartTime", datetime(2024, 3, 1, 12, 0, 0));
B.Properties.TimeStep</pre>
<pre class="out">A = 6×1 timetable

        Time           x
    ────────────    ────────
        00:00:00           0
    00:00:00.500    0.479426
        00:00:01    0.841471
    00:00:01.500    0.997495
        00:00:02    0.909297
    00:00:02.500    0.598472
ans = 00:10:00</pre>

<pre class="ex" data-fig="fn-timetable">% a day of readings every 30 minutes, and its 3-hour maxima
t = datetime(2024, 6, 1) + minutes(0:30:1410)';
P = 2 + 1.5 * sin(2*pi*(hours(t - t(1)) - 6) / 24) + 0.3 * cos((1:48)');
TT = timetable(t, P * unit("kW"), "VariableNames", "P");
M = retime(TT, "regular", "max", "TimeStep", hours(3));
plot(TT.t, TT.P, ".-"); hold on
stairs(M.t, M.P, "LineWidth", 2)
legend("every 30 min", "3-hour maximum")</pre>

<pre class="ex" data-fn="table2timetable">T = table("x", [1; 2; 3], "t", seconds([0; 10; 20]));
TT = table2timetable(T)          % the first datetime or duration column
U = table2timetable(table("x", [5; 6]), "RowTimes", hours([1; 2]));
U.Time</pre>
<pre class="out">TT = 3×1 timetable

       t        x
    ────────    ─
    00:00:00    1
    00:00:10    2
    00:00:20    3
ans = 2×1 duration array

    01:00:00
    02:00:00</pre>

<pre class="ex" data-fn="timetable2table">TT = timetable([1; 2], "RowTimes", hours([0; 1]), "VariableNames", "x");
T = timetable2table(TT);
class(T)
width(T)          % the row times are a column now</pre>
<pre class="out">ans = table
ans = 2</pre>

<pre class="ex" data-fn="readtimetable">% write a small CSV file first, then read it as a timetable
fid = fopen("log.csv", "w");
fprintf(fid, "time,level (m)\\n2024-04-01 06:00,1.2\\n2024-04-01 07:00,1.5\\n2024-04-01 08:00,1.4\\n");
fclose(fid);
TT = readtimetable("log.csv")
TT.Properties.StartTime</pre>
<pre class="out">TT = 3×1 timetable

          time          level (m)
    ────────────────    ─────────
    2024-04-01 06:00          1.2
    2024-04-01 07:00          1.5
    2024-04-01 08:00          1.4
ans = 2024-04-01 06:00</pre>

<pre class="ex" data-fn="istimetable">TT = timetable([1; 2], "RowTimes", seconds([0; 1]), "VariableNames", "x");
[istimetable(TT) istable(TT) istabular(TT)]
T = timetable2table(TT);
[istimetable(T) istable(T) istabular(T)]</pre>
<pre class="out">ans =

   1   0   1

ans =

   0   1   1</pre>

<pre class="ex" data-fn="istable">T = table("x", [1; 2]);
istable(T)
istable([1 2])</pre>
<pre class="out">ans = 1
ans = 0</pre>

<pre class="ex" data-fn="istabular">istabular(table("x", 1))
istabular(timetable(1, "RowTimes", seconds(0), "VariableNames", "x"))</pre>
<pre class="out">ans = 1
ans = 1</pre>

<pre class="ex" data-fn="isregular">x = (1:4)';
A = timetable(x, "TimeStep", minutes(5));
[tf, dt] = isregular(A)
B = timetable(x, "RowTimes", minutes([0; 5; 10; 20]));
isregular(B)</pre>
<pre class="out">tf = 1
dt = 00:05:00
ans = 0</pre>

<pre class="ex" data-fn="timerange">t = datetime(2024, 3, 1) + hours(0:5)';
x = (1:6)';
TT = timetable(t, x);
r = timerange("2024-03-01 01:00", "2024-03-01 03:00")   % up to 03:00, not included
TT(r, :)
TT(timerange(t(2), t(4), "closed"), :).x'</pre>
<pre class="out">r = timerange [2024-03-01 01:00, 2024-03-01 03:00)
ans = 2×1 timetable

           t            x
    ────────────────    ─
    2024-03-01 01:00    2
    2024-03-01 02:00    3
ans =

   2   3   4</pre>

<pre class="ex" data-fn="varfun">T = table("site", ["a"; "b"; "a"; "b"], "temp", [3; 18; 5; 20] * unit("°C"), "rain", [12; 0; 8; 1]);
varfun(@mean, T, "InputVariables", ["temp" "rain"])
varfun(@max, T, "GroupingVariables", "site")</pre>
<pre class="out">ans = 1×2 table

    mean_temp (°C)    mean_rain
    ──────────────    ─────────
              11.5         5.25
ans = 2×4 table

    site    GroupCount    max_temp (°C)    max_rain
    ────    ──────────    ─────────────    ────────
    a                2                5          12
    b                2               20           1</pre>

<pre class="ex" data-fn="rowfun">T = table("w", [2; 3; 4] * unit("m"), "h", [1; 2; 5] * unit("m"));
A = rowfun(@(w, h) w * h, T, "OutputVariableNames", "area")
% per group, with two outputs
G = table("g", ["x"; "y"; "x"], "v", [1; 5; 3]);
rowfun(@(v) deal(min(v), max(v)), G, "InputVariables", "v", "GroupingVariables", "g", "OutputVariableNames", ["lo" "hi"])</pre>
<pre class="out">A = 3×1 table

    area (m^2)
    ──────────
             2
             6
            20
ans = 2×4 table

    g    GroupCount    lo    hi
    ─    ──────────    ──    ──
    x             2     1     3
    y             1     5     5</pre>

<pre class="ex" data-fn="lag">x = [5; 7; 6; 9];
TT = timetable(x, "TimeStep", hours(1), "StartTime", datetime(2024, 5, 1));
TT.change = TT.x - lag(TT).x       % the change since the hour before
lag(TT, hours(2)).x'</pre>
<pre class="out">TT = 4×2 timetable

          Time          x    change
    ────────────────    ─    ──────
          2024-05-01    5       NaN
    2024-05-01 01:00    7         2
    2024-05-01 02:00    6        -1
    2024-05-01 03:00    9         3
ans =

   NaN   NaN     5     7</pre>

<pre class="ex" data-fn="outerjoin">orders = table("id", [1; 2; 3], "qty", [4; 1; 2]);
stock = table("id", [2; 3; 4], "place", ["A3"; "B1"; "C2"]);
outerjoin(orders, stock)                      % both key columns
outerjoin(orders, stock, "MergeKeys", true)   % one key column</pre>
<pre class="out">ans = 4×4 table

    id_orders    qty    id_stock    place
    ─────────    ───    ────────    ─────
            1      4         NaN
            2      1           2    A3
            3      2           3    B1
          NaN    NaN           4    C2
ans = 4×3 table

    id    qty    place
    ──    ───    ─────
     1      4
     2      1    A3
     3      2    B1
     4    NaN    C2</pre>

<pre class="ex" data-fn="parquetwrite">x = [1.5; 2.5; 2.0];
TT = timetable(x, "TimeStep", minutes(10), "StartTime", datetime(2024, 1, 1, 8, 0, 0));
parquetwrite("log.parquet", TT);
class(parquetread("log.parquet"))                        % a table, as in MATLAB
A = parquetread("log.parquet", "OutputType", "auto")     % a timetable again</pre>
<pre class="out">ans = table
A = 3×1 timetable

          Time           x
    ────────────────    ───
    2024-01-01 08:00    1.5
    2024-01-01 08:10    2.5
    2024-01-01 08:20      2</pre>

<pre class="ex" data-fn="featherread">T = table("city", ["Oslo"; "Rome"], "temp", [3.5; 18] * unit("°C"));
featherwrite("cities.feather", T);
B = featherread("cities.feather")
B.temp</pre>
<pre class="out">B = 2×2 table

    city    temp (°C)
    ────    ─────────
    Oslo          3.5
    Rome           18
ans (°C) =

   3.5000
       18</pre>

<pre class="ex" data-fn="featherwrite">t = datetime(2024, 3, 1) + days(0:2)';
level = [1.2; 1.5; 1.4] * unit("m");
featherwrite("levels.feather", timetable(t, level));
TT = featherread("levels.feather", "OutputType", "timetable");
TT.Properties.TimeStep</pre>
<pre class="out">ans = 24:00:00</pre>

<pre class="ex" data-fn="calmonths">datetime(2024, 1, 31) + calmonths(1)    % the end of February
t0 = datetime(2024, 1, 15);
t0 + calmonths(0:3)                    % the same day each month</pre>
<pre class="out">ans = 2024-02-29
ans = 1×4 datetime array

    2024-01-15    2024-02-15    2024-03-15    2024-04-15</pre>

<pre class="ex" data-fn="caldays">d = datetime(2024, 3, 30, 12, 0, 0, "TimeZone", "Europe/Amsterdam");
d + caldays(1)     % the same clock time, across the change to summer time
d + days(1)        % 24 hours later</pre>
<pre class="out">ans = 2024-03-31 12:00 CEST
ans = 2024-03-31 13:00 CEST</pre>

<pre class="ex" data-fn="calyears">birthday = datetime(2024, 2, 29);
birthday + calyears(0:2)'</pre>
<pre class="out">ans = 3×1 datetime array

    2024-02-29
    2025-02-28
    2026-02-28</pre>

<pre class="ex" data-fn="calendarDuration">c = calendarDuration(1, 2, 3)
c2 = calendarDuration(0, 0, 1, hours(6)) + calweeks(1)
datetime(2024, 1, 1) + c</pre>
<pre class="out">c = 1y 2mo 3d
c2 = 8d 06:00:00
ans = 2025-03-04</pre>

<pre class="ex" data-fn="categorical">c = categorical(["red" "blue" "red" "green" "red"])
categories(c)
countcats(c)
c == "red"
s = categorical(["M" "S" "L"], ["S" "M" "L"], "Ordinal", true);
s &gt; "S"</pre>
<pre class="out">c = 1×5 categorical array

    red      blue     red      green    red
ans =
  3×1 cell array
    {'blue'}
    {'green'}
    {'red'}
ans =

   1   1   3

ans =

   1   0   1   0   1

ans =

   1   0   1</pre>

<pre class="ex" data-fn="countcats">T = table("size", categorical(["M"; "S"; "L"; "M"; "M"], ["S" "M" "L"]), "price", [12; 8; 15; 11; 13]);
countcats(T.size)'
groupsummary(T, "size", "mean", "price")     % groups in category order</pre>
<pre class="out">ans =

   1   3   1

ans = 3×3 table

    size    GroupCount    mean_price
    ────    ──────────    ──────────
    S                1             8
    M                3            12
    L                1            15</pre>

<pre class="ex" data-fn="renamecats">c = categorical(["lo" "hi" "lo"]);
d = renamecats(c, ["lo" "hi"], ["low" "high"])
mergecats(d, ["low" "high"], "any")</pre>
<pre class="out">d = 1×3 categorical array

    low     high    low
ans = 1×3 categorical array

    any    any    any</pre>

<pre class="ex" data-fn="isregular">t = datetime(2024, 1, 31) + calmonths(0:3)';
y = [4; 7; 5; 6];
TT = timetable(t, y);
isregular(TT)                % not equally spaced in time...
[tf, step] = isregular(TT, "months")</pre>
<pre class="out">ans = 0
tf = 1
step = 1mo</pre>

<pre class="ex" data-fn="innerjoin">people = table("id", [1; 2; 3], "name", ["Ann"; "Bo"; "Cy"]);
orders = table("person", [2; 3; 3], "item", ["pen"; "cup"; "ink"]);
innerjoin(people, orders, "LeftKeys", "id", "RightKeys", "person")</pre>
<pre class="out">ans = 3×3 table

    id    name    item
    ──    ────    ────
     2    Bo      pen
     3    Cy      cup
     3    Cy      ink</pre>

<pre class="ex" data-fn="between">between(datetime(2024, 1, 31), datetime(2024, 3, 1))
a = datetime(2024, 1, 15, 8, 0, 0);
b = datetime(2025, 3, 20, 6, 30, 0);
d = between(a, b)
a + d == b
between(a, b, "days")      % whole calendar days only</pre>
<pre class="out">ans = 1mo 1d
d = 1y 2mo 4d 22:30:00
ans = 1
ans = 429d</pre>

<pre class="ex" data-fn="caldiff">t = datetime(2024, 1, 31) + calmonths(0:3)
caldiff(t)
caldiff(t, "days")</pre>
<pre class="out">t = 1×4 datetime array

    2024-01-31    2024-02-29    2024-03-31    2024-04-30

ans = 1×3 calendarDuration

       1mo  1mo 2d     1mo
ans = 1×3 calendarDuration

    29d  31d  30d</pre>

<pre class="ex" data-fn="convertvars">T = table("size", ["M"; "S"; "M"], "price", [12; 8; 11]);
writetable(T, "shirts.csv");
U = readtable("shirts.csv");          % CSV keeps only the text
class(U.size)
U = convertvars(U, "size", @(x) categorical(x, ["S" "M" "L"], "Ordinal", true));
U.size'</pre>
<pre class="out">ans = string
ans = 1×3 categorical array (ordinal)

    M    S    M</pre>

<pre class="ex" data-fn="categorical">a = categorical(["red" "blue"]);
b = categorical(["green" "red"]);
c = [a b "white"]          % the categories of both, and white
categories(c)</pre>
<pre class="out">c = 1×5 categorical array

    red      blue     green    red      white
ans =
  4×1 cell array
    {'blue'}
    {'red'}
    {'green'}
    {'white'}</pre>

<pre class="ex" data-fn="calendarDuration">T = table("start", datetime(2024, [1; 3], 31), "term", [calmonths(1); calyears(1)]);
T.stop = T.start + T.term</pre>
<pre class="out">T = 2×3 table

      start       term       stop
    ──────────    ────    ──────────
    2024-01-31    1mo     2024-02-29
    2024-03-31    1y      2025-03-31</pre>

<pre class="ex" data-fn="parquetwrite">s = categorical(["M"; "S"; "L"], ["S" "M" "L"], "Ordinal", true);
T = table("size", s, "n", [3; 1; 2]);
parquetwrite("sizes.parquet", T);   % a dictionary column, ordered
B = parquetread("sizes.parquet");
categories(B.size)'
B.size(1) &gt; B.size(2)</pre>
<pre class="out">ans =
  1×3 cell array
    {'S'}    {'M'}    {'L'}
ans = 1</pre>

<pre class="ex" data-fn="split">c = calyears(2) + calmonths(2) + caldays(10) + hours(5.5)
[y, m, d, t] = split(c, ["years" "months" "days" "time"])
[q, m] = split(c, ["quarters" "months"])</pre>
<pre class="out">c = 2y 2mo 10d 05:30:00
y = 2
m = 2
d = 10
t = 05:30:00
q = 8
m = 2</pre>

<pre class="ex" data-fn="time">c = [caldays(3) + hours(2.25), calmonths(1)];
time(c)</pre>
<pre class="out">ans = 1×2 duration array

    02:15:00    00:00:00</pre>

<pre class="ex" data-fn="writetable">s = categorical(["M"; "S"; ""], ["S" "M" "L"], "Ordinal", true);
T = table("size", s, "term", [calmonths(1); caldays(10); calyears(1)]);
writetable(T, "sizes.xlsx");    % text in Excel, the types on a hidden sheet
B = readtable("sizes.xlsx");
categories(B.size)'
B.size(1) &gt; B.size(2)</pre>
<pre class="out">ans =
  1×3 cell array
    {'S'}    {'M'}    {'L'}
ans = 1</pre>

<pre class="ex" data-fn="lazytable">s = categorical(["M"; "S"; "L"; "M"], ["S" "M" "L"], "Ordinal", true);
writetable(table("size", s, "price", [12; 8; 15; 11]), "shirts.parquet");
L = lazytable("shirts.parquet");
gather(groupsummary(L, "size", "mean", "price"))   % groups in category order
gather(where(L, @(T) T.size &gt; "S"))</pre>
<pre class="out">ans = 3×3 table

    size    GroupCount    mean_price
    ────    ──────────    ──────────
    S                1             8
    M                2          11.5
    L                1            15
ans = 3×2 table

    size    price
    ────    ─────
    M          12
    L          15
    M          11</pre>

<pre class="ex" data-fn="sortrows">S = ["pear" "3"; "Apple" "1"; "apple" "2"; missing "0"];
sortrows(S)              % by character code: "Apple" before "apple"; missing last
[B, i] = sortrows(S, -1) % descending by the first column</pre>
<pre class="out">ans = 4×2 string array

    "Apple"      "1"
    "apple"      "2"
    "pear"       "3"
    &lt;missing&gt;    "0"

B = 4×2 string array

    &lt;missing&gt;    "0"
    "pear"       "3"
    "apple"      "2"
    "Apple"      "1"

i =

   4
   1
   3
   2</pre>
`);
