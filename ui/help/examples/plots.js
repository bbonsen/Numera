// Function examples for the help's function pages: plotting, images, maps.
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<pre class="ex" data-fig="fn-contour3">[X, Y] = meshgrid(-2:0.1:2);
Z = X .* exp(-X.^2 - Y.^2);
contour3(X, Y, Z, 20)
xlabel("x"); ylabel("y"); zlabel("z")
title("20 levels of x exp(-x^2 - y^2)")</pre>

<pre class="ex" data-fig="fn-plot3">t = linspace(0, 6*pi, 300);
plot3(cos(t), sin(t), t / (2*pi), "LineWidth", 2)
xlabel("x"); ylabel("y"); zlabel("turns")
title("A helix")</pre>

<pre class="ex" data-fig="fn-plot3-2">% datetimes on any axis of a 3-D plot get calendar ticks
t = datetime(2026, 3, 1) + days(0:30);
plot3(t, cos((0:30) / 5), sin((0:30) / 5), "LineWidth", 2)
zlabel("phase")</pre>

<pre class="ex" data-fig="fn-sphere">[X, Y, Z] = sphere(30);
surf(X, Y, Z)
hold on
surf(0.4*X + 1.4, 0.4*Y, 0.4*Z)      % a smaller one beside it
hold off
axis equal
title("Two spheres")</pre>

<pre class="ex" data-fig="fn-cylinder">t = linspace(0, 2*pi, 20);
[X, Y, Z] = cylinder(1.2 + 0.5*cos(t), 30);   % a radius for each height: a vase
surf(X, Y, 3*Z)
axis equal</pre>

<pre class="ex" data-fig="fn-ellipsoid">[X, Y, Z] = ellipsoid(0, 0, 0, 3, 2, 1, 24);
mesh(X, Y, Z)
axis equal
title("Semi-axes 3, 2 and 1")</pre>

<pre class="ex" data-fig="fn-surf-2">% X, Y and Z of any shape give a parametric surface: a torus
[u, v] = meshgrid(linspace(0, 2*pi, 40), linspace(0, 2*pi, 20));
X = (2 + cos(v)) .* cos(u);
Y = (2 + cos(v)) .* sin(u);
Z = sin(v);
surf(X, Y, Z, "FaceAlpha", 0.8)
axis equal</pre>

<pre class="ex" data-fig="fn-scatter3">rng(4);
x = randn(200, 1); y = randn(200, 1);
z = x .* y + 0.3 * randn(200, 1);
scatter3(x, y, z, 20, z, "filled")
colorbar("Label", "z")
title("z = xy with noise")</pre>

<pre class="ex" data-fig="fn-quiver3">[X, Y] = meshgrid(-1:0.5:1);
Z = zeros(size(X));
quiver3(X, Y, Z, -Y, X, 0.5 + Z)      % a swirl that also rises
title("Velocity of a rising vortex")</pre>

<pre class="ex" data-fig="fn-quiver-2">[X, Y] = meshgrid(-2:0.5:2);
h = quiver(X, Y, -Y, X, "Color", "#c2410c", "LineWidth", 1.8);
hold on
quiver(X, Y, X, Y, "b:", "DisplayName", "outward")
h.DisplayName = "swirl";
legend show
title("Two fields: colour, width and line style")</pre>

<pre class="ex" data-fig="fn-surf-3">% surf(X, Y, Z, C): the heights from Z, the colours from C
[X, Y] = meshgrid(linspace(-2, 2, 30));
Z = exp(-(X.^2 + Y.^2));
C = X .* Y;                           % colour by x·y, not by height
surf(X, Y, Z, C, "EdgeColor", "none")
colorbar
title("A bump coloured by its own data")</pre>

<pre class="ex" data-fig="fn-bar-3">bar([4 7 3 5], "FaceColor", "#fde68a", "EdgeColor", "#92400e", "LineWidth", 1.5)
title("Bars with their own face and edge")</pre>

<pre class="ex" data-fig="fn-triplot">rng(3);
x = rand(30, 1); y = rand(30, 1);
T = delaunay(x, y);
triplot(T, x, y, "b")
axis equal
title("Delaunay triangles of 30 points")</pre>

