// Function examples for the help's function pages: PDEs, integrals & ODEs, sparse matrices, iterative solvers & eigs.
//
// Each example, <pre class="ex" data-fn="…">, shows under "Example" on that function's page; write
// data-fig="fn-…" instead when the example draws a figure, and it gets the picture too. An
// optional <pre class="out"> right after the example shows what it prints. Code is HTML in a
// template literal: write &lt; &gt; &amp; and \` \$ for < > & ` $. After a change, run
//   node scripts/help-figures.mjs
// which runs every example (each must work) and draws the pictures into ui/help/.
(window.NUMERA_FN_EXAMPLES ||= []).push(`
<pre class="ex" data-fn="gradient">x = 0:0.5:2;
gradient(x.^2, 0.5)        % 2x, one-sided at the ends</pre>
<pre class="ex" data-fn="gradient">[X, Y] = meshgrid(0:0.1:1);
[gx, gy] = gradient(X.^2 + 3*Y, 0.1);
[gx(5, 5) gy(5, 5)]        % ∂/∂x = 2x = 0.8, ∂/∂y = 3</pre>
<pre class="ex" data-fn="del2">[X, Y] = meshgrid(0:0.25:2);
L = del2(X.^2 + Y.^2, 0.25);
L(4, 4)                    % Δu / 4 = (2 + 2) / 4</pre>
<pre class="ex" data-fn="trapz">x = linspace(0, pi, 101);
trapz(x, sin(x))           % ≈ 2</pre>
<pre class="ex" data-fn="cumtrapz">t = 0:0.1:1;
v = 9.81 * t;               % speed of a falling stone
s = cumtrapz(t, v);         % distance so far
s(end)                      % g/2 = 4.905</pre>
<pre class="ex" data-fn="integral">integral(@(x) exp(-x.^2), -Inf, Inf)    % √π</pre>
<pre class="ex" data-fn="integral">f = @(x, a) 1 ./ (x.^2 + a^2);
integral(@(x) f(x, 2), 0, 10, "RelTol", 1e-12)</pre>
<pre class="ex" data-fn="quadgk">[q, err] = quadgk(@(x) log(x), 0, 1)    % −1, with an endpoint singularity</pre>
<pre class="ex" data-fn="integral2">% the volume under 1 − x² − y² over the unit square
integral2(@(x, y) 1 - x.^2 - y.^2, 0, 1, 0, 1)    % 1/3</pre>
<pre class="ex" data-fn="integral2">% the area of the unit disk, with y limits that depend on x
integral2(@(x, y) ones(size(x)), -1, 1, @(x) -sqrt(1 - x.^2), @(x) sqrt(1 - x.^2))</pre>
<pre class="ex" data-fn="integral3">integral3(@(x, y, z) x .* y .* z, 0, 1, 0, 2, 0, 3)    % 1/2 · 2 · 9/2 = 4.5</pre>
<pre class="ex" data-fn="quad">quad(@(x) 1 ./ (1 + x.^2), 0, 1) * 4    % π</pre>
<pre class="ex" data-fn="quadl">quadl(@(x) x .* sin(x), 0, pi)    % π</pre>
<pre class="ex" data-fn="dblquad">dblquad(@(x, y) x.^2 + y, 0, 1, 0, 2)    % 2/3 + 2</pre>
<pre class="ex" data-fn="triplequad">triplequad(@(x, y, z) x + y + z, 0, 1, 0, 1, 0, 1)    % 3/2</pre>
<pre class="ex" data-fn="ode45">% the pendulum θ'' = −sin θ from 1 rad at rest
f = @(t, y) [y(2); -sin(y(1))];
[t, y] = ode45(f, [0 10], [1; 0]);
y(end, 1)</pre>
<pre class="ex" data-fig="fn-ode45">f = @(t, y) [y(2); -sin(y(1))];
[t, y] = ode45(f, [0 20], [2.5; 0]);
plot(t, y(:, 1), t, y(:, 2))
legend("angle", "angular speed"); xlabel("t")
title("A pendulum released at 2.5 rad")</pre>
<pre class="ex" data-fn="ode23">[t, y] = ode23(@(t, y) -2 * y + sin(t), [0 5], 1);
[numel(t) y(end)]</pre>
<pre class="ex" data-fn="ode113">% a planet on a circular orbit: high accuracy over many periods
f = @(t, y) [y(3:4); -y(1:2) / norm(y(1:2))^3];
opts = odeset("RelTol", 1e-10, "AbsTol", 1e-12);
[t, y] = ode113(f, [0 20*pi], [1; 0; 0; 1], opts);
norm(y(end, 1:2) - [1 0])    % back where it started</pre>
<pre class="ex" data-fn="ode23s">% a stiff decay: explicit solvers would need tiny steps
[t, y] = ode23s(@(t, y) -1000 * (y - cos(t)), [0 1], 0);
[numel(t) y(end) cos(1)]</pre>
<pre class="ex" data-fn="ode15s">% Robertson's chemical reactions: stiff over many decades of time
f = @(t, y) [-0.04*y(1) + 1e4*y(2)*y(3); 0.04*y(1) - 1e4*y(2)*y(3) - 3e7*y(2)^2; 3e7*y(2)^2];
[t, y] = ode15s(f, [0 4e5], [1; 0; 0], odeset("RelTol", 1e-6, "AbsTol", 1e-10));
y(end, :)                    % the three concentrations at t = 4e5; they still sum to 1</pre>
<pre class="ex" data-fn="ode15i">% y' = −y written implicitly: f(t, y, y') = y' + y = 0
[t, y] = ode15i(@(t, y, yp) yp + y, [0 2], 1, -1);
[y(end) exp(-2)]</pre>
<pre class="ex" data-fn="decic">% y1' = −y1 with the algebraic y2 = 2 y1: find a consistent y2 and slopes
f = @(t, y, yp) [yp(1) + y(1); y(2) - 2*y(1)];
[y0, yp0] = decic(f, 0, [1; 0], [1; 0], [0; 0], [0; 0])</pre>
<pre class="ex" data-fn="odeset">opts = odeset("RelTol", 1e-8, "AbsTol", 1e-10, "MaxStep", 0.1);
[t, y] = ode45(@(t, y) cos(t), [0 1], 0, opts);
abs(y(end) - sin(1))</pre>
<pre class="ex" data-fn="odeset">% stop when a ball dropped from 10 m reaches the ground
ev = @(t, y) deal(y(1), 1, -1);       % value, terminal, falling direction
opts = odeset("Events", ev);
[t, y, te] = ode45(@(t, y) [y(2); -9.81], [0 5], [10; 0], opts);
te                                     % √(2·10/9.81) ≈ 1.43</pre>
<pre class="ex" data-fn="odeget">opts = odeset("RelTol", 1e-6);
[odeget(opts, "RelTol") odeget(opts, "AbsTol", 1e-3)]    % a default for an option not set</pre>
<pre class="ex" data-fn="deval">sol = ode45(@(t, y) -y, [0 3], 1);
deval(sol, [0.5 1 2])        % the solution between its steps, ≈ exp(-t)</pre>

<pre class="ex" data-fn="sparse">S = sparse([1 2 3 3], [1 2 1 3], [4 5 6 7], 3, 3)</pre>
<pre class="ex" data-fn="sparse">% a large tridiagonal system: stored and solved without the zeros
n = 10000; e = ones(n, 1);
A = spdiags([-e 2*e -e], -1:1, n, n);
x = A \\ ones(n, 1);
[nnz(A) max(x)]</pre>
<pre class="ex" data-fn="full">full(speye(3) * 2)</pre>
<pre class="ex" data-fn="issparse">[issparse(speye(3)) issparse(eye(3))]</pre>
<pre class="ex" data-fn="nnz">nnz(delsq(numgrid("S", 6)))    % 5-point Laplacian on a 4×4 grid</pre>
<pre class="ex" data-fn="nzmax">nzmax(sparse([1 0 2; 0 0 3]))</pre>
<pre class="ex" data-fn="nonzeros">nonzeros(sparse([0 5 0; 7 0 9]))'</pre>
<pre class="ex" data-fn="spones">full(spones(sparse([0 5; -2 0])))</pre>
<pre class="ex" data-fn="spfun">full(spfun(@exp, sparse([0 1; 2 0])))    % exp only of the non-zeros</pre>
<pre class="ex" data-fn="speye">S = speye(4); S(2, 3) = 5; full(S)</pre>
<pre class="ex" data-fn="spalloc">S = spalloc(100, 100, 300);   % room for 300 non-zeros
for k = 1:100, S(k, k) = k; end
nnz(S)</pre>
<pre class="ex" data-fn="spdiags">n = 5; e = ones(n, 1);
full(spdiags([e -2*e e], -1:1, n, n))</pre>
<pre class="ex" data-fn="sprand">S = sprand(1000, 1000, 0.001);   % about 1000 random non-zeros in (0, 1)
[size(S, 1) nnz(S) > 900]</pre>
<pre class="ex" data-fn="sprandn">S = sprandn(500, 500, 0.01);    % normally distributed values
nnz(S) > 2000</pre>
<pre class="ex" data-fn="sprandsym">S = sprandsym(50, 0.1);
isequal(S, S')</pre>
<pre class="ex" data-fn="numgrid">G = numgrid("S", 5)       % the interior points of a square, numbered</pre>
<pre class="ex" data-fn="numgrid">G = numgrid("L", 7);      % an L-shaped region
nnz(G)</pre>
<pre class="ex" data-fn="delsq">% Poisson's equation −Δu = 1 on the unit square, 30×30 interior points
n = 32; h = 1 / (n - 1);
G = numgrid("S", n);
A = delsq(G) / h^2;
u = A \\ ones(nnz(G), 1);
max(u)                    % 0.0735 (the exact solution: 0.0737)</pre>
<pre class="ex" data-fn="gallery">A = gallery("tridiag", 4);
full(A)</pre>
<pre class="ex" data-fn="gallery">size(gallery("poisson", 10))    % the 2-D Laplacian on a 10×10 grid</pre>
<pre class="ex" data-fn="ichol">A = delsq(numgrid("S", 40));
b = ones(size(A, 1), 1);
L = ichol(A);
[x, flag, relres, iter] = pcg(A, b, 1e-8, 500, L, L');
[flag iter]                    % far fewer iterations than without L</pre>
<pre class="ex" data-fn="ichol">% the modified factorization keeps the row sums: L*L'*e = A*e
A = delsq(numgrid("S", 50)); b = ones(size(A, 1), 1);
L0 = ichol(A); Lm = ichol(A, struct("michol", "on"));
[~, ~, ~, i0] = pcg(A, b, 1e-8, 500, L0, L0');
[~, ~, ~, i1] = pcg(A, b, 1e-8, 500, Lm, Lm');
[i0 i1]                         % pcg iterations with IC(0) and MIC(0)</pre>
<pre class="ex" data-fn="ilu">% a zero on the diagonal stops "crout"; "ilutp" pivots rows: L*U = P*A
A = sparse([0 2 0; 1 0 3; 0 4 5]);
[L, U, P] = ilu(A, struct("type", "ilutp", "droptol", 0));
full(P)                                     % the rows taken in pivot order
norm(full(L*U - P*A))                       % exact with droptol 0</pre>
<pre class="ex" data-fn="ilu">% threshold ILU with dropped entries moved to the diagonal (row sums kept)
A = delsq(numgrid("S", 30)); n = size(A, 1);
A = A + spdiags(0.5 * ones(n, 1), 1, n, n);       % make it non-symmetric
[L, U] = ilu(A, struct("type", "crout", "droptol", 1e-2, "milu", "row"));
e = ones(n, 1);
norm(L*U*e - A*e, inf)                            % zero up to rounding</pre>
<pre class="ex" data-fn="ilu">A = delsq(numgrid("S", 30)) + 0.1 * speye(784);
[L, U] = ilu(A);
[x, flag, relres, iter] = gmres(A, ones(784, 1), [], 1e-8, 200, L, U);
[flag iter]</pre>

<pre class="ex" data-fn="pcg">A = delsq(numgrid("S", 50));          % symmetric positive definite
b = ones(size(A, 1), 1);
[x, flag, relres, iter] = pcg(A, b, 1e-10, 1000);
[flag iter norm(A*x - b) / norm(b) < 1e-9]</pre>
<pre class="ex" data-fn="pcg">% A as a function: the 1-D Laplacian applied without building it
n = 200;
afun = @(x) 2*x - [x(2:end); 0] - [0; x(1:end-1)];
[x, flag] = pcg(afun, ones(n, 1), 1e-10, 500);
[flag max(x)]                  % max of i(n+1−i)/2 = 5050</pre>
<pre class="ex" data-fn="gmres">% a non-symmetric convection–diffusion matrix
n = 400; e = ones(n, 1);
A = spdiags([-1.5*e 2*e -0.5*e], -1:1, n, n);
[x, flag, relres, iter] = gmres(A, e, 20, 1e-10, 50);
[flag relres < 1e-10]</pre>
<pre class="ex" data-fn="bicgstab">n = 400; e = ones(n, 1);
A = spdiags([-1.2*e 3*e -0.8*e], -1:1, n, n);
[x, flag, relres] = bicgstab(A, e, 1e-10, 200);
[flag norm(A*x - e) / norm(e) < 1e-9]</pre>
<pre class="ex" data-fn="minres">% symmetric but indefinite: pcg would not do
A = spdiags([ones(100, 1) linspace(-1, 1, 100)' ones(100, 1)], -1:1, 100, 100);
[x, flag, relres] = minres(A, ones(100, 1), 1e-10, 500);
[flag relres < 1e-9]</pre>
<pre class="ex" data-fn="lsqr">% least squares: fit a line to 1000 noisy points, A tall and sparse
x = linspace(0, 1, 1000)';
A = sparse([x ones(1000, 1)]);
b = 3*x + 1 + 0.01*sin(50*x);
c = lsqr(A, b, 1e-10, 100)'      % slope ≈ 3, intercept ≈ 1</pre>
<pre class="ex" data-fn="eigs">A = delsq(numgrid("S", 32));
d = eigs(A, 4, "smallestabs")'    % the lowest modes of the grid Laplacian</pre>
<pre class="ex" data-fn="eigs">% the largest eigenvalues of a large sparse symmetric matrix: they lie within 1e-5 of
% each other, which shift-invert near the end of the spectrum separates
n = 20000; e = ones(n, 1);
A = spdiags([e 2*e e], -1:1, n, n);
d = eigs(A, 3)';
d - (2 + 2*cos((1:3) * pi / (n + 1)))    % against the exact values</pre>
<pre class="ex" data-fn="svds">A = sparse(1:100, 1:100, 1:100);
svds(A, 3)'                  % 100 99 98</pre>

<pre class="ex" data-fn="pdepe">% heat in a rod: u_t = u_xx, u(0) = u(1) = 0, u(x, 0) = sin(πx)
pdefun = @(x, t, u, dudx) deal(1, dudx, 0);
icfun = @(x) sin(pi * x);
bcfun = @(xl, ul, xr, ur, t) deal(ul, 0, ur, 0);
x = linspace(0, 1, 21); t = [0 0.1 0.2];
sol = pdepe(0, pdefun, icfun, bcfun, x, t);
[sol(3, 11) exp(-pi^2 * 0.2)]    % centre at t = 0.2 against the exact value</pre>
<pre class="ex" data-fig="fn-pdepe">pdefun = @(x, t, u, dudx) deal(1, dudx, 0);
icfun = @(x) double(abs(x - 0.5) &lt; 0.2);       % a hot middle section
bcfun = @(xl, ul, xr, ur, t) deal(0, 1, 0, 1);  % insulated ends
x = linspace(0, 1, 51); t = linspace(0, 0.1, 30);
sol = pdepe(0, pdefun, icfun, bcfun, x, t);
surf(x, t, sol); xlabel("x"); ylabel("t"); zlabel("u")
title("Heat spreading in an insulated rod")</pre>
<pre class="ex" data-fn="pdeval">pdefun = @(x, t, u, dudx) deal(1, dudx, 0);
bcfun = @(xl, ul, xr, ur, t) deal(ul, 0, ur, 0);
x = linspace(0, 1, 21);
sol = pdepe(0, pdefun, @(x) sin(pi*x), bcfun, x, [0 0.025 0.05]);
[u, dudx] = pdeval(0, x, sol(3, :), [0.25 0.5]);
[u; dudx]</pre>

<pre class="ex" data-fn="createpde">model = createpde();
model.Geometry = multicuboid(1, 1, 1);
model</pre>
<pre class="ex" data-fn="createpde">model = createpde(2);     % a system of two equations
gd = [3 4 0 1 1 0 0 0 1 1]';
geometryFromEdges(model, decsg(gd));
model.Geometry.NumEdges</pre>
<pre class="ex" data-fn="decsg">% a rectangle with a round hole: R1 − C1
gd = [3 4 -1 1 1 -1 -1 -1 1 1; 1 0 0 0.4 0 0 0 0 0 0]';
dl = decsg(gd, "R1-C1", ["R1"; "C1"]');
size(dl)                    % one column per edge</pre>
<pre class="ex" data-fig="fn-decsg">% a square and a circle that cross: three faces (square only, both, circle only)
gd = [3 4 0 1 1 0 0 0 1 1; 1 1 1 0.5 0 0 0 0 0 0]';
dl = decsg(gd, "R1+C1", ["R1"; "C1"]');
pdegplot(dl, "FaceLabels", "on", "EdgeLabels", "on"); axis equal</pre>
<pre class="ex" data-fig="fn-csgdel">% the same union with the borders inside removed: one face
gd = [3 4 0 1 1 0 0 0 1 1; 1 1 1 0.5 0 0 0 0 0 0]';
dl = csgdel(decsg(gd, "R1+C1", ["R1"; "C1"]'));
pdegplot(dl, "FaceLabels", "on"); axis equal</pre>
<pre class="ex" data-fn="csgdel">% two overlapping rectangles: remove only the border at x = 1
gd = [3 4 0 2 2 0 0 0 1 1; 3 4 1 3 3 1 0 0 1 1]';
dl = decsg(gd);
inner = find(dl(6, :) &gt; 0 &amp; dl(7, :) &gt; 0);    % the borders x = 1 and x = 2
at1 = inner(dl(2, inner) == 1);
dl1 = csgdel(dl, [], at1);
max(max(dl1(6:7, :)))      % two faces left</pre>
<pre class="ex" data-fig="fn-movie">% a travelling wave: draw each frame, keep it, then play them in the figure
x = linspace(0, 1, 100);
figure(1)
for k = 1:12
    plot(x, sin(2*pi*(x - k/12)), "xlim", [0 1], "ylim", [-1.2 1.2], "title", sprintf("frame %d", k));
    F(k) = getframe;
end
movie(F, 0, 6)              % over and over, 6 frames per second; saveas(gcf, "wave.gif") for a GIF</pre>
<pre class="ex" data-fn="getframe">% heat spreading from the left edge: one frame per time, on a fixed colour scale
model = createpde(); geometryFromEdges(model, decsg([3 4 0 1 1 0 0 0 1 1]'));
generateMesh(model, "Hmax", 0.1);
specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
applyBoundaryCondition(model, "dirichlet", "Edge", 4, "u", 1);
setInitialConditions(model, 0);
t = linspace(0, 0.5, 11); r = solvepde(model, t);
figure(1)
for k = 1:numel(t)
    pdeplot(model, "XYData", r.NodalSolution(:, k), "ColorLimits", [0 1], "Title", sprintf("t = %.2f", t(k)));
    F(k) = getframe;
end
numel(F)                    % 11 frames; movie(F) plays them</pre>
<pre class="ex" data-fig="fn-pdeReduce">% a plate heated through its right edge, left edge held at a temperature: 2 inputs,
% the temperature in the middle as the output, reduced to its 12 lowest modes
model = createpde();
geometryFromEdges(model, decsg([3 4 0 1 1 0 0 0 1 1]'));
generateMesh(model, "Hmax", 0.1, "GeometricOrder", "linear");
specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
sys = pdeReduce(model, "ValueInputs", 4, "FluxInputs", 2, "OutputPoints", [0.5; 0.5], "Modes", 12);
[A, B, C, D] = ssdata(sys);  % 12 states, for the simulator's state_space block
size(A)
step(ss(A, B(:, 2), C, D(:, 2)), 3)   % the middle warming under a unit flux</pre>
<pre class="ex" data-fn="pdeReduce">% a 3-D block: bottom held at 0, a flux into the top; the centre and the top's mean
model = createpde(); model.Geometry = multicuboid(1, 1, 1);
generateMesh(model, "Hmax", 0.3, "GeometricOrder", "linear");
specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 0);
sys = pdeReduce(model, "FluxInputs", 2, "OutputPoints", [0; 0; 0.5], "OutputFaces", 2);
dcgain(sys)                  % steady state u = z: 0.5 at the centre, 1 on top</pre>
<pre class="ex" data-fn="pdeReduce">% a system: equation 2 is heated only through its exchange with equation 1
model = createpde(2); geometryFromEdges(model, decsg([3 4 0 1 1 0 0 0 1 1]'));
generateMesh(model, "Hmax", 0.15, "GeometricOrder", "linear");
specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", [1; -1; -1; 1], "f", [0; 0]);
applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", [0 0]);
sys = pdeReduce(model, "SourceInputs", 1, "OutputPoints", [0.5 0.5; 0.5 0.5], "OutputEquations", [1 2]);
dcgain(sys)                  % u1 and u2 in the middle under a unit source in equation 1</pre>
<pre class="ex" data-fig="fn-elasticityC">% plane stress: a quarter of a plate with a round hole (radius 1), pulled in x by sigma;
% Kirsch: sigma_xx at the side of the hole is 3·sigma (3.03 for this width)
L = 10; E = 200e9; nu = 0.3; sigma = 1e6;
dl = decsg([3 4 0 L L 0 0 0 L L; 1 0 0 1 0 0 0 0 0 0]', "R1-C1", ["R1"; "C1"]');
model = createpde(2); geometryFromEdges(model, dl);          % unknowns: displacements u, v
generateMesh(model, "Hmax", 0.5);
specifyCoefficients(model, "m", 0, "d", 0, "c", elasticityC(E, nu, "plane-stress"), "a", 0, "f", [0; 0]);
applyBoundaryCondition(model, "dirichlet", "Edge", 4, "u", 0, "EquationIndex", 1);   % x = 0: symmetry, u = 0
applyBoundaryCondition(model, "dirichlet", "Edge", 1, "u", 0, "EquationIndex", 2);   % y = 0: symmetry, v = 0
applyBoundaryCondition(model, "neumann", "Edge", 2, "g", [sigma; 0]);                % x = L: traction
r = solvepde(model);
p = model.Mesh.Nodes;
[ux, uy] = evaluateGradient(r, p(1, :), p(2, :), 1); [vx, vy] = evaluateGradient(r, p(1, :), p(2, :), 2);
sxx = E/(1 - nu^2) * (ux + nu*vy);
pdeplot(model, "XYData", sxx/sigma, "Title", "\\sigma_{xx} / \\sigma"); axis equal
[ux, uy] = evaluateGradient(r, 0, 1, 1); [vx, vy] = evaluateGradient(r, 0, 1, 2);
Kt = E/(1 - nu^2) * (ux + nu*vy) / sigma    % 3.11 on this mesh, 3.07 at Hmax 0.25</pre>
<pre class="ex" data-fn="elasticityC">% 3-D elasticity: a steel shaft fixed at the bottom, twisted by a torque T at the top;
% it turns by theta = T·H/(G·J), J = pi·R^4/2
R = 0.02; H = 0.1; E = 200e9; nu = 0.3; T = 100;
model = createpde(3); model.Geometry = multicylinder(R, H);  % unknowns: u, v, w
generateMesh(model, "Hmax", R);                              % quadratic tetrahedra
specifyCoefficients(model, "m", 0, "d", 0, "c", elasticityC(E, nu), "a", 0, "f", [0; 0; 0]);
applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", [0; 0; 0]);
J = pi*R^4/2;          % the top carries the shear stress T·r/J around the axis
applyBoundaryCondition(model, "neumann", "Face", 2, "g", @(loc, st) [-loc.y; loc.x; 0*loc.x] * (T/J));
r = solvepde(model);
theta = interpolateSolution(r, 0.999*R, 0, 0.999*H, 2) / (0.999*R)
G = E/(2*(1 + nu)); exact = T*H/(G*J)       % the two agree to 1.2%</pre>
<pre class="ex" data-fn="elasticityC">c = elasticityC(210e9, 0.3, "plane-strain");   % 16 values: 2×2 blocks for createpde(2)
reshape(c, 4, 4) / 1e9</pre>
<pre class="ex" data-fn="solvepde">% electrostatics: a coaxial cable, inner conductor (radius a) at V0, screen (radius b) at 0;
% -div(eps grad V) = 0, so V = V0·ln(b/r)/ln(b/a) and C = 2·pi·eps/ln(b/a) per metre
a = 1e-3; b = 4e-3; V0 = 100; ep = 2.3 * 8.854e-12;
dl = decsg([1 0 0 b; 1 0 0 a]', "C1-C2", ["C1"; "C2"]');
model = createpde(); geometryFromEdges(model, dl);
generateMesh(model, "Hmax", 3e-4);
specifyCoefficients(model, "m", 0, "d", 0, "c", ep, "a", 0, "f", 0);
applyBoundaryCondition(model, "dirichlet", "Edge", find(abs(dl(10, :) - a) &lt; 1e-12), "u", V0);
applyBoundaryCondition(model, "dirichlet", "Edge", find(abs(dl(10, :) - b) &lt; 1e-12), "u", 0);
r = solvepde(model);
th = linspace(0, 2*pi, 121); th(end) = []; rc = 2.5e-3;      % the charge: Gauss on a circle
[gx, gy] = evaluateGradient(r, rc*cos(th), rc*sin(th));
C = -ep * mean(gx'.*cos(th) + gy'.*sin(th)) * 2*pi*rc / V0
C_exact = 2*pi*ep/log(b/a)                  % 92.3 pF/m both</pre>
<pre class="ex" data-fn="geometryFromEdges">model = createpde();
gd = [2 3 0 1 0 0 0 1]';     % a triangle (polygon with 3 corners)
gm = geometryFromEdges(model, decsg(gd));
[gm.NumFaces gm.NumEdges]</pre>
<pre class="ex" data-fn="generateMesh">model = createpde();
geometryFromEdges(model, decsg([1 0 0 1]'));    % the unit disk
mesh = generateMesh(model, "Hmax", 0.1);
[size(mesh.Nodes, 2) size(mesh.Elements)]       % quadratic: 6 nodes per triangle</pre>
<pre class="ex" data-fn="generateMesh">model = createpde();
model.Geometry = multicylinder(0.5, 2);
mesh = generateMesh(model, "Hmax", 0.25, "GeometricOrder", "linear");
size(mesh.Elements, 1)        % 4-node tetrahedra</pre>
<pre class="ex" data-fn="applyBoundaryCondition">model = createpde();
geometryFromEdges(model, decsg([3 4 0 1 1 0 0 0 1 1]'));
generateMesh(model, "Hmax", 0.1);
applyBoundaryCondition(model, "dirichlet", "Edge", [1 3], "u", 0);      % fixed
applyBoundaryCondition(model, "neumann", "Edge", 2, "g", 1);            % a flux in
applyBoundaryCondition(model, "neumann", "Edge", 4, "q", 2, "g", 0);    % Robin: n·∇u + 2u = 0
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
r = solvepde(model);
max(r.NodalSolution)</pre>
<pre class="ex" data-fn="specifyCoefficients">% −∇·((1 + x²)∇u) = 1 on the unit square, c as a function of location
model = createpde();
geometryFromEdges(model, decsg([3 4 0 1 1 0 0 0 1 1]'));
generateMesh(model, "Hmax", 0.1);
applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
specifyCoefficients(model, "m", 0, "d", 0, "c", @(loc, st) 1 + loc.x.^2, "a", 0, "f", 1);
r = solvepde(model);
max(r.NodalSolution)</pre>
<pre class="ex" data-fn="setInitialConditions">% heat in the unit square from a hot spot, kept at 0 on the edges
model = createpde();
geometryFromEdges(model, decsg([3 4 0 1 1 0 0 0 1 1]'));
generateMesh(model, "Hmax", 0.1);
applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
setInitialConditions(model, @(loc) exp(-50 * ((loc.x - 0.5).^2 + (loc.y - 0.5).^2)));
r = solvepde(model, 0:0.01:0.05);
max(r.NodalSolution)          % the peak at each time</pre>
<pre class="ex" data-fn="solvepde">% −Δu = 2π² sin(πx) sin(πy): the exact u is sin(πx) sin(πy)
model = createpde();
geometryFromEdges(model, decsg([3 4 0 1 1 0 0 0 1 1]'));
generateMesh(model, "Hmax", 0.05);
applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", @(loc, st) 2*pi^2 * sin(pi*loc.x) .* sin(pi*loc.y));
r = solvepde(model);
p = r.Mesh.Nodes;
max(abs(r.NodalSolution - (sin(pi*p(1,:)) .* sin(pi*p(2,:)))'))</pre>
<pre class="ex" data-fn="solvepdeeig">% the vibration modes of a square membrane: λ = π²(j² + k²)
model = createpde();
geometryFromEdges(model, decsg([3 4 0 1 1 0 0 0 1 1]'));
generateMesh(model, "Hmax", 0.05);
applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
r = solvepdeeig(model, [0 100]);
r.Eigenvalues' / pi^2          % ≈ 2 5 5 8</pre>
<pre class="ex" data-fig="fn-adaptmesh">% an L-shaped region: the mesh is refined at the re-entrant corner
model = createpde();
gd = [2 6 0 2 2 1 1 0 0 0 1 1 2 2]';
geometryFromEdges(model, decsg(gd));
generateMesh(model, "Hmax", 0.5, "GeometricOrder", "linear");
applyBoundaryCondition(model, "dirichlet", "Edge", 1:6, "u", 0);
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
r = adaptmesh(model, "Ngen", 6);
pdemesh(model); axis equal
title(sprintf("%d triangles after adaptive refinement", size(model.Mesh.Elements, 2)))</pre>
<pre class="ex" data-fn="adaptmesh">% 3-D: a sharp source in a cube; tetrahedra are bisected where the error indicator is large
model = createpde(); model.Geometry = multicuboid(1, 1, 1);
generateMesh(model, "Hmax", 0.25, "GeometricOrder", "linear");
applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", 0);
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, ...
    "f", @(l, s) 500*exp(-80*((l.x - 0.2).^2 + l.y.^2 + (l.z - 0.6).^2)));
r = adaptmesh(model, "Ngen", 5, "Tripick", "pdeadgsc", "Par", 1);
size(r.Mesh.Elements, 2)                    % tetrahedra after refining</pre>
<pre class="ex" data-fn="multicuboid">model = createpde();
model.Geometry = multicuboid(2, 1, 0.5);   % width, depth, height
generateMesh(model, "Hmax", 0.25);
applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 0);   % the bottom
applyBoundaryCondition(model, "dirichlet", "Face", 2, "u", 1);   % the top
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
r = solvepde(model);
interpolateSolution(r, 0, 0, 0.25)          % u = z / 0.5 halfway up</pre>
<pre class="ex" data-fn="multicuboid">% two layers, k = 1 below and 4 above: cells with their own coefficients
gm = multicuboid(1, 1, [0.5 0.5], "ZOffset", [0 0.5]);
model = createpde(); model.Geometry = gm;
[gm.NumCells gm.NumFaces]                   % the shared face counts once
generateMesh(model, "Hmax", 0.25);
applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 0);   % bottom of cell 1
applyBoundaryCondition(model, "dirichlet", "Face", 7, "u", 1);   % top of cell 2
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0, "Cell", 1);
specifyCoefficients(model, "m", 0, "d", 0, "c", 4, "a", 0, "f", 0, "Cell", 2);
r = solvepde(model);
interpolateSolution(r, 0, 0, 0.5)           % 0.8: most of the drop is in the poor conductor</pre>
<pre class="ex" data-fn="multicylinder">% heat flow along a rod of radius 0.1 and length 1
model = createpde();
model.Geometry = multicylinder(0.1, 1);
generateMesh(model, "Hmax", 0.05);
applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 100);   % bottom end
applyBoundaryCondition(model, "dirichlet", "Face", 2, "u", 20);    % top end
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 0);
r = solvepde(model);
interpolateSolution(r, 0, 0, 0.5)           % 60, halfway</pre>
<pre class="ex" data-fn="multisphere">% −Δu = 1 in the unit ball, u = 0 on the sphere: u = (1 − r²)/6
model = createpde();
model.Geometry = multisphere(1);
generateMesh(model, "Hmax", 0.3);
applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 0);
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
r = solvepde(model);
[interpolateSolution(r, 0, 0, 0) 1/6]</pre>
<pre class="ex" data-fn="importGeometry">% write a closed surface (a tetrahedron) as ASCII STL, then mesh it
fid = fopen("tet.stl", "w");
fprintf(fid, "solid t\\n");
V = [0 0 0; 1 0 0; 0 1 0; 0 0 1]; F = [1 3 2; 1 2 4; 2 3 4; 1 4 3];
for k = 1:4
  fprintf(fid, "facet normal 0 0 0\\nouter loop\\n");
  fprintf(fid, "vertex %g %g %g\\n", V(F(k, :), :)');
  fprintf(fid, "endloop\\nendfacet\\n");
end
fprintf(fid, "endsolid t\\n"); fclose(fid);
model = createpde();
gm = importGeometry(model, "tet.stl");
mesh = generateMesh(model, "Hmax", 0.2);
[gm.NumFaces size(mesh.Elements, 2) > 100]</pre>
<pre class="ex" data-fn="interpolateSolution">model = createpde();
geometryFromEdges(model, decsg([1 0 0 1]'));      % the unit disk
generateMesh(model, "Hmax", 0.1);
applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 4);
r = solvepde(model);                              % exact: u = 1 − x² − y²
interpolateSolution(r, [0 0.5 0.9], [0 0 0])'</pre>
<pre class="ex" data-fn="evaluateGradient">model = createpde();
geometryFromEdges(model, decsg([1 0 0 1]'));
generateMesh(model, "Hmax", 0.1);
applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0);
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 4);
r = solvepde(model);                              % ∇u = (−2x, −2y)
[gx, gy] = evaluateGradient(r, [0.5 0], [0 0.5]);
[gx gy]</pre>
<pre class="ex" data-fn="findNodes">model = createpde();
geometryFromEdges(model, decsg([3 4 0 1 1 0 0 0 1 1]'));
mesh = generateMesh(model, "Hmax", 0.25, "GeometricOrder", "linear");
bottom = findNodes(model, "region", "Edge", 1);
mesh.Nodes(:, bottom)                   % all have y = 0
k = findNodes(mesh, "nearest", [0.5; 0.5])</pre>
<pre class="ex" data-fig="fn-pdegplot">model = createpde();
gd = [3 4 -1 1 1 -1 -1 -1 1 1; 1 0 0 0.4 0 0 0 0 0 0]';
geometryFromEdges(model, decsg(gd, "R1-C1", ["R1"; "C1"]'));
pdegplot(model, "EdgeLabels", "on", "FaceLabels", "on"); axis equal
title("Edge and face numbers for boundary conditions")</pre>
<pre class="ex" data-fig="fn-pdemesh">model = createpde();
geometryFromEdges(model, decsg([1 0 0 1]'));
generateMesh(model, "Hmax", 0.2, "GeometricOrder", "linear");
pdemesh(model); axis equal
title("A Delaunay mesh of the unit disk")</pre>
<pre class="ex" data-fig="fn-pdeplot">% −Δu = 1 on a square with a hole, u = 0 on every edge
model = createpde();
gd = [3 4 -1 1 1 -1 -1 -1 1 1; 1 0 0 0.4 0 0 0 0 0 0]';
geometryFromEdges(model, decsg(gd, "R1-C1", ["R1"; "C1"]'));
generateMesh(model, "Hmax", 0.08);
applyBoundaryCondition(model, "dirichlet", "Edge", 1:model.Geometry.NumEdges, "u", 0);
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
r = solvepde(model);
pdeplot(model, "XYData", r.NodalSolution, "Contour", "on"); axis equal
title("u with contour lines")
figure
pdeplot(model, "XYData", r.NodalSolution, "ZData", r.NodalSolution)
title("The same u as a surface")</pre>
<pre class="ex" data-fn="initmesh">gd = [3 4 0 2 2 0 0 0 1 1]';       % a 2×1 rectangle
[p, e, t] = initmesh(decsg(gd), "Hmax", 0.25);
[size(p, 2) size(e, 2) size(t, 2)]   % nodes, boundary pieces, triangles</pre>
<pre class="ex" data-fn="refinemesh">dl = decsg([1 0 0 1]');            % the unit disk
[p, e, t] = initmesh(dl, "Hmax", 0.5);
[p2, e2, t2] = refinemesh(dl, p, e, t);
[size(t, 2) size(t2, 2)]           % four times as many triangles</pre>
<pre class="ex" data-fn="assema">% −Δu = 1 on the unit square with the legacy functions, u = 0 at the boundary nodes
[p, e, t] = initmesh(decsg([3 4 0 1 1 0 0 0 1 1]'), "Hmax", 0.05);
[K, M, F] = assema(p, t, 1, 0, 1);
b = unique(e(1:2, :));               % boundary nodes
free = setdiff(1:size(p, 2), b);
u = zeros(size(p, 2), 1);
u(free) = K(free, free) \\ F(free);
max(u)                               % ≈ 0.0737</pre>
`);
