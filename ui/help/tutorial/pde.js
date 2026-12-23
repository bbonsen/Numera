// Tutorial part: Solving a PDE. Shown in the help's Tutorial page, in `order`.
//
// html is the part's text, as in the guides of ui/help.js: <p>, <h4>, <ul>, and <pre class="ex">
// for code the reader can run (data-fig="tut-…" when it draws, so the picture is shown). Sample
// files it uses belong in examples/tutorial/. A part with empty html is left out of the page.
(window.NUMERA_TUTORIAL ||= []).push({
  order: 11,
  id: "pde",
  title: "Solving a PDE",
  html: `
<p>This part solves two problems from start to finish: steady heat in a plate with a hole, with the
finite-element functions, and then heat in a rod over time with <code>pdepe</code>. Every block runs on
its own: paste it into the editor or a notebook cell.</p>

<h4>1. The geometry</h4>
<p>A plate is described by a <em>geometry matrix</em>: one column per shape. A rectangle is
<code>[3; 4; x1..x4; y1..y4]</code>, a circle <code>[1; xc; yc; r]</code> (padded with zeros to the
same length). <code>decsg</code> combines the shapes with a set formula, here the rectangle minus the
circle, and <code>geometryFromEdges</code> puts the result into a PDE model. <code>pdegplot</code> with
labels shows how the edges are numbered; boundary conditions refer to those numbers.</p>
<pre class="ex" data-fig="tut-pde-geometry">model = createpde();
R1 = [3 4 0 2 2 0 0 0 1 1]';          % a 2 × 1 plate
C1 = [1 0.6 0.5 0.25 0 0 0 0 0 0]';   % a hole of radius 0.25
dl = decsg([R1 C1], "R1-C1", ["R1"; "C1"]');
geometryFromEdges(model, dl);
pdegplot(model, "EdgeLabels", "on", "FaceLabels", "on"); axis equal
title("The plate: edges E1…E8, face F1")</pre>

<h4>2. Mesh, equation, boundary conditions, solution</h4>
<p>The equation is the general form m u'' + d u' − ∇·(c∇u) + a u = f. Steady heat conduction with
conductivity 1 is c = 1 and everything else 0. The left edge is held at 100°, the right edge at 20°,
the hole and the top and bottom are insulated (a Neumann condition with no flux, which is also what an
edge without a condition gets). <code>generateMesh</code> makes quadratic triangles no larger than
<code>Hmax</code>; <code>solvepde</code> assembles and solves.</p>
<pre class="ex" data-fig="tut-pde-solution">model = createpde();
R1 = [3 4 0 2 2 0 0 0 1 1]';
C1 = [1 0.6 0.5 0.25 0 0 0 0 0 0]';
geometryFromEdges(model, decsg([R1 C1], "R1-C1", ["R1"; "C1"]'));
mesh = generateMesh(model, "Hmax", 0.08);
pdemesh(model); axis equal
title(sprintf("%d nodes, %d triangles", size(mesh.Nodes, 2), size(mesh.Elements, 2)))

applyBoundaryCondition(model, "dirichlet", "Edge", 4, "u", 100);   % left
applyBoundaryCondition(model, "dirichlet", "Edge", 2, "u", 20);    % right
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
result = solvepde(model);

figure
pdeplot(model, "XYData", result.NodalSolution, "Contour", "on", "ColorMap", "jet"); axis equal
title("Temperature: the heat flows around the hole")</pre>
<p>Check the edge numbers on your own geometry with <code>pdegplot</code> first: the left and right
edges here are E4 and E2 because of the order <code>decsg</code> found them in.</p>

<h4>3. Using the solution</h4>
<p><code>result.NodalSolution</code> holds u at the mesh nodes. Between them,
<code>interpolateSolution</code> evaluates the finite-element solution at any point, and
<code>evaluateGradient</code> gives ∇u, here the heat flux −∇u. Without the hole the temperature
would fall linearly from 100 to 20 (60 in the middle, a flux of 40). The hole blocks part of the
plate near the hot edge, so more of the drop happens there: u(1, 0.5) is about 51, and above the
hole, where the heat squeezes past, the flux is about 64.</p>
<pre class="ex">model = createpde();
R1 = [3 4 0 2 2 0 0 0 1 1]';
C1 = [1 0.6 0.5 0.25 0 0 0 0 0 0]';
geometryFromEdges(model, decsg([R1 C1], "R1-C1", ["R1"; "C1"]'));
generateMesh(model, "Hmax", 0.08);
applyBoundaryCondition(model, "dirichlet", "Edge", 4, "u", 100);
applyBoundaryCondition(model, "dirichlet", "Edge", 2, "u", 20);
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
result = solvepde(model);
u = interpolateSolution(result, [0.6 1.0 1.5], [0.85 0.5 0.5])'
[gx, gy] = evaluateGradient(result, 0.6, 0.85);
flux = -[gx gy]                      % above the hole</pre>

<h4>4. Over time</h4>
<p>With d = 1 the equation becomes the heat equation u' = ∇·∇u. It needs an initial condition, and
<code>solvepde</code> gets the times to report. Here the plate starts at 20° and the left edge is
heated to 100° from t = 0; <code>result.NodalSolution</code> then has one column per time.</p>
<pre class="ex" data-fig="tut-pde-transient">model = createpde();
R1 = [3 4 0 2 2 0 0 0 1 1]';
C1 = [1 0.6 0.5 0.25 0 0 0 0 0 0]';
geometryFromEdges(model, decsg([R1 C1], "R1-C1", ["R1"; "C1"]'));
generateMesh(model, "Hmax", 0.1);
applyBoundaryCondition(model, "dirichlet", "Edge", 4, "u", 100);
applyBoundaryCondition(model, "dirichlet", "Edge", 2, "u", 20);
specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
setInitialConditions(model, 20);
t = [0 0.05 0.2 1];
result = solvepde(model, t);
for k = 2:4
  subplot(1, 3, k - 1)
  pdeplot(model, "XYData", result.NodalSolution(:, k)); axis equal
  title(sprintf("t = %g", t(k)))
end</pre>

<h4>5. One space dimension: pdepe</h4>
<p>For problems in one space variable, <code>pdepe</code> is simpler: there is no mesh object, only a
vector of x points. The equation is written c u_t = x^−m (x^m f)_x + s, with the three pieces returned
by one function, and boundary conditions as p + q·f = 0 at each end. Heat in a rod of length 1 with
the left end at 1 and the right end insulated is c = 1, f = u_x, s = 0, with p = u − 1, q = 0 on
the left and p = 0, q = 1 on the right.</p>
<pre class="ex" data-fig="tut-pde-pdepe">m = 0;                                       % slab (1 = cylinder, 2 = sphere)
pdefun = @(x, t, u, dudx) deal(1, dudx, 0);  % c, f, s
icfun = @(x) 0;                              % cold at the start
bcfun = @(xl, ul, xr, ur, t) deal(ul - 1, 0, 0, 1);   % pl, ql, pr, qr
x = linspace(0, 1, 41);
t = linspace(0, 1, 41);
sol = pdepe(m, pdefun, icfun, bcfun, x, t);
surf(x, t, sol); xlabel("x"); ylabel("t"); zlabel("u")
title("The rod warms up from its left end")
figure
plot(x, sol([3 9 21 41], :)); xlabel("x"); ylabel("u")
legend("t = 0.05", "t = 0.2", "t = 0.5", "t = 1")</pre>
<p><code>sol(j, k, i)</code> is component i at time t(j) and point x(k). <code>pdeval</code> evaluates
one time of it, and its x-derivative, between the points.</p>

<h4>Next</h4>
<ul>
<li>3-D: <code>multicuboid</code>, <code>multicylinder</code>, <code>multisphere</code> or an STL file
with <code>importGeometry</code> give a solid; faces then take the place of edges.</li>
<li>Systems of equations: <code>createpde(N)</code>, with coefficients as N×N matrices.</li>
<li>Vibration modes: <code>solvepdeeig</code>. A finer mesh where it matters: <code>adaptmesh</code>.</li>
<li>The PDE guide in the help has more on each of these.</li>
</ul>
`,
});