<pre class="ex" data-fig="fn-trisurf">rng(5);
x = 4*rand(200, 1) - 2; y = 4*rand(200, 1) - 2;
z = sin(x) .* cos(y);
trisurf(delaunay(x, y), x, y, z)
colorbar
title("Scattered samples of sin(x) cos(y)")</pre>

<pre class="ex" data-fig="fn-trimesh">rng(5);
x = 4*rand(120, 1) - 2; y = 4*rand(120, 1) - 2;
trimesh(delaunay(x, y), x, y, exp(-x.^2 - y.^2))
title("A bump on scattered points")</pre>

<pre class="ex" data-fig="fn-triangulation">P = [0 0; 1 0; 1 1; 0 1; 0.5 0.5];
T = [1 2 5; 2 3 5; 3 4 5; 4 1 5];
TR = triangulation(T, P);
size(TR.ConnectivityList)
triplot(TR)
axis equal</pre>
<pre class="out">ans =

   4   3
</pre>

<pre class="ex" data-fig="fn-tetramesh">% a unit cube cut into six tetrahedra
X = [0 0 0; 1 0 0; 0 1 0; 1 1 0; 0 0 1; 1 0 1; 0 1 1; 1 1 1];
T = [1 2 4 8; 1 2 6 8; 1 3 4 8; 1 3 7 8; 1 5 6 8; 1 5 7 8];
tetramesh(T, X, X(:, 1) + X(:, 3))
colorbar("Label", "x + z")</pre>

<pre class="ex" data-fig="fn-tetramesh-2">% one value per tetrahedron: each is drawn flat in its colour
X = [0 0 0; 1 0 0; 0 1 0; 1 1 0; 0 0 1; 1 0 1; 0 1 1; 1 1 1];
T = [1 2 4 8; 1 2 6 8; 1 3 4 8; 1 3 7 8; 1 5 6 8; 1 5 7 8];
tetramesh(T, X, 1:6, "SliceZ", 0.5)
colormap(jet(6))
colorbar("Label", "tetrahedron")
title("The cube's six tetrahedra, cut at z = 0.5")</pre>

<pre class="ex" data-fig="fn-colormap">[X, Y] = meshgrid(linspace(-3, 3, 40));
surf(X, Y, sin(X) .* cos(Y))
colormap("plasma")
colorbar</pre>

<pre class="ex" data-fig="fn-colorbar">imagesc(magic(8))
colorbar("Label", "value")
title("magic(8)")</pre>

<pre class="ex" data-fig="fn-colorbar-2">[X, Y] = meshgrid(-2:0.1:2);
contourf(X, Y, X .* exp(-X.^2 - Y.^2), 10)
colorbar("southoutside", "Ticks", [-0.4 0 0.4], "TickLabels", ["low" "zero" "high"], "Label", "height")</pre>

<pre class="ex" data-fig="fn-colorbar-3">% a handle changes the colorbar afterwards; "east", "north", … put it inside the plot
[X, Y] = meshgrid(linspace(-3, 3, 60));
imagesc(sin(X) .* cos(Y)); clim([-1 1])
c = colorbar("north");
c.Ticks = [-1 0 1];
c.TickLabels = ["cold" "mild" "warm"];
c.Label.String = "temperature"</pre>

<pre class="ex" data-fig="fn-plot-2">% a categorical x: the categories in order, all of them on the axis
day = categorical(["Tue" "Mon" "Wed" "Fri"], ["Mon" "Tue" "Wed" "Thu" "Fri"]);
plot(day, [5 3 2 6], "o-")
ylabel("visits")</pre>

<pre class="ex" data-fig="fn-scatter-2">% a categorical y
level = categorical(["low" "high" "mid" "high" "low"], ["low" "mid" "high"]);
scatter([1.2 2.5 3.1 4.8 5.0], level, "filled")
xlabel("dose")</pre>

