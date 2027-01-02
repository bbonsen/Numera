# Numera — detailed notes

The full reference for Numera: what each part does, how to build it and how to use it from the
command line, the app and AI agents. For a short introduction and the downloads, see the
[README](README.md).

**Open-source math in Rust: a MATLAB/Octave-style matrix language, notebooks for writing
papers, block-diagram simulation, and C code generation for microcontrollers — with a CLI
and an MCP server for AI agents.**

> Early stage. This repository has a working foundation; see [ARCHITECTURE.md](ARCHITECTURE.md)
> for the full design and roadmap (desktop app, symbolic math, big data, more plots, more targets).

## What works today

| Area | Status |
|---|---|
| Language | Matrices, ranges, `A\b`, `'`, `.*`, `end`, logical masks, `if/for/while`, `switch/case/otherwise`, `try/catch err`, functions with multiple outputs and `varargin`/`varargout`, anonymous functions `@(x) ...`, string arrays (`["a" "b"]`, `contains`, `split`, `join`, `upper`, `==`, `<`, `sort`, missing strings last; patterns such as `"id" + digitsPattern(3)` in `extract`, `contains`, `replace`), `dictionary`, `onCleanup` and `'char'` rows, structs and cell arrays, `do…until`, `unwind_protect`, Octave's `x += 1` (also `-= *= /= ^=`) and `k++`/`k--`, `global`/`persistent`, `eval`/`evalin`/`assignin`, multi-row char matrices, integer classes `int8`…`uint64` (int64/uint64 exact over their whole range), `containers.Map`, `inputParser` for name-value arguments, type checks and `mustBe*` validators, command syntax (`hold on`, `print -dpng f.png`), `%{ … %}` block comments, `format long` (also `short`, `shortG`, `longG`, `shortE`, `longE`), the everyday builtins (`flip`, `rot90`, `sub2ind`, `strfind`, `strtok`, `sscanf`, `dec2bin`, `gcd`, `primes`, `sind`, `func2str`, `assert`, `input`, `pause`, …), `help()` lists them all |
| Structs and cells | `s.a.b = 1`, `s.(name)`, struct arrays (`s(2).x`, `[s.x]`), `struct`, `fieldnames`, `isfield`, `rmfield`, `cell2struct`, `repmat`/`reshape`/`cat` of struct arrays, N-D cell and struct arrays (`cell(2,3,4)`), `classdef` value and handle classes (properties with validation, access attributes, `get.`/`set.` methods and `Dependent`, constructor and `obj@Super(…)`, methods, static methods, operator methods, `disp`, arrays of value and handle objects, `@Name` folders, enumerations, events and listeners, property events, `delete`/`isvalid`, `copy`, hidden, abstract and sealed members, `addprop`, `metaclass` and `?Name`, `findobj`/`findprop`, `set`/`get` for `matlab.mixin.SetGet` classes, several superclasses, objects saved in MAT files with `saveobj`/`loadobj`); cell arrays `{1, "two"}`, `c{i}`, `c{end+1} = …`, `[a, b] = c{:}`, `cellfun`, `arrayfun`, `cell2mat`, `num2cell` |
| Complex numbers | `3 + 4i`, `1j`, `complex(a, b)`; arithmetic, `'` (conjugate) and `.'`, `A \ b` with complex values; `abs`, `angle`, `real`, `imag`, `conj`, `isreal`; `sqrt(-4)` and `log(-1)` give complex results; complex values in symbolic expressions and table columns |
| Function files | `addpath("lib")`, then `area(2)` runs `lib/area.nm` (or `area.m`); other functions in the file stay local; a file without `function` runs as a script. Files in `~/Numera/lib` (`userpath`) are always callable by name; `path`, `rmpath`, `genpath`, `savepath`, `which`, `exist`; `help name` / `doc name` show a file's leading comment; edits are picked up on the next call. Folders and files: `mkdir`, `rmdir`, `isfolder`, `isfile`, `filesep`, `pathsep`, `dir`, `ls`, `copyfile`, `movefile`, `delete`, `type`, `tempname`, `what`, `fileattrib`; `mfilename`, `inputname`, `evalc` |
| Packages | `pkg install <folder or zip>` into `~/Numera/packages`, `pkg list`, `pkg load`/`unload`, `pkg describe`, `pkg uninstall`; an optional Octave-style `DESCRIPTION` (name, version, description, dependencies); installed packages load at start |
| Linear algebra | Backed by [faer](https://github.com/sarah-quinones/faer-rs): `A\b` (LU; least squares via QR for tall systems), `det`, `inv`, `norm` (1, 2, Inf, `"fro"`), `rank`, `cond`, `pinv`, `eig` incl. `[V, D] = eig(A)`, `svd` incl. `[U, S, V]`, `chol`, `qr` (full, economy, pivoted `[Q, R, P]`), `lu`, `ldl`, `expm` (complex too), `logm`, `sqrtm`, `funm`, `schur`, `ordschur` (by a selection, region or clusters; real 2×2 blocks kept), `hess`, `qz` (with eigenvectors `[AA, BB, Q, Z, V, W]`), `ordqz`, `balance`, `rcond`, `null`, `orth`, `rref`, `subspace`, `givens`, `triu`/`tril`, `kron`, `blkdiag`, `sylvester`, `linsolve`, `lsqminnorm`, `lsqnonneg`, `toeplitz`, `hankel`, `vander`, `compan`, `hilb`, `magic`, `circshift` (N-D), `roots`, `poly`. `eig` and `roots` return complex values where needed (`"parts"` gives `[real, imaginary]` columns instead) |
| Statistics, sets and text | Statistics per column or along a dimension: `mode`, `prctile`, `quantile`, `iqr`, `skewness`, `kurtosis`, `zscore`, `cov`, `corrcoef` (with p-values), `cummax`/`cummin`, moving windows (`movmean`, `movmedian`, `movsum`, `movmax`, `movmin`, `movstd`, `movvar`), `randi` and `randperm` (repeatable with `rng`); linear regression with `regress` (confidence intervals, residual intervals, R², F and p) and `fitlm` (coefficient table with SE, t and p; Wilkinson formulas such as `"y ~ x1*x2 - 1"`, named models, categorical predictors). Grouped data: `accumarray` (any function, N-D subscripts, fill value), `histc`, `grpstats` (mean, sem, numel, gname, std, var, min, max, range, median, meanci, predci, function handles; several grouping variables; tables with `DataVars`); tests `ttest` (one-sample and paired), `ttest2` (equal or unequal variances), with `Alpha` and `Tail`, one-way `anova1` (table, stats struct) and N-way `anovan` (interactions, continuous factors, sums of squares of type 1, 2 or 3); rank tests `ranksum` and `signrank` (exact for small samples) and `kruskalwallis`. Everyday helpers: `range`, `bounds`, `mad`, `rescale`, `normalize`, `vecnorm`, `maxk`/`mink`, `issorted`, `perms`, missing data (`ismissing`, `rmmissing`, `fillmissing`), `islocalmax`/`islocalmin`, `detrend`, `discretize`, distances (`pdist`, `pdist2`, `squareform`), `pagemtimes`/`pagetranspose`, `cbrt`, `sinc`, `polyvalm`; random numbers `normrnd`, `unifrnd`, `exprnd`, `binornd`, `poissrnd`, `gamrnd`, `betarnd`, `chi2rnd`, `trnd`, `lognrnd` and `randsample` (repeatable with `rng`). Data analysis: `findpeaks`, `smoothdata`, `isoutlier`/`filloutliers`, `histcounts2`, `kmeans`, `pca`, `mvnpdf`, `griddata` (linear, natural, cubic, nearest, v4), `delaunay`, `scatteredInterpolant`, `multcompare` after `anova1` and `kruskalwallis`, `resample`; distribution objects from `fitdist`/`makedist` with `pdf`, `cdf`, `icdf`, `random`, `paramci`, `negloglik`, `mean`, `std`; `fitlm` on rank-deficient designs; the numeric `gradient` and `del2` of vectors, matrices and N-D arrays (even or uneven spacing); `delaunayTriangulation` with `pointLocation` and `nearestNeighbor`; `multcompare` after `anovan`; `polyarea`, `inpolygon`, `convhull`, `dsearchn`, coordinate conversions (`cart2pol`, `sph2cart`, …), `unwrap`, `rms`, `hilbert`, `interpft`, `ecdf`; `normfit`, `gamfit`, `wblfit` and the other fit functions, `mle`; `medfilt1`, `sgolayfilt`; constrained and 3-D Delaunay triangulations (`delaunayn`, `isInterior`; constraints may cross); `griddata` and `scatteredInterpolant` in 3-D (linear, natural, nearest); censored fits (right-censored with frequencies; left-censored and intervals in `mle`), kernel distributions, `ksdensity` (censored data too, and bivariate on n×2 data, with reflection at the support's ends) and `truncate`; Logistic, Nakagami, Rician, tLocationScale, Burr, Birnbaum–Saunders, inverse Gaussian, generalized extreme value and generalized Pareto fits (censored too). Text: `compose` (format arrays into a string array) and `textscan` (formatted text, or a file opened with `fopen`, into a cell array). Special functions `gamma`, `gammaln`, `gammainc`, `beta`, `betaln`, `betainc`, `psi`, `erfinv`, `erfcinv`, `factorial`, `nchoosek`, `besselj`/`bessely`/`besseli`/`besselk` (any real order); distributions `normpdf`/`normcdf`/`norminv`, `tpdf`/`tcdf`/`tinv`, `chi2pdf`/`chi2cdf`/`chi2inv`, `fpdf`/`fcdf`/`finv`, exponential, uniform, Poisson and binomial. Sets on numbers, text and table rows: `unique` (`"stable"`, `"rows"`, `[C, ia, ic]`), `ismember`, `union`, `intersect`, `setdiff`, `setxor`. Regular expressions with MATLAB's syntax: `regexp`/`regexpi` (`match`, `tokens`, `names`, `split`, `once`), `regexprep`; `pad`, `strip`, `extractBefore`/`extractAfter`/`extractBetween`, `eraseBetween`, `replaceBetween`, `insertBefore`/`insertAfter`, `splitlines`, `count`, `reverse`, `validatestring`, missing strings (`<missing>`), and the string functions on cell arrays of text |
| Friendly errors | The failing line with a caret under the failing part, and hints: *"did you mean element-wise `.*`?"*, *"did you mean `sin`?"* |
| ODEs | `ode45`, `ode23`, `ode113` (non-stiff; `ode113` variable-order Adams–Bashforth–Moulton), `ode15s`, `ode23s` (stiff, on the simulator's Rodas4 and Rosenbrock solvers) with `odeset` options (`RelTol`, `AbsTol` per component, `MaxStep`, `Events` with `[t, y, te, ye, ie]`, `Mass` (singular for `ode15s`: index-1 DAEs), `Jacobian`), `sol = ode45(...)` with `deval`; `ode15i` (implicit DAEs F(t, y, y') = 0, variable-order BDF) and `decic` |
| Sparse matrices | `sparse`, `speye`, `spdiags`, `full`, `issparse`, `nnz`, `nonzeros`, `find` (`[i, j, v]`), `spones`, `spfun`, `sprand`/`sprandn`/`sprandsym`, `numgrid`, `delsq`, `gallery("poisson"/"tridiag")`; `+ - * .* '`, scaling, indexing and assignment, `kron`, `diag`, `tril`/`triu`, `sum` keep the sparse form; `A\b` by faer's sparse Cholesky, LU or QR. Iterative solvers `pcg`, `gmres`, `bicgstab`, `minres` (symmetric indefinite), `lsqr` (least squares) (MATLAB's arguments and `[x, flag, relres, iter, resvec]`, matrices or function handles, preconditioners from `ichol`/`ilu`, also with threshold dropping: `"ict"`, `"crout"`, `"ilutp"`, `droptol`); `eigs` (largest/smallest magnitude or real part, nearest a shift) and `svds` by faer's Krylov–Schur method; generalized `eigs(A, B, …)` and `eigs(afun, n, …)` by thick-restart Lanczos (B inner product) and Krylov–Schur Arnoldi |
| PDEs | `pdepe` for 1-D parabolic/elliptic systems with MATLAB's interface (slab, cylinder, sphere with Skeel–Berzins ξ-points; Dirichlet and flux boundary conditions; events), by the method of lines on a second-order finite-volume grid and Rodas4 with a banded sparse Jacobian; `pdeval`. 2-D finite elements in the style of MATLAB's PDE Toolbox: `createpde`, `decsg`/`geometryFromEdges` (polygons, circles, ellipses, holes, shapes that cross; `csgdel`), `generateMesh` (Delaunay with refinement, linear or quadratic triangles, curved edges), `specifyCoefficients` (numbers or functions of location and state; systems with `createpde(N)` and coefficient matrices), Dirichlet/Neumann/Robin/mixed `applyBoundaryCondition` (with `EquationIndex`), `solvepde` (static, nonlinear, transient incl. hyperbolic), `solvepdeeig` (also λ² with m), `adaptmesh` (also nonlinear), `interpolateSolution`, `evaluateGradient`, `findNodes`, `pdeplot`/`pdemesh`/`pdegplot`; legacy `initmesh`, `refinemesh`, `assema`. 3-D: `multicuboid` (also stacked or nested cells), `multicylinder`, `multisphere` or any closed STL surface (`importGeometry`, meshed by 3-D Delaunay with quality refinement; nested closed parts are cells), coefficients per cell, `adaptmesh` with linear or quadratic tetrahedra (static, transient incl. hyperbolic, eigenvalues; systems and anisotropic c), drawn with `pdeplot3D(model, "ColorMapData", u)` (also slice planes), `pdegplot(model, "FaceLabels", "on")` and `pdemesh(model)`. Complex sparse matrices, also in `eigs`, `pcg`, `gmres`, `bicgstab`, `minres`, `lsqr`. `ode15s` factors a sparse iteration matrix for sparse Jacobians, `JPattern` (coloured finite differences) and sparse mass matrices. Finite differences on grids with sparse matrices and `ode15s`/`ode45` (heat, wave, Poisson, advection–diffusion). See `examples/pdes.nmd` Animations of solutions: `getframe` in a loop, `movie`, saved as an animated SVG or GIF. STL parts that touch across faces are cells; fine STLs get a mesh graded to Hmax. `pdeReduce` reduces a linear model (2-D or 3-D, systems too) to a small state-space system for the simulator's state_space block. |
| Fitting, interpolation and integrals | `polyfit` (with `[p, S, mu]` and `[y, delta] = polyval(p, x, S)`), `deconv`, `residue`, `polyder`, `polyint`; `interp1` (linear, nearest, previous, next, spline, pchip, makima, extrapolation), `spline`, `pchip`, `makima`, `ppval`/`mkpp`/`unmkpp`, `interp2` (linear, nearest, cubic, spline, makima), `interp3` and `interpn` (any number of dimensions; also pchip), `ndgrid`, `griddedInterpolant` (any number of dimensions); `integral` (adaptive Gauss–Kronrod, infinite limits, `Waypoints`, `ArrayValued`), `quadgk`, `integral2`, `integral3`, `trapz`, `cumtrapz` |
| Signal processing | `fft`/`ifft` of any length (mixed radix, Bluestein), `fft2`/`ifft2`, `fftshift`/`ifftshift`, `nextpow2`; `filter` (with initial/final conditions), `filtfilt`, `conv` (`"same"`, `"valid"`), `deconv`, `xcorr`; filter design with `butter`, `cheby1`, `cheby2`, `ellip` (low/high/band pass/stop, analog with `"s"`, `[z, p, k]`), `fir1`, `bilinear`; `freqz`, `freqs`; `periodogram`, `pwelch`, `spectrogram`; windows `hann`, `hamming`, `blackman`, `kaiser`, `rectwin`. See `examples/signals.nmd` |
| Optimization | Roots with `fzero` (Brent) and `fsolve` (trust-region dogleg or Levenberg–Marquardt); minima with `fminbnd`, `fminsearch` (Nelder–Mead), `fminunc` (BFGS); least squares with `lsqnonlin`, `lsqcurvefit` (bounds too); `linprog` (simplex), `quadprog` (active set) and `fmincon` (SQP with bounds, linear and nonlinear constraints); `intlinprog` (branch and bound), `fminimax` and `fgoalattain` (goal attainment). MATLAB's `[x, fval, exitflag, output, lambda]` outputs, options from `optimset`/`optimget` or `optimoptions` (tolerances, limits, `Display`, `OutputFcn`, user gradients). See `examples/optimization.nmd` |
| Plots | SVG: `plot`, `scatter`, `bar`, `stairs`, `area`, `stem`, `histogram`, `errorbar`, `pie`, `boxplot`, `violin`, `contour`, `contourf`, `imagesc`, `heatmap`, `surf`, `mesh` (also of parametric X, Y, Z: `sphere`, `cylinder`, `ellipsoid`), `plot3`, `scatter3` (datetimes on any 3-D axis), `quiver`, `quiver3`, `contour3`, `triplot`, `trisurf`, `trimesh` (with `delaunay`, a `delaunayTriangulation` or `triangulation`), `tetramesh` (the outside of a tetrahedral mesh coloured by a value, or slice planes through it; linear or quadratic tetrahedra), `polarplot`, `semilogx`/`semilogy`/`loglog`. Colorbars in eleven colormaps (`colormap("RdBu")`, viridis by default) or your own (`colormap(M)`, `jet(8)`), `subplot(m, n, k)`, `hold on`, `xlim`/`ylim`/`zlim` (also `"auto"`, and `axis` with 4 or 6 values), `"MarkerSize"`, line handles (`h = plot(…); set(h(2), "Color", "r", "MarkerSize", 8); get(h, "LineWidth")`) and `set(gcf, "MarkerSize", 10, "XLim", [0 5])`, `zlabel`, 3-D limits that cut faces and lines at the box, colour limits (`clim`/`caxis`, also in the Edit dialog), `colorbar("Label", …)` on any side (`colorbar("southoutside")`) with your own `"Ticks"` and `"TickLabels"`, `histogram(C)` and `bar(C, y)` of categorical arrays in category order, `plot` and `scatter` with a categorical axis (hover reads the category), `ginput` and `gtext` (click in the figure while code waits, in the app), `drawnow` (watch a plot change while code runs, in the app), colorbar handles (`c = colorbar; c.Ticks = …; c.Label.String = …`) and colorbars inside the plot (`colorbar("north")`), animated GIFs (`exportgraphics(gcf, "a.gif", "Append", true)` in a loop), `scatter3` with one RGB row per point, `axis equal` (in 3-D too), legend location, line specs such as `"r--o"`, per-series `"Color"` (names, `"#rrggbb"`, `[r g b]`, transparency) and `"DisplayName"` for legends, figure size, `view(az, el)`. Plots follow the app's dark theme; files stay light unless `theme("dark")`. **Images:** `imread`/`imwrite` (PNG, JPEG, TIFF, GIF, BMP, WebP; H×W×3 `uint8`/`uint16` arrays as in MATLAB), `imfinfo`, `imshow`/`image` with `colorbar`, `imresize`, `imrotate`, `rgb2gray`, `conv2`, `imfilter`, `fspecial`, `imhist`. **Maps:** `geoplot`, `geoscatter`, `geodensityplot` (latitude first) with lat/lon axes, equirectangular or Mercator (`"Projection"`), land, coastlines and borders from Natural Earth 1:50m (`geobasemap`), `geolimits`, GeoJSON with `readgeojson` and `geoplot(S)` (polygons filled; `"ColorData"` for choropleths), sizes and colours per point (`scatter(x, y, s, c)`, `geoscatter(lat, lon, s, c, "filled")`), `fill`, GeoTIFF (`readgeoraster`/`geotiffread`, `georasterinfo`, `geotiffwrite`, `georefcells`) shown with `geoshow(A, R)` or `mapshow(A, R)`, tile backgrounds from a folder on this computer (`addCustomBasemap`, never downloaded). **Figures** as in MATLAB: `figure(n)` creates or selects figure n and later `plot`, `xlabel`, `title`, `hold`, `subplot`, `legend` draw into it (replacing or, under `hold on`, adding); `f = figure`, `figure("Name", …)`, `clf`, `close(n)`, `close all`, `gcf`. Save as PNG, PDF or SVG with `saveas(gcf, "plot.png")`, `saveas(2, "fig2.pdf")`, `print -dpdf plot.pdf` or `exportgraphics`. Reference lines, bands and text (`xline`, `yline`, `xregion`, `yregion`, `text`, `subtitle`, `sgtitle`, and `annotation` in figure units). Text in plots is read as TeX as in MATLAB (`xlabel('t_{1} in s')`, `ylabel('v^2 (m^2/s^2)')`, `\alpha`, `\bf`, `\color{red}`; `"Interpreter", "none"` or `"latex"`). Two y axes with `yyaxis left`/`yyaxis right` or `plotyy`; ticks with `xticks`, `yticks`, `xticklabels`, `yticklabels`. `patch` and see-through faces (`FaceAlpha`) in 3-D. Dates on axes (`plot(t, y)` with datetimes or durations). Plots of a million points stay small and quick (min-max decimation). In the app, plots are interactive: hover for values, Ctrl/⌘+scroll to zoom, drag a box to zoom to it with double-click stepping back one zoom at a time and the reset button going back to the start (Bode and step plots too; Shift+drag or the box-zoom button pans), drag a `surf`/`mesh` plot to turn it, and set marker sizes and x/y/z limits per subplot in the plot's Edit dialog. See `examples/data.nmd` |
| Data | Tables: `readtable`/`writetable` for CSV, **Excel (.xlsx)**, **MAT**, **Parquet** and **Arrow IPC/Feather**, `save`/`load` of variables in MAT files (v5, v7 and HDF5-based v7.3, `save(f, "-v7.3")`) and HDF5 `.h5` files, dates and durations (`datetime("2024-03-01 14:30")`, `t2 - t1`, `t + hours(2)`, `year(t)`, time zones with `datetime(..., "TimeZone", "Europe/Amsterdam")`, date columns read from CSV, Parquet and Excel), `T.col` (text columns are string arrays), `T.new = …`, `T(T.age > 30, :)`, `T(T.city == "Oslo", :)`, `head`, `summary`, `sortrows`, `groupsummary`, `innerjoin`/`join`, `matches`, `retime`/`synchronize` (resample tables over time, as in MATLAB), timetables (`timetable`, `table2timetable`, `readtimetable`, `TT(timerange(t1, t2), :)`, `isregular`, `lag`), `T{rows, cols}`, `varfun`/`rowfun`, `outerjoin` (and `LeftKeys`/`RightKeys` on joins), calendar durations (`calmonths`, `caldays`, `between`, `caldiff`, `split`, `time`; also as table columns), categorical arrays (with concatenation, sorting in category order, and through Parquet, MAT, Excel and CSV files and lazy tables), `convertvars`, `parquetwrite`/`featherread`/`featherwrite`, `T.Properties` (units, descriptions, row names, user data; kept in Parquet, Arrow and MAT files); plot straight from columns with `plot(T, "x", "y")`. Files line by line as in MATLAB (`fopen`, `fgetl`, `fgets`, `fprintf(fid, …)`, `textscan(fid, …)`, `fseek`/`ftell`/`frewind`/`feof`, `fclose`), paths (`fullfile`, `fileparts`) and JSON (`jsondecode`, `jsonencode`). Files larger than memory: `parquetinfo`, `parquetread` with `"SelectedVariableNames"` and `"RowFilter", @(T) …`, and `scantable(file, fn)`, which reads a CSV or Parquet file a chunk at a time; lazy tables (`lazytable`, `where`, `select`, `head`, `tail`, `sortrows`, `groupsummary`, `join`/`innerjoin` with a table, indexing `L(L.x > 1, :)`, `gather`, `explain`) plan a query first, then read only the columns it uses, skip Parquet row groups a filter rules out, stop at `head`, keep only top or last rows, and join and group while reading, group by time bins (`groupsummary(L, "t", "hour", "mean", "x")`, also in memory) and bin edges for numbers (`groupsummary(L, "x", [0 10 20], "mean", "y")`), and `writetable(L, file)` writes CSV, Parquet or Arrow a chunk at a time |
| Units | `v = 90 * unit("km/h")`, `convert(v, "m/s")`: values with physical units, checked in arithmetic (a length plus a time is an error), SI prefixes and common non-SI units, `sum`/`max`/indexing keep the unit, typeset as `25\,\mathrm{m/s}` and in `{{v:.1f km/h}}` |
| Typeset math | LaTeX math between `$…$` in plot titles, axis labels and legends; `show('\frac{a}{b}')` displays a formula, `show(x)` typesets any value (matrices, complex and integer arrays, structs, cell arrays, tables, transfer functions, zero-pole-gain and state-space models, PID controllers), `show('A', A, '.2f')` with a name and a number format; `latex(x)`, `latex(x, '.3g')` and `latex(p, 's')` give the LaTeX; `sprintf('G = %tex', G)` puts a value in a string as math; `typeset on` shows every result typeset. Typeset by Numera itself, so no LaTeX install is needed |
| Control | LTI values: `tf`, `zpk`, `ss`, `pid`, `pidstd` (continuous or discrete, `s = tf("s")` for writing models as formulas), conversions, `series`, `parallel`, `feedback`, `minreal`, `*` `+` `-` `/` `^` on systems; MIMO transfer-function matrices `[G11 G12; G21 G22]` with `G(i,j)`, `tzero`; time delays (`exp(-T*s)`, `"InputDelay"`, `pade`), exact inside feedback loops too; `pole`, `zero`, `dcgain`, `isstable`, `c2d` (ZOH, FOH, Tustin with prewarping, matched; fractional delays)/`d2c` (ZOH, Tustin); `step`, `impulse`, `lsim`, `stepinfo` (a struct as MATLAB's, with its options); `bode`, `nyquist`, `nichols`, `sigma`, `pzmap`, `margin`, `rlocus`; `lqr`, `dlqr`, `care`, `dare`, `lyap`, `place` (multi-input too), `acker`, `ctrb`, `obsv`, `lqe`, `kalman`, `pidtune`; `allmargin`, `loopsens`; models from data with `tfest` (delays per input or per input-output pair, given or estimated), `arx`, `oe`, `armax`, `bj` (MIMO data too, as matrices or `iddata`), time series with `ar` and `armax(data, [na nc])`, online estimation with `recursiveARX`, `recursiveLS` and `rarx`, nonlinear ARX models with `nlarx` (sigmoid network or linear), checked with `compare`, `predict`, `resid`; `step`, `impulse`, `bode` and `nyquist` of MIMO systems as a grid of plots (N-D outputs); IODelay matrices (one delay per input-output pair); reduction with `hsvd`, `balred`, `hankelsv`; robust control: `norm(G, 2)`/`norm(G, Inf)`, `hinfnorm`, `icare`/`idare`, `lft`, `hinfsyn`, `h2syn`, `mixsyn`, `ncfsyn`; uncertain systems (`ureal`, `ultidyn`, `uss`, `usample`, `usubs`) with `robstab`, `robgain`, `wcgain`, `mussv` and sampled/worst-case `step` and `bode`; `diskmargin`, `wcdiskmargin`, μ-synthesis `musyn`; frequency-response data (`frd`, `frdata`, plots, margins, `tfest` from frd; `frd` of uncertain systems with `robstab`, `wcgain`, `robgain`); `c2d` of systems with internal delays, `balred` of unstable systems; finite-horizon `lqrfinite`/`dlqrfinite`; noise (`wgn`, `awgn`, `colorednoise`, `mvnrnd`, noise in `lsim`). See `examples/control.nmd` |
| Symbolic math | Own CAS in pure Rust (`numera-sym`): `syms x y`, exact rationals, automatic simplification; `diff`, `int` (rational functions, parts, substitution), `taylor`, `simplify`, `expand`, `factor` (over ℚ), `collect`, `coeffs`, `subs`, `solve` (exact up to degree 4, numeric beyond, linear systems), `jacobian`/`hessian`/`det`/`inv` on symbolic matrices, `matlabFunction`, `double`, `latex(f)`/`show(f)`, `tf(f)` and `sym(G)`; `limit` (one-sided, at ±Inf), `laplace`/`ilaplace`/`ztrans`/`iztrans`/`partfrac` (also of transfer functions), `dsolve` with initial conditions (`syms y(t)`), assumptions (`assume(x > 0)`, `syms x positive`) used by `simplify` and `solve`; nonlinear systems, multivariate `factor`, `vpa` to any precision, `rewrite`/`combine`, `syms f(x, y)` with `gradient`/`divergence`/`curl`/`laplacian`, Gröbner bases (`gbasis`), boundary-value problems in `dsolve`; exact numbers of any size; `solve(..., 'ReturnConditions', true)` with parameters and conditions (`sin(x) == 0` → `pi*k`, curves and surfaces in terms of `z`); `ilaplace` of non-rational functions (`atan(1/s)`, `log`, `1/sqrt(s + 1)`, `exp(-sqrt(s))`); symbolic Bessel functions, `sinint`/`cosint` and their Laplace transforms; exact univariate `factor` for coefficients of any size (Berlekamp–Zassenhaus); domain conditions in `solve` (`sqrt(x) == a` → `0 <= real(a)`); separable PDEs with `pdsolve` (heat, wave, Laplace); interval assumptions (`assume(x > 3)`); `int`, `solve` and `limit` results checked numerically before they are returned; exact `factorial`/`nchoosek` of symbolic numbers; Fourier series from `pdsolve` with an initial condition, `symsum`; more elementary integrals (rational Risch for `R(x)·e^(q(x))`, functions of `log(x)`, Weierstrass substitution), with a proof when an exponential integral is not elementary; the Risch algorithm for towers of `exp`/`log` and `sin`/`cos`/`tan` (`int(log(log(x)))`, `int(x^x)`, `int(sin(x)/x)` proved non-elementary; with parameters for generic values, conditions stated; `rootsum` answers for residues of degree ≥ 3, exact in place of floats; `asin`/`acos` and `sqrt` of quadratics through `u = sin θ` and Euler substitutions, `asin` of nonlinear arguments, `atan` in proofs (also `atan(tan x)`); the algebraic Risch algorithm for one radical: `int(1/(x*sqrt(x^3 + 1)))`, `int(x^(1/3)/(x + 1))`, and `1/sqrt(x^3 + 1)` proved non-elementary; several square roots, `int(1/(sqrt(x) + sqrt(x + 1)))`); `symsum` closed forms (polynomial × geometric, telescoping, `exp` series, `ζ(2m)`, Gosper's algorithm for `factorial`/`nchoosek` terms, also to `Inf`, harmonic numbers with `harmonic`, definite binomial sums by Zeilberger's algorithm such as `symsum(nchoosek(n, k)^2, k, 0, n)`, and answers of several such terms, `symsum(nchoosek(n, k)/(k + 1), k, 0, n)`); logarithms for cube and higher roots (`int(1/(x*(x^2 + 1)^(1/3)))`, `int(x*(x^3 + 1)^(1/3))`); domain conditions for fractional powers (`x^(1/3) == a` → `-pi/3 < angle(a) <= pi/3`); `symsum` closed forms checked at the first values of `n` (`symsum((-1)^k*nchoosek(n, k), k, 0, n)` is `kroneckerDelta(n)`); residues in a number field (`int(1/(x*sqrt(x^3 + 2)))`) and one radical next to `exp`/`log` (`int(exp(x^(1/3)))`, `int(sqrt(exp(x) + 1))`); Fibonacci sums (`symsum(nchoosek(n - k, k), k, 0, n)`), a logarithm next to a radical (`int(log(x)*x^2/sqrt(x^3 + 1))`), and non-elementary proofs for genus-1 square roots by reduction mod primes; real forms (`ilaplace(1/(s^2 + a^2))` is `sin(a*t)/a`), `laplace(log(t))`, inequalities in `solve` (`x < 1 | 2 < x`) and `Inf`/`NaN` for divergent definite integrals as in MATLAB. See `examples/symbolic.nmd` |
| Notebooks | `.nmd` = Markdown + ```` ```numera ```` cells → executed Markdown with outputs and figures; `{{x}}` in the text shows a variable's value as typeset math (symbolic results, numbers, matrices, structs, systems) as computed above it, refreshed on every run and kept in exports; a number format and unit may follow: `{{g:.3f}}`, `{{R:si Ω}}`; `{#fig:step}` after an image or `$$…$$` (or `%| label:`/`%| caption:` at the top of a code cell) numbers a figure or equation, and `@fig:step` refers to it |
| Export | Notebooks to **PDF** (typeset with Typst, built in: no TeX needed) and **ODT** for LibreOffice/Word with editable formulas, from `numera notebook export` or the app's **Export…** button, which asks for the format, whether to include the code and the layout (article, report with title page and contents, two columns). Front matter at the top of the notebook gives the title, authors, date and abstract; `bibliography: refs.bib` with `[@key]` citations adds a reference list (any Typst citation style in the PDF; numbered or author-year in ODT and HTML); figures and equations are numbered and cross-referenced in every format |
| Simulation | Block diagrams in JSON with nested subsystems and vector signals: sources (constant, step, sine, ramp, pulse, inport), gain, sum, product, abs, sign, min/max, relational and logic operators, mux/demux, 1-D and 2-D lookup tables, saturation, dead zone, switch, multiport switch, relay, quantizer, backlash, rate limiter, integrator (with reset), transfer function, state space (MIMO), PID, transport delay, unit delay, discrete integrator, zero-order hold, discrete transfer function, scope, display, LED, outport. Solvers: Euler and RK4 (fixed step), Dormand–Prince 4(5) (adaptive, `rtol`/`atol`), and for stiff systems Rosenbrock 2(3) and Rodas4. Zero crossings of discontinuous blocks are located exactly; discrete blocks run at their own sample times. Clear algebraic-loop errors; From Workspace / From File, script blocks in Numera code, state-machine charts (substates, parallel states, history junctions, transitions with events, guards, `after`/`before`/`every`, counts of events and `duration(C)` in guards and actions, default transitions through junctions, entry/during/exit actions, flows of junctions inside states, local and output events between states and charts, exactly located triggers); conditional subsystems (enabled, triggered on edges, enabled-and-triggered, function-call, If and Switch Case action subsystems with Merge; states and outputs held or reset); buses (Bus Creator and Bus Selector, nested, through subsystems, named in scopes and logs; typed bus definitions with data types, nonvirtual buses as C structs, through delays and switches too); truth tables; parameters may be workspace expressions; linearization (`findop`/`trim` operating points, `linearize` to an `ss` between linearization points, exact delays, parameter sweeps and one model per chart-state combination; `frestimate` by simulation) |
| Block editor | Graphical editor for `.nsim` in the app: searchable block library with icons, your own block libraries (each a palette section; save a selection as a library block and edit it), drag-and-drop, orthogonal wiring, parameters, subsystems, a state-machine chart editor (nested and parallel states, the active states animated after a run), undo, pan/zoom, Simulate (plots that update while it runs, with Stop), **Real time** (runs paced to the clock with a speed factor, live scopes, parameter changes taken while running, overruns counted) and Generate C; several diagrams in tabs; blocks turn in quarter turns (R); select several blocks (Shift click or drag) and copy, cut and paste them with their wires; switch between notebook and simulation with Ctrl/⌘ E, or give the diagram its own window |
| Code generation | Allocation-free C99 (`init()` / `step()`, inputs/outputs structs) for fixed-step models, including multirate discrete blocks and subsystems, verified against the simulator |
| Firmware projects | Complete, self-contained projects for STM32F4 boards (Nucleo-F446RE, STM32F4DISCOVERY), the Raspberry Pi Pico (RP2040), the ESP32-DevKitC (ESP-IDF) and the Raspberry Pi 4 with GPIO, analog, PWM, encoder, serial, I²C, SPI and CAN blocks, pin and timer clash checks, a watchdog, a file for your own code, and live tuning: change parameters and watch signals while the board runs. A **desktop target** for macOS, Linux and Windows: a native program with a real-time loop (high-resolution timers, overrun counting, inports and outports over UDP, serial ports, CAN through SocketCAN or UDP, CSV logs, live tuning over UDP) and a shared library with a `step()` function, for test benches and rapid prototyping |
| Agents | MCP server: `eval`, `get_variable`, `list_variables`, `simulate`, `codegen`; `eval` sends its output as it is printed (`notifications/progress`) when the call has a `progressToken` |
| Desktop app | Tauri app with notebook, console, variables, file browser, settings and a help window with guides and a function reference; same UI in the browser via `numera web` |

## Build

Needs Rust (stable) — install from <https://rustup.rs>. Works on Windows, macOS and Linux.

```bash
cargo build --release
```

The command-line binary is `target/release/numera`. It carries the app's pages, so
`numera web` works from the release archive; `numera web --ui ui` serves the `ui/` folder from
disk instead, for working on the pages. Run `npm ci && npm run vendor` before building to
include KaTeX too (otherwise `numera web` and exported pages load it from a CDN).

### The help

The guides of the app's help are in `ui/help.js`. An example written `<pre class="ex" data-fig="name">`
shows the plot it draws: `node scripts/help-figures.mjs` runs those examples and saves the pictures in
`ui/help/`; run it again after changing one. It also runs every function example, and changes nothing
if one fails.

Function pages show the examples in `ui/help/examples/<area>.js`, one file per area so work on
different areas doesn't collide: `<pre class="ex" data-fn="name">` for code, `data-fig="fn-name"`
when it draws (a second picture of the same function: `data-fig="fn-name-2"`), and an optional `<pre class="out">` after it for what it prints. The **Tutorial**
page lists the parts in `ui/help/tutorial/*.js`, one part per file in `order`; each part is a page of its own
(`tut:<id>`, with links to the parts before and after it), and its sample files go in
`examples/tutorial/`. A new file there must also be listed in `ui/index.html`
(`ui/tests/help-parts.test.mjs` checks this). `node scripts/help-site.mjs` builds the web version of
the help in `site/`: a plain HTML page for every guide, tutorial part, topic and function (`fn/plot.html`),
with a title, a description and a `sitemap.xml`, so search engines can read it without JavaScript
(`numera functions` gives its function reference, `scripts/help-site.js` adds search and copy buttons); the **Help site** workflow
publishes it at <https://bbonsen.github.io/Numera/> for every version tag.

### Downloads

Pre-releases with the desktop app (`.dmg`, `.msi`/`.exe`, `.deb`/`.rpm`/`.AppImage`) and the
`numera` CLI for macOS, Windows and Linux are on the
[Releases](https://github.com/bbonsen/Numera/releases) page. They are built by
`.github/workflows/release.yml` whenever a `v*` tag is pushed; tags with a `-` (such as
`v0.2.0-alpha.1`) become pre-releases. The builds are not code-signed yet: on macOS, open the
app with right-click → Open the first time. Code signing, notarization and the update-signing
key switch on as soon as their secrets are added to the repository
([docs/RELEASING.md](docs/RELEASING.md), which also says how to check a signed download). The
*Signing preflight* workflow checks those secrets in a minute without building anything; the
release runs it first. The macOS app and CLI are signed with the hardened runtime and one entitlement,
`com.apple.security.cs.disable-library-validation` (`crates/numera-app/Entitlements.plist`):
without it macOS refuses to load an FMU's binary ("different Team IDs"). That also holds for
the ad-hoc signature of unsigned builds, which Tauri makes with the hardened runtime too.

`numera update` replaces the CLI with the newest release: it shows the release notes, checks the
download's SHA-256 against the release's `SHA256SUMS.txt` and asks before installing
(`--yes` skips the question, `--check` only reports). It uses the system's `curl` and `tar`.
Copies installed by Homebrew, Nix or a system package, and source builds, are left alone with a
hint.

The desktop app looks for a new version a few seconds after it starts (Settings ▸ Updates turns
that off; Help ▸ Check for Updates… asks at any time), shows the release notes, and
*Install and Restart* downloads the signed update, checks its signature, asks to save open work,
installs it and restarts. This needs the update-signing key described in
[docs/RELEASING.md](docs/RELEASING.md); a build without its public key says it cannot update
itself. After an update, the first start shows the release notes of every version since the one
that ran before (Help ▸ What's New in Numera shows this version's). On Linux the AppImage
updates itself; a `.deb` or `.rpm` install needs an administrator's password (pkexec), and
Settings ▸ Updates says so. Development builds and copies installed another way do not update
themselves.

The installers register `.nmd`, `.nm`, `.nsim` and `.nblock` (Numera opens them on a
double-click) and `.mo` and `.fmu` (Numera is offered in Open With; on macOS it never claims to
own them). On Windows the installer makes the app the default program of every type it lists,
so `.mo`, which is also gettext's compiled translations, is left out there
(`crates/numera-app/tauri.windows.conf.json`, the same list without it). A `.mo` or `.fmu`
opens the same way from a double-click, the Files tab, Open… and Open Recent: the kernel's
`import_model` makes an unsaved block diagram (the Modelica model's blocks, or an FMU block
with a constant at each input and a scope at each output, ready to run), and nothing is
written until you save it (Save suggests `motor.nsim` beside the file); the FMU's description
is in the block's properties. Each file type has its own document icon (`icons/documents`,
drawn by `scripts/document-icons.py`): on macOS through `crates/numera-app/Info.plist`, on
Windows through an installer hook (`bundle/windows-hooks.nsh`), on Linux through a
shared-mime-info file in the `.deb` and `.rpm` (`bundle/numera-mime.xml`); the AppImage has none.
Only one copy of the app runs: opening a file while it runs (a double-click, or
`numera-app file.nm`) hands the file to the running app and brings its window to the front.
The open notebooks and scripts, the open block diagrams and the simulation view, and the main
window's place, size and maximized state come back at the next start (`ui/session.js`, kept
every second, so also after a crash). Quitting with unsaved work asks first, from ⌘Q, the Dock
or a logout alike (macOS: `crates/numera-app/src/quit.rs`; a logout or shutdown stops there, as
it does for any app with unsaved documents). On Windows and Linux, Quit (Ctrl+Q, File ▸ Quit)
and closing the main window ask. A Windows logout or shutdown asks too: a subclass of the main
window answers `WM_QUERYENDSESSION` (tao does not), says no while work is unsaved, gives
Windows the reason "Numera has unsaved work." and closes the main window, which asks; "Shut down
anyway" still ends it. A Linux logout ends the app unasked, and the recovery copies (every 45
seconds and when the window loses the focus) bring the work back at the next start. The Window menu lists the open
notebooks and scripts, block diagrams and plot windows; choosing one brings it to the front
(`window_menu.rs`, `ui/window-menu.js`). On macOS it lacks the system's tiling items: the system
adds those to the Window menu in a way the menu library cannot update around. On Windows each
window's menu bar has it; on Linux its Minimize, Maximize and Close Window are the app's own
(GTK greys out the menu library's), acting on the window in front.

### Desktop app

The desktop app is a [Tauri 2](https://tauri.app) shell around the same kernel. It also needs
Node.js (for the Tauri CLI and the offline copy of KaTeX); on Linux, install Tauri's
[WebView prerequisites](https://tauri.app/start/prerequisites/) first.

```bash
npm install
npm run dev      # run the app in development mode
npm run build    # build an installer: .dmg/.app (macOS), .msi/.exe (Windows), .deb/.rpm/.AppImage (Linux)
```

Optional, and not needed for any normal build or test: to compile-check the app's Windows-only
code from a Mac, add the Windows target (`rustup target add x86_64-pc-windows-msvc`, a download)
and run `cargo clippy -p numera-app --target x86_64-pc-windows-msvc`. CI does not need this; the
Windows release build checks the same code. Two build scripts want Windows tools: `stacker`
compiles a C file against `windows.h`, and Tauri's embeds the icon with `llvm-rc`. For a check
only, stand-ins that write empty outputs do: point `CC_x86_64_pc_windows_msvc` and
`AR_x86_64_pc_windows_msvc` at them, and put an `llvm-rc` that answers `/?` with "LLVM Resource
Converter" on `PATH` for that one command. Never name them `cc` or `ar` on `PATH`: the Mac
build would link with them.

The app has:

- **Notebook** — code cells and text cells (Markdown with LaTeX math, rendered by KaTeX).
  `{{name}}` in a text cell shows a value typeset: `The gain is {{K}}` inline, `$$f'(x) = {{df}}$$`
  as a display equation, `{{g:.3f}}` or `{{R:si Ω}}` with a number format and unit; it shows the value
  computed above it and updates when cells run.
  `Shift+Enter` runs a cell and moves on; double-click text to edit it; hover a cell to move,
  delete, or switch it between code and text. `Esc` leaves a cell for command mode, where the
  arrow keys move between cells and single keys run, add, move or delete them (Help ▸ Keyboard
  shortcuts).
- **Code editor** — line numbers, matching brackets and `if`…`end` blocks, auto-indent,
  `Ctrl/⌘ /` to comment or uncomment lines, `Tab`/`Shift+Tab` to indent or outdent them,
  find and replace across all cells (`Ctrl/⌘ F`), and step-by-step undo of every edit.
- **Stop** — a runaway loop or a long `ode45` stops with the Stop button, `Ctrl/⌘ .`, `Esc` in the
  editor or `Ctrl+C` in the console; it ends with "Interrupted" and the variables stay.
- **Console** — a command line under the notebook that shares the same variables.
  Plots open in their own windows, or in the notebook and console if you prefer (Settings).
  The editor and the console can each be hidden from the **View** menu or in Settings (File ▸ Settings…, Ctrl/⌘ ,).
- **Sidebar** — **Variables** and **Files** (the current folder).
- **C files** — `.c` and `.h` files, such as the ones **Generate C** writes, open in an editor tab
  (from Open or the Files sidebar) with C highlighting and save as plain text; they are not run.
- **Settings** (File ▸ Settings…, Ctrl/⌘ ,) — light, dark or system theme, text and code size,
  start folder and the AI assistant; remembered between launches.
- **Assistant** — a chat panel for a cloud or local model. With *Share* ticked it sees the open
  notebook or diagram and can work on your open files with tools: read scripts, notebooks and
  diagrams, change them (each change shown first as a diff or a list, for you to apply or
  reject; Undo on the card and Ctrl/⌘ Z take it back), and run code in the console, cells or a
  simulation to check its work (asking first, unless Settings › AI assistant says otherwise).
  Code in answers inserts as a cell or runs in the console with a click.
- **Help** (`F1`, the **?** button, the desktop app's **Help** menu, or `doc name` in the console) — guides with runnable examples
  and a searchable reference of every function, grouped by topic.
- **Toolbar** — new notebook or script, open, save, export (PDF, ODT or HTML; the Export dialog asks
  whether to include the code of code cells), new block diagram,
  run all, stop and restart. The desktop app has these in the **File** menu too, with recent files. Relative paths in a notebook resolve from its folder.

No desktop install? `numera web` serves the same interface to your browser on
`127.0.0.1` (with a one-time token in the printed URL).

## Quick start

```bash
numera                                   # interactive console
numera run examples/intro.nm             # run a script
numera -e "A = [2 1; 1 3]; eig(A)"       # one-liner
```

```
>> A = [4 -2; 1 1];
>> x = A \ [2; 3]
x =

   1.3333
   1.6667

>> [1 2 3] * [4 5 6]
error: Inner matrix dimensions must agree: 1×3 * 1×3 (line 1)
  hint: did you mean element-wise `.*`?
```

### Your own functions and packages

Save a function file in your library folder, `~/Numera/lib` (set `NUMERA_HOME` to move
`~/Numera`), and call it by name from the console, notebooks, scripts, the CLI and the MCP
server:

```
% ~/Numera/lib/hypot3.nm
function d = hypot3(x, y, z)
% Length of the vector (x, y, z).
  d = sqrt(x.^2 + y.^2 + z.^2);
end
```

```
>> hypot3(1, 2, 2)
ans = 3
>> which hypot3
/Users/you/Numera/lib/hypot3.nm
>> help hypot3
d = hypot3(x, y, z) — Length of the vector (x, y, z).
>> addpath(genpath("~/work/tools")); savepath    % more folders, kept for later sessions
>> pkg install geomtools.zip                    % a package: a folder of .nm files
>> pkg list
```

A package is a folder of function files with an optional `DESCRIPTION` file (`Name:`,
`Version:`, `Description:`, `Depends:`, `Autoload:` lines, as in Octave). `pkg install` copies
it to `~/Numera/packages`; dropping the folder there by hand works too. Function names are
global (there are no `+namespace` folders). In the app, Settings ▸ Function search path edits
the saved folders, the Files tab lists **Your functions**, and the help window shows their
help. `~/Numera/blocks` is reserved for user block libraries of the simulator.

### Notebooks

```bash
cd examples
numera notebook run paper.nmd            # writes paper.out.md + paper_files/*.svg
numera notebook run control.nmd          # control toolbox tour: margins, LQR, PID, delays, Kalman, MIMO, tfest, balred, robustness
numera notebook run optimization.nmd     # roots, minima, curve fitting, linear/quadratic programs, fmincon
numera notebook run pdes.nmd             # sparse matrices, pcg/eigs, pdepe, finite differences (heat, wave, Poisson)
numera notebook export paper.nmd -o paper.pdf   # a typeset PDF with results and figures
numera notebook export paper.nmd -o paper.odt   # OpenDocument text with editable formulas
numera notebook export paper.nmd -o paper.html  # one web page; animations play
numera notebook export paper.nmd -o paper.pdf --template report   # title page and contents (or two-column)
```

### Control systems

```
>> s = tf("s");
>> G = 4 / (s^2 + 2*s + 4)
G(s) = 4 / (s^2 + 2 s + 4)

>> [Gm, Pm] = margin(2 / (s * (0.5*s + 1)));
>> step(feedback(G, 1)), bode(G)          % plot when no outputs are requested
>> [y, t] = step(G);                      % ...or return the data
```

`pole`, `zero` and `zpkdata` return columns that are complex where needed; `zpk` and `place`
take complex poles such as `[-1+2i, -1-2i]` (and the older `[re im]` rows).

### Simulation and firmware

```bash
cd examples
numera sim motor_speed.nsim --plot speed.svg --csv speed.csv
numera codegen motor_speed.nsim -o firmware
cc -std=c99 -O2 -o firmware/test firmware/main.c firmware/motor_speed.c -lm && ./firmware/test
```

On a microcontroller: call `motor_speed_init()` once, then from a timer interrupt every
`MOTOR_SPEED_DT` seconds write `motor_speed_U.speed_meas`, call `motor_speed_step()`, and read
`motor_speed_Y.voltage`.

**A whole program for a board.** A model with a `target` and hardware blocks becomes a project that
compiles as it is (CMake and `arm-none-eabi-gcc`) and runs the model from a timer interrupt:

```bash
numera codegen motor_drive.nsim -o drive
cmake -S drive -B drive/build && cmake --build drive/build --target flash
```

```json
"target": { "board": "nucleo_f446re", "can_bitrate": 500000 },
"blocks": [
  { "id": "speed", "type": "analog_in", "pin": "PA0", "scale": 40, "sim_input": true },
  { "id": "bridge", "type": "pwm_out", "pin": "PA8", "frequency": 20000 },
  { "id": "command", "type": "can_receive", "message": 256,
    "signals": [ { "name": "speed", "start": 0, "length": 16, "scale": 0.1 } ] } ]
```

Boards: `nucleo_f446re`, `stm32f4discovery`, `raspberry_pi_pico`, `esp32_devkitc`, `raspberry_pi_4` and `desktop`. Blocks: `digital_in`, `digital_out`, `analog_in`,
`pwm_out`, `encoder`, `serial_receive`, `serial_transmit`, `can_receive`, `can_transmit`, `i2c_read`, `i2c_write`,
`spi_read`, `spi_write`. In simulation a hardware input gives its `value`, or with
`sim_input` the signal wired to it, such as a model of the motor; that part of the diagram is left
out of the firmware. Outputs have a `safe` value for start-up and faults. `"precision": "single"`
in the target computes in 32-bit floats, which the chip does in hardware; time stays a 64-bit
number, so sources and delays do not drift over long runs. With `"adc": true` an `analog_in` with
`sim_input` measures in simulation as the board does (clipped to 0..3.3 V and rounded to 12-bit
steps), and a `pwm_out` duty cycle is clipped to 0..1 in simulation as on the board.

**Fault state.** When a state or an output of the model becomes NaN or infinite, the implicit
solver's matrix is singular, or a physical network cannot be solved, the generated step sets
`<model>_fault` (codes `<MODEL>_FAULT_NOT_FINITE` 1, `_SINGULAR` 2, `_NEWTON` 3) and does nothing
more until `<model>_init()`. The board program then calls `board_safe_outputs()` (a weak function:
define your own to replace it) and stops stepping; live tuning reports the fault (`numera tune`
and the editor show it), and the watchdog stays fed. The desktop program prints the fault and
exits with code 3; its library has `<model>_lib_fault()`. The simulator ends with an error in the
same cases. `src/user.c` holds your
own code and is never overwritten. The projects are built and tested against simulated registers;
they have not been run on real boards yet. `docs/HARDWARE-CHECKLIST.md` goes through every board in one
sitting: what to connect, what to run and what you should see.

On the **Raspberry Pi 4** the project is a Linux program (pins are named `GPIO17`): a real-time loop
that uses the kernel's GPIO, PWM and SocketCAN interfaces, with a `systemd` service that starts it
with the Pi and restarts it if it hangs. It builds on the Pi or cross-compiled. The Pi has no analog
inputs, and CAN needs an add-on board. Try `examples/pi_lamp.nsim`.

The **Raspberry Pi Pico** (`raspberry_pi_pico`, pins `GP0` to `GP28`, the LED on `GP25`) gets a bare-metal
CMake project like the STM32 boards, with its own boot code and drivers and nothing to download: build it
with `arm-none-eabi-gcc` and copy the `.uf2` file to the Pico while it shows up as a drive (hold BOOTSEL
when plugging it in). Analog inputs are `GP26` to `GP28`; the RP2040 has no CAN controller. Try
`examples/pico_dimmer.nsim`.

The **ESP32-DevKitC** (`esp32_devkitc`, pins `GPIO0` to `GPIO39`) gets an ESP-IDF project (version 5.2 or
later): `idf.py build flash` in the project folder. It uses ESP-IDF's own drivers; the model steps in a task
of its own on the second core, woken by a hardware timer. Analog inputs are the pins of the first
converter (`GPIO32` to `GPIO36`, `GPIO39`), measured up to about 3.1 V and corrected with the chip's
calibration; `GPIO34` to `GPIO39` are inputs only. CAN works through the chip's TWAI controller and a
transceiver on `GPIO4`/`GPIO5`. Try `examples/esp32_fan.nsim`. The Pico and ESP32 projects are tested
against simulated registers and drivers, not yet on real boards.

**CAN FD** (`"can_fd": true` in the target, data phase at `"can_data_bitrate"`, default 2 Mbit/s) carries
messages of up to 64 bytes. It works on the Raspberry Pi (with a CAN FD add-on board, such as one with an
MCP2518FD) and on the desktop target (SocketCAN, or 72-byte datagrams over UDP); the STM32F4, the RP2040
and the ESP32 have no CAN FD controller and say so.

An `encoder` gives the angle and speed of a motor or wheel. On an STM32 a timer counts every edge; on
the Pi Linux does, which suits slower encoders. The serial blocks exchange lines of numbers as plain
text (`1.5,20`), so a serial terminal, a plotter or a short Python script can follow and steer a
running model. `examples/servo.nsim` is a position control with both.

**I²C and SPI** reach sensors and converters outside the chip: the Pi's missing analog inputs, an IMU or a
DAC. `i2c_read` reads bytes from a device (after a register, if given) every step, and `spi_read` sends a
command and reads the answer; `i2c_write` and `spi_write` send their inputs. Signals sit in the bytes as in
a CAN message, in DBC notation, and `setup` lists bytes written once at start-up, such as a converter's
configuration. A device that does not answer makes the block's `new` output 0 and `timed_out` 1 after its
time-out, while the rest of the program goes on. Numera refuses transfers that would take more than half
of a step. The block's **Device** setting in the editor fills in everything for a common chip: TMP102,
LM75 and MCP9808 temperature sensors, the ADS1115 converter, the INA219 current monitor, the MPU-6050
accelerometer and gyroscope (with its wake-up and range settings, signals in m/s² and rad/s), the MCP3008
and MCP3208 converters, the MAX31855 thermocouple converter and the MCP4921 DAC. `examples/converters.nsim` reads an ADS1115 converter over I²C and drives an MCP4921 DAC
over SPI.

**Live tuning** changes parameters and shows signals while the program runs on the board. Switch it on
in the model's board settings (`"tuning": true` in the target), generate and flash the program, then
press **Live tuning** in the editor and choose the serial port. From then on every change of a parameter
in the diagram goes to the board at once, and the scopes show what the board computes. Or from the
command line:

```bash
numera tune motor_drive.nsim --set control.kp=0.05 --watch 5 --csv step.csv
```

The change lasts until the board restarts; save the diagram and flash again to keep it. Numera checks
every value before it is sent, and refuses a board that runs another version of the diagram. Gains,
limits, constants, PID settings, and the numerator and denominator of transfer functions (continuous
and discrete) can be tuned; lookup tables and charts cannot yet. A transfer function keeps its order
and whether its output follows its input at once: the leading zeros of the denominator stay 0, its
first other coefficient keeps its sign, and a numerator coefficient that would add a degree stays 0
(the board refuses such a value; change the diagram and flash again instead). Live tuning needs the serial port for itself, so it does not go together with the serial
blocks, and it does not work on Windows yet. It has been tested with the generated program running on
a computer, not on a real board.

**Capture on the board.** The signals that come over live tuning are thinned out to what the line
carries. For a fast event, open **Capture on the board** in the Live tab: the board records the shown
signals (up to 8) at every step into a ring buffer, waits for the trigger signal to cross the level
(rising, falling or either edge, or no trigger at all), keeps the chosen number of samples before the
trigger, and sends the whole capture once it is complete. It appears as a plot with the time from the
trigger, like a scope of a simulation. *Every N steps* records every N-th step for longer captures. The
board keeps 4096 values for a capture on the STM32, 8192 on the Pico and the ESP32 and 65536 on a
computer: samples × signals must fit. A restart of the board arms the capture again.

**Fixed-point code** for a chip without a floating-point unit (the Pico's Cortex-M0+): put the part to
run in integers in a subsystem, and let the rest of the model drive it like a test bench.

```bash
numera codegen loop.nsim --fixed ctrl --word 16 -o ctrl_fx
cc -std=c99 -O2 -o ctrl_fx/ctrl_fx_test ctrl_fx/ctrl_fx.c ctrl_fx/ctrl_fx_test.c -lm && ctrl_fx/ctrl_fx_test
```

Numera simulates the model, logs the range of every signal in the subsystem and gives each one a format
of `--word` bits (8 to 32, default 16) with as many fraction bits as its range (plus 25 %) leaves; it
prints them as `Q2.13` and so on. The C (`ctrl_fx.c`, `ctrl_fx.h`) has `ctrl_fx_init()`,
`ctrl_fx_step()` and the raw values in `ctrl_fx_U` and `ctrl_fx_Y` (value = raw / 2^frac, the fraction
bits are in the header; a port that carries a nonvirtual bus is a struct of raw values there, with a member
per element: `ctrl_fx_U.u.a`). It computes in integers only, rounds to the nearest and saturates instead of
wrapping. `ctrl_fx_test.c` replays the simulated inputs and fails when an output differs from the
simulation by more than its tolerance: one step of its format for every rounding before it, plus a small
part of its range; a comparison, a sign or a staircase lookup may land on the other side of a threshold
at 1 step in 200. With 16 bits a PI controller stays within a few tenths of a percent of its range; with
32 bits within 1e-4. The subsystem may hold inports, outports, constant, gain (also a vector of gains),
sum and min_max (also over the elements of one vector), product (two inputs), abs, sign, saturation,
switch, relational, mux, lookup1d and lookup2d (all their interpolation and end modes), unit_delay, zero-order hold,
discrete_integrator and discrete_tf (scalar) blocks and subsystems of them, on vectors too; discrete
blocks may run at any sample time that is a whole multiple of `dt`. Other blocks (integrators,
lookup2d, script blocks, …) are refused by name.

**Fixed point in the editor and on the board.** Select a subsystem at the top level of the model and set
*Arithmetic in C* to *fixed point* with 8-, 16-, 24- or 32-bit words; the model file keeps it as
`"fixed_point": { "word": 16 }` on the subsystem (`"margin"`, default 1.25, is the room left above the
simulated range). *Show the formats* simulates the model and lists the Q format and simulated range of
every signal in the subsystem; inside the subsystem the formats appear on the wires. Then Generate C and
the board projects compute that subsystem in integers, inside the code of the whole model: its inputs
are converted to raw values once per step, its outputs back to `real_t`, and the rest of the model stays
in floating point. `examples/pico_fixed.nsim` is a PI heater controller for the Pico done this way.
A `fixed_point` subsystem inside another subsystem is refused.

A nonvirtual bus (a C struct) can go into and out of a fixed-point subsystem. Inside it, each element
has a format of its own: from its own range, or whole numbers in a word of their own for an integer type
(an `int8` in 8 bits, a `uint8` in 9), so an element up to 0.01 next to one up to 1000 both keep their
precision. Give one element its own word or fraction bits by its dotted name (`"signals": {"d.big":
{"frac": 2}}`, also in the editor's table, where a bus has a row per element). A unit delay of the bus
keeps its state as a struct of raw values (`<sub>_fx_Pair_q`, a member per element as wide as its
format). The bus goes through ports, delays, holds, switches and element-wise arithmetic (gain, sum,
product, abs, sign, saturation, comparisons, min/max); a lookup table, integrator or transfer function
on a bus is refused. Bus creators and selectors have no fixed-point code yet.

The formats come from the simulation, so a signal that goes further on the board than in the simulation
(an integrator that winds up, a gain you will tune higher) saturates there. Give such a signal its own
format in the table: a *word* of 8 to 32 bits, or the *frac*tion bits themselves (`Q1.14` is 14); the
model keeps them as `"fixed_point": { "word": 16, "signals": { "ki": { "frac": 14 } } }` (names as in
the table, `inner/block` in a nested subsystem), and `numera codegen --fixed` uses them too. A sign or comparison
needs a format with an exact 1 (0 to *word* − 2 fraction bits); any other is refused.

**Live tuning of a fixed-point subsystem** works as for the rest of the model: the board keeps the
parameters you can change (constants, gains, saturation limits, switch thresholds, the gain of a
discrete integrator, the coefficients of a discrete transfer function) as integers, and turns each value that arrives into the integer of its format
(`<model>_params_changed()`, which the tuning code and the desktop library's `set_parameter` call).
A gain or a filter coefficient gets room for 16 times its value; a value beyond what its format holds is saturated, and so is a
signal that a bigger gain drives beyond its format, so give those signals room in the table first.
Signals inside the subsystem can be watched and captured as usual. Changing a value in the diagram does
not make the program another version, even though it changes the formats the editor shows: the board
keeps the formats it was built with until you generate and flash it again.
`examples/stm32_fixed.nsim` is a speed controller for the Nucleo-F446RE with a 2-D feedforward table, live
tuning and its own formats for the PI terms.

**On a desktop computer** (`"board": "desktop"`) the project is a native program for macOS, Linux or
Windows that runs the model in a real-time loop on the system's high-resolution clock, for test benches,
rapid prototyping and soft-real-time control. It builds with CMake, or with `make` on macOS and Linux:

```bash
numera codegen bench.nsim -o bench
make -C bench && ./bench/bench --duration 10 --log run.csv --in 17726 --out 127.0.0.1:17727
```

It counts *overruns* (steps that end after their period) and prints them with the latest step when it
stops; `--speed 2` runs twice as fast, `--fast` does not wait at all. The model's inports and outports
travel over UDP (8-byte numbers, or text such as `1.5,20` for the inputs), serial blocks use a serial
port of the computer, and CAN blocks use SocketCAN on Linux or CAN frames in UDP datagrams anywhere.
Live tuning works as with the boards, over UDP: connect to `udp://127.0.0.1:17725` in the editor, or
`numera tune bench.nsim --port udp://127.0.0.1:17725`. The same project also builds a shared library
(`libbench_lib.dylib`, `.so` or `.dll`) whose `bench_lib_step(inputs, outputs)` takes one step, for
C, C++, Python's `ctypes` or another simulator; it does not wait, so the caller keeps the time. A
desktop computer has no pins, I²C or SPI. The program and library are built and checked against the
simulation on macOS in the tests; the Linux and Windows parts of the code have not been compiled yet.

**Test benches (hardware in the loop).** Keep the controller in a subsystem and a model of the machine
around it; `numera hil` splits the model there:

```bash
numera hil motor.nsim --dut control -o rig
make -C rig/bench && rig/bench/motor_bench --serial /dev/cu.usbmodem1103 --duration 10 --log run.csv
numera sim rig/expected.nsim --csv expected.csv
```

`rig/board` is the subsystem as firmware for the model's board, with its own hardware blocks;
`rig/bench` is the rest of the model as a desktop program that runs it in real time. They exchange the
subsystem's inputs and outputs as lines of numbers on the board's serial port, once a step each way,
and each side takes the newest line. `rig/expected.nsim` is the whole model with one step of delay each
way on the link, to compare the log with; `board.nsim` and `bench.nsim` are the two halves. A serial
link takes the board's serial port, so live tuning is off on the board and serial blocks are refused;
hardware blocks outside the subsystem are refused too (the bench has no pins). A link too slow for the
step is refused with the shortest period it allows: raise `serial_baud` (both ends use it) or the
step size.

`--link can` sends the numbers in CAN messages instead (on the STM32 boards, the ESP32 and the Pi):
two signed 32-bit signals in each, from message 0x600 to the board and from 0x680 back
(`--can-ids 0x300,0x380` to move them). A signal is a count times its scale, 0.0001 unless
`--scale duty=1e-6` says otherwise, so the scale decides both the resolution and the range. The
bench uses SocketCAN on Linux (`--can can0`) or CAN frames in UDP datagrams. Live tuning keeps the
serial port.

Live I/O in the app's own real-time run (`numera-kernel/src/live_links.rs`, round 13). Each
connection has a thread of its own, so a step only takes what arrived and hands over what to send:

- serial ports (`serial.rs`, now also `COM3` on Windows through kernel32, no extra crate:
  type-checked for Windows but not yet tried on one), and lines of numbers in UDP datagrams;
- CAN as 16- or 72-byte datagrams (the desktop target's format), slcan/LAWICEL USB adapters on a
  serial port (`C`, `S0`–`S8`, `O`, then `t`/`T` frames; classic CAN only), and SocketCAN on Linux.

`LiveLinks` is the engine's `LiveIo` (`numera_sim::live`) for `can_receive`, `can_transmit`,
`serial_receive` and `serial_transmit`: it decodes and encodes with `firmware::codec`, the
generated C's DBC packing and number lines (compared bit for bit with that C in its tests), and
the runner times `new`, `timed_out` and the periods. A run has one serial connection (a stored
`serial` or `udp` one) and one CAN connection (`can` or `udp`); blocks without one are simulated,
and nothing is sent anywhere unless the run names it. On stop, error and end each sending block
with a safe value (its `safe` field, one number per signal, or `set_safe`) sends it once; a port waits (at most 1 s) until those bytes are
out, then closes. Stored settings: serial `{ port, baud: 115200 }`; udp `{ host: "127.0.0.1",
port, local_port: 0 }`; can `{ interface }` (SocketCAN) or `{ port, bitrate: 500000 }` (slcan).
`live_links::test(kind, settings)` opens and closes one without sending anything on a bus;
`check_settings` and `address_text` check and show the settings for desktop's stored connections. A
connection that fails for good (`LiveIo::error`) stops the run. `LiveLinks::new(serial, can,
read, write)` serves receiving blocks only with `read` and sending blocks only with `write`.
SocketCAN is tested on a virtual interface (`frames_on_a_virtual_can_interface`: `NUMERA_VCAN`
names it, default `vcan0`; skipped without one unless `NUMERA_REQUIRE_VCAN=1`). CI's Linux job
installs `linux-modules-extra-$(uname -r)` (where GitHub's Azure kernel keeps the `vcan` module),
makes `vcan0` and sets `NUMERA_REQUIRE_VCAN=1`, so the test must pass; when the package for the
runner's kernel cannot be installed, the test skips and the run shows a warning.

Adapters that need their maker's driver are not there yet. PEAK (PCAN-USB) needs PCANBasic
(`PCANBasic.dll` on Windows, `libPCBUSB` on macOS) loaded at run time: `CAN_Initialize(channel,
bitrate)`, `CAN_Read`/`CAN_Write` of `TPCANMsg`, `CAN_Uninitialize`; on Linux its adapters are
SocketCAN interfaces already. Kvaser needs CANlib (`canlib32.dll`, `libcanlib.so`): `canOpenChannel`,
`canSetBusParams`, `canBusOn`, `canRead`/`canWrite`, `canBusOff`, `canClose`. Both would be a
`Device` like the others, loading the library with `LoadLibrary`/`dlopen` so Numera needs no
build-time dependency, and both need the user to install the maker's driver and library.

A recorded real-time run (`.nrec`) replays through the model's own C, made as for its board, and
every step is compared with the simulator: `numera replay model.nsim run.nrec [-o dir]
[--tolerance x]` (needs a C compiler on this computer; exits with an error when an output differs
by more than 1e-9, or 1e-3 on a single-precision board, of the larger of 1 and its value). The C's
inputs are what the simulator's blocks gave at each step, so this checks the firmware's arithmetic,
not its drivers. Parameter changes made while recording reach the C through its live-tuning
parameters before the step after the change; a change live tuning cannot make is refused. Bus
ports are filled field by field in their data types.

**Single precision is float throughout.** With `"precision": "single"` the generator writes the
model's C in `float`: constants with `f` (`0.5f`, a value beyond float's range as `INFINITY`), the
float functions (`sqrtf`, `powf`, `fabsf`, …), also in the physical networks, charts, MATLAB
Function blocks and the shared helpers. Double stays only where it is meant, cast explicitly: time
(`(double)K * DT`, a chart's entry times, kept in a `double` array, and its timers), the
breakpoints of lookup tables, and the conversion to whole-number bus types. So a chart's
`after(0.03)` still lasts exactly 3 steps of 10 ms after 28 hours (t = 1e5 s), where a float time
is only good to 8 ms. A signal is float, though: a network that reads `time` gets it as a float
input, good to about 2^24 steps, and a temperature near 300 K integrated in small steps loses
increments below float's resolution (about 3e-5 K there). `-Wdouble-promotion` finds no float promoted to double in the
C of any example (it found 4749 places in 103 of 119 example variants before: 406 in the pneumatic
example); `tests/single_precision.rs` builds every example this way with
`-Werror=double-promotion`, and the board projects build the model with `-Wdouble-promotion`. The
C for double is byte for byte what it was.

Measured on this computer (Apple silicon, `-O2`; a Cortex-M4F is far slower, and computes
`double` in software), the model's C alone (the time per step varies by about 20% between runs):

| Model | Format | Time per step | Code | Static data | Largest error vs simulator |
|---|---|---|---|---|---|
| pneumatic example, ROS2, dt 1e-4 | float | 1.85 µs (3.3 µs with double inside) | 5.9 KB | 860 B | 1.4e-4 |
| pneumatic example | double | 3.8 µs | 6.5 KB | 1.7 KB | bit for bit |
| 2-D plate, `pdeReduce` 10 modes, RK4 | float | 0.035 µs (0.095 µs with double inside) | 2.1 KB | 56 B | 2.3e-5 |
| 2-D plate | double | 0.037 µs | 2.2 KB | 96 B | bit for bit |

**Estimate: the pneumatic example on a Cortex-M4F at 168 MHz (the Nucleo-F446RE as Numera sets it
up) takes about 0.3–0.7 ms per step, so it does not keep up with dt = 0.1 ms; it would at about
dt = 1 ms.** This is an estimate from counting, not a measurement. Counted by running the float C
with every float operation counted (operations on constants left out, as the compiler folds
them), per step: 2181 additions, 4070 multiplications, 554 divisions, 306 comparisons, 338 `fabsf`,
68 `sqrtf` and 204 `powf`, and no conversion between float and double except for the time. Most of
it is the implicit solver: ROS2 builds its Jacobian from 6 extra derivative evaluations, each of
which solves the network's algebraic equations with Newton's method. Assumed cycles on the M4F's
FPU: 1 for an addition, multiplication, comparison or `fabsf`; 14 for a division or a square root;
150–400 for newlib's `powf` (the float version, as newlib builds for a chip without a double FPU);
plus 30–100% for loads, stores and branches on everything but `powf`. That gives 7.2k cycles of
simple operations, 8.7k of divisions and square roots, 31–82k of `powf`: 51–113k cycles, 0.30–0.67
ms. `powf` is most of it: the flow of the orifices raises pressure ratios to constant powers. Step
10 of `docs/HARDWARE-CHECKLIST.md` measures it on the board.

`--lockstep` makes the board's timer the only clock: the bench (run with `--lockstep`) takes a step
whenever the board's outputs of a step have arrived, and answers at once, so the board's next step
has its numbers. Then the delay is exactly one step, on the subsystem's inputs, and `expected.nsim`
has only those delays: the log follows it up to the resolution of the link (7 digits, or the CAN
scales). The bench stops with exit code 4 when the board sends nothing for 1 s. Any desktop program
with a serial or CAN receive block takes `--lockstep`.

Tested with both halves as desktop programs: free-running and in lock-step over two pseudo-terminals,
and in lock-step over CAN in UDP datagrams (the log within 3·10⁻⁷ and 2·10⁻⁵ of `expected.nsim`). The
board's half is compiled for the STM32 boards and the Pico, but no test bench has run against a real
board yet.

**Real time in the simulator.** Press **Real time** next to Simulate to pace a fixed-step model to the
clock (×0.1 to ×10, to `t_end` or until Stop). The scopes scroll like an oscilloscope, every change of a
number in the diagram is taken between two steps while it runs (a change of structure waits for the next
run), and the results bar shows overruns and the load of a step. The computer's other work can make a
step late now and then; the run then goes on from the present instead of hurrying to catch up.

From the language: `[t, y, names] = simulate("motor_speed.nsim")`, and in real time
`[t, y, names, info] = simulate("motor_speed.nsim", "RealTime", 1, "Duration", 5)`, where `info` holds the
steps, overruns, latest step and load.

**Live data.** Knobs, sliders, toggles and push buttons are set from the dashboard while a model runs in
real time; `live_in` and `live_out` blocks take and send values on a live connection of the computer,
named in the model (its address and passwords stay on the computer), and the CAN and serial blocks use
the same path. Without a connection they run as in a simulation. The connection `loopback` needs no
network: `examples/live_dashboard.nsim` runs a room's thermostat whose sensor reading goes through it,
e.g. `simulate("live_dashboard.nsim", "RealTime", 1, "Duration", 60)`. For programs around the
simulator: implement `numera_sim::live::LiveIo` and run `realtime::simulate_realtime_live`.

**Recording and replay.** `simulate(m, "RealTime", 1, "Record", "run.nrec")` records what the live points
gave the steps (and the parameter changes made while running); `simulate(m, "Replay", "run.nrec")` runs
the model on it as fast as possible, with no connection, and gives the same signals. The file is JSON
Lines, written as the run goes; it never holds addresses or passwords.

`nrecread("run.nrec")` gives a recording as data: a struct with `t` (one per step) and a field per
recorded input, held between its messages, for `simfit`, `iddata` or `compare`; `[d, info] = nrecread(...)`
also gives the model, `dt`, the steps and whether the recording is complete.

**A 2-D PDE as a block.** A `pde2d` block runs a PDE model built in `init` (`createpde`, geometry, mesh,
constant coefficients) reduced by `pdeReduce` to its lowest modes: inputs on edges (a value or a flux) and
faces (a source), outputs at points or the mean over edges and faces. It becomes a state-space block when
the model runs, so it linearizes and generates C. See `examples/heated_plate.nsim`.

**A 3-D model or a system in a `pde2d` block.** The block builds PDE's `Spec` itself and calls
`reduce_value`, so 3-D models work (points are [x, y, z]; `output_faces` then averages over
boundary faces and `output_cells` over cells) and so do systems (`input_equations`,
`output_equations`: one number for all, or one per input or output). The numbers are those of
`pdeReduce` + `ssdata` bit for bit. The kernel's `pde2d_picture` draws the mesh with the inputs
and outputs numbered, for the block's icon.

**Faster stiff solvers on large models.** Rosenbrock, Rodas4 and ROS2 take their Jacobian by finite
differences. They now perturb together the states whose blocks reach different blocks, and
evaluate only what a state reaches, so a model of many separate loops costs a few evaluations per
Jacobian instead of one per state. The entries are the same numbers, so the results are too. A
model with a physical network, or whose states are all in one block (a reduced PDE), is as before.

**Replaying a changed model.** `simulate("new.nsim", "Replay", "run.nrec", "Compare", true)` runs the
changed model on the recorded inputs and the recorded model next to it: `info.recorded` is that run
and `info.difference` the largest difference of each signal. The inputs must still fit: every live
input of the new model (by block name) must be in the recording. Parameter changes made during the
recorded run apply only to blocks you did not change yourself.

**Units on signals.** A block's `unit` (`"V"`, `"m/s"`, or a list per output port) is carried along the
connections and checked: units that do not fit stop the model with a message naming the connection, and
km into m asks for a gain of 1000 instead of converting. Models without units are not checked.

**Connections** for live data are stored on the computer (Connections for live data, in the command
palette): MQTT (`mqtt://`, or `mqtts://` with TLS) and HTTP (`http://`, `https://`) with a user name and
password or a token, and serial, UDP and CAN. A real-time run started from the editor shows first what
it will read and write, and reading and writing are allowed separately; a model from elsewhere connects to
nothing until trusted. Runs started from code (`simulate(..., "RealTime", 1)`) use the stored connections
and may read and write.

More examples: `digital_control.nsim` (a sampled PI controller in a subsystem, with
code generation), `bouncing_ball.nsim` (adaptive solver, an integrator reset by a
zero-crossing event), `cruise_control.nsim` (a 2-D engine map, rate limiter and a
muxed scope) and `thermostat.nsim` (a state-machine chart with a guard, timers and a
reset event, a script block, and parameters from the model's `init` code).

**Conditional subsystems and buses.** A subsystem with `"control"` runs only some of the time;
its control ports come after its inports (on the top edge in the editor):

```json
{ "id": "hold", "type": "subsystem", "control": "triggered", "trigger": "rising",
  "reset_outputs": false, "blocks": [ ... ], "connections": [ ... ] }
```

`control` is `enabled` (runs while the input is > 0; `reset_states` and `reset_outputs` choose
what happens when it is disabled, `initial_outputs` the values before it first runs), `triggered`
(`trigger`: `rising`, `falling`, `either`, or `function_call` for a chart's output event),
`enabled_triggered`, or `action`: driven by an output of an `if` block
(`"conditions": ["u1 > 0", "u1 < -1"]`, an else output unless `"else": false`) or a
`switch_case` block (`"cases": [1, [2, 3]]`, a default output). A `merge` block passes on the output
of whichever subsystem ran. `bus_creator` (`names`) bundles signals into one wire and
`bus_selector` (`"select": ["motion.speed", "temp"]`) picks elements out; scopes and logs name
each element. Examples: `enabled_subsystem.nsim`, `triggered_subsystem.nsim`,
`function_call.nsim`, `if_action.nsim`, `switch_case.nsim`, `buses.nsim`; all generate C.
Continuous states in a triggered subsystem integrate between triggers with the inputs held from
the last one; transport and variable delays work in enabled and triggered subsystems (a reset
clears their history). Charts, script blocks and derivative blocks run while their subsystem
runs (once per trigger in a triggered one) and keep their state otherwise. A chart with exact
triggers in an enabled or action subsystem also runs at its triggers while the subsystem runs
(input events located while it is off are dropped). FMU blocks step while their subsystem runs:
a co-simulation catches up over the time it was off (one step per trigger in a triggered one,
with the input taken at the trigger before), Model Exchange integrates and handles its events
only while it runs. Exact charts and Model Exchange FMUs are refused in triggered subsystems.

Typed buses: `"bus_types"` in the model defines them,

```json
"bus_types": { "Motion": [ { "name": "speed", "unit": "m/s" }, { "name": "pos", "width": 2 } ],
               "Status": [ { "name": "motion", "bus": "Motion" }, { "name": "mode", "type": "int8" } ] }
```

(`type`: double, single, boolean, int8 … uint32; integers are truncated and saturated, NaN gives 0).
A `bus_creator` with `"bus_type": "Status"` makes such a bus (inputs in the type's order, names and
widths checked), `"nonvirtual": true` makes it a struct in the generated C (`typedef struct
{ ... } Status;`): at the model's inports and outports, and inside, where every block that puts
out the bus (bus creator, unit delay, switch, merge, a conditional subsystem's outport, …) fills a
struct of its own once its outputs are final and bus selectors read it. The desktop program and library take such ports too (their
tables of numbers convert into and out of the structs). Inports and outports take `bus_type`
too: a top-level inport receives that bus, other ports check theirs. See `bus_types.nsim`.

**Parameters from the workspace.** Any parameter can be an expression, such as
`"k": "2*Kp"` or `"data": "D(:, [1 3])"`; it is evaluated in the workspace (the notebook's,
when run from the app) after the model's own `init` code, e.g. `"init": "Kp = 2;"`.

**User blocks.** `from_workspace` / `from_file` play a table or CSV file over time. A `script`
block runs Numera code (`"code": "y = k * u^2;"`, with `inputs`, `outputs`, `params`, and
`state` when it has a sample time `ts`). A `chart` block is a state machine:

```json
{ "id": "heater", "type": "chart", "inputs": ["temp"], "outputs": ["power"],
  "states": [ { "name": "Off", "entry": "power = 0;" }, { "name": "On", "entry": "power = 1;" } ],
  "transitions": [ { "from": "Off", "to": "On", "guard": "temp < 20" },
                   { "from": "On", "to": "Off", "guard": "temp > 22" },
                   { "from": "On", "to": "Off", "after": 600 } ] }
```

Transitions may also have an `event` (a signal edge on an extra input), `every: T` and an
`action`; states have `entry`, `during` and `exit` actions. States can have substates
(`"parent": "On"`), which are exclusive or `parallel`, with an `initial` substate and a
`history` junction (`shallow` or `deep`); actions `send(name)` local events to the chart's own
states or output events to other charts (read there with a `count` input event); `"exact": true`
runs the chart at the instant an event, guard or timer fires (the solver's zero-crossing
detection). See `examples/traffic_light.nsim`. Scalar script and chart code is
translated to C by `numera codegen`.

Charts can also have **junctions** (`"junctions": [{"name": "j1"}]`): a transition from a state
to `j1` and segments from `j1` to states, each with a guard and an action, make an if / elseif /
else, taken only when a whole path reaches a state. **Graphical functions**
(`"functions": [{"name": "sat", "inputs": ["x"], "outputs": ["y"], "junctions": […],
"transitions": […]}]`) are flows of junctions that actions and guards call as `y = sat(u)`; they
also read the chart's inputs, outputs and variables and the time `t` (without changing them),
and `"sizes": {"x": 3}` in a function makes its input or output `x` a vector. A transition
between parallel states leaves their parallel parent and enters it again (the other regions
start in their default states).
**Vector data**: `"sizes": {"u": 3}` makes input or output `u` a vector, and a variable or
parameter with a vector value is one; the code indexes them as `u(k)`.

A `truth_table` block decides by a grid: `conditions` (expressions of its `inputs` and
`params`), `actions` (code), and `decisions`, each with one `T`, `F` or `-` per condition and
the actions it runs, by number: `{ "values": ["T", "-", "F"], "actions": [1, 5] }`. The first
matching decision is taken; missing cases and decisions that are never taken are errors, overlaps
are noted. It becomes a one-state chart, so it simulates and generates C. See `truth_table.nsim`.

A `state_table` block is a state machine as a table: `states` (rows with `entry`, `during`,
`exit`) and `transitions` (`from`, a `guard` or `after`/`every`, an `event`, an `action`, `to`)
tried in the order listed, starting in the first state; `events` as a chart's (input events are
ports after the inputs, output events ports after the outputs, `send(name)` sends). Unknown
states and events, transitions after one without a condition or event, transitions on output
events and substates are errors. It becomes a flat chart. See `state_table.nsim`.

**Linearization.** Mark linearization points on signals (`"linearization": [{ "signal": "motor",
"type": "loop" }]`, or select a wire in the editor), then

```
>> op = findop("motor_speed.nsim");          % a steady state (or findop(model, t), trim(model, spec))
>> [L, info] = linearize("motor_speed.nsim", op);
>> margin(L), bode(L)
>> P = linearize("pendulum.nsim", "torque", "angle", op);   % or name the inputs and outputs
```

Each block is linearized exactly where its derivative is known (finite differences for script
blocks), `transport_delay` blocks stay exact delays, and discrete and continuous parts are brought
to one sample time. In the editor, **Linearize** shows the Bode diagram, margins and poles.

```
>> [Ls, info] = linearize(model, op, "params", struct("Kp", [1 2], "tau", [0.1 0.2]));  % 4 models
>> Lc = linearize(model, "charts");   % one per combination of active chart states
```

A sweep returns a cell array of systems and the grid in `info.values` (first parameter fastest);
`"charts"` simulates once and linearizes at the first moment each chart-state combination is
active, with the charts held in it. In the editor, the Linear tab's **Sweep** setting does
either (a grid of workspace variables, or the chart states) and shows one Bode diagram with a
curve per model and a table of their margins and stability; a click on a row highlights that
model's curves (or shows only them).

In the desktop app (or `numera web`), **Open…** a `.nsim` file or press **New model** to
edit it graphically: drag blocks from the palette, drag from an output port to an input port
to wire them, double-click a subsystem or a chart to open it, then **▶ Simulate** or **Generate C**.
Model files are JSON inside; older `.nmodel.json` files still open, and saving one offers `.nsim`.
Saving writes `"format_version": 1`; a file from a newer Numera is refused with a message rather
than read wrongly, and opening a model (or `numera sim`) warns about every key that Numera does not
know, such as a misspelled parameter.

A model file looks like this (`pos` is only used by the editor):

```json
{
  "name": "lag", "dt": 0.01, "t_end": 2, "solver": "dopri45", "rtol": 1e-6,
  "blocks": [
    { "id": "u", "type": "step", "time": 0.5 },
    { "id": "g", "type": "transfer_fn", "num": [1], "den": [0.2, 1] },
    { "id": "y", "type": "scope", "pos": [400, 80] }
  ],
  "connections": [["u", "g"], ["g", "y"]]
}
```

| Setting | Meaning |
|---|---|
| `solver` | `rk4` (default), `euler`, `dopri45` (alias `ode45`); for stiff systems `rosenbrock` (alias `ode23s`, order 2, loose tolerances) or `rodas4` (alias `rodas`, order 4, tight tolerances) |
| `dt` | Fixed step (and firmware sample time); for adaptive solvers the output interval. Also the default sample time `ts` of discrete blocks |
| `rtol`, `atol`, `max_step` | Error control of the adaptive solvers (defaults 1e-6, 1e-8, `t_end/50`, and with zero crossings to watch at most 1/8 of the period of every sine source, so that no crossing is stepped over). The stiff solvers also shorten their steps automatically when values between steps (output points, event times) would be less accurate than the tolerance |

Drag a segment of a wire or of a physical link to route it your way (**Automatic route** in its
properties undoes that; the route moves along when both blocks move), click a wire to give it a label, and double-click the background (or use **Text label** in
the palette) for free text such as titles and notes. They are kept as editor data, which the
simulator and the code generator ignore: a wire's optional third element
`{"points": [[x, y], …], "label": "…"}` and a diagram's `"notes": [{"text": "…", "pos": [x, y]}]`.

Subsystems are blocks of `"type": "subsystem"` with their own `blocks` and `connections`; their
`inport`/`outport` blocks are the subsystem's ports, in order. Connect to `"ctrl:2"` (input 2)
and from `"ctrl:2"` (output 2); the same holds for demux outputs.

**Block libraries.** Your own blocks live in libraries, each a section of the editor's palette. A
library block is a masked subsystem: a small model with inports and outports, an icon, and
parameters set on each instance. In the editor, select blocks (or a subsystem) and choose **Save as
library block…**; double-click an instance or press **Edit library block** to change the block, and
save it to update every model that uses it. A library is a folder of `.nblock` files (with an
optional `library.json`: name, description, author, version) or a single `.nlib` file, so sharing one
is copying it into a library folder: `blocks/` next to your model, the user library folder (default
`~/Numera/blocks`, set in Settings ▸ Block libraries), or another folder added there.

```json
{ "id": "plant", "type": "library_block", "library": "mechatronics", "block": "msd",
  "params": { "m": 2, "k": "k_spring" }, "copy": { "…": "the block definition" } }
```

An instance links to its library and keeps a copy of the block. When the library is found its
current version is used; when it is missing the model still opens, simulates and generates C from the
copy, with a warning. Parameters are expressions in the model's workspace; inside the block only its
own parameters and the values its `init` code defines are visible, which keeps libraries
self-contained. See `examples/library_demo.nsim` and its library in `examples/blocks/mechatronics`
(a mass-spring-damper and a PI controller with anti-windup); the file format is described in
`crates/numera-sim/src/library.rs`.

- **Parameter types and ranges.** A mask parameter can have a `type` (`number`, `integer`,
  `boolean` or `choice` with `options`), a `min`, a `max` and a `unit`. The instance's dialog shows
  on/off and choices as lists and the range under each field, and a value out of range (also one
  computed from workspace variables) stops the simulation with a message naming the block and the
  parameter. Set them in the block file's properties, under its parameters.
- **Versions and change notes.** **New version…** in a block file's properties raises its
  `version` and asks what changed. Each instance records the version it was made with; opening a
  model whose instances are older lists the notes since then, and the instance's properties show
  them until you press **Mark as reviewed**.
- **Locked libraries.** `"locked": true` in `library.json` (or in a `.nlib`) makes a library
  read-only: its blocks are used and opened, but saving into it is refused. Use it for a team's
  shared library; the palette marks it with 🔒.
- **Breaking a link.** **Break link** gives one instance its own copy of the block
  (`"linked": false` in the file): double-click it to open and change that copy in the model, and
  library changes no longer reach it. **Restore link** takes the library's block again.
- Opening a model also names keys Numera does not know in library blocks (and parameters the block
  does not have) and in physical components.

Signals can be vectors: a constant `"value": [1, 2, 3]`, an integrator with a vector `x0`, a
mux, or a state space block with several inputs or outputs. Element-wise blocks (gain, sum,
saturation, lookup, …) work on every element and broadcast scalars; `"k": [1, 2, 3]` is an
element-wise gain. Sum and MinMax with one input reduce a vector to a scalar.

| Block | Parameters |
|---|---|
| `pulse` | `amplitude`, `period`, `duty` (0..1), `delay` |
| `lookup1d` | `breakpoints`, `table`, `interp` (`linear`, `nearest`, `previous`), `extrap` (`clip`, `linear`) |
| `lookup2d` | `row_breakpoints` (input 1), `col_breakpoints` (input 2), `table` (rows), `interp`, `extrap` |
| `dead_zone` | `start`, `end` |
| `rate_limiter` | `rising`, `falling` (per second), optional `x0`, `ts` (discrete, default `dt`) |
| `backlash` | `width`, `x0` |
| `quantizer` | `interval` |
| `min_max` | `function` (`min`, `max`), `inputs` |
| `relational` | `op` (`<`, `<=`, `>`, `>=`, `==`, `!=`) |
| `logic` | `op` (`and`, `or`, `xor`, `not`, `nand`, `nor`), `inputs` |
| `mux` / `demux` | `inputs` / `outputs` |
| `multiport_switch` | `inputs` (data inputs); input 1 picks one: 1, 2, … (rounded, held to the range) |
| `display` | `digits`; shows the latest value on the block (editor only, like a scope) |
| `led` | `style` (`onoff` with `threshold`, or `levels`: a colour per whole value), `colors` |

Every block may also have `rotation` (90, 180 or 270: the ports turn, editor only); Sum, Gain and Product `shape` (`circle`, and for Gain `triangle`).

### Use from Claude or other agents (MCP)

Add to your MCP client configuration (Claude Desktop, Claude Code, …):

```json
{ "mcpServers": { "numera": { "command": "/path/to/numera", "args": ["mcp"] } } }
```

Each `eval` stops after 60 seconds (or its own `timeout`, at most an hour) with an error;
the variables assigned before the stop are kept. `simulate` and `codegen` have the same time
limit; output longer than 200,000 characters is cut with a note, and `get_variable` refuses a
value that large and suggests getting a part of it. A bug in one call answers with an error and
the session goes on. At the `numera` prompt, `Ctrl+C` stops the
running line without leaving the session (if a long built-in does not notice, a second `Ctrl+C` quits).

### 3-D Delaunay: what the tetrahedral mesher needs

The tetrahedral mesher (`pde/mesh3.rs`) uses `numera_core::delaunay3`, which numerics owns; its
own copy, `pde/delaunay3.rs`, was removed in round 10 (see the proposal below). What the mesher
needs from it, so changes to it keep these:

- **Exact predicates.** `orient` and `insphere` must have the right sign on every input. The
  mesher's points are degenerate by construction: lattices of exactly coplanar points on
  each planar STL facet, cocircular quad corners on tori and cylinders, a near-cospherical
  BCC lattice inside. With floating-point predicates, both codes failed on an STL torus
  (64×24 quads, read back in single precision): the triangulation folded (total volume 5.27
  and 7.71 against a hull of 3.57), and `crate::delaunay3` also panicked (`delaunay3.rs:175`,
  a missing neighbour in the walk: the torus at Hmax 0.15 and an icosphere(3) at Hmax 0.06).
  With exact predicates both meshed (`mesh3::tests::a_torus_from_stl` keeps this case).
- **No panics and no broken adjacency.** When a cavity cannot be filled consistently, undo
  it and retry the point later, or return an error.
- **The hull filled exactly once, with no holes.** Tets must be positively oriented. Flat
  tets of coplanar points may be peeled off the hull, but flat ones inside must stay.
  The mesher keeps tets by the sign of the distance at their centroid, so a hole inside
  looks like a boundary.
- **Repeated points reported as an error**, not merged silently.
- **Speed for whole re-triangulations.** The mesher re-tetrahedralizes everything after
  each refinement and sliver round: 10⁴–10⁵ points, 10–20 times per `generateMesh`. Both
  codes take about 0.2 s for 20 000 points. Incremental insertion and removal on an
  existing triangulation would make that cheaper.
- **Not needed:** constrained Delaunay or boundary recovery inside the kernel. The mesher
  recovers the surface itself: boundary triangles must join surface samples and lie on the
  surface, and the volume must equal the surface's. If not, it samples the surface more
  densely. Quality (radius–edge refinement, sliver repair) is also the mesher's job.

Mesh quality of the mesher (min of 12V/(√2·Lmax³), 1 = regular): about 0.05 or better for
boxes, the L-prism, an icosphere and an STL torus at Hmax down to h/8 of their size. The
exception is an STL whose triangles are much smaller than Hmax: the layer between the fine
surface and the coarse interior is poorly shaped (0.024 for an icosphere(4) at Hmax 0.4),
because the mesh is not graded. There, Hmax near the STL's edge length works best.

## Workspace

```
crates/numera-core   language: lexer, parser, interpreter, matrices, builtins, SVG plots
crates/numera-sim    block-diagram models, solvers (fixed-step, adaptive, stiff, events), C code generator
crates/numera-data   Parquet, Arrow IPC, Excel (.xlsx), MAT and HDF5 files for tables and save/load; imread/imwrite/imfinfo, readgeojson, GeoTIFF, chunked reading (lazy.rs)
crates/numera-mcp    MCP server
crates/numera-kernel JSON command API shared by the desktop app and browser mode
crates/numera-cli    the `numera` binary (REPL, scripts, notebooks, sim, codegen, web, mcp)
crates/numera-app    the desktop app (Tauri)
ui/                  the app's interface (plain HTML/CSS/JS, no build step)
examples/            intro.nm, paper.nmd, motor_speed / digital_control / bouncing_ball / cruise_control / thermostat .nsim
```

```bash
cargo test        # includes compiling the generated C and comparing it to the simulator
```

### Proposal: one 3-D Delaunay module

There are two 3-D Delaunay codes: `numera_core::delaunay3` (for `delaunay(x, y, z)`,
`delaunayn` and the 3-D `delaunayTriangulation`) and `numera_core::pde::delaunay3` (for the
tetrahedral mesher in `pde/mesh3.rs`). Both use Bowyer–Watson with ghost tetrahedra on the
hull. The proposal is to keep `numera_core::delaunay3` and remove `pde/delaunay3.rs`:

- Its predicates are exact: a float test with an error bound, and exact arithmetic when the
  test is unsure. Each cavity also starts at the tetrahedron that holds the new point. So
  grids, thin slabs and points on a few planes give a valid result. The float version gives
  overlapping tetrahedra on a 20×20×20 `linspace` grid (volume 3.70009 instead of 3.7) and on
  a 1000 × 1000 × 0.001 slab.
- It is faster on grids (25³ points: 0.4 s against 6 s in a release build). On random points
  the two are about as fast (10⁵ points in about 1.5 s).
- It returns more: the neighbours across each face (`nb`), the outward hull faces (`hull`),
  `locate` and `bary` for point location, and `circumcenter`.
- It does not fail on repeated points: it leaves them out and lists them in `skipped`. To
  keep the mesher's current behaviour, it can error when `skipped` is not empty.

The change in `pde/mesh3.rs` is small: `tetrahedralize(pts)?` becomes
`crate::delaunay3::tetrahedralize(pts).map_err(Error::msg)?.t`, with the `skipped` check, and
`circumcenter` comes from `crate::delaunay3`. With that change made locally, the 13 tests
in `tests/fem3d.rs` pass. The PDE session should make the change, since it owns `pde/`.
Done in round 10: `inside_tets` calls `crate::delaunay3::tetrahedralize` and treats a non-empty
`skipped` as an internal error; the quality survey gives the same meshes as before.

Checked again for 0.7.0 with the swap made locally: the 17 `pde::` unit tests and the 15 tests in
`tests/fem3d.rs` pass, and the torus at Hmax 0.3 and `icosphere(3)` at Hmax 0.06 (which made
the round 8 version panic) mesh to the surface volume.

## License

Licensed under the Apache License, Version 2.0 ([LICENSE](LICENSE)).

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion
in this project, as defined in the Apache-2.0 license, shall be licensed as above, without
any additional terms or conditions.

Code generated by Numera (for example C firmware from `numera codegen`) belongs to you and is
not covered by this license.
