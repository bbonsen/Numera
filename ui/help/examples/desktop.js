// Function examples for the help's function pages: files.
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<pre class="ex" data-fn="fopen">fid = fopen("log.txt", "w");
fprintf(fid, "run %d: %.2f s\\n", [1 2 3; 0.5 0.75 1.25]);
fclose(fid);
disp(fileread("log.txt"))</pre>
<pre class="out">run 1: 0.50 s
run 2: 0.75 s
run 3: 1.25 s</pre>
<pre class="ex" data-fn="fopen">[fid, msg] = fopen("no_such_file.txt");
fid
msg</pre>
<pre class="out">fid = -1
msg = No such file or directory (os error 2)</pre>
<pre class="ex" data-fn="fclose">fid = fopen("notes.txt", "w");
fprintf(fid, "first line\\n");
status = fclose(fid)</pre>
<pre class="out">status = 0</pre>
<pre class="ex" data-fn="fgetl">fid = fopen("data.txt", "w");
fprintf(fid, "alpha\\nbeta\\ngamma\\n");
fclose(fid);

fid = fopen("data.txt");
while true
  line = fgetl(fid);
  if ~ischar(line), break; end
  fprintf("%s has %d letters\\n", line, length(line));
end
fclose(fid);</pre>
<pre class="out">alpha has 5 letters
beta has 4 letters
gamma has 5 letters</pre>
<pre class="ex" data-fn="fgets">fid = fopen("two.txt", "w");
fprintf(fid, "one\\ntwo\\n");
fclose(fid);

fid = fopen("two.txt");
s = fgets(fid);
double(s)
fclose(fid);</pre>
<pre class="out">ans =

   111   110   101    10</pre>
<pre class="ex" data-fn="feof">fid = fopen("nums.txt", "w");
fprintf(fid, "%d\\n", [4 8 15]);
fclose(fid);

fid = fopen("nums.txt");
total = 0;
while ~feof(fid)
  total = total + str2double(fgetl(fid));
end
fclose(fid);
total</pre>
<pre class="out">total = 27</pre>
<pre class="ex" data-fn="frewind">fid = fopen("header.csv", "w");
fprintf(fid, "t,v\\n0,1.5\\n1,2.5\\n");
fclose(fid);

fid = fopen("header.csv");
first = fgetl(fid)
frewind(fid);
again = fgetl(fid)
fclose(fid);</pre>
<pre class="out">first = t,v
again = t,v</pre>
<pre class="ex" data-fn="ftell">fid = fopen("bytes.txt", "w");
fprintf(fid, "hello\\nworld\\n");
fclose(fid);

fid = fopen("bytes.txt");
fgetl(fid);
ftell(fid)
fclose(fid);</pre>
<pre class="out">ans = 6</pre>
<pre class="ex" data-fn="fseek">fid = fopen("abc.txt", "w");
fprintf(fid, "abcdefghij");
fclose(fid);

fid = fopen("abc.txt");
fseek(fid, 3, "bof");
fgetl(fid)
fseek(fid, -2, "eof");
fgetl(fid)
fclose(fid);</pre>
<pre class="out">ans = defghij
ans = ij</pre>
<pre class="ex" data-fn="fprintf">x = [0.5 1.0 1.5];
fprintf("x = %.2f, x^2 = %.3f\\n", [x; x.^2]);</pre>
<pre class="out">x = 0.50, x^2 = 0.250
x = 1.00, x^2 = 1.000
x = 1.50, x^2 = 2.250</pre>
<pre class="ex" data-fn="fprintf">fid = fopen("table.txt", "w");
fprintf(fid, "%-6s %5s\\n", "name", "value");
fprintf(fid, "%-6s %5.1f\\n", "gain", 2.5);
fclose(fid);
disp(fileread("table.txt"))</pre>
<pre class="out">name   value
gain     2.5</pre>
<pre class="ex" data-fn="textscan">C = textscan("a,1\\nb,2\\nc,3", "%s %f", "Delimiter", ",");
names = C{1}
values = C{2}</pre>
<pre class="out">names =
  3×1 cell array
    {'a'}
    {'b'}
    {'c'}
values =

   1
   2
   3</pre>
<pre class="ex" data-fn="textscan">fid = fopen("readings.csv", "w");
fprintf(fid, "time,temp\\n0,20.5\\n60,21.0\\n120,21.75\\n");
fclose(fid);

fid = fopen("readings.csv");
C = textscan(fid, "%f %f", "Delimiter", ",", "HeaderLines", 1);
fclose(fid);
t = C{1}'
temp = C{2}'</pre>
<pre class="out">t =

     0    60   120

temp =

   20.5000        21   21.7500</pre>
<pre class="ex" data-fn="fullfile">f = fullfile("results", "2024", "run1.csv")</pre>
<pre class="out">f = results/2024/run1.csv</pre>
<pre class="ex" data-fn="fileparts">[folder, name, ext] = fileparts("results/2024/run1.csv")</pre>
<pre class="out">folder = results/2024
name = run1
ext = .csv</pre>
<pre class="ex" data-fn="jsondecode">s = jsondecode('{"name": "motor", "gain": 2.5, "poles": [-1, -3]}')
s.poles</pre>
<pre class="out">s =
  struct with fields:
     name: 'motor'
     gain: 2.5000
    poles: [2×1 double]
ans =

   -1
   -3</pre>
<pre class="ex" data-fn="jsondecode">fid = fopen("config.json", "w");
fprintf(fid, '{"rate": 1000, "channels": ["a", "b"]}');
fclose(fid);
cfg = jsondecode(fileread("config.json"));
cfg.rate
cfg.channels</pre>
<pre class="out">ans = 1000
ans =
  2×1 cell array
    {'a'}
    {'b'}</pre>
<pre class="ex" data-fn="jsonencode">s = struct("name", "motor", "gain", 2.5, "poles", [-1 -3]);
jsonencode(s)</pre>
<pre class="out">ans = {"name":"motor","gain":2.5,"poles":[-1,-3]}</pre>
<pre class="ex" data-fn="jsonencode">jsonencode(struct("x", 1, "ok", true), "PrettyPrint", true)</pre>
<pre class="out">ans = {
  "x": 1,
  "ok": true
}</pre>
<pre class="ex" data-fn="fileread">fid = fopen("hello.txt", "w");
fprintf(fid, "Hello\\nfrom a file\\n");
fclose(fid);
text = fileread("hello.txt");
lines = strsplit(strtrim(text), "\\n")</pre>
<pre class="out">lines = 1×2 string array

    "Hello"    "from a file"</pre>
<pre class="ex" data-fn="tempdir">d = tempdir;
exist(d, "dir")</pre>
<pre class="out">ans = 7</pre>
<pre class="ex" data-fn="genpath">fid = fopen("double_it.m", "w");
fprintf(fid, "function y = double_it(x)\\n  y = 2*x;\\nend\\n");
fclose(fid);
addpath(genpath(pwd));
double_it(21)</pre>
<pre class="out">ans = 42</pre>
<pre class="ex" data-fn="userpath">[~, name] = fileparts(userpath)</pre>
<pre class="out">name = lib</pre>
<pre class="ex" data-fn="savepath">addpath(pwd);
savepath("mypath.txt");
exist("mypath.txt", "file")</pre>
<pre class="out">ans = 2</pre>
`);