<pre class="ex" data-fn="drawnow">% shows each step in the app while the loop runs (does nothing on the command line)
x = linspace(0, 1, 100);
figure(1)
for k = 1:20
    plot(x, sin(2*pi*(x - k/20))); ylim([-1 1])
    drawnow
end</pre>

<pre class="ex" data-fig="fn-histogram-2">% a categorical array: one bar per category, in category order
sizes = categorical(["M" "S" "L" "M" "M" "XL" "S" "M" "L"], ["S" "M" "L" "XL"]);
histogram(sizes)
title("Shirts sold by size")</pre>

<pre class="ex" data-fig="fn-bar-2">% bars named by a categorical array stand in category order
day = categorical(["Wed" "Mon" "Tue"], ["Mon" "Tue" "Wed"]);
bar(day, [12 7 9])
ylabel("orders")</pre>

<pre class="ex" data-fig="fn-clim">imagesc(magic(8))
colorbar
clim([10 50])      % values below 10 and above 50 take the end colours
title("Colour limits 10 to 50")</pre>

<pre class="ex" data-fig="fn-caxis">[X, Y] = meshgrid(linspace(-2, 2, 30));
surf(X, Y, X.^2 - Y.^2)
caxis([-1 1])      % the same as clim
colorbar</pre>

<pre class="ex" data-fn="viridis">C = viridis(4)</pre>
<pre class="out">C =

   0.2667   0.0039   0.3294
   0.1922   0.4039   0.5529
   0.2235   0.7176   0.4667
   0.9922   0.9059   0.1451
</pre>

<pre class="ex" data-fig="fn-plasma">imagesc(magic(6))
colormap(plasma(6))      % six colours: one band per step
colorbar</pre>

<pre class="ex" data-fig="fn-inferno">[X, Y] = meshgrid(linspace(-2, 2, 60));
imagesc(exp(-X.^2 - Y.^2))
colormap(inferno)
colorbar</pre>

<pre class="ex" data-fig="fn-magma">[X, Y] = meshgrid(linspace(0, 4*pi, 60));
contourf(X, Y, sin(X) + cos(Y))
colormap(magma)
colorbar</pre>

<pre class="ex" data-fig="fn-cividis">imagesc(rand(10))
colormap(cividis)        % readable with most colour-vision deficiencies
colorbar</pre>

<pre class="ex" data-fig="fn-gray">[X, Y] = meshgrid(1:64);
imagesc(mod(X + Y, 16))
colormap(gray)
axis equal</pre>

<pre class="ex" data-fig="fn-hot">[X, Y] = meshgrid(linspace(-1, 1, 50));
imagesc(1 - sqrt(X.^2 + Y.^2))
colormap(hot)
colorbar</pre>

<pre class="ex" data-fig="fn-cool">[X, Y] = meshgrid(linspace(-2, 2, 40));
surf(X, Y, X .* exp(-X.^2 - Y.^2))
colormap(cool)</pre>

<pre class="ex" data-fig="fn-jet">imagesc(magic(8))
colormap(jet(8))
colorbar</pre>

<pre class="ex" data-fig="fn-theme">x = linspace(0, 10, 200);
plot(x, sin(x), x, cos(x))
legend("sin", "cos")
theme("dark")      % the saved file is dark as well</pre>

<pre class="ex" data-fig="fn-figure">t = linspace(0, 5, 200);
figure("Name", "Response")
plot(t, exp(-t) .* sin(5*t))
title("Damped oscillation")
figure(2)                     % a second window
bar([3 7 4])
title("Counts")</pre>

<pre class="ex" data-fig="fn-clf">plot(1:5)
clf                           % empty the figure ...
plot(5:-1:1, "r")             % ... and draw again
title("Only the red line is left")</pre>

<pre class="ex" data-fn="close">figure(1); plot(1:3)
figure(2); bar([3 1 2])
close(1)                      % figure 2 stays
close all</pre>

<pre class="ex" data-fig="fn-subplot">x = linspace(0, 2*pi, 100);
subplot(2, 2, 1); plot(x, sin(x)); title("sin")
subplot(2, 2, 2); plot(x, cos(x), "r"); title("cos")
subplot(2, 2, 3); bar([2 5 3]); title("bar")
subplot(2, 2, 4); histogram(randn(500, 1)); title("histogram")</pre>

