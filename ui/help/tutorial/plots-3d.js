// Tutorial part: Plotting in 3-D. Shown in the help's Tutorial page, in `order`.
//
// html is the part's text, as in the guides of ui/help.js: <p>, <h4>, <ul>, and <pre class="ex">
// for code the reader can run (data-fig="tut-…" when it draws, so the picture is shown). Sample
// files it uses belong in examples/tutorial/. A part with empty html is left out of the page.
(window.NUMERA_TUTORIAL ||= []).push({
  order: 4,
  id: "plots-3d",
  title: "Plotting in 3-D",
  html: `
<p>Here one function of two variables, a hill and a valley side by side,
z = x·e<sup>−x²−y²</sup>, is shown in the ways 3-D plots offer: as a surface, a wire mesh, contour lines,
and seen from different sides; then lines and points in space. Every block runs on its own.</p>

<h4>1. A grid and a surface</h4>
<p>A surface needs z at every point of a grid. <code>meshgrid</code> turns a vector of x values and one of y
values into two matrices X and Y holding the coordinates of every grid point; compute Z from them element by
element. <code>surf(X, Y, Z)</code> draws the faces coloured by height, and <code>colorbar</code> shows the
scale. Name all three axes.</p>
<pre class="ex" data-fig="tut-3d-surf">[X, Y] = meshgrid(linspace(-2, 2, 40));
Z = X .* exp(-X.^2 - Y.^2);
surf(X, Y, Z)
xlabel("x"); ylabel("y"); zlabel("z")
title("z = x e^{-x^2 - y^2}")
colorbar</pre>

<h4>2. A wire mesh, and the point of view</h4>
<p><code>mesh</code> draws only the grid lines, so what is behind stays visible. <code>view(az, el)</code>
turns the plot: the azimuth az rotates around the vertical axis, the elevation el lifts the eye (90 looks
straight down). The default is <code>view(-37.5, 30)</code>. In the app you can simply drag a 3-D plot to
turn it.</p>
<pre class="ex" data-fig="tut-3d-mesh">[X, Y] = meshgrid(linspace(-2, 2, 30));
Z = X .* exp(-X.^2 - Y.^2);
mesh(X, Y, Z)
view(20, 45)
xlabel("x"); ylabel("y"); zlabel("z")</pre>

<h4>3. Contour lines</h4>
<p>Contour lines join the points of equal height. <code>contour3</code> draws them at their height in space,
<code>contour</code> and <code>contourf</code> (filled) as a map seen from above. A number gives how many
levels, a vector gives the levels themselves.</p>
<pre class="ex" data-fig="tut-3d-contour">[X, Y] = meshgrid(linspace(-2, 2, 60));
Z = X .* exp(-X.^2 - Y.^2);
subplot(1, 2, 1)
contour3(X, Y, Z, 15)
title("contour3")
subplot(1, 2, 2)
contourf(X, Y, Z, -0.4:0.1:0.4)
colorbar
title("contourf, seen from above")</pre>

<h4>4. Colours: colormap, colorbar and colour limits</h4>
<p><code>colormap</code> picks the colours: <code>"viridis"</code> (the default), <code>"plasma"</code>,
<code>"inferno"</code>, <code>"magma"</code>, <code>"cividis"</code>, <code>"RdBu"</code> for values around
zero, <code>"gray"</code>, <code>"hot"</code>, <code>"cool"</code>, <code>"jet"</code>, or your own n×3
matrix of RGB rows. <code>clim([lo hi])</code> fixes which values the ends of the scale stand for, so two
plots can share one scale; <code>colorbar("Label", …)</code> names it.</p>
<pre class="ex" data-fig="tut-3d-colour">[X, Y] = meshgrid(linspace(-2, 2, 40));
Z = X .* exp(-X.^2 - Y.^2);
surf(X, Y, Z)
colormap("RdBu")
clim([-0.5 0.5])                  % zero in the middle of the scale
colorbar("Label", "height")
view(-20, 50)</pre>

<h4>5. Lines and points in space</h4>
<p><code>plot3(x, y, z)</code> is <code>plot</code> with a third coordinate: here a ball that spirals down a
funnel. <code>scatter3(x, y, z, size, colour)</code> draws points, each with its own size and colour, and
<code>"filled"</code> fills them: here 300 samples of the function, coloured by their height.
<code>hold on</code> would put either on top of a surface.</p>
<pre class="ex" data-fig="tut-3d-lines">t = linspace(0, 8*pi, 400);
r = 1 - t / (10*pi);
subplot(1, 2, 1)
plot3(r .* cos(t), r .* sin(t), -t / (8*pi), "LineWidth", 2)
xlabel("x"); ylabel("y"); zlabel("z"); title("plot3: a spiral path")
rng(2);
x = 4 * rand(300, 1) - 2; y = 4 * rand(300, 1) - 2;
z = x .* exp(-x.^2 - y.^2);
subplot(1, 2, 2)
scatter3(x, y, z, 25, z, "filled")
title("scatter3: 300 samples")
colorbar</pre>

<h4>6. More</h4>
<p><code>quiver3</code> draws arrows in space, <code>trisurf</code> and <code>trimesh</code> surfaces over
scattered points (with <code>delaunay</code>), and <code>tetramesh</code> and <code>pdeplot3D</code> solids
with a value on them (see the PDE part). <code>zlim</code> cuts a surface at a height, <code>axis equal</code>
gives the box the data's proportions, and the plot window's Edit dialog sets x, y, z and colour limits.</p>
<pre class="ex" data-fig="tut-3d-more">[X, Y] = meshgrid(linspace(-2, 2, 40));
surf(X, Y, 1 ./ (X.^2 + Y.^2 + 0.2))
zlim([0 3])                        % the peak is cut at z = 3
title("A surface cut by zlim")</pre>
`,
});