<pre class="ex" data-fig="fn-hold">x = linspace(0, 2*pi, 100);
plot(x, sin(x))
hold on
plot(x, cos(x), "--")
plot(pi/4, sin(pi/4), "ko")
hold off
legend("sin", "cos", "crossing")</pre>

<pre class="ex" data-fig="fn-title">t = linspace(0, 4, 200);
plot(t, 1 - exp(-2*t))
title("Step response of 1/(s/2 + 1)")</pre>

<pre class="ex" data-fig="fn-title-2">% text in plots is read as TeX: scripts, Greek letters, symbols, bold and colour
t = linspace(0, 6, 300);
plot(t, exp(-t/2) .* cos(3*t))
title('\\bf Damped wave: \\omega_0 = 3 rad/s, \\zeta \\approx 0.16')
subtitle('\\color{red}envelope \\color{blue}e^{-t/2} \\pm 1')
xlabel('t_{1} in s')
ylabel('v^2 (m^2/s^2)')</pre>

<pre class="ex" data-fig="fn-title-3">% "Interpreter": "none" shows the text as typed (file and variable names),
% "latex" typesets only \$…\$
plot(1:5, [3 1 4 1 5], "o-")
title("data_2024_run_1.csv", "Interpreter", "none")
xlabel('sample index n_i, \$\\frac{n}{N}\$ of the run', "Interpreter", "latex")</pre>

<pre class="ex" data-fig="fn-xlabel">t = 0:0.5:10;
plot(t, 20 + 5*exp(-t/3), "o-")
xlabel("time (s)")
ylabel("temperature (°C)")</pre>

<pre class="ex" data-fig="fn-ylabel">f = logspace(0, 3, 100);
semilogx(f, -20*log10(sqrt(1 + (f/50).^2)))
xlabel("frequency (Hz)")
ylabel("gain (dB)")</pre>

<pre class="ex" data-fig="fn-zlabel">[X, Y] = meshgrid(linspace(-2, 2, 30));
surf(X, Y, X.^2 + Y.^2)
xlabel("x (m)"); ylabel("y (m)"); zlabel("height (m)")</pre>

<pre class="ex" data-fig="fn-legend">x = linspace(0, 3, 100);
plot(x, x, x, x.^2, x, x.^3)
legend("x", "x^2", "x^3", "Location", "northwest")</pre>

<pre class="ex" data-fig="fn-grid">x = linspace(0, 1, 50);
plot(x, sqrt(x))
grid on</pre>

<pre class="ex" data-fig="fn-axis">t = linspace(0, 2*pi, 200);
plot(cos(t), sin(t))
axis equal                    % a circle looks round
axis([-1.5 1.5 -1.2 1.2])</pre>

<pre class="ex" data-fig="fn-xlim">x = linspace(0, 20, 500);
plot(x, sin(x) ./ x)
xlim([0 10])</pre>

<pre class="ex" data-fig="fn-ylim">x = linspace(-5, 5, 400);
plot(x, tan(x))
ylim([-5 5])                  % cut off the poles</pre>

<pre class="ex" data-fig="fn-zlim">[X, Y] = meshgrid(linspace(-2, 2, 40));
surf(X, Y, 1 ./ (X.^2 + Y.^2 + 0.1))
zlim([0 4])                   % the peak is cut at the box</pre>

<pre class="ex" data-fig="fn-view">[X, Y] = meshgrid(linspace(-2, 2, 30));
surf(X, Y, X .* exp(-X.^2 - Y.^2))
view(30, 60)                  % azimuth 30°, elevation 60°</pre>

<pre class="ex" data-fig="fn-set">x = linspace(0, 2*pi, 100);
h = plot(x, sin(x), x, cos(x));
set(h(2), "Color", "r", "LineWidth", 3, "LineStyle", "--")
set(gca, "XLim", [0 2*pi])</pre>

<pre class="ex" data-fn="get">h = plot(1:3, [2 1 3], "r--");
style = get(h, "LineStyle")
c = get(h, "Color")           % "r" is Numera's red
</pre>
<pre class="out">style = --
c =

   0.8627   0.1490   0.1490
</pre>

<pre class="ex" data-fig="fn-gca">plot(1:10, (1:10).^2)
set(gca, "YScale", "log", "Title", "Squares on a log axis")</pre>

<pre class="ex" data-fn="gcf">figure(3)
plot(1:4)
n = gcf</pre>
<pre class="out">n = 3
</pre>

<pre class="ex" data-fn="saveas">x = linspace(0, 1, 100);
plot(x, x.^2)
saveas(gcf, "square.png")
saveas(gcf, "square.pdf")
exist("square.pdf", "file")   % 2: a file</pre>
<pre class="out">ans = 2
</pre>

<pre class="ex" data-fn="print">plot(1:10, rand(1, 10))
print -dpng -r200 noise.png
print("-dsvg", "noise.svg")</pre>

<pre class="ex" data-fn="exportgraphics">bar([4 2 5])
exportgraphics(gcf, "bars.png", "Resolution", 300)</pre>
<pre class="ex" data-fn="exportgraphics">% an animated GIF, one frame per pass of the loop
x = linspace(0, 1, 60);
figure(1)
for k = 1:8
    plot(x, sin(2*pi*(x - k/8))); ylim([-1 1])
    exportgraphics(gcf, "wave.gif", "Append", true, "Resolution", 48)
end</pre>

<pre class="ex" data-fn="imwrite">[X, Y] = meshgrid(1:128);
RGB = uint8(cat(3, 2*X - 1, 2*Y - 1, 128 * ones(128)));
imwrite(RGB, "gradient.png")
imwrite(RGB, "gradient.jpg", "Quality", 90)</pre>

<pre class="ex" data-fn="imread">[X, Y] = meshgrid(1:64);
imwrite(uint8(4 * (X - 1)), "ramp.png")
I = imread("ramp.png");
size(I)
class(I)</pre>
<pre class="out">ans =

   64   64

ans = uint8
</pre>

<pre class="ex" data-fn="imfinfo">imwrite(uint8(255 * rand(48, 64, 3)), "noise.png")
info = imfinfo("noise.png");
[info.Width info.Height]
info.ColorType</pre>
<pre class="out">ans =

   64   48

ans = truecolor
</pre>

<pre class="ex" data-fig="fn-imresize">I = magic(8) / 64;
J = imresize(I, 4, "bilinear");    % 32×32, smooth
imshow(J)</pre>

<pre class="ex" data-fig="fn-imrotate">[X, Y] = meshgrid(1:80);
I = double(X > 20 &amp; X &lt; 60 &amp; Y > 30 &amp; Y &lt; 50);
imshow(imrotate(I, 30, "bilinear"))</pre>

<pre class="ex" data-fig="fn-rgb2gray">[X, Y] = meshgrid(linspace(0, 1, 100));
RGB = cat(3, X, Y, 1 - X);
G = rgb2gray(RGB);
imshow(G)</pre>

<pre class="ex" data-fn="im2double">I = uint8([0 64 128 255]);
im2double(I)</pre>
<pre class="out">ans =

        0   0.2510   0.5020        1
</pre>

<pre class="ex" data-fn="conv2">A = [1 2 3; 4 5 6; 7 8 9];
K = [1 0; 0 -1];
conv2(A, K, "same")</pre>
<pre class="out">ans =

    4    4   -3
    4    4   -6
   -7   -8   -9
</pre>

<pre class="ex" data-fig="fn-imfilter">[X, Y] = meshgrid(1:64);
I = double(mod(floor(X/8) + floor(Y/8), 2));     % a checkerboard
imshow(imfilter(I, fspecial("gaussian", 9, 2)))</pre>

<pre class="ex" data-fn="fspecial">fspecial("average", 3)
fspecial("sobel")</pre>
<pre class="out">ans =

   0.1111   0.1111   0.1111
   0.1111   0.1111   0.1111
   0.1111   0.1111   0.1111

ans =

    1    2    1
    0    0    0
   -1   -2   -1
</pre>

<pre class="ex" data-fig="fn-imhist">rng(1);
I = uint8(min(max(128 + 40 * randn(100), 0), 255));
imhist(I)</pre>

<pre class="ex" data-fig="fn-mapshow">[X, Y] = meshgrid(linspace(-1, 1, 60), linspace(-1, 1, 30));
A = exp(-3 * (X.^2 + Y.^2));
R = maprefcells([0 2000], [0 1000], size(A));   % metres
mapshow(A, R)
colorbar</pre>

<pre class="ex" data-fig="fn-geobasemap">geoplot([52.37 48.86 40.42], [4.90 2.35 -3.70], "-o")
geobasemap("coastlines")
title("Amsterdam – Paris – Madrid")</pre>

<pre class="ex" data-fig="fn-geolimits">lat = [52.37 48.86 51.51 41.90 40.42];
lon = [4.90 2.35 -0.13 12.50 -3.70];
geoscatter(lat, lon, 40, "filled")
geolimits([35 60], [-12 20])</pre>

<pre class="ex" data-fig="fn-addCustomBasemap">% one 256×256 tile of the whole world, zoom level 0; a real folder holds
% many levels, usually as "tiles/{z}/{x}/{y}.png"
[X, Y] = meshgrid(1:256);
imwrite(uint8(cat(3, X - 1, Y - 1, 200 * ones(256))), "tile-0-0-0.png")
addCustomBasemap("local", "tile-{z}-{x}-{y}.png", "Attribution", "my tiles", "MaxZoomLevel", 0)
geoplot([52.37 40.71], [4.90 -74.01], "-o", "Basemap", "local")   % Amsterdam – New York</pre>

<pre class="ex" data-fn="removeCustomBasemap">imwrite(uint8(128 * ones(256)), "grey-0-0-0.png")
addCustomBasemap("grey", "grey-{z}-{x}-{y}.png", "MaxZoomLevel", 0)
removeCustomBasemap("grey")   % "grey" is no longer a basemap name</pre>

<pre class="ex" data-fig="fn-readgeojson">f = fopen("places.geojson", "w");
fprintf(f, '{"type": "FeatureCollection", "features": [');
fprintf(f, '{"type": "Feature", "properties": {"name": "route"}, "geometry": {"type": "LineString", "coordinates": [[4.9, 52.37], [2.35, 48.86], [-3.7, 40.42]]}}');
fprintf(f, ']}');
fclose(f);
S = readgeojson("places.geojson");
S(1).Properties.name
geoplot(S)</pre>
<pre class="out">ans = route
</pre>

<pre class="ex" data-fig="fn-readgeoraster">[X, Y] = meshgrid(1:50, 1:40);
R = georefcells([50 54], [3 8], [40 50]);
geotiffwrite("bump.tif", sin(X/8) .* cos(Y/6), R)
[A, R2] = readgeoraster("bump.tif");
geoshow(A, R2)
colorbar</pre>

<pre class="ex" data-fn="geotiffread">R = georefcells([50 54], [3 8], [4 5]);
geotiffwrite("small.tif", uint8(magic(5)(1:4, :)), R)
[A, R2] = geotiffread("small.tif");
class(A)
R2.LatitudeLimits</pre>
<pre class="out">ans = uint8
ans =

   50   54
</pre>

<pre class="ex" data-fn="georasterinfo">R = georefcells([50 54], [3 8], [40 50]);
geotiffwrite("grid.tif", rand(40, 50), R)
info = georasterinfo("grid.tif");
info.RasterSize
info.CoordinateReferenceSystem</pre>
<pre class="out">ans =

   40   50

ans = EPSG:4326
</pre>

<pre class="ex" data-fn="geotiffwrite">R = georefcells([-90 90], [-180 180], [18 36]);
[LON, LAT] = meshgrid(-175:10:175, -85:10:85);
geotiffwrite("temperature.tif", 30 * cosd(LAT), R)</pre>

<pre class="ex" data-fig="fn-georefcells">A = magic(6);
R = georefcells([45 50], [5 11], size(A));
geoshow(A, R)
title("A 6×6 raster over the Alps")</pre>

<pre class="ex" data-fn="georefpostings">R = georefpostings([50 54], [3 8], [5 6]);
R.RasterSize
R.LatitudeLimits</pre>
<pre class="out">ans =

   5   6

ans =

   50   54
</pre>

<pre class="ex" data-fn="maprefcells">R = maprefcells([0 1000], [0 500], [5 10]);
R.XWorldLimits
R.RasterSize</pre>
<pre class="out">ans =

      0   1000

ans =

    5   10
</pre>

<pre class="ex" data-fn="maprefpostings">R = maprefpostings([0 1000], [0 500], [6 11]);
R.YWorldLimits</pre>
<pre class="out">ans =

     0   500
</pre>

<pre class="ex" data-fig="fn-xline">t = linspace(0, 10, 200);
plot(t, sin(t) .* exp(-t/5), "LineWidth", 2)
xline(pi, "r--", "\$t = \\pi\$")
xline([2 6], ":", ["start", "stop"], "LabelOrientation", "horizontal")
title("Vertical reference lines")</pre>

<pre class="ex" data-fig="fn-yline">rng(1);
y = 20 + 2 * randn(1, 40);
plot(y, "o-")
yline(mean(y), "-", "mean", "LineWidth", 2)
yline(mean(y) + [-2 2] * std(y), "--", "±2σ", "Color", "r")
title("Readings with their mean and spread")</pre>

<pre class="ex" data-fig="fn-xregion">t = 0:0.1:24;
load = 50 + 30 * sin((t - 8) * pi / 12);
plot(t, load)
xregion([0 22], [6 24])                 % two night bands
xlabel("hour"); ylabel("load (MW)")
title("Night hours shaded")</pre>

<pre class="ex" data-fig="fn-yregion">t = linspace(0, 60, 300);
T = 37 + 1.5 * sin(t / 6) .* exp(-t / 40);
plot(t, T, "LineWidth", 2)
yregion(36.5, 37.5, "FaceColor", "g", "FaceAlpha", 0.15)
xlabel("minutes"); ylabel("°C")
title("Temperature and its target band")</pre>

<pre class="ex" data-fig="fn-text">x = linspace(0, 2*pi, 100);
plot(x, sin(x))
[m, k] = max(sin(x));
text(x(k), m, "maximum", "HorizontalAlignment", "center", "VerticalAlignment", "bottom")
text([pi 2*pi], [0 0], ["π", "2π"], "HorizontalAlignment", "center", ...
     "VerticalAlignment", "top", "Color", "r")
text(4.5, 0.6, "\$\\sin x\$ in one period", "FontSize", 12)</pre>

<pre class="ex" data-fig="fn-subtitle">x = 0:0.5:10;
plot(x, x.^2, "s-")
title("Distance fallen")
subtitle("g = 2 m/s² on this planet")
xlabel("time (s)"); ylabel("distance (m)")</pre>

<pre class="ex" data-fig="fn-sgtitle">x = linspace(0, 2*pi, 100);
subplot(1, 2, 1); plot(x, sin(x)); title("sin")
subplot(1, 2, 2); plot(x, cos(x)); title("cos")
sgtitle("Two waves, a quarter period apart")</pre>
<pre class="ex" data-fig="fn-yyaxis">% two y axes: each side has its own limits, label, ticks and colour
t = linspace(0, 10, 200);
yyaxis left
plot(t, sin(t), "DisplayName", "U_{in}")
hold on
plot(t, 0.5*cos(t), "DisplayName", "U_{out}")
ylabel("voltage (V)")
yyaxis right
plot(t, 80*exp(-t/4) + 20, "DisplayName", "T")
ylabel('temperature (^\\circC)')
ylim([0 120])
hold off
xlabel("t (s)")
legend("Location", "southwest")
title("yyaxis left / yyaxis right")</pre>

<pre class="ex" data-fig="fn-yyaxis-2">% with datetimes on x and units on the y axes
d = datetime(2024, 6, 1) + hours(0:3:72);
P = (2 + sin((0:24) / 4)) * unit("kW");
yyaxis left
bar(d, P)
yyaxis right
plot(d, (18 + 4*cos((0:24) / 4)) * unit("degC"), "LineWidth", 2)
title("Power and temperature over three days")</pre>

<pre class="ex" data-fig="fn-plotyy">% older code: plotyy(x1, y1, x2, y2), here with a log scale on the right
x = linspace(1, 10, 50);
plotyy(x, sqrt(x), x, exp(x), "plot", "semilogy")
title("plotyy with plot on the left, semilogy on the right")</pre>

<pre class="ex" data-fig="fn-xticks">x = linspace(0, 2*pi, 200);
plot(x, sin(x))
xticks([0 pi/2 pi 3*pi/2 2*pi])
xticklabels(["0", "\\pi/2", "\\pi", "3\\pi/2", "2\\pi"])
yticks([-1 0 1])
title("Ticks at multiples of \\pi")</pre>

<pre class="ex" data-fig="fn-yticks">bar([12 30 18])
yticks(0:10:30)
xticklabels(["north", "east_side", "south"], "Interpreter", "none")</pre>

<pre class="ex" data-fn="xticklabels">plot(1:3, [2 5 3], "o-")
xticklabels(["low", "mid", "high"])
L = xticklabels</pre>

<pre class="ex" data-fn="yticklabels">plot(1:3, [1 2 3])
yticks([1 2 3])
yticklabels(["\\alpha", "\\beta", "\\gamma"])</pre>

<pre class="ex" data-fig="fn-annotation">x = linspace(0, 10, 200);
plot(x, sin(x) ./ (1 + x/3), "LineWidth", 2)
title("Annotations sit on the figure, not in the axes")
% positions are 0–1 across the whole figure, from its bottom left
annotation("textarrow", [0.45 0.27], [0.8 0.78], "String", "first peak")
annotation("arrow", [0.6 0.75], [0.25 0.4], "Color", "r", "LineWidth", 2)
annotation("doublearrow", [0.3 0.55], [0.15 0.15])
annotation("textbox", [0.68 0.62 0.22 0.15], "String", ["damped", "oscillation"], ...
           "FaceColor", "y", "FaceAlpha", 0.3)
annotation("ellipse", [0.45 0.35 0.12 0.15], "FaceColor", "g", "FaceAlpha", 0.2)
annotation("rectangle", [0.12 0.6 0.12 0.3], "Color", "b", "LineStyle", "--")</pre>

<pre class="ex" data-fig="fn-patch">% one polygon per column of X and Y, coloured by a value each
X = [0 1 0.5; 1 2 1.5; 2 3 2.5]';
Y = [0 0 1; 0 0 1; 0 0 1]';
patch(X, Y, [1 2 3], "FaceAlpha", 0.7)
colorbar
title("Three triangles")</pre>

<pre class="ex" data-fig="fn-patch-2">% a cube from Faces and Vertices, see-through, around a surface
V = [0 0 0; 1 0 0; 1 1 0; 0 1 0; 0 0 1; 1 0 1; 1 1 1; 0 1 1];
F = [1 2 3 4; 5 6 7 8; 1 2 6 5; 2 3 7 6; 3 4 8 7; 4 1 5 8];
patch("Faces", F, "Vertices", V, "FaceColor", "c", "FaceAlpha", 0.25)
hold on
[X, Y] = meshgrid(linspace(0.1, 0.9, 17));
surf(X, Y, 0.5 + 0.3*sin(2*pi*X).*cos(2*pi*Y))
title("FaceAlpha: the faces behind show through")</pre>

<pre class="ex" data-fig="fn-pdegplot-2">% a 3-D model's faces, before generateMesh
model = createpde();
model.Geometry = multicylinder(1, 2);
pdegplot(model, "FaceLabels", "on", "FaceAlpha", 0.5)
title("Face numbers of a cylinder")</pre>
`);
