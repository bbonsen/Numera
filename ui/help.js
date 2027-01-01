// Numera help window: guides plus a searchable function reference.
//
// Open with F1, the toolbar's help button, the app's Help menu, or `doc` / `doc name` in the console.
// The function reference comes from the kernel (`functions` command: name + help text), so
// every built-in is listed; the groups below only decide where each one is shown. A function
// that is in no group appears under "Other", so new built-ins are never missing.
(function () {
  "use strict";

  const GROUPS = [
    ["Workspace & output", "help disp printf fprintf sprintf num2str str2num mat2str class exist who whos clear clc tic toc error rethrow lasterr feval run cd pwd mkdir rmdir isfolder isfile filesep pathsep dir ls copyfile movefile delete type tempname what fileattrib addpath rmpath path which MException throw throwAsCaller getReport lastwarn builtin nthargout getenv setenv ispc isunix ismac computer version onCleanup addCause"],
    ["Constants", "pi e eps Inf inf NaN nan true false"],
    ["Strings", "strcmp strcat upper lower matches string strings isstring contains startsWith endsWith replace split join strjoin strlength strrep strsplit strtrim str2double char ischar cellstr compose textscan extractBefore extractAfter extractBetween eraseBetween replaceBetween insertBefore insertAfter splitlines newline isStringScalar convertStringsToChars convertCharsToStrings count reverse validatestring missing erase deblank strjust isstrprop regexptranslate isvarname matlab.lang.makeValidName matlab.lang.makeUniqueStrings dec2base base2dec readlines writelines"],
    ["Sets", "unique ismember union intersect setdiff setxor"],
    ["Regular expressions & padding", "regexp regexpi regexprep pad strip extract pattern digitsPattern lettersPattern alphanumericsPattern whitespacePattern wildcardPattern characterListPattern optionalPattern asManyOfPattern asFewOfPattern textBoundary lineBoundary letterBoundary lookAheadBoundary lookBehindBoundary regexpPattern caseInsensitivePattern caseSensitivePattern"],
    ["Creating & shaping arrays", "zeros ones eye rand randn rng linspace meshgrid ndgrid repmat diag reshape horzcat transpose size length numel isempty find sort colon"],
    ["Structs & cells", "struct fieldnames isfield rmfield getfield setfield isstruct struct2cell cell iscell iscellstr cellfun arrayfun num2cell cell2mat deal celldisp orderfields"],
    ["Workspaces & evaluation", "global persistent eval evalc evalin assignin inputname mfilename narginchk nargoutchk nargin nargout"],
    ["Maps & argument parsing", "containers.Map keys values isKey remove inputParser addRequired addOptional addParameter addParamValue parse dictionary configureDictionary numEntries isConfigured types entries insert lookup"],
    ["Type checks & validators", "isnumeric islogical isfloat isinteger isscalar isvector isrow iscolumn ismatrix isobject isa mustBeNumeric mustBeNumericOrLogical mustBePositive mustBeNonnegative mustBeInteger mustBeFinite mustBeNonempty mustBeText mustBeTextScalar mustBeNonzeroLengthText mustBeFile mustBeFolder mustBeMember validateattributes typecast"],
    ["Complex numbers", "i j complex real imag conj angle isreal iscomplex"],
    ["Elementary math", "abs sign sqrt exp log log10 log2 sin cos tan asin acos atan atan2 sinh cosh tanh hypot floor ceil round fix mod rem deg2rad rad2deg cart2pol pol2cart cart2sph sph2cart isnan xor isequal bsxfun isequaln"],
    ["Statistics & reductions", "sum prod cumsum mean median std var min max all any histcounts"],
    ["Statistics & regression", "mode prctile quantile iqr skewness kurtosis zscore cov corrcoef cummax cummin movmean movmedian movsum movmax movmin movstd movvar randi randperm regress fitlm"],
    ["Grouped data & tests", "accumarray histc histcounts2 grpstats ttest ttest2 anova1 anovan ranksum signrank kruskalwallis multcompare"],
    ["Peaks, smoothing & outliers", "findpeaks smoothdata isoutlier filloutliers ecdf"],
    ["Clusters & components", "kmeans pca mvnpdf"],
    ["Scattered data", "delaunay delaunayn delaunayTriangulation pointLocation nearestNeighbor convexHull edges neighbors vertexAttachments circumcenter isInterior griddata scatteredInterpolant dsearchn convhull polyarea inpolygon"],
    ["Spread, scaling & missing data", "range bounds mad rescale normalize vecnorm maxk mink issorted perms ismissing rmmissing fillmissing islocalmax islocalmin detrend discretize pdist pdist2 squareform pagemtimes pagetranspose cbrt sinc polyvalm"],
    ["Random samples", "normrnd unifrnd exprnd binornd poissrnd gamrnd betarnd chi2rnd trnd lognrnd randsample"],
    ["Special functions", "gamma gammaln gammainc beta betaln betainc psi erfinv erfcinv factorial nchoosek besselj bessely besseli besselk"],
    ["Probability distributions", "fitdist makedist pdf cdf icdf random paramci negloglik truncate ksdensity mle normfit lognfit expfit gamfit wblfit betafit poissfit raylfit binofit normpdf normcdf norminv tpdf tcdf tinv chi2pdf chi2cdf chi2inv fpdf fcdf finv exppdf expcdf expinv unifpdf unifcdf poisspdf poisscdf binopdf binocdf"],
    ["Linear algebra", "inv det rank trace norm cond eig svd lu qr chol ldl pinv expm logm sqrtm funm schur hess qz ordqz balance ordschur rcond null orth rref subspace givens triu tril kron blkdiag sylvester linsolve lsqminnorm lsqnonneg dot cross"],
    ["Special matrices", "toeplitz hankel vander compan hilb magic pascal circshift"],
    ["Polynomials & fitting", "poly roots polyval polyfit polyder polyint conv deconv residue"],
    ["Interpolation", "interp1 interp2 interp3 interpn spline pchip makima ppval mkpp unmkpp griddedInterpolant"],
    ["Integrals & ODEs", "gradient del2 trapz cumtrapz integral quadgk integral2 integral3 quad quadl dblquad triplequad ode45 ode23 ode113 ode23s ode15s ode15i decic odeset odeget deval"],
    ["Sparse matrices", "sparse full issparse nnz nzmax nonzeros spones spfun speye spalloc spdiags sprand sprandn sprandsym numgrid delsq gallery ichol ilu"],
    ["Iterative solvers & eigs", "pcg gmres bicgstab minres lsqr eigs svds"],
    ["PDEs", "pdepe pdeval createpde decsg geometryFromEdges generateMesh applyBoundaryCondition specifyCoefficients setInitialConditions solvepde solvepdeeig adaptmesh multicuboid multicylinder multisphere importGeometry interpolateSolution evaluateGradient findNodes pdegplot pdemesh pdeplot pdeplot3D initmesh refinemesh assema"],
    ["Signal processing", "fft ifft fft2 ifft2 fftshift ifftshift nextpow2 hilbert interpft unwrap medfilt1 sgolay sgolayfilt rms peak2peak peak2rms mag2db db2mag pow2db db2pow filter filtfilt deconv xcorr resample butter cheby1 cheby2 ellip bilinear fir1 freqz freqs hann hamming blackman kaiser rectwin periodogram pwelch spectrogram"],
    ["Optimization & root finding", "fzero fminbnd fminsearch fminunc fsolve lsqnonlin lsqcurvefit linprog quadprog fmincon intlinprog fminimax fgoalattain optimset optimget optimoptions"],
    ["Plotting", "plot scatter bar stairs area errorbar stem pie histogram boxplot violin contour contourf imagesc heatmap surf mesh sphere cylinder ellipsoid plot3 scatter3 quiver quiver3 contour3 triplot trisurf trimesh triangulation tetramesh polarplot fill patch colormap colorbar clim caxis viridis plasma inferno magma cividis gray hot cool jet theme semilogx semilogy loglog figure clf close subplot hold title subtitle sgtitle xlabel ylabel zlabel legend text gtext ginput drawnow xline yline xregion yregion annotation grid axis xlim ylim zlim xticks yticks xticklabels yticklabels yyaxis plotyy view set get gca gcf saveas print exportgraphics"],
    ["Images", "imread imwrite imfinfo imshow image colorbar imresize imrotate rgb2gray im2double conv2 imfilter fspecial imhist"],
    ["Maps", "geoplot geoscatter geodensityplot geoshow mapshow geobasemap geolimits addCustomBasemap removeCustomBasemap readgeojson readgeoraster geotiffread georasterinfo geotiffwrite georefcells georefpostings maprefcells maprefpostings"],
    ["Typeset math", "latex show typeset"],
    ["Files", "fopen fclose fgetl fgets feof frewind ftell fseek fprintf textscan fullfile fileparts jsondecode jsonencode fread fwrite fscanf"],
    ["Tables", "table readtable writetable array2table table2array head tail height width colnames summary sortrows groupsummary varfun rowfun innerjoin join outerjoin removevars renamevars addvars movevars stack unstack categorical categories countcats iscategorical isundefined isordinal iscategory addcats removecats renamecats mergecats reordercats convertvars timetable table2timetable timetable2table readtimetable istimetable istable istabular isregular timerange lag retime synchronize parquetread parquetwrite featherread featherwrite parquetinfo scantable lazytable where select gather explain save load"],
    ["Dates & durations", "datetime duration NaT milliseconds seconds minutes hours days years year month day hour minute second weekday datestr dateshift tzoffset timezones posixtime datenum exceltime isdatetime isduration isnat calyears calquarters calmonths calweeks caldays calendarDuration iscalendarduration between caldiff now date clock etime time"],
    ["Symbolic math", "sym syms str2sym simplify expand factor collect coeffs subs numden rewrite combine diff int taylor limit solve dsolve jacobian hessian gbasis gradient divergence curl laplacian laplace ilaplace ztrans iztrans partfrac symsum harmonic pdsolve assume assumeAlso assumptions heaviside dirac kroneckerDelta erf erfc sinint cosint besselj bessely besseli besselk isAlways vpa digits double matlabFunction sym2poly poly2sym symvar"],
    ["Control systems", "tf zpk ss tfdata zpkdata ssdata series parallel feedback minreal cancel pole zero dcgain evalfr freqresp isstable c2d c2dOptions d2c step impulse lsim stepinfo bode nyquist margin rlocus lqr dlqr care dare lyap place acker ctrb obsv tzero sigma nichols pzmap lqe kalman pid pidstd piddata pidstddata pidtune pade allmargin loopsens hsvd balred iddata arx oe armax bj ar tfest compare predict resid recursiveARX recursiveLS rarx reset nlarx idSigmoidNetwork idLinear hinfnorm hankelsv icare idare lft hinfsyn h2syn mixsyn ncfsyn ureal ultidyn uss usample usubs robstab robgain wcgain mussv lqrfinite dlqrfinite wgn awgn colorednoise mvnrnd frd frdata logspace diskmargin wcdiskmargin musyn"],
    ["Simulation", "simulate findop trim linearize frestimate simfit nrecread"],
  ].map(([name, list]) => ({ name, names: list.split(/\s+/) }));

  const isMac = navigator.platform.toUpperCase().includes("MAC");
  // the web version is read on every system, so scripts/help-site.mjs asks for both names
  const MOD = window.NUMERA_HELP_MOD || (isMac ? "⌘" : "Ctrl");

  // The tutorial: worked examples from start to finish, one part per file in ui/help/tutorial/
  // (each pushes { order, id, title, html } to window.NUMERA_TUTORIAL; parts with no html are left out).
  // The Tutorial guide lists the parts; each part is a page of its own, "tut:<id>".
  const TUTORIAL = (window.NUMERA_TUTORIAL || []).filter((p) => p && p.html && p.html.trim()).sort((a, b) => a.order - b.order);
  // the first sentence of a part, for the list
  const firstSentence = (html) => {
    const text = (html.match(/<p>([\s\S]*?)<\/p>/)?.[1] || "").replace(/<[^>]+>/g, "").replace(/\s+/g, " ").trim();
    return text.match(/^.*?[.!?](?=\s|$)/)?.[0] || text;
  };
  function tutorialHtml() {
    if (!TUTORIAL.length) return `<p>The tutorial is being written.</p>`;
    return `<p>Worked examples, each one complete: type or run the code as you read. Each part stands on its own.</p><dl class="tut-index">` +
      TUTORIAL.map((p) => `<dt><a href="#" data-goto="tut:${p.id}">${p.title}</a></dt><dd>${firstSentence(p.html)}</dd>`).join("") + `</dl>`;
  }

  // Guides: short, task-oriented pages. Code in <pre class="ex"> gets a "Run in console" button.
  const GUIDES = [
    {
      id: "start",
      title: "Getting started",
      html: `
<p>Numera is a math environment: a language close to MATLAB/Octave, notebooks that mix text,
math and code, plots, symbolic math, control design and a block-diagram simulator.</p>
<h3>The window</h3>
<ul>
  <li><b>Notebook</b> (middle): code cells and text cells. Run a cell with <kbd>Shift</kbd>+<kbd>Enter</kbd>.</li>
  <li><b>Console</b> (bottom): type a command and press <kbd>Enter</kbd>. All cells and the console share one workspace.</li>
  <li><b>Variables</b> (left): everything in the workspace; click a row to print it.</li>
  <li><b>Files</b> (left): the current folder. Relative paths in your code start here.</li>
  <li><b>Toolbar</b> (top): <b>Notebook</b>, <b>Script</b> and <b>Model</b> start a new notebook, script or block model
  (<code>.nsim</code>); <b>Save</b> saves the document in use. The rest of the bar belongs to the side in use: <b>Run all</b>,
  <b>Stop</b> and <b>Restart</b> for a notebook or script, <b>Simulate</b> and the other diagram buttons for a block diagram.
  Side by side, the side you clicked last counts. Buttons that do not fit in the window are under <b>More</b>.</li>
</ul>
<figure class="help-shot"><img src="help/app-notebook.png" alt="The Numera window" loading="lazy"><figcaption>The window with a notebook open: variables on the left, a code cell with its plot in the middle, the console at the bottom.</figcaption></figure>
<p>Plots open in their own windows; running a cell again updates its window. To show plots inline, in the
notebook or console, change <b>Settings</b> &rsaquo; Show plots.</p>
<p>The notebook and the console can each be hidden: use the <b>View</b> menu of the desktop app, or <b>Settings</b> &rsaquo; Window.</p>
<h3>Try it</h3>
<pre class="ex" data-fig="start-plot">x = linspace(0, 2*pi, 200);
plot(x, sin(x), "title", "A first plot")</pre>
<pre class="ex">A = [4 1; 2 3];
eig(A)</pre>
<h3>Finding a function</h3>
<p>Search above, browse the <a href="#" data-goto="fn:">function reference</a>, or type
<code>doc name</code> in the console. <code>help("name")</code> prints the same text in the console.</p>
<h3>Opening files</h3>
<p>The desktop app opens notebooks (<code>.nmd</code>), scripts (<code>.nm</code>), block diagrams (<code>.nsim</code>)
and library blocks (<code>.nblock</code>) when you double-click them, and offers itself in <b>Open With</b> for
Modelica models (<code>.mo</code>, not on Windows, where <code>.mo</code> is also a translation file) and FMUs
(<code>.fmu</code>). Either opens as a new, unsaved block diagram, also from the Files tab and <b>Open</b>: a Modelica
model as its blocks, an FMU as an FMU block with a constant at each input and a scope at each output, ready to
simulate (the block's properties show what the FMU is). Nothing is written until you save it. The documents,
block diagrams and windows that were open come back when Numera starts again. The <b>Window</b> menu lists the open
notebooks, scripts, block diagrams and plot windows: choose one to bring it to the front.</p>
<h3>Updates</h3>
<p>The desktop app looks for a new version a few seconds after it starts (turn that off in <b>Settings</b> &rsaquo;
Updates) and when you choose <b>Help</b> &rsaquo; Check for Updates…. It shows what is new; <b>Install and Restart</b>
downloads the update, checks its signature, asks to save your work and restarts. If code or a simulation is running, it
asks first; a real-time run then stops as with its Stop button, so live outputs, CAN and serial send their safe values
before Numera restarts. An update whose signature does not
match is not installed: Numera says why and stays as it was. After an update, Numera shows the
release notes of every version since the one you had; <b>Help</b> &rsaquo; What’s New in Numera shows them again.</p>
<p>On Linux, the AppImage updates itself. A copy installed from the <code>.deb</code> or <code>.rpm</code> package
needs an administrator's password to update (the system asks for it); if no password prompt appears, download the
new package and install it with your package manager. On Windows, the setup program and the MSI both update
themselves; Windows may ask you to allow the MSI's installer. If a release has no automatic update for the kind of
installer you used, Numera says so and points to the download page. A copy built from source, or installed some
other way, cannot update itself, and neither can 0.9.0 and earlier: install the next version by hand once.
<b>Settings</b> &rsaquo; Updates says which kind you have. The command-line tool updates with
<code>numera update</code>.</p>`,
    },
    {
      id: "tutorial",
      title: "Tutorial",
      // its parts are in ui/help/tutorial/*.js, one file per part, shown in `order`
      html: tutorialHtml(),
    },
    {
      id: "language",
      title: "Language basics",
      html: `
<h3>Values and matrices</h3>
<pre class="ex">a = 3                 % a number; % or # starts a comment
v = [1 2 3]           % row vector
w = [1; 2; 3]         % column vector
A = [1 2; 3 4]        % matrix: ; separates rows
r = 0:0.5:2           % range start:step:stop
s = "text"            % strings: "..." or '...'</pre>
<p>End a statement with <code>;</code> to hide its result. Results without a name go to <code>ans</code>.</p>
<h3>Indexing</h3>
<pre class="ex">A = [1 2 3; 4 5 6];
A(2, 3)               % row 2, column 3 (indices start at 1)
A(:, 1)               % whole first column
A(end, :)             % last row
v = 10:10:50;
v(v > 25)             % logical mask</pre>
<h3>Operators</h3>
<p><code>+ - * / ^</code> are matrix operations; <code>.* ./ .^</code> work element by element.
<code>A'</code> transposes, <code>A \\ b</code> solves <i>Ax = b</i>.
Comparisons <code>== != ~= &lt; &lt;= &gt; &gt;=</code>; logic <code>&amp;&amp; || ! ~</code>.
<code>+</code> joins strings.
As in Octave, <code>x += 2</code> means <code>x = x + 2</code> (also <code>-= *= /= ^=</code>, and on
<code>v(i)</code> or <code>s.f</code>), and the statements <code>k++</code> and <code>k--</code> add or subtract 1.
Integer classes (<code>int8</code> … <code>uint64</code>) round and saturate; <code>int64</code> and <code>uint64</code>
are exact over their whole range, e.g. <code>intmax("int64") - 1</code>.</p>
<h3>Control flow</h3>
<pre class="ex">for k = 1:3
  if mod(k, 2) == 0
    printf("%d is even\\n", k)
  else
    printf("%d is odd\\n", k)
  end
end</pre>
<p>Also <code>while … end</code>, <code>elseif</code>, <code>break</code>, <code>continue</code> and <code>return</code>.</p>
<h3>Functions</h3>
<pre class="ex">f = @(x) x.^2 + 1;    % anonymous function
f(3)
g = @sin;             % handle to a built-in
g(pi/2)</pre>
<p>Scripts and notebooks can define named functions. A file <code>square.nm</code> (or
<code>.m</code>) in the current folder, or in a folder added with <code>addpath</code>, defines the
function <code>square</code>; other functions in that file stay private to it. Save it in your
library folder to call it from anywhere: see <a href="#" data-goto="guide:path">Your functions and packages</a>.</p>
<pre>function y = square(x)
  y = x^2;
end
function s = total(varargin)   % any number of arguments, as a cell
  s = sum([varargin{:}]);
end</pre>
<h3>switch and try</h3>
<pre class="ex">unit = "cm";
switch unit
  case {"mm", "cm"}
    disp("metric")
  otherwise
    disp("other")
end
try
  [1 2] * [3 4]
catch err
  disp(err.message)
end</pre>
<h3>Structs and cell arrays</h3>
<pre class="ex">p.name = "pump";      % struct with fields
p.flow.max = 12;
fieldnames(p)
c = {1, "two", [3 4]};  % cell array: any values
c{3}(2)
cellfun(@numel, c)</pre>
<h3>More control flow</h3>
<pre class="ex">k = 0;
do                       % runs at least once
  k = k + 1;
until k >= 3
unwind_protect           % the cleanup always runs
  error('oops');
unwind_protect_cleanup
  disp('cleaned up');
end_unwind_protect</pre>
<h3>Persistent and global variables</h3>
<pre class="ex">function c = counter()
  persistent n           % keeps its value between calls
  if isempty(n), n = 0; end
  n = n + 1;
  c = n;
end
counter(); counter()</pre>
<h3>Character matrices</h3>
<pre class="ex">names = char('pump', 'fan')   % rows padded to one width
size(names)
cellstr(names)</pre>
<h3>Maps</h3>
<pre class="ex">m = containers.Map();   % text keys, any values
m('pump') = 12;
m('fan') = 3;
keys(m)                 % sorted: {'fan', 'pump'}
isKey(m, 'valve')</pre>
<h3>Classes</h3>
<p>A file <code>Point.m</code> that starts with <code>classdef</code> defines the class
<code>Point</code> (code you run can define one too). Objects of a value class are copied like
numbers; a class that starts <code>classdef Name &lt; handle</code> gives shared objects, so a
method can change them. Methods are called as <code>p.norm()</code> or <code>norm(p)</code>;
methods named <code>plus</code>, <code>minus</code>, <code>mtimes</code>, <code>eq</code>, … define
the operators, and a <code>disp</code> method how the object is shown. Also supported:
<code>methods (Static)</code> (<code>Point.origin()</code>), <code>properties (Constant)</code>,
<code>(Dependent)</code> with <code>get.x</code>/<code>set.x</code> methods, validation
(<code>x (1,1) double {mustBePositive}</code>), <code>SetAccess</code>/<code>GetAccess</code>/<code>Access</code>
(<code>private</code>, <code>protected</code>, <code>immutable</code>), inheritance
(<code>classdef Point3 &lt; Point</code>, with <code>obj = obj@Point(x, y)</code> in the constructor and
<code>norm@Point(obj)</code> in a method), arrays of objects (<code>p(3) = Point(1, 2)</code>,
<code>[p.x]</code>), a class folder <code>@Point</code> with methods in their own files, and
<code>enumeration</code> blocks (<code>Color.Red</code>). A handle class can declare <code>events</code>:
<code>lh = addlistener(obj, 'Changed', @(src, evt) disp(evt.EventName))</code> calls the function each
time a method runs <code>notify(obj, 'Changed')</code>. A class may have several superclasses
(<code>classdef Box &lt; Named &amp; Sized</code>). <code>save</code> keeps objects in MAT files and
<code>load</code> gives them back (MATLAB reads them as structs); a class's <code>saveobj</code> and
static <code>loadobj</code> methods are called on the way. A <code>properties (SetObservable)</code> property fires
<code>PreSet</code> and <code>PostSet</code>: <code>addlistener(obj, 'level', 'PostSet', @(src, evt) …)</code>.
<code>delete(obj)</code> runs the class's <code>delete</code> method and ends the object (<code>isvalid(obj)</code> is then false).
Also: <code>copy(obj)</code> for <code>matlab.mixin.Copyable</code>, <code>properties (Hidden)</code>,
<code>classdef (Abstract)</code> and <code>methods (Abstract)</code>, <code>classdef (Sealed)</code> and <code>methods (Sealed)</code>,
<code>addprop</code> for <code>dynamicprops</code>, <code>metaclass(obj)</code> or <code>?Name</code>, <code>findprop(obj, 'name')</code>,
and <code>findobj(objs, 'level', 3)</code> to pick objects from an array. <code>addlistener</code> also takes an array of
objects or a list of properties (<code>{'a', 'b'}</code>) and gives one listener for all of them.</p>
<pre>classdef Point
  properties
    x = 0
    y = 0
  end
  methods
    function obj = Point(x, y)
      if nargin > 0, obj.x = x; obj.y = y; end
    end
    function d = norm(obj)
      d = hypot(obj.x, obj.y);
    end
    function r = plus(a, b)
      r = Point(a.x + b.x, a.y + b.y);
    end
  end
end</pre>
<h3>Name-value arguments</h3>
<pre class="ex">function r = area_of(w, varargin)
  p = inputParser;
  addRequired(p, 'w', @(x) isnumeric(x) && x > 0);
  addParameter(p, 'Units', 'm', @ischar);
  parse(p, w, varargin{:});
  r = p.Results;
end
area_of(2, 'units', 'cm')</pre>
<h3>Complex numbers</h3>
<pre class="ex">z = 3 + 4i;
[abs(z), angle(z)]
roots([1 2 5])</pre>
<h3>Units</h3>
<p>Numbers can carry a physical unit. <code>unit("km/h")</code> is one km/h; multiply to make a quantity:</p>
<pre class="ex">v = 90 * unit("km/h")
t = 20 * unit("min");
d = v * t                        % 30 km: minutes become hours
convert(d, "mi")                 % 18.64 mi
F = 2 * unit("kN"); x = 15 * unit("cm");
W = convert(F * x, "J")          % 300 J
R = 4.7 * unit("kΩ");
I = convert(12 * unit("V") / R, "mA")
sin(30 * unit("deg"))            % angles go in as radians</pre>
<ul>
  <li><code>+</code>, <code>-</code> and comparisons need the same kind of quantity (adding a length to a time is an error); the
  right side is converted to the unit of the left one. <code>*</code>, <code>/</code> and <code>^</code> combine the units; when they cancel
  the result is a plain number.</li>
  <li><code>convert(x, "m/s")</code> changes the unit, <code>convert(x, "SI")</code> gives SI base units, <code>double(x)</code> the number
  in its unit and <code>unitof(x)</code> the unit as text.</li>
  <li>Units: SI units with prefixes (<code>mm</code>, <code>kN</code>, <code>µs</code> or <code>us</code>, <code>MΩ</code> or <code>MOhm</code>),
  <code>g L min h d bar atm eV Wh deg rpm in ft mi lb lbf psi</code>; combine them with <code>*</code>, <code>/</code> and <code>^</code>:
  <code>"kg*m^2/s^2"</code>, <code>"1/s"</code>.</li>
  <li><code>sum</code>, <code>min</code>, <code>max</code>, <code>mean</code>, <code>abs</code>, <code>sort</code>, <code>diff</code>, indexing and
  <code>[a, b]</code> keep the unit; <code>sqrt</code> halves it. Other functions only take quantities without a dimension (angles).</li>
  <li>In text cells <code>{{v}}</code> shows the value with its unit; <code>{{v:.1f m/s}}</code> converts first, <code>{{R:si}}</code> picks a prefix (4.7 kΩ).</li>
</ul>
<h3>Temperatures</h3>
<pre class="ex">T1 = 20 * unit("°C");            % or "degC"; "°F" or "degF" for Fahrenheit
convert(T1, "°F")                % 68 °F
convert(T1, "K")                 % 293.15 K
dT = 30 * unit("°C") - T1        % 10 Δ°C: a difference
T2 = T1 + 5 * unit("K")          % 25 °C
Q = 4186 * unit("J/(kg*K)") * 2 * unit("kg") * dT    % 83720 J</pre>
<ul>
  <li>°C and °F are temperatures on a scale with an offset: converting them adds it. The difference of two temperatures is in
  <code>Δ°C</code> (or <code>Δ°F</code>), which converts by the scale alone (10 Δ°C is 10 K and 18 Δ°F).</li>
  <li>A difference, or K, can be added to a temperature; two temperatures cannot be added, and a temperature cannot be
  multiplied by another unit or squared: use a difference or K there, as in <code>J/(kg*K)</code>. Comparisons work across
  °C, °F and K.</li>
  <li><code>mean</code>, <code>min</code>, <code>max</code> and <code>sort</code> keep °C; <code>diff</code> and <code>std</code> give Δ°C; <code>sum</code> refuses.</li>
</ul>
<h3>Units in plots and tables</h3>
<pre class="ex">t = (0:10) * unit("s");
v = 3 * t.^2 / unit("s^2") * unit("m/s");
plot(t, v); xlabel("Time")       % axes read "Time (s)" and "(m/s)"
T = table("t", t', "v", v')      % headings "t (s)" and "v (m/s)"
T.v(end)                         % a quantity again</pre>
<ul>
  <li>The unit of the first quantity on an axis goes after its label. Later data of the same kind, in the same call or after
  <code>hold on</code>, is converted to that unit (m/s on a km/h axis); another kind is an error. <code>xlim</code> and
  <code>ylim</code> take limits in any unit of the axis.</li>
  <li>A table column made from a quantity keeps its unit: <code>T.v</code> reads it back as one, <code>plot(T, "t", "v")</code>
  labels the axes, and the typeset table shows it. Assigning plain numbers to the column drops the unit.</li>
  <li><code>[A; B]</code> stacks tables with the same column names, converting B's columns to A's units (m/s under km/h);
  <code>[A, B]</code> puts them side by side. Joins match keys in any unit of the same kind (100 cm finds 1 m) and keep the
  units of both tables. A length under a time, or a column with a unit on one without, is an error.</li>
  <li>CSV files: <code>writetable</code> puts the unit in the heading, <code>v (km/h)</code>, and <code>readtable</code> reads it
  back from there, from <code>v [km/h]</code>, or from a row of units under the headings. Or say them:
  <code>readtable("run.csv", "VariableUnits", ["s" "km/h" ""])</code>, with <code>""</code> for a column without a unit.</li>
  <li>Other files keep units too: Excel (<code>.xlsx</code>) has a row of units under the headings, Parquet and Arrow a
  <code>unit</code> in each column's metadata, and a MAT file a struct of units: <code>VariableUnits</code> from
  <code>writetable</code>, or <code>T_units</code> beside a table <code>T</code> saved with <code>save</code>.</li>
  <li><code>groupsummary</code> keeps units: <code>mean_v</code> is in the unit of <code>v</code>; <code>std</code> and
  <code>range</code> of a temperature are differences (Δ°C), and <code>var</code> is in the square of the unit.</li>
  <li><code>groupsummary</code> takes datetime and duration columns too, in tables and lazy tables: the <code>max</code>,
  <code>min</code>, <code>mean</code> or <code>median</code> of dates is a date, their <code>range</code> and <code>std</code> are
  durations; durations take every method but <code>var</code>. Calendar durations read back from CSV as calendar durations.</li>
  <li>Reshaping keeps units with their columns: <code>renamevars(T, "v", "speed")</code>, <code>addvars(T, d * unit("m"),
  "NewVariableNames", "d", "After", "t")</code>, <code>movevars</code>, <code>removevars</code>.
  <code>stack(T, ["a" "b"])</code> makes one column of several (converted to the first one's unit, with a column naming
  where each value came from), and <code>unstack(L, "a_b", "a_b_Indicator")</code> turns it back.</li>
  <li><code>T.Properties</code> holds <code>VariableNames</code>, <code>VariableUnits</code> (<code>""</code> for none),
  <code>VariableDescriptions</code> and <code>Description</code>; set them as in MATLAB:
  <code>T.Properties.VariableUnits = ["s" "km/h" ""]</code> or <code>T.Properties.VariableUnits(2) = "m/s"</code>.
  It also has <code>RowNames</code> (shown as a first column; <code>T("Oslo", :)</code> picks a row by name),
  <code>DimensionNames</code> and <code>UserData</code>. A lazy table's <code>L.Properties</code> gives its names and units
  from the plan, without reading the file; <code>L.Properties.VariableUnits = […]</code> sets its units.</li>
  <li>Properties in files: Parquet, Arrow and MAT files keep row names, descriptions, <code>DimensionNames</code>,
  <code>UserData</code> and time zones. In CSV and Excel files, row names are a first column:
  <code>writetable(T, "t.csv", "WriteRowNames", true)</code> and <code>readtable("t.csv", "ReadRowNames", true)</code>.</li>
  <li><code>unstack(L, "n", "what", "AggregationFunction", @mean)</code> combines the rows of one cell with any function
  that gives one value; it gets them as <code>T.n</code> reads them, so a unit carries through.</li>
  <li>Tables over time: <code>retime(T, "hourly", "mean")</code> resamples a table with a datetime or duration column
  (to <code>"daily"</code>, <code>"monthly"</code>…, a time vector, or <code>"regular"</code> with
  <code>"TimeStep", minutes(15)</code> or <code>"SampleRate", 10</code>) by <code>previous</code>, <code>next</code>,
  <code>nearest</code>, <code>linear</code>, <code>spline</code>, <code>pchip</code>, <code>makima</code> (these extrapolate;
  <code>"EndValues", NaN</code> does not), or over each step by <code>mean</code>, <code>sum</code>, <code>prod</code>,
  <code>min</code>, <code>max</code>, <code>median</code>, <code>mode</code>, <code>count</code>, <code>firstvalue</code>,
  <code>lastvalue</code> or a function handle. As in MATLAB, the named methods skip missing values.
  <code>synchronize(A, B, C)</code> puts tables on common times (<code>"union"</code>, <code>"intersection"</code>,
  <code>"commonrange"</code>, …) side by side. Units stay with their columns; time zones are compared as instants.</li>
  <li>Timetables: <code>timetable(t, x, y)</code> (or <code>table2timetable(T)</code>, <code>readtimetable(file)</code>) is a table
  whose rows have times. <code>TT.t</code> reads them; <code>TT(:, 1)</code> and <code>width</code> count only the variables;
  <code>TT(timerange("2024-03-01", "2024-03-02"), :)</code> selects rows by time; <code>TT{:, "x"}</code> gives the values.
  <code>TT.Properties</code> adds <code>RowTimes</code>, <code>StartTime</code>, <code>TimeStep</code> and <code>SampleRate</code>;
  <code>isregular(TT)</code> checks the spacing. retime, synchronize, sorting, joins and <code>save</code>/<code>load</code> keep it a timetable;
  <code>lag(TT)</code> shifts its data a time step. <code>parquetwrite</code>/<code>featherwrite</code> mark it in the file, and
  <code>parquetread(f, "OutputType", "auto")</code> reads it back as a timetable (a table by default, as in MATLAB).</li>
  <li>Functions over tables: <code>varfun(@mean, T)</code> of each variable, <code>rowfun(@(a, b) a + b, T)</code> of each row, both
  with <code>"GroupingVariables"</code> (rowfun may give several rows per group); <code>outerjoin(A, B)</code> keeps the rows without
  a match (<code>"MergeKeys", true</code>, <code>"Type", "left"</code>). Joins take <code>"LeftKeys"</code>/<code>"RightKeys"</code> for keys
  with other names and <code>"LeftVariables"</code>/<code>"RightVariables"</code> for the columns to keep.</li>
  <li>Calendar durations: <code>datetime(2024, 1, 31) + calmonths(1)</code> is the end of February, <code>caldays(1)</code> keeps the clock
  time across a change to summer time, and <code>retime(TT, "regular", "sum", "TimeStep", calmonths(1))</code> or <code>lag(TT, calmonths(1))</code>
  work on monthly data (<code>isregular(TT, "months")</code>). <code>between(t1, t2)</code> gives the calendar duration from one
  datetime to another (<code>1mo 1d</code>), <code>caldiff(t)</code> between successive ones; a table column can hold them.
  <code>[m, d] = split(c, ["months" "days"])</code> takes a calendar duration apart and <code>time(c)</code> gives its clock part.</li>
  <li>Categorical arrays: <code>c = categorical(["red" "blue" "red"])</code> holds values out of a list of categories
  (<code>categories(c)</code>, <code>countcats(c)</code>, <code>c == "red"</code>); with <code>"Ordinal", true</code> they have an order.
  As a table column they stay categorical: <code>groupsummary</code> lists the groups and <code>sort</code> and <code>sortrows</code> sort
  in category order, also in a lazy table. <code>[a b]</code> joins them (the categories of both). Parquet, Arrow, MAT and Excel
  files keep the categories and their order (Excel shows the text, with the categories on a hidden sheet); a CSV
  file keeps the text, and <code>convertvars(T, "c", "categorical")</code> makes it categorical again.</li>
</ul>`,
    },
    {
      id: "path",
      title: "Your functions and packages",
      html: `
<p>A call to a name that is not a variable looks for a file <code>name.nm</code> (or <code>name.m</code>):
first in the current folder, then in each folder on the <em>search path</em>. A file that starts with
<code>function</code> is a function; any other file is a script that runs in your workspace. Files are
read again when they change, so edit and call again.</p>
<h3>Your library folder</h3>
<p><code>~/Numera/lib</code> (or <code>$NUMERA_HOME/lib</code>) is always on the path, in the app, the
<code>numera</code> command and the MCP server alike. Save a file there and call it by name from the
console, notebooks and scripts. The Files tab lists these under <b>Your functions</b>, and its
<b>Library folder</b> button opens the folder.</p>
<pre>% ~/Numera/lib/hypot3.nm
function d = hypot3(x, y, z)
% Length of the vector (x, y, z).
%   d = hypot3(x, y, z) works elementwise on arrays.
  d = sqrt(x.^2 + y.^2 + z.^2);
end</pre>
<p>The comment right after the <code>function</code> line is the function's help:
<code>help hypot3</code> prints it and <code>doc hypot3</code> shows it here.</p>
<h3>The search path</h3>
<table class="keys">
<tr><td><code>addpath("folder")</code></td><td>Search that folder too (first); <code>addpath(genpath("folder"))</code> adds its subfolders</td></tr>
<tr><td><code>rmpath("folder")</code></td><td>Stop searching it</td></tr>
<tr><td><code>path</code></td><td>List the folders, in search order</td></tr>
<tr><td><code>savepath</code></td><td>Keep the added folders for later sessions (also in Settings ▸ Function search path)</td></tr>
<tr><td><code>which name</code></td><td>Where a name comes from: variable, file, package or built-in</td></tr>
<tr><td><code>exist("name")</code></td><td>1 variable, 2 file, 5 built-in, 7 folder, 0 nothing</td></tr>
<tr><td><code>userpath</code></td><td>Your library folder</td></tr>
</table>
<p>A function file with the name of a built-in replaces it (as in MATLAB); <code>which</code> says so.</p>
<h3>Packages</h3>
<p>A package is a folder of function files that you can pass on, with an optional
<code>DESCRIPTION</code> file:</p>
<pre>Name: geomtools
Version: 1.0.0
Description: Small geometry helpers
Depends: othertools</pre>
<table class="keys">
<tr><td><code>pkg install folder</code></td><td>Install from a folder or a <code>.zip</code> into <code>~/Numera/packages</code></td></tr>
<tr><td><code>pkg list</code></td><td>The installed packages</td></tr>
<tr><td><code>pkg load name</code>, <code>pkg unload name</code></td><td>Put a package on the path or take it off</td></tr>
<tr><td><code>pkg describe name</code></td><td>Its description and functions</td></tr>
<tr><td><code>pkg uninstall name</code></td><td>Remove it</td></tr>
</table>
<p>Installed packages load when Numera starts (unless <code>Autoload: no</code>); copying a package
folder into <code>~/Numera/packages</code> by hand works too. Function names are global (there are no
<code>+namespace</code> folders), so give a package's functions distinctive names.</p>`,
    },
    {
      id: "notebooks",
      title: "Notebooks & scripts",
      html: `
<p>A notebook (<code>.nmd</code>) is a Markdown file: text cells are Markdown and code cells are
<code>\`\`\`numera</code> blocks. After a run, results are stored in the file too, so it reads well on GitHub.</p>
<h3>Text cells</h3>
<ul>
  <li><code># Heading</code>, <code>*italic*</code>, <code>**bold**</code>, lists, tables and links.</li>
  <li>Math in LaTeX: inline <code>$E = mc^2$</code>, or on its own line <code>$$\\int_0^1 x^2\\,dx$$</code>.</li>
  <li>Double-click a text cell to edit it; <kbd>Esc</kbd> shows it rendered again.</li>
  <li>Links open in your web browser. Only <code>http</code>, <code>https</code>, <code>mailto</code> and relative links work;
  others show as plain text.</li>
</ul>
<h3>Files from elsewhere</h3>
<p>Opening a notebook, script or model never runs it. A file from outside your own folders (Downloads, a mail attachment,
a temporary folder, a USB drive or network share) shows its content, but the first time you run a cell, simulate or
generate code, Numera asks whether you trust it (<b>Trust and run</b> or <b>Don’t run</b>); once you trust it, it does not ask again for that file. A model
from such a file shows the values of its parameters only where they are plain numbers.</p>
<h3>Unsaved work</h3>
<p>Every 45 seconds, and when you switch to another window, unsaved notebooks, scripts and models are copied to a
recovery folder. If Numera closes without saving them, it offers to restore them the next time it starts. Closing the
window or quitting with unsaved files lists them, with <b>Save</b>, <b>Don't save</b> and <b>Cancel</b>. On a Mac
or Windows a logout or shutdown stops at that question (Windows lists Numera as preventing it; <b>Shut down anyway</b>
ends it, and the recovery copies bring the work back). On Linux it does not wait, and the recovery copies bring the work
back.</p>
<h3>Values in text</h3>
<p>Write <code>{{name}}</code> in a text cell to show the value of a variable as typeset math, for example
<code>The gain is {{K}}.</code> Inside math it inserts the formula, so <code>$$f'(x) = {{df}}$$</code> is a display
equation with the derivative computed in a code cell. <code>{{ans}}</code> is the last result and
<code>{{s.field}}</code> a field of a struct.</p>
<ul>
  <li>Symbolic expressions are typeset like <code>latex(f)</code>, numbers with four decimals
  (<code>1.5 × 10<sup>-6</sup></code> for very small or large ones), matrices as a bracketed matrix, transfer functions as a fraction, text as text.</li>
  <li>A text cell shows the values as of its place in the notebook. <b>Run all</b> typesets each text cell when it
  gets there; running one code cell updates the text cells right after it, up to the next code cell. At any other time
  (editing the text, running cells elsewhere, the console) a text cell keeps the values it got there, so a later
  <code>F = …</code> never changes an earlier formula. Only a name it has no value for yet is taken from the workspace as it is.</li>
  <li>A name that is not defined yet is marked in red with the reason underneath: run the cell that computes it.</li>
  <li>Exports (PDF, ODT, HTML) and <code>numera notebook run</code>/<code>export</code> contain the values as formulas.</li>
  <li>In code (<code>\`{{x}}\`</code>) nothing is replaced; write <code>\\{{x}}</code> to show the braces themselves.</li>
</ul>
<h3>Number formats and units</h3>
<p>A format after a colon sets how numbers are written: <code>{{g:.3f}}</code> gives three decimals,
<code>{{g:.4g}}</code> four significant digits, <code>{{g:.2e}}</code> scientific notation, <code>{{P:eng}}</code> a power of
ten that is a multiple of three, <code>{{R:si}}</code> an SI prefix (k, M, µ, …) and <code>{{n:d}}</code> a whole number.
C-style formats work too (<code>{{g:%.2f}}</code>). A unit may follow after a space: <code>{{v:.1f m/s}}</code>,
<code>{{R:si Ω}}</code> (4.7 kΩ). The format applies to every number in a matrix, a complex number, a transfer function or a struct.
The same formats work in <code>show(x, ".3f")</code>, <code>latex(x, ".3f")</code> and <code>%.3tex</code>.</p>
<h3>Figures, tables, equations and references</h3>
<p>Give a figure or an equation a label to number it, then refer to it in the text:</p>
<pre>![Step response of the plant](step.png){#fig:step}

$$m \\ddot{x} + c \\dot{x} + k x = F$$ {#eq:motion}

As @fig:step shows, the solution of @eq:motion settles; [-@eq:motion] alone is the number.</pre>
<p>For a plot or a <code>show()</code> formula made by a code cell, put options in comment lines at the top of the cell:</p>
<pre class="ex">%| label: fig:bode
%| caption: Bode plot of $G$
bode(G)</pre>
<p>The label and caption go to the cell's first figure; a <code>show()</code> formula with an <code>eq:</code> label becomes a numbered
equation. Figures and equations are numbered on their own, in the order of the notebook, the same in the notebook and in
every export. <code>@fig:step</code> reads "Figure 1", <code>@eq:motion</code> "Equation (1)", and links to it. The <code>%|</code> lines
are left out of exported code. A label nothing has is shown in red as <code>@fig:name??</code>.</p>
<p>A table gets a caption from a paragraph that starts with <code>Table:</code>, right before the table (or right after it), with
an empty line between:</p>
<pre>Table: Controller gains {#tbl:gains}

| K | Ti  |
|---|-----|
| 2 | 0.5 |

The gains in @tbl:gains were tuned by hand.</pre>
<p>The caption goes above the table, as "Table 1: Controller gains"; the label is optional. For a table a code cell prints,
use <code>%| label: tbl:name</code> and <code>%| caption:</code>: the caption goes above the cell's output. Tables are numbered on
their own, and <code>@tbl:gains</code> reads "Table 1".</p>
<h3>Typeset results</h3>
<p><code>typeset on</code> shows results (<code>A = …</code> without a semicolon) as typeset formulas instead of text: matrices,
complex and integer arrays, structs, cell arrays, tables, transfer functions, zero-pole-gain and state-space models, PID
controllers, text and dates. <code>typeset off</code> goes back to text. Values that cannot be typeset (very large arrays,
handle objects) are still shown as text. <code>show(x)</code> typesets one value whatever the setting.</p>
<h3>Code cells</h3>
<p><kbd>Shift</kbd>+<kbd>Enter</kbd> runs a cell and moves on, <kbd>${MOD}</kbd>+<kbd>Enter</kbd> runs it and stays.
The <b>Run all</b> button runs every cell from the top; <b>Restart</b> clears the workspace.</p>
<h3>Stopping a long run</h3>
<p>Code that runs too long, such as a <code>while true</code> loop or an <code>ode45</code> over a very long time span,
stops with the <b>Stop</b> button, <kbd>${MOD}</kbd>+<kbd>.</kbd>, <kbd>Esc</kbd> in the editor, <kbd>Ctrl</kbd>+<kbd>C</kbd> in the
console, or a click on the running cell's ■ button. It ends with the error <i>Interrupted</i>; the variables it assigned
before the stop stay in the workspace, and <b>Run all</b> stops at that cell. <code>try</code>/<code>catch</code> does not catch a
stop, but <code>unwind_protect_cleanup</code> still runs. Loops, function calls, the ODE solvers, the optimisers and
<code>sim</code> notice the stop at once; a single long built-in (one huge matrix product) finishes first.
At the <code>numera</code> prompt <kbd>Ctrl</kbd>+<kbd>C</kbd> stops the line and the session goes on (a second <kbd>Ctrl</kbd>+<kbd>C</kbd> quits, should a long built-in not notice); over MCP each
<code>eval</code> stops after a time limit (60 s, or its <code>timeout</code>).</p>
<h3>The code editor</h3>
<ul>
  <li>Line numbers (per cell or script section, as in error messages; Settings ▸ Appearance turns them off).</li>
  <li>The bracket next to the cursor and its partner are marked, an unmatched one in red; on a block keyword
  (<code>if</code>, <code>else</code>, <code>end</code>…) its whole block's keywords are underlined.</li>
  <li><kbd>Enter</kbd> keeps the indent and goes one step in after <code>if</code>, <code>for</code>, <code>while</code>,
  <code>function</code>, <code>switch</code>, <code>try</code>…; typing <code>end</code>, <code>else</code>, <code>case</code> or <code>catch</code> moves it
  back under its opening line. The step is the one the text uses (2 spaces unless it uses 4 or tabs).</li>
  <li><kbd>${MOD}</kbd>+<kbd>/</kbd> comments or uncomments the selected lines; <kbd>Tab</kbd> and <kbd>Shift</kbd>+<kbd>Tab</kbd> indent and outdent them.</li>
  <li><kbd>${MOD}</kbd>+<kbd>F</kbd> finds in all cells of the notebook or script (match case, whole words, regular expressions);
  ${{ "⌘": "<kbd>⌘</kbd>+<kbd>Alt</kbd>+<kbd>F</kbd>", Ctrl: "<kbd>Ctrl</kbd>+<kbd>H</kbd>" }[MOD] || "<kbd>Ctrl</kbd>+<kbd>H</kbd> (<kbd>⌘</kbd>+<kbd>Alt</kbd>+<kbd>F</kbd> on a Mac)"} also replaces. <b>All</b> replaces every result, one undo step per cell.</li>
  <li>Every edit, these included, can be undone step by step with <kbd>${MOD}</kbd>+<kbd>Z</kbd>.</li>
</ul>
<h3>From the keyboard</h3>
<p><kbd>Esc</kbd> leaves a cell's text and keeps the cell selected (command mode). Then <kbd>↑</kbd> <kbd>↓</kbd> move between
cells, <kbd>Enter</kbd> edits, <kbd>A</kbd> / <kbd>B</kbd> add a cell above / below, <kbd>D</kbd> <kbd>D</kbd> deletes and <kbd>Z</kbd>
brings it back. All keys: <a href="#" data-goto="guide:keys">Keyboard shortcuts</a>; they are in the command palette
(<kbd>${MOD}</kbd>+<kbd>K</kbd>) too.</p>
<p>Numera remembers the width of the sidebar and the tab it shows, the width of the assistant panel, the height of the console and
the divider between notebook and diagram for each screen: on a laptop and on a large monitor each keeps its own, and moving the window
to the other screen brings that screen's layout. The diagram's window and the plot windows open where they were last on that
screen, at the size they had. The open files come back at the next start.</p>
<h3>Scripts</h3>
<p>Plain scripts (<code>.nm</code>, <code>.m</code>) open in script mode: one code file, where lines starting
with <code>%%</code> split it into sections you can run one at a time. It looks like the console, but
<kbd>Enter</kbd> starts a new line: run a section with <kbd>Shift</kbd>+<kbd>Enter</kbd> or a click on its
<code>&gt;&gt;</code>.</p>
<h3>C files</h3>
<p>C source and header files (<code>.c</code>, <code>.h</code>), such as the ones <b>Generate C</b> writes, open in a tab of
their own from <b>Open</b> or the <b>Files</b> sidebar. They are highlighted as C and saved as plain text; Numera does not run
them, so Run is off for them. Build them with your own C compiler.</p>
<h3>From the command line</h3>
<pre>numera notebook run paper.nmd                 # writes paper.out.md with results
numera notebook export paper.nmd -o paper.pdf # or .odt, .html, .zip
numera notebook export paper.nmd -o paper.tex # LaTeX, with paper-fig1.pdf and paper.bib beside it
                                              # (--citations biblatex, or text for no .bib)
numera run script.nm</pre>`,
    },
    {
      id: "plots",
      title: "Plots",
      html: `
<pre class="ex" data-fig="plots-waves">x = linspace(0, 10, 300);
plot(x, sin(x), "b-", x, cos(x), "r--", "title", "Waves", "xlabel", "t [s]", "legend", "sin, cos")</pre>
<p>Options are name/value pairs after the data: <code>"title"</code>, <code>"xlabel"</code>, <code>"ylabel"</code>,
<code>"legend"</code>, <code>"grid"</code>, <code>"xlim"</code>, <code>"ylim"</code>, <code>"MarkerSize"</code>, <code>"size"</code>, …
Line specs combine a colour (<code>r g b c m y k</code>), a line (<code>- -- : -.</code>) and a marker (<code>o s d + x * ^ v .</code>).</p>
<pre class="ex">x = 1:8;
h = plot(x, sqrt(x), "o-", x, x/2, "s-", "MarkerSize", 10);   % marker size in points (6 is the default)
ylim([0 4])                                      % fixed y range; ylim("auto") goes back
set(h(2), "Color", "r", "LineWidth", 2)          % h holds one handle per line: change the second only
get(h(1), "MarkerSize")</pre>
<p><code>xlim</code>, <code>ylim</code> and <code>zlim</code> take <code>[lo hi]</code> or <code>"auto"</code>; without an argument they
give the fixed range (empty when it follows the data). <code>axis([x0 x1 y0 y1])</code> sets x and y,
<code>axis([x0 x1 y0 y1 z0 z1])</code> z too, and <code>axis auto</code> clears all three. On a <code>surf</code> or
<code>mesh</code> plot the limits fix the box, and faces and lines are cut where they leave it.
<code>h = plot(…)</code> (and <code>scatter</code>, <code>stem</code>, <code>errorbar</code>, <code>plot3</code>, <code>scatter3</code>, …) gives one
handle per line. <code>set(h(2), …)</code> changes that line's <code>Color</code>, <code>LineWidth</code>, <code>LineStyle</code>,
<code>Marker</code>, <code>MarkerSize</code> and <code>DisplayName</code>; plot properties such as <code>XLim</code> or <code>Title</code>
change the plot the line is in. <code>get(h, "Color")</code> reads them back (also <code>XData</code>, <code>YData</code>,
<code>ZData</code>), and <code>get(h(1))</code> gives them all. <code>set(gcf, …)</code> or <code>set(gca, …)</code> changes every line
of the current plot at once. With sizes per point, <code>scatter(x, y, s, …, "MarkerSize", 12)</code> scales them (6 leaves
them as given); the legend shows markers at the size they are drawn.</p>
<p>In the plot's toolbar, the pencil opens <b>Edit plot</b>: title, labels, grid, and for each line its colour, width,
style, marker and marker size (or one size for all lines), and the x and y limits (z too on a 3-D plot) with
<b>Auto</b> to follow the data again, and the tick values (empty: automatic; <code>none</code>: no ticks). On a plot with
two y axes (<code>yyaxis</code>) it has the label, limits and ticks of both sides. With several subplots, pick the panel to change.</p>
<p>In the app, hover over a plot to read values and drag a box over it to zoom to that box (a tiny drag does nothing).
Double-click steps back one zoom at a time; the reset button goes straight back to the limits the plot was drawn with.
Shift+drag pans, or turn the box-zoom button off to make a plain drag pan (then Shift+drag draws the box).
To zoom only along x or only along y, click the zoom-direction button in the plot's toolbar (it cycles both axes,
x only and y only), or hold Alt (x) or Shift (y) with Ctrl/⌘+scroll.
Drag a <code>surf</code> or <code>mesh</code> plot to turn it. Plots of millions of points stay quick: only the points that
change the picture are drawn, and zooming in brings the detail back.</p>
<h3>Several plots</h3>
<pre class="ex" data-fig="plots-subplot">x = 0:0.2:6;
subplot(1, 2, 1); plot(x, sin(x)); title("line")
subplot(1, 2, 2); stem(0:10, 0.8.^(0:10)); title("stem")</pre>
<p><code>hold on</code> adds the next plot to the current one; <code>hold off</code> starts fresh.</p>
<p><code>title</code>, <code>ylabel</code>, <code>legend</code> and the like change the last plot, also from a later
cell or console line. The handles <code>h = plot(x, y)</code> gives also stand for the figure: <code>figure(h)</code> goes
back to it, and <code>saveas(h, "plot.png")</code> saves it. <code>sgtitle</code> titles all the subplots together, and
<code>subtitle</code> adds a smaller line under a title.</p>
<h3>Reference lines, bands and text</h3>
<p><code>xline(x)</code> and <code>yline(y)</code> draw a line across the plot at that x or y, with a line spec and a label:
<code>yline(100, "r--", "limit")</code>. <code>xregion(x1, x2)</code> and <code>yregion(y1, y2)</code> shade a band.
<code>text(x, y, "peak")</code> writes at a point (TeX and <code>$…$</code> math as in labels; <code>text(x, y, z, …)</code> in a 3-D plot).
They all add to the current plot without <code>hold on</code>; positions may be datetimes or quantities in the axis's unit.
<code>annotation</code> draws on the figure itself, over every subplot, in figure units (0–1 from the bottom left):
<code>annotation("arrow", [x1 x2], [y1 y2])</code> (also <code>"line"</code>, <code>"doublearrow"</code>, and <code>"textarrow"</code>
with its <code>"String"</code> at the tail) and <code>annotation("textbox", [x y w h], "String", "…")</code> (also
<code>"rectangle"</code> and <code>"ellipse"</code>, with <code>"FaceColor"</code> and <code>"FaceAlpha"</code>). Annotations stay
when the figure's plot is replaced.</p>
<h3>Clicking in a figure: ginput and gtext</h3>
<pre class="ex">plot(1:10, (1:10).^2)
[x, y] = ginput(3)        % click three points
gtext("here", "Color", "r")   % click where the text goes</pre>
<p>While code waits in <code>ginput(n)</code>, the app shows its current figure, in the figure's own window when plots open
in windows (else over the main window): each click inside the
axes is a point, in the axes' own units (log axes, subplots and time axes too; on a time axis the values are datetimes or
durations). <code>[x, y, button] = ginput(n)</code> also gives the mouse button (1 left, 2 middle, 3 right), and a key
pressed with the mouse over the axes counts as a point with the key's character code. <kbd>Enter</kbd> (or Done) ends
early with the points so far; <code>ginput</code> without a count takes points until <kbd>Enter</kbd>. <kbd>Esc</kbd>,
the Stop button or the dialog's Stop end the run as Stop does, and the variables made so far stay.
<code>gtext("text", …)</code> waits for one click and writes the text there with <code>text</code>'s options; a click in a
subplot makes that subplot current. On the command line, in scripts run from a terminal and through the MCP server there
is no window to click in, so both stop at once with an error instead of waiting.</p>
<h3>Watching a plot change: drawnow and animated GIFs</h3>
<pre class="ex">figure(1)
for k = 1:100
    plot(x, u(:, k)); ylim([-1 1]); title(sprintf("t = %.2f", t(k)))
    drawnow                      % or pause(0.05)
    exportgraphics(gcf, "u.gif", "Append", true)
end</pre>
<p><code>drawnow</code> shows the current figure in the app while the code goes on, so a loop that changes a plot can be
watched as it is computed; <code>pause(t)</code> does the same before it waits, as in MATLAB. The cell (or the console)
shows the newest picture, and the usual figure comes when the code ends. On the command line, in scripts run from a
terminal and through the MCP server <code>drawnow</code> does nothing, so code that uses it runs there too.
<code>exportgraphics(gcf, "u.gif", "Append", true)</code> adds the figure to an animated GIF as one more frame (it makes
the file if there is none; 12 frames a second, looping); every frame must have the same size, and
<code>"Resolution", 48</code> makes a smaller GIF. To play the frames in the figure itself, keep them with
<code>F(k) = getframe</code> and play them with <code>movie(F)</code>.</p>
<h3>Lines and points in 3-D</h3>
<pre class="ex" data-fig="plots-plot3">t = linspace(0, 6*pi, 300);
plot3(sin(t), cos(t), t / (2*pi), "LineWidth", 2, "DisplayName", "helix")
hold on
scatter3(randn(40, 1) / 2, randn(40, 1) / 2, 3 * rand(40, 1), 30, rand(40, 1), "filled")
hold off
zlabel("turns"); zlim([0 2.5])</pre>
<p><code>plot3(x, y, z, spec)</code> draws lines in space (one per column of matrices), <code>scatter3(x, y, z, s, c)</code> points
with sizes (areas in points²) and one colour or a value per point. They share the box with <code>surf</code> and
<code>mesh</code> under <code>hold on</code>; drag the plot in the app to turn it, and set its limits with <code>xlim</code>,
<code>ylim</code>, <code>zlim</code> or in the Edit plot dialog, which lists its lines too. Datetimes and durations may go on
any of the three axes, which then get calendar ticks.</p>
<h3>Spheres and other parametric surfaces</h3>
<pre class="ex" data-fig="plots-sphere">[X, Y, Z] = sphere(24);
surf(X, Y, Z, "FaceAlpha", 0.6)
hold on
[X, Y, Z] = cylinder(0.3, 24);
surf(X, Y, 2.4*Z - 1.2)
hold off
axis equal</pre>
<p><code>surf(X, Y, Z)</code> and <code>mesh(X, Y, Z)</code> take X and Y from <code>meshgrid</code> for a height field, or
matrices of any shape the size of Z for a surface that may fold back on itself: each point is joined to its neighbours in
the rows and columns. <code>[X, Y, Z] = sphere(n)</code>, <code>cylinder(r, n)</code> (r: one radius, or one for each height
from 0 to 1) and <code>ellipsoid(xc, yc, zc, xr, yr, zr, n)</code> make such matrices; scale and shift them before
plotting (<code>surf(2*X + 1, 2*Y, 2*Z)</code>). Called without outputs, each one draws itself.</p>
<h3>Triangles, arrows and level lines in 3-D</h3>
<pre class="ex" data-fig="plots-trisurf">rng(4); x = 2*rand(200, 1) - 1; y = 2*rand(200, 1) - 1;
T = delaunay(x, y);
trisurf(T, x, y, exp(-3*(x.^2 + y.^2)))
colorbar("Label", "height"); clim([0 0.8])</pre>
<p><code>T = delaunay(x, y)</code> gives triangles as rows of point numbers. <code>triplot(T, x, y)</code> draws their edges
in the plane, <code>trisurf(T, x, y, z)</code> a surface of them coloured by height, and <code>trimesh(T, x, y, z)</code> a
wire frame. <code>quiver3(x, y, z, u, v, w)</code> draws arrows in space, scaled so the longest is about the spacing
of the points (a 7th argument multiplies that; 0 keeps the lengths as given). <code>contour3(X, Y, Z, n)</code> draws
the level lines at their heights, each in its level's colour.</p>
<p>Colour scales: <code>clim([lo hi])</code> (or <code>caxis</code>) fixes the range the colormap spans, for images,
contours, surfaces and points coloured by value; values outside take the end colours, and
<code>clim("auto")</code> goes back. <code>colorbar("Label", "T (°C)")</code> labels the scale and <code>colorbar off</code>
hides it, in 3-D too. <code>colorbar("southoutside")</code> (or <code>"Location"</code>, with <code>"westoutside"</code>,
<code>"northoutside"</code> and the default <code>"eastoutside"</code>) moves it to another side of a flat plot; a 3-D plot
keeps it on the right; <code>"east"</code>, <code>"west"</code>, <code>"north"</code> and <code>"south"</code> put it inside the
plot against that side, on a light panel. <code>"Ticks", [0 0.5 1]</code> chooses the values marked on it and
<code>"TickLabels", ["low" "mid" "high"]</code> what they say. <code>c = colorbar</code> gives a handle to change it later:
<code>c.Ticks</code>, <code>c.TickLabels</code>, <code>c.Location</code>, <code>c.Label.String</code>, <code>c.Limits</code>
and <code>c.Visible</code> read what is drawn and set it (also with <code>get</code> and <code>set</code>). The Edit plot dialog has a <em>colour</em> row for these limits.</p>
<p>The triangle plots also take a <code>delaunayTriangulation</code> (<code>triplot(DT)</code>, <code>trisurf(DT, z)</code>) or a
<code>triangulation(T, P)</code>, whose points may lie in space (<code>trisurf(TR)</code>).</p>
<h3>Meshes of tetrahedra</h3>
<pre class="ex" data-fig="plots-tetramesh">model = createpde();
model.Geometry = multicylinder(1, 2);
generateMesh(model, "Hmax", 0.3);
N = model.Mesh.Nodes'; E = model.Mesh.Elements';
u = N(:, 3) + N(:, 1).^2;
tetramesh(E, N, u, "SliceX", 0, "SliceZ", [0.5 1.5])
colorbar("Label", "u")</pre>
<p><code>tetramesh(T, X, c)</code> draws the outside of a mesh of tetrahedra (<code>T</code>: m×4 point numbers, or m×10 for quadratic ones,
<code>X</code>: n×3 points) coloured by <code>c</code>: one value per point (blended across the faces) or one per tetrahedron (each drawn flat in
its colour, also on slices; <code>pdeplot3D</code>'s <code>"ColorMapData"</code> takes one per element the same way). With
<code>"SliceX"</code>, <code>"SliceY"</code> or <code>"SliceZ"</code> and one or more positions it draws the cuts through
the mesh at those planes instead, with <code>c</code> interpolated on them; slices that cross are cut where they meet, so
each part is drawn in front of or behind the other as it should be (so are two surfaces that cross under <code>hold on</code>, and
faces of one <code>patch</code> or <code>trisurf</code> that pass through each other). <code>"FaceAlpha"</code> (0–1) makes the faces
see-through, drawn back to front, on <code>tetramesh</code>, <code>surf</code>, <code>trisurf</code>, <code>patch</code> and the PDE solids.
<code>patch(X, Y, C)</code> draws polygons as <code>fill</code> does, <code>patch(X, Y, Z, C)</code> faces in 3-D, and
<code>patch("Faces", F, "Vertices", V)</code> faces by vertex number, coloured by <code>"FaceColor"</code> or by
<code>"FaceVertexCData"</code> (one value per face or per vertex). <code>clim</code>, <code>zlim</code> and the
Edit dialog work as for any 3-D plot.</p>
<h3>Numbered figures</h3>
<p>As in MATLAB, <code>figure(n)</code> makes figure n current, creating it if there is none, and the next
<code>plot</code>, <code>xlabel</code>, <code>title</code>, <code>subplot</code> or <code>legend</code> draws into it: a new
plot replaces what the figure shows, or is added under <code>hold on</code>.</p>
<pre class="ex" data-fig="plots-figures">x = 0:0.1:10;
figure(1); plot(x, sin(x)); title("sine")
figure(2); plot(x, cos(x)); xlabel("x"); ylabel("cos x")
figure(1); hold on; plot(x, 0.5*sin(2*x)); hold off</pre>
<p><code>figure</code> alone makes a new figure with the next free number; <code>f = figure</code> gives it and
<code>figure(f)</code> goes back to it. <code>figure("Name", "Battery")</code> or <code>figure(2, "Name", "…")</code> names
the window, <code>"Position", [x y w h]</code> sets its size. <code>clf</code> clears the current figure,
<code>close(n)</code> or <code>close</code> closes one and <code>close all</code> all of them (numbers start again at 1);
<code>gcf</code> is the current figure's number. Without <code>figure</code>, each plot gets a figure of its own.
In a script a figure is shown once: drawing into it from a later section updates it where it first appeared.
The command line saves each as <code>figure&lt;n&gt;.svg</code>.</p>
<h3>Math in labels</h3>
<p>Text in plots is read as TeX, as MATLAB reads it: titles, axis labels, legends, <code>text</code>, annotations,
colorbar labels and tick labels. <code>x^2</code> and <code>x^{10}</code> are superscripts, <code>t_1</code> and
<code>v_{max}</code> subscripts; <code>\\alpha</code>, <code>\\Omega</code> and the other Greek letters,
<code>\\circ</code> (<code>30^\\circ</code>), <code>\\pm</code>, <code>\\infty</code>, <code>\\leq</code>,
<code>\\approx</code>, <code>\\rightarrow</code> and the like are symbols; <code>\\bf</code>, <code>\\it</code> and
<code>\\rm</code> switch to bold, italic and back, <code>\\fontsize{14}</code> sets the size and <code>\\color{red}</code>
(or <code>\\color[rgb]{0 0.5 0}</code>) the colour; braces group, and <code>\\_</code>, <code>\\^</code>,
<code>\\{</code> show the character itself.
Text between <code>$…$</code> is typeset as LaTeX math: <code>title("$y = e^{-t/\\tau}$")</code>.
<code>"Interpreter", "none"</code> shows text as typed, for file and variable names with underscores:
<code>title("run_2.csv", "Interpreter", "none")</code>; <code>"latex"</code> typesets only the <code>$…$</code>.
<code>legend("Interpreter", "none")</code> changes the labels already there.</p>
<pre class="ex" data-fig="plots-tex">t = linspace(0, 2, 100);
plot(t, t.^2, t, 2*t)
xlabel('t_{1} in s')
ylabel('v^2 (m^2/s^2)')
legend('v_{max} t^2', '2\\alpha t', "Location", "northwest")
title('\\bf Scripts, \\omega and \\pm in labels')</pre>
<h3>Two y axes</h3>
<p><code>yyaxis left</code> and <code>yyaxis right</code> give a plot two y axes. Later plots, <code>ylabel</code>,
<code>ylim</code>, <code>yticks</code> and <code>axis</code> go to the active side; each side has its own limits, label,
ticks and colour, and its lines take the side's colour (several lines on one side take turns of line style). The first
<code>yyaxis</code> puts the plots already there on the left. A plot without <code>hold on</code> replaces that side's plots
only; the legend lists both sides. It works in subplots, with datetimes on x and units on either side, and in the app
zooming and panning moves both sides together. <code>plotyy(x1, y1, x2, y2)</code> does the same in one call for older code.</p>
<pre class="ex" data-fig="plots-yyaxis">t = 0:0.1:10;
yyaxis left
plot(t, sin(t))
ylabel("signal")
yyaxis right
plot(t, t.^2)
ylabel("t^2")</pre>
<h3>Colours and legends</h3>
<pre class="ex" data-fig="plots-colours">x = 0:0.1:6;
hold on
plot(x, sin(x), "Color", [0 0.45 0.74], "DisplayName", "measured")
plot(x, sin(x) + 0.1 * randn(size(x)), "o", "Color", "#d95319", "DisplayName", "noisy")
legend show</pre>
<p><code>"Color"</code> takes a name (<code>"red"</code>, <code>"r"</code>), <code>"#rrggbb"</code>, <code>[r g b]</code>
(0–1 or 0–255) or <code>[r g b a]</code> with transparency; an N×3 matrix colours N series in turn.
<code>"DisplayName"</code> names a series for the legend. <code>colormap("plasma")</code> or
<code>colormap(M)</code> with an N×3 matrix (e.g. <code>jet(8)</code>) colours surfaces, fields and images.</p>
<p>Plots follow the app's light or dark theme on screen, and are drawn again when it changes; files from <code>saveas</code>/<code>print</code>,
the plot tools' save and copy, and exported notebooks stay light.
<code>theme("dark")</code> (or the <code>"theme"</code> option) fixes a figure's theme, in files too.</p>
<h3>Images</h3>
<pre class="ex" data-fig="plots-images">[X, Y] = meshgrid(linspace(-2, 2, 200));
I = exp(-(X.^2 + Y.^2));
imwrite(I, "blob.png");
J = imread("blob.png");           % uint8, 0–255
subplot(1, 2, 1); imshow(J); colorbar
subplot(1, 2, 2); imshow(imfilter(J, fspecial("sobel"), "replicate"), []); colormap(hot)</pre>
<p><code>imread</code> reads PNG, JPEG, TIFF, GIF, BMP and WebP as in MATLAB: a grey image is an H×W array, a colour
image H×W×3 (<code>RGB(:, :, 1)</code> is red), of class <code>uint8</code> (16-bit files <code>uint16</code>). Functions
such as <code>imresize</code>, <code>imfilter</code> and <code>rgb2gray</code> give the same class back;
<code>im2double</code> turns an image into doubles 0–1. <code>imfinfo("photo.png")</code> tells the size, bit depth and
colour type without reading the pixels into a variable, and <code>colorbar</code> shows the scale of a grey or indexed image.</p>
<pre class="ex">RGB = uint8(cat(3, 255 * eye(64), zeros(64), 255 * triu(ones(64))));
imwrite(RGB, "cross.png");
info = imfinfo("cross.png")       % Width 64, Height 64, BitDepth 24, ColorType "truecolor"
G = rgb2gray(imread("cross.png")); class(G)</pre>
<h3>Maps</h3>
<pre class="ex" data-fig="plots-maps">lat = [52.37 48.86 51.51 40.42 41.90 59.33];   % latitude first, degrees
lon = [ 4.90  2.35 -0.13 -3.70 12.50 18.07];
geoplot(lat, lon, "-o", "title", "A tour of Europe")
figure
geodensityplot(48 + 4*randn(400, 1), 8 + 8*randn(400, 1), "Projection", "mercator"); colorbar</pre>
<p><code>geoplot</code>, <code>geoscatter</code> and <code>geodensityplot</code> draw on a map with lat/lon axes, over land,
coastlines and country borders that come with Numera (Natural Earth, 1:50 million: good down to a single country). <code>"Projection"</code> is
<code>"equirectangular"</code> (default) or <code>"mercator"</code>; <code>geobasemap coastlines</code> or
<code>geobasemap none</code> changes what is under the data, and <code>geolimits([35 60], [-12 30])</code> the part shown.
<code>S = readgeojson("regions.geojson")</code> reads GeoJSON features (Type, Lat, Lon, Properties) and
<code>geoplot(S)</code> draws them, polygons filled: <code>geoplot(S, "ColorData", "pop_est")</code> colours each
polygon by a property (a choropleth; <code>colorbar</code> shows the scale), and <code>"FaceColor"</code>,
<code>"FaceAlpha"</code> and <code>"EdgeColor"</code> style them. In the app, hovering shows latitude and longitude.</p>
<h4>Sizes and colours per point</h4>
<pre class="ex" data-fig="plots-geobubbles">lat = [35.7 -33.9 55.8 -22.9 19.4 1.35 30.0];
lon = [139.7 151.2 37.6 -43.2 -99.1 103.8 31.2];
pop = [37 5 12 13 22 6 21];                          % millions
geoscatter(lat, lon, 15*pop, pop, "filled")         % area, colour by value
colorbar; title("City populations (millions)")</pre>
<p>As with <code>scatter(x, y, s, c)</code>: <code>s</code> is the marker area in points² (36 is the usual size),
<code>c</code> one colour, one value per point (through the colormap) or N×3 RGB rows; markers are outlines
unless <code>"filled"</code>.</p>
<h4>Rasters and GeoTIFF</h4>
<pre class="ex" data-fig="plots-geoshow">[lon, lat] = meshgrid(linspace(5, 16, 220), linspace(48.5, 43.5, 100));
Z = 3000*exp(-((lon - 9).^2/8 + (lat - 46.3).^2/0.6));     % a made-up mountain range
R = georefcells([43.5 48.5], [5 16], size(Z), "ColumnsStartFrom", "north");
geoshow(Z, R, "Basemap", "coastlines"); colorbar
geotiffwrite("alps.tif", Z, R);        % and back: [A, R] = readgeoraster("alps.tif")</pre>
<p><code>[A, R] = readgeoraster("dem.tif")</code> (or <code>geotiffread</code>) reads a GeoTIFF: <code>A</code> in the
file's own class, <code>R</code> a struct saying where it lies (<code>LatitudeLimits</code>, <code>LongitudeLimits</code>,
<code>RasterSize</code>, <code>CellExtentInLatitude</code>, …; <code>XWorldLimits</code>/<code>YWorldLimits</code> for
projected files). <code>"OutputType", "double"</code> turns the file's no-data value into NaN, which is drawn
transparent. <code>geoshow(A, R)</code> shows grids of values (coloured by the colormap) and RGB images on a map,
including Web Mercator (EPSG:3857) files; <code>mapshow(A, R)</code> shows other projected rasters in their own x and y.
<code>georasterinfo</code> describes a file without reading it, <code>georefcells</code>/<code>georefpostings</code> make
a reference for your own grids.</p>
<h4>Tile backgrounds from a folder</h4>
<pre>addCustomBasemap("osm", "C:/maps/osm/{z}/{x}/{y}.png", "Attribution", "© OpenStreetMap contributors")
geoplot(lat, lon, "r-o", "Basemap", "osm")    % or: geobasemap osm</pre>
<p>If you have map tiles saved on this computer (the usual <code>{z}/{x}/{y}.png</code> folders, as made by tile
downloaders or exported from QGIS), <code>addCustomBasemap</code> uses them under your maps: Numera picks the zoom
level that suits the plot and redraws when you zoom in the app. It reads only the folder and never downloads tiles;
<code>{-y}</code> is for folders that count rows from the south (TMS).</p>
<h3>Plot types</h3>
<p>One example of each; click a name for its full description.</p>
<div class="gallery">
<div class="gal"><h4><a href="#" data-goto="fn:plot"><code>plot</code></a></h4>
<pre class="ex" data-fig="fn-plot">x = linspace(0, 10, 200);
plot(x, sin(x), x, cos(x), "--", "legend", "sin, cos")</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:scatter"><code>scatter</code></a></h4>
<pre class="ex" data-fig="fn-scatter">x = randn(200, 1); y = 0.6*x + 0.5*randn(200, 1);
scatter(x, y, 20 + 40*abs(y), y, "filled")   % sizes and colours per point</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:bar"><code>bar</code></a></h4>
<pre class="ex" data-fig="fn-bar">bar(2020:2024, [3 7 4 8 5])</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:stairs"><code>stairs</code></a></h4>
<pre class="ex" data-fig="fn-stairs">n = 0:15;
stairs(n, 1 - 0.8.^n)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:area"><code>area</code></a></h4>
<pre class="ex" data-fig="fn-area">x = linspace(0, 2*pi, 100);
area(x, sin(x).^2)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:errorbar"><code>errorbar</code></a></h4>
<pre class="ex" data-fig="fn-errorbar">x = 1:8;
errorbar(x, sqrt(x), 0.3*ones(1, 8))</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:stem"><code>stem</code></a></h4>
<pre class="ex" data-fig="fn-stem">n = 0:20;
stem(n, 0.85.^n .* cos(n))</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:pie"><code>pie</code></a></h4>
<pre class="ex" data-fig="fn-pie">pie([35 25 20 20], "rent, food, travel, other")</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:histogram"><code>histogram</code></a></h4>
<pre class="ex" data-fig="fn-histogram">histogram(randn(1000, 1), 30)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:boxplot"><code>boxplot</code></a></h4>
<pre class="ex" data-fig="fn-boxplot">boxplot([randn(100, 1), 1 + 2*randn(100, 1), 4*rand(100, 1)], "labels", "a, b, c")</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:violin"><code>violin</code></a></h4>
<pre class="ex" data-fig="fn-violin">violin([randn(200, 1), 1 + 0.5*randn(200, 1)], "labels", "a, b")</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:contour"><code>contour</code></a></h4>
<pre class="ex" data-fig="fn-contour">[X, Y] = meshgrid(linspace(-2, 2, 60));
contour(X, Y, X .* exp(-X.^2 - Y.^2), 12)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:contourf"><code>contourf</code></a></h4>
<pre class="ex" data-fig="fn-contourf">[X, Y] = meshgrid(linspace(-3, 3, 40));
contourf(X, Y, sin(X) .* cos(Y), 10)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:imagesc"><code>imagesc</code></a></h4>
<pre class="ex" data-fig="fn-imagesc">imagesc(magic(8))</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:imshow"><code>imshow</code></a></h4>
<pre class="ex" data-fig="fn-imshow">[X, Y] = meshgrid(linspace(-3, 3, 200));
imshow(exp(-(X.^2 + Y.^2) / 2))</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:geoplot"><code>geoplot</code></a></h4>
<pre class="ex" data-fig="fn-geoplot">geoplot([51.5 40.7], [-0.1 -74.0], "r-o")   % London to New York</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:geoscatter"><code>geoscatter</code></a></h4>
<pre class="ex" data-fig="fn-geoscatter">geoscatter([35.7 -33.9 55.8 -22.9 19.4], [139.7 151.2 37.6 -43.2 -99.1], "Basemap", "coastlines")</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:geodensityplot"><code>geodensityplot</code></a></h4>
<pre class="ex" data-fig="fn-geodensityplot">geodensityplot(45 + 5*randn(300, 1), 10 + 10*randn(300, 1)); colorbar</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:geoshow"><code>geoshow</code></a></h4>
<pre class="ex" data-fig="fn-geoshow">[lon, lat] = meshgrid(-180:2:180, 90:-2:-90);
geoshow(cos(pi*lat/180).*sin(pi*lon/90), georefpostings([-90 90], [-180 180], size(lon), "ColumnsStartFrom", "north"))</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:fill"><code>fill</code></a></h4>
<pre class="ex" data-fig="fn-fill">t = linspace(0, 2*pi, 6);
fill(cos(t), sin(t), "y", "FaceAlpha", 0.6)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:image"><code>image</code></a></h4>
<pre class="ex" data-fig="fn-image">image(magic(6))
colormap(jet(36))</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:heatmap"><code>heatmap</code></a></h4>
<pre class="ex" data-fig="fn-heatmap">heatmap("Mon, Tue, Wed", "am, pm", [3 5 2; 4 1 6])</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:surf"><code>surf</code></a></h4>
<pre class="ex" data-fig="fn-surf">[X, Y] = meshgrid(linspace(-2, 2, 40));
surf(X, Y, X .* exp(-X.^2 - Y.^2))</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:mesh"><code>mesh</code></a></h4>
<pre class="ex" data-fig="fn-mesh">[X, Y] = meshgrid(linspace(-8, 8, 40));
R = sqrt(X.^2 + Y.^2) + eps;
mesh(X, Y, sin(R) ./ R)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:quiver"><code>quiver</code></a></h4>
<pre class="ex" data-fig="fn-quiver">[X, Y] = meshgrid(-2:0.4:2);
quiver(X, Y, -Y, X)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:polarplot"><code>polarplot</code></a></h4>
<pre class="ex" data-fig="fn-polarplot">th = linspace(0, 2*pi, 400);
polarplot(th, abs(cos(3*th)))</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:semilogx"><code>semilogx</code></a></h4>
<pre class="ex" data-fig="fn-semilogx">f = logspace(-1, 2, 200);
semilogx(f, 1 ./ sqrt(1 + f.^2))</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:semilogy"><code>semilogy</code></a></h4>
<pre class="ex" data-fig="fn-semilogy">n = 0:30;
semilogy(n, 0.7.^n)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:loglog"><code>loglog</code></a></h4>
<pre class="ex" data-fig="fn-loglog">f = logspace(-1, 3, 200);
loglog(f, 1 ./ (1 + f.^2))</pre></div>
</div>`,
    },
    {
      id: "tables",
      title: "Tables & data",
      html: `
<pre>T = readtable("data/cities.csv");   % read a CSV file
head(T)                             % first rows
T.population                        % a column as a vector
big = T(T.population > 500000, :);  % rows where a condition holds
sortrows(T, "population", "descend")
G = groupsummary(T, "country", "sum", "population")
writetable(G, "summary.csv")</pre>
<p>Plot straight from columns: <code>bar(G, "country", "sum_population")</code>.
<code>summary(T)</code> describes every column. The example notebook <code>examples/data.nmd</code> shows more.</p>
<p>A table from variables, as in MATLAB: <code>id = [1; 2; 3]; g = ["a"; "b"; "a"]; T = table(id, g)</code> names its
columns <code>id</code> and <code>g</code>; <code>table(x, y, "VariableNames", ["a" "b"])</code> names them yourself.</p>
<h3>Other file formats</h3>
<p><code>readtable</code> and <code>writetable</code> also take Excel (<code>.xlsx</code>, option <code>"Sheet"</code>),
MAT (<code>.mat</code>), Parquet and Arrow/Feather files, chosen by extension.
<code>save("work.mat")</code> stores your variables in a MATLAB file and <code>load("work.mat")</code> brings them back.
<code>save("work.mat", "-v7.3")</code> writes the HDF5-based v7.3 format, which also keeps complex numbers, cells and structs;
<code>load</code> reads MAT files of any version and HDF5 files (<code>.h5</code>).</p>
<h3>Files larger than memory</h3>
<pre>info = parquetinfo("trips.parquet")     % NumRows, VariableNames, … without reading the data
T = parquetread("trips.parquet", "SelectedVariableNames", ["start" "fare"], ...
                "RowFilter", @(T) T.fare > 50)   % only these columns, only these rows
S = scantable("trips.csv", @(T) [height(T) sum(T.fare)]);   % a chunk at a time
avg = sum(S(:, 2)) / sum(S(:, 1))</pre>
<p><code>parquetread</code> reads only the selected columns from disk and applies the row filter one chunk at a time,
so only the rows you keep need to fit in memory. <code>scantable(file, fn)</code> reads a CSV or Parquet file in chunks
of 100 000 rows (<code>"ReadSize"</code>), calls <code>fn</code> on each chunk (a table) and stacks what it returns:
the rows it keeps, or partial results such as counts and sums to combine afterwards.</p>
<h3>Lazy tables: plan first, read once</h3>
<pre>L = lazytable("trips.parquet");                 % reads only the column names
L = where(L, @(T) T.fare > 50 & T.zone == "airport");
Q = groupsummary(L, "zone", "mean, max", "fare");
explain(Q)                                      % what will be read, and what skipped
S = gather(Q)                                   % now the file is read</pre>
<p>A lazy table is a query over a CSV or Parquet file. <code>where</code>, <code>select</code>, <code>head</code>, <code>tail</code>,
<code>sortrows</code>, <code>groupsummary</code>, and <code>join</code>/<code>innerjoin</code> with a table in memory add steps
without reading; <code>gather</code> runs them. Before reading, the plan reads only the columns the steps use (a filter
written as <code>T.column</code> comparisons shows which; in a CSV file the other fields of each line are skipped
unparsed), skips Parquet row groups whose minimum and maximum rule out a comparison with a constant, stops at
<code>head</code>'s rows, and groups while reading, keeping one row per group. <code>height(L)</code> counts rows;
<code>width(L)</code> and <code>colnames(L)</code> need no reading.</p>
<pre>H = gather(groupsummary(L, "pickup", "hour", "mean", "fare"))   % one row per hour (hour_pickup)
writetable(where(L, @(T) T.fare > 50), "big_fares.parquet")    % written a chunk at a time</pre>
<p>A datetime or duration column can be grouped by the <code>year</code>, <code>quarter</code>, <code>month</code>, <code>week</code>,
<code>day</code>, <code>hour</code>, <code>minute</code> or <code>second</code> it falls in, on a lazy table or one in memory; the group
column holds the start of each bin. A numeric column is grouped by bin edges: <code>groupsummary(L, "fare", [0 10 20 50],
"mean", "tip")</code> makes the bins [0, 10), [10, 20) and [20, 50], named so (in that order) in <code>disc_fare</code>;
rows outside the edges are left out. <code>writetable(L, file)</code> runs the plan and writes CSV, TSV, Parquet or Arrow
files a chunk at a time, so the result never has to fit in memory (a plan with a <code>groupsummary</code>,
<code>sortrows</code> or <code>tail</code> writes what it kept at the end).</p>
<pre>L = lazytable("trips.parquet");
A = L(L.fare > 50, ["zone" "fare"]);            % indexing like a table adds steps too
top = gather(head(sortrows(A, "fare", "descend"), 10))   % keeps only 10 rows while reading
Z = table("zone", ["airport"; "center"], "name", ["Airport"; "City center"]);
J = gather(join(tail(L, 1000), Z, "zone"))      % the last 1000 trips, with the zone names</pre>
<p><code>L(L.fare &gt; 50, :)</code> becomes a <code>where</code> step, <code>L(1:10, :)</code> a <code>head</code>, and
<code>L(:, ["a" "b"])</code> a <code>select</code>. A join reads the file a chunk at a time and joins each chunk with the
table, which stays in memory (only one side of a join can be lazy). <code>sortrows</code> followed by <code>head</code>
keeps only the first rows in sorted order while reading; <code>tail</code> keeps only the last rows, and on a Parquet
file reads only its last row groups. A <code>sortrows</code> without a <code>head</code> holds every row that comes
through, as does any step after a <code>groupsummary</code>, <code>sortrows</code> or <code>tail</code>.</p>
<h3>Dates and times</h3>
<pre class="ex">t = datetime("2024-03-01 08:00") + hours(0:6:72);
d = t(end) - t(1)          % a duration: 72:00:00
day(t(end)), weekday(t(end))
plot(t, sin(hours(t - t(1)) / 8))</pre>
<p>Dates in CSV, Parquet and Excel files become datetime columns, so <code>T(T.when > "2024-03-02", :)</code> filters by date
and plots get calendar ticks.</p>
<pre class="ex">m = datetime("2024-07-01 09:00", "TimeZone", "Europe/Amsterdam")
m.TimeZone = "America/New_York"   % the same moment: 03:00 EDT
tzoffset(m)                       % -04:00:00</pre>
<p>A datetime with a time zone is a moment in time: differences and comparisons are exact across zones and
daylight saving changes, and <code>hour</code>, <code>day</code> and <code>dateshift</code> use the local clock.</p>`,
    },
    {
      id: "linalg",
      title: "Linear algebra",
      html: `
<p>Solve systems with <code>A\\b</code> (least squares when <code>A</code> is tall), or <code>lsqminnorm</code> for the
minimum-norm solution of a rank-deficient system and <code>lsqnonneg</code> for nonnegative least squares.</p>
<pre class="ex">A = [4 1 2; 1 3 0; 2 0 5];
[Q, R, P] = qr(A);      % pivoted QR: A*P = Q*R
[L, D, p] = ldl(A, "vector");
[U, T] = schur(A)       % A = U*T*U'
norm(U*T*U' - A)</pre>
<h3>Decompositions</h3>
<p><code>lu</code>, <code>qr</code> (full, <code>qr(A, 0)</code> economy, <code>[Q, R, P]</code> pivoted), <code>chol</code>,
<code>ldl</code> (symmetric indefinite), <code>svd</code>, <code>eig</code> and <code>eig(A, B)</code>, <code>schur</code>
(real quasi-triangular, or <code>schur(A, "complex")</code>), <code>hess</code>, <code>qz</code> (generalized Schur form) and
<code>balance</code>. Spaces: <code>null</code>, <code>orth</code>, <code>rank</code>, <code>rref</code>, <code>subspace</code>.</p>
<h3>Matrix functions</h3>
<pre class="ex">A = [2 1; 0 3];
X = sqrtm(A); norm(X*X - A)
L = logm(A);  norm(expm(L) - A)
C = funm(A, @cos)</pre>
<p><code>sylvester(A, B, C)</code> solves <code>A*X + X*B = C</code>. Test matrices: <code>magic</code>, <code>hilb</code>, <code>pascal</code>,
<code>toeplitz</code>, <code>hankel</code>, <code>vander</code>, <code>compan</code>.</p>`,
    },
    {
      id: "statistics",
      title: "Statistics, sets & text",
      html: `
<p>Statistics work down the columns of a matrix (or along a vector); give a dimension to work along rows.
Percentiles, <code>mode</code>, <code>skewness</code> and <code>kurtosis</code> skip NaN; <code>sum</code>, <code>mean</code>, <code>median</code>,
<code>std</code> and <code>var</code> give NaN when there is one, unless you add <code>"omitnan"</code> (<code>mean(x, "omitnan")</code>);
<code>min</code> and <code>max</code> skip NaN unless you add <code>"includenan"</code>.</p>
<pre class="ex">rng(1);                          % repeatable random numbers
x = randn(200, 1) * 2 + 10;
[mean(x) median(x) mode(round(x))]
prctile(x, [5 50 95])
iqr(x), skewness(x), kurtosis(x)
plot(movmean(x, 20))</pre>
<h3>Regression</h3>
<pre class="ex">t = (1:20)';  y = 3 + 0.5*t + randn(20, 1);
[b, bint, r, rint, stats] = regress(y, [ones(20, 1) t])   % bint: 95% intervals
mdl = fitlm(t, y);  mdl.Coefficients                      % estimates, SE, t and p
corrcoef(t, y)
T = table("x", t, "g", repmat(["a"; "b"], 10, 1), "y", y);
mdl = fitlm(T, "y ~ x*g");  mdl.CoefficientNames          % a line per level of g: x, g_b, x:g_b</pre>
<p>Formulas use <code>+</code> (add a term), <code>-</code> (remove one; <code>- 1</code> removes the intercept),
<code>:</code> (interaction), <code>*</code> (<code>a*b</code> is <code>a + b + a:b</code>) and <code>^</code>
(<code>x^2</code> is <code>x + x^2</code>). Text variables are categorical; <code>"CategoricalVars"</code> makes numeric ones so.</p>
<h3>Distributions and special functions</h3>
<pre class="ex">tinv(0.975, 10)        % critical t value for a 95% interval
1 - normcdf(1.96)      % upper tail
chi2inv(0.95, 2), binopdf(0:3, 3, 0.5)
gamma(0.5)^2, besselj(0, 2.4048), nchoosek(10, 3)</pre>
<h3>Sets</h3>
<pre class="ex">[c, ia, ic] = unique([3 1 2 3 1])      % c = a(ia), a = c(ic)
unique([3 1 2 3 1], "stable")
[tf, loc] = ismember(["b" "x"], ["a" "b" "c"])
union([1 3], [2 3]), intersect({'a', 'b'}, {'b', 'c'}), setdiff(1:6, [2 4])</pre>
<h3>Grouped data and tests</h3>
<pre class="ex">accumarray([1; 2; 1; 3], [10; 20; 30; 40])     % sums per index: [40; 20; 40]
histc([1 2 2 3 5], 1:5)                          % counts per bin
g = [1 1 1 2 2 2];  x = [5.1 4.9 5.3 6.2 6.0 6.4]';
[m, sem, n] = grpstats(x, g)                     % mean, standard error, count per group
[h, p, ci] = ttest2(x(1:3), x(4:6))              % equal means? h = 1 rejects at 5 %
p = anova1(x, g, "off")                          % one-way ANOVA
p = ranksum(x(1:3), x(4:6))                      % rank sum test: 0.1 (exact)
p = signrank(x - 5)                              % signed rank test of the median 5
y = [1 3 4 6 5 7 10 12]';  A = [1 1 1 1 2 2 2 2]';  B = [1 1 2 2 1 1 2 2]';
p = anovan(y, {A, B}, "Model", "interaction", "Varnames", {"A", "B"})   % two-way ANOVA</pre>
<p>They take numbers, text (strings, string arrays, cell arrays of text), matrix rows with <code>"rows"</code>, and table rows.</p>
<h3>Formatted text</h3>
<pre class="ex">compose("%.2f", [pi exp(1)])                     % ["3.14" "2.72"]: one string per value
compose("%d: %s", [1; 2], ["a"; "b"])            % ["1: a"; "2: b"]: one per row
C = textscan("a,1\\nb,2", "%s %f", "Delimiter", ",");
C{1}, C{2}                                       % {'a'; 'b'} and [1; 2]
fid = fopen("data.txt");  C = textscan(fid, "%f %f", "HeaderLines", 1);  fclose(fid);</pre>
<h3>Files, line by line</h3>
<pre class="ex">fid = fopen("out.txt", "w");                     % "r" read, "w" write, "a" append
fprintf(fid, "%d,%.2f\\n", [1:3; rand(1, 3)]);   % one line per column
fclose(fid);
fid = fopen("out.txt");
while true
  s = fgetl(fid);                                % -1 at the end of the file
  if ~ischar(s), break; end
  disp(s)
end
fclose(fid);
p = fullfile("data", "2024", "run.csv")          % data/2024/run.csv
[folder, name, ext] = fileparts(p)               % "data/2024", "run", ".csv"</pre>
<p><code>fopen</code> gives -1 when a file cannot be opened; <code>[fid, msg] = fopen(…)</code> says why.
1 and 2 are the output and error output, so <code>fprintf(1, …)</code> prints.</p>
<h3>JSON</h3>
<pre class="ex">s = jsondecode('{"name": "Ada", "scores": [1, 2.5], "tags": ["a", "b"]}')
s.scores                                         % [1; 2.5]: a column of numbers
jsonencode(struct("x", [1 2 3], "ok", true))      % {"x":[1,2,3],"ok":true}
jsonencode(magic(3), "PrettyPrint", true)</pre>
<p>Objects become structs (keys made valid field names), arrays of numbers columns, arrays of equal-length arrays matrices,
arrays of objects with the same keys struct arrays, other arrays cells; <code>null</code> is <code>[]</code>, or NaN among numbers.
<code>jsonencode</code> writes NaN and Inf as <code>null</code>.</p>
<p><code>textscan</code> uses the format again and again until the text ends: <code>%f</code> and <code>%d</code> read numbers,
<code>%s</code> words, <code>%q</code> quoted text, <code>%*f</code> skips a field. Options include <code>"Delimiter"</code>,
<code>"HeaderLines"</code>, <code>"CommentStyle"</code>, <code>"TreatAsEmpty"</code> and <code>"CollectOutput"</code>.</p>
<h3>Regular expressions</h3>
<pre class="ex">regexp('x=12, y=345', '\\d+', 'match')
tok = regexp('key=value', '(\\w+)=(\\w+)', 'tokens', 'once')
n = regexp('2024-03-01', '(?<year>\\d+)-(?<month>\\d+)', 'names')
regexprep('hello world', '(\\w+) (\\w+)', '$2 $1')</pre>
<p>MATLAB's syntax: lookaround, backreferences, named tokens and the word anchors <code>\\&lt;</code> and <code>\\&gt;</code>.
Positions count characters from 1.</p>`,
    },
    {
      id: "symbolic",
      title: "Symbolic math",
      html: `
<pre class="ex">syms x a
f = x^3 - 4*x
diff(f, x)
int(x*exp(x), x)
solve(x^2 - 2*x - 1 == 0, x)
factor(x^4 + 4)</pre>
<p>Numbers stay exact (<code>sym(1)/3</code> is <code>1/3</code>). Use <code>subs</code> to substitute,
<code>double</code> or <code>vpa</code> for numbers, and <code>matlabFunction</code> to get a numeric function.</p>
<figure class="help-shot"><img src="help/app-symbolic.png" alt="Symbolic results in a notebook" loading="lazy"><figcaption>Symbolic results in a notebook are typeset as math, next to text cells with formulas.</figcaption></figure>
<pre class="ex">syms x
show("\\frac{d}{dx}\\sin^2 x", diff(sin(x)^2, x))</pre>
<p><code>show</code> typesets a result; <code>latex(f)</code> gives its LaTeX source.
Rational functions of <code>s</code> convert to transfer functions with <code>tf(f)</code>.</p>
<pre class="ex">syms y(t)
dsolve(diff(y, t, 2) + y == 0, y(0) == 1)
S = solve([x^2 + a^2 == 25, x - a == 1], [x a])
limit(exp(x + exp(-x)) - exp(x), x, Inf)
gradient(x^2*a, [x a])</pre>
<p>Systems return a struct (<code>S.x</code>), or one column per unknown with
<code>[xs, as] = solve(...)</code>. <code>syms f(x, y)</code> declares an unknown function of
several variables.</p>
<pre class="ex">syms x a s
S = solve(sin(x) == 0, x, "ReturnConditions", true)
[xs, as, params, conds] = solve(x^2 + a^2 == 1, [x a], "ReturnConditions", true)
ilaplace(atan(1/s)), ilaplace(1/sqrt(s + 1))
sym("123456789012345678901234567890")^2</pre>
<p><code>"ReturnConditions", true</code> gives every solution: periodic equations get an integer
parameter (<code>pi*k</code> with the condition <code>in(k, 'integer')</code>), and a system with
infinitely many solutions is solved in terms of parameters <code>z</code>, <code>z1</code>, ….
<code>"PrincipalValue", true</code> keeps one solution. Exact numbers have no size limit.
Inverting <code>sqrt</code>, <code>log</code> or <code>asin</code> adds the condition the other side must meet
(<code>sqrt(x) == a</code> needs <code>0 &lt;= real(a)</code>).</p>
<pre class="ex">syms u(x, t) k L s
ilaplace(1/sqrt(s^2 + 1)), laplace(sinint(t)), diff(besselj(0, x), x)
pdsolve(diff(u, t) == k*diff(u, x, 2))
[un, n, cond] = pdsolve(diff(u, t) == k*diff(u, x, 2), u(0, t) == 0, u(L, t) == 0)</pre>
<p>Bessel functions (<code>besselj</code>, <code>bessely</code>, <code>besseli</code>, <code>besselk</code>) and
<code>sinint</code>/<code>cosint</code> work on symbols as well as numbers. <code>pdsolve</code> separates the
variables of heat, wave and Laplace equations; with zero boundary values at both ends it gives
the <code>n</code>-th mode.</p>
<pre class="ex">syms u(x, t) k
w = pdsolve(diff(u, t) == diff(u, x, 2), u(0, t) == 0, u(1, t) == 0, u(x, 0) == x*(1 - x))
double(subs(w, [x t], [0.3 0.01])), symsum(1/k^2, k, 1, Inf), double(ans)
int(exp(x)*log(x) + exp(x)/x, x), int(1/(2 + cos(x)), x, 0, 2*pi)</pre>
<p>With an initial condition (and a velocity for the wave equation) <code>pdsolve</code> gives the
whole solution: a finite sum when the data are modes, otherwise a Fourier series written with
<code>symsum</code>, which <code>double</code> adds up. <code>symsum</code> gives closed forms for polynomial and
geometric terms (<code>symsum(k*2^k, k, 0, n)</code>), rational terms (they telescope, or give
<code>harmonic(n)</code> for <code>1/k</code>), terms with <code>factorial</code> and <code>nchoosek</code> by Gosper's algorithm
(<code>symsum(k*factorial(k), k, 0, n)</code> is <code>factorial(n + 1) - 1</code>, also to <code>Inf</code>), definite
binomial sums by Zeilberger's algorithm (<code>symsum(nchoosek(n, k)^2, k, 0, n)</code> is <code>nchoosek(2*n, n)</code>), <code>x^k/factorial(k)</code>
(<code>exp(x)</code>) and <code>1/k^2</code>, <code>1/k^4</code>, … (<code>pi^2/6</code>). <code>int</code> says when an integral such as
<code>exp(x)/x</code> has no elementary antiderivative.</p>
<p>For integrands built from <code>exp</code>, <code>log</code> and <code>atan</code> (nested to any depth, with
rational functions of <code>x</code>) <code>int</code> runs the Risch algorithm: it finds an antiderivative when
one exists, or proves that none does (<code>int(x^x)</code>, <code>int(log(log(x)))</code>,
<code>int(exp(x)*log(x))</code> report "it has no elementary antiderivative"). <code>sin</code>, <code>cos</code>
and <code>tan</code> are part of it too (<code>int(x^2*exp(x)*cos(x))</code>; <code>sin(x^2)</code> is proved not
elementary), with symbolic parameters a proof holds for generic values and names its conditions
(<code>int(exp(a*x^3))</code>: "the proof assumes a ≠ 0"), and a residue polynomial of degree three or
more that the other methods cannot split gives a <code>rootsum(p, z, g)</code>, the sum of <code>g</code> over
the roots <code>z</code> of <code>p</code> (<code>double</code> evaluates it; it also takes the place of numeric
roots, as in <code>int(x/(x^4 + x + 1))</code>). <code>asin</code>, <code>acos</code> and <code>sqrt(1 - u^2)</code> of a
linear <code>u</code> are handled through <code>u = sin(θ)</code> (<code>int(asin(x)^2)</code>; <code>asin(x)/x</code> and
<code>atan(x)/x</code> are proved not elementary); so are square roots of quadratics such as
<code>sqrt(x^2 + 1)</code> (answers with <code>log(x + sqrt(x^2 + 1))</code>; <code>exp(x)/sqrt(x^2 + 1)</code> is
proved not elementary) and <code>asin(x^2)</code>-type arguments. Other radicals of one base go through
the algebraic Risch algorithm: <code>int(1/(x*sqrt(x^3 + 1)))</code> gives a logarithm,
<code>int(x^(1/3)/(x + 1))</code> and <code>int(sqrt((x + 1)/(x - 1)))</code> are rational after a substitution, and
elliptic integrals such as <code>int(1/sqrt(x^3 + 1))</code> or <code>int(sqrt(1 - x^4))</code> are proved not
elementary. Square roots of two or three different bases are split into parts with one root each
(<code>int(1/(sqrt(x) + sqrt(x + 1)))</code>). Cube, fourth and sixth roots get logarithms and
<code>atan</code> terms when the residues sit at rational points (<code>int(1/(x*(x^2 + 1)^(1/3)))</code>). Nested
radicals and radicals mixed with <code>exp</code>/<code>log</code> are outside it.</p>
<pre class="ex">syms x
int(x^x*(log(x) + 1), x), int((exp(x) + 1)/(exp(x) + x), x)
int(log(log(x))/x, x), int(exp(x)/(1 + exp(2*x)), x)</pre>
<pre class="ex">syms x
assume(x > 3); solve(x^2 == 16, x), simplify(abs(x - 3))
assume(x, "clear"); int(1/(1 + tan(x)^2), x, 0, pi)
factorial(sym(30)), limit((1 + x)^(1/x), x, 0)</pre>
<p>Assumptions can bound a symbol (<code>assume(x &gt; 3)</code>, <code>assumeAlso(x &lt; 10)</code>);
<code>solve</code> drops roots outside the bounds. Results of <code>int</code>, <code>solve</code> and
<code>limit</code> are checked numerically (by quadrature, by substituting the roots, by values near
the point) before they are returned, and a definite integral across a pole reports the pole.</p>`,
    },
    {
      id: "optimization",
      title: "Optimization & root finding",
      html: `
<p>The solvers follow MATLAB's: each takes a function handle and a start point and returns
<code>[x, fval, exitflag, output]</code>. An <code>exitflag</code> above 0 means success, 0 that a limit was
reached, below 0 that something failed; <code>output.message</code> says what happened.</p>
<pre class="ex">x = fzero(@(x) x.^3 - 2*x - 5, 2)          % a root near 2
x = fzero(@cos, [1 2])                      % a root in a bracket
[x, fval] = fminbnd(@(x) x.^3 - 2*x, 0, 2)  % minimum on an interval</pre>
<h3>Unconstrained minimization</h3>
<pre class="ex">rb = @(x) 100*(x(2) - x(1)^2)^2 + (1 - x(1))^2;
[x, fval, flag, out] = fminsearch(rb, [-1.2 1])   % no derivatives (Nelder–Mead)
x = fminunc(rb, [-1.2; 1])                         % quasi-Newton (BFGS)</pre>
<p>With <code>optimoptions("fminunc", "SpecifyObjectiveGradient", true)</code> the function returns
<code>[f, g]</code> and no finite differences are needed.</p>
<h3>Equations and curve fitting</h3>
<pre class="ex">F = @(x) [2*x(1) - x(2) - exp(-x(1)); -x(1) + 2*x(2) - exp(-x(2))];
x = fsolve(F, [-5; -5])
xd = 0:0.5:5; yd = 3*exp(-0.7*xd) + 0.5 + 0.02*randn(size(xd));
p = lsqcurvefit(@(p, x) p(1)*exp(-p(2)*x) + p(3), [1 1 0], xd, yd)</pre>
<p><code>lsqnonlin(F, x0, lb, ub)</code> minimizes <code>sum(F(x).^2)</code>; <code>lsqnonneg(C, d)</code> solves
<code>C*x ≈ d</code> with <code>x &gt;= 0</code>.</p>
<h3>Constraints</h3>
<p>Constraints are given as <code>A*x &lt;= b</code>, <code>Aeq*x = beq</code>, <code>lb &lt;= x &lt;= ub</code> and,
for <code>fmincon</code>, <code>[c, ceq] = nonlcon(x)</code> with <code>c &lt;= 0</code>, <code>ceq = 0</code>.
Use <code>[]</code> for any that are absent. The fifth output, <code>lambda</code>, holds the Lagrange multipliers.</p>
<pre class="ex">x = linprog([-3 -5], [1 0; 0 2; 3 2], [4 12 18], [], [], [0 0], [])
x = quadprog([1 -1; -1 2], [-2; -6], [1 1; -1 2; 2 1], [2; 2; 3])
x = fmincon(rb, [0 0], [], [], [], [], [], [], @(x) deal(x(1)^2 + x(2)^2 - 1, []))
x = intlinprog([-1; -2], [1 2], [2 1; 1 2], [4; 4], [], [], [0; 0], [])     % whole numbers: [0; 2]
x = fminimax(@(x) [x^2; (x - 2)^2], 0)                                      % smallest worst case: 1
x = fgoalattain(@(x) [x(1)^2 + x(2)^2; (x(1) - 2)^2 + x(2)^2], [0; 0], [0; 0], [1; 1])</pre>
<h3>Options</h3>
<p><code>optimset("TolX", 1e-8, "Display", "iter")</code> uses the classic names, <code>optimoptions("fminunc",
"StepTolerance", 1e-8)</code> the newer ones; every solver reads both. <code>Display</code> is
<code>"notify"</code> by default (a message only when a solver fails); <code>"iter"</code> prints progress and
<code>"final"</code> the exit message. <code>OutputFcn</code> is called as <code>stop = f(x, optimValues, state)</code>
and stops the solver by returning true.</p>`,
    },
    {
      id: "numerics",
      title: "Fitting, interpolation & ODEs",
      html: `
<h3>Fitting</h3>
<pre class="ex" data-fig="fit">x = 0:0.5:5;
y = 2*x.^2 - 3*x + 1 + 0.3*randn(size(x));
[p, S] = polyfit(x, y, 2)      % coefficients, highest power first
[yfit, delta] = polyval(p, x, S);  % fit and prediction error
plot(x, y, "o", x, yfit, "-")</pre>
<p><code>[p, S, mu] = polyfit(x, y, n)</code> centers and scales x for high degrees; pass <code>mu</code> on to <code>polyval</code>.
Polynomial algebra: <code>conv</code>, <code>deconv</code>, <code>polyder</code>, <code>polyint</code>, <code>roots</code>, <code>poly</code>, and
<code>[r, p, k] = residue(b, a)</code> for partial fractions.</p>
<h3>Interpolation</h3>
<pre class="ex" data-fig="interp">x = 0:5;  y = [0 1 0 2 1 3];
xq = 0:0.05:5;
plot(x, y, "o", xq, interp1(x, y, xq), xq, interp1(x, y, xq, "spline"), xq, pchip(x, y, xq))
legend(["data", "linear", "spline", "pchip"])</pre>
<p><code>interp1</code> methods: linear, nearest, previous, next, spline, pchip, makima; outside the data the result is NaN unless
you add <code>"extrap"</code> or a value. <code>pp = spline(x, y)</code> returns a piecewise polynomial for <code>ppval</code>.
Gridded data: <code>interp2(X, Y, V, Xq, Yq, method)</code>, or <code>F = griddedInterpolant(x, v)</code> and then <code>F(xq)</code>.
In three or more dimensions, <code>interp3</code> takes meshgrid arrays and <code>interpn</code> ndgrid arrays (or grid vectors);
both offer linear, nearest, cubic, spline and makima, and NaN (or a value you give) outside the grid.</p>
<pre class="ex">[X, Y, Z] = ndgrid(0:4);  V = X.^2 + Y - Z;
interpn(X, Y, Z, V, 1.5, 2, 0.5)               % linear: 4
interpn(X, Y, Z, V, 1.5, 2, 0.5, "spline")     % exact for polynomials: 3.75
F = griddedInterpolant({0:4, 0:4, 0:4}, V);  F([1.5 2 0.5; 3 3 3])</pre>
<h3>Integrals</h3>
<pre class="ex">integral(@(x) exp(-x.^2), -Inf, Inf)    % sqrt(pi)
integral2(@(x, y) x.*y, 0, 1, 0, @(x) x)  % y from 0 to x
cumtrapz(0:0.1:1, (0:0.1:1).^2)</pre>
<p>The integrand gets a vector x, so write it with <code>.*</code>, <code>./</code> and <code>.^</code>
(or set <code>"ArrayValued", true</code>). Options: <code>"AbsTol"</code>, <code>"RelTol"</code>, <code>"Waypoints"</code>.</p>
<h3>Differential equations</h3>
<pre class="ex" data-fig="ode">f = @(t, y) [y(2); (1 - y(1)^2)*y(2) - y(1)];   % van der Pol
[t, y] = ode45(f, [0 20], [2; 0]);
plot(t, y(:, 1))</pre>
<pre class="ex">opts = odeset("RelTol", 1e-6, "AbsTol", 1e-9);
stiff = @(t, y) [y(2); 1000*(1 - y(1)^2)*y(2) - y(1)];
[t, y] = ode15s(stiff, [0 3000], [2; 0], opts);
plot(t, y(:, 1))</pre>
<p><code>ode45</code>, <code>ode23</code> and <code>ode113</code> (variable-order Adams, efficient at tight tolerances) are for non-stiff problems; <code>ode15s</code> and <code>ode23s</code> for stiff ones (also with a
<code>"Mass"</code> matrix and an optional <code>"Jacobian"</code>). An <code>"Events"</code> function
<code>[value, isterminal, direction] = f(t, y)</code> finds when value crosses zero; <code>[t, y, te, ye, ie] = ode45(...)</code>
returns them. <code>sol = ode45(...)</code> gives a struct for <code>deval(sol, t)</code>.</p>
<h3>Differential-algebraic equations</h3>
<p>Equations where some unknowns have no derivative (a constraint, a balance, a conservation law) are
differential-algebraic. Give <code>ode15s</code> a singular <code>"Mass"</code>: a zero row makes that equation
algebraic, and the algebraic components of <code>y0</code> are corrected to fit at the start.</p>
<pre class="ex">% Robertson kinetics, the third equation the conservation law
f = @(t, y) [-0.04*y(1) + 1e4*y(2)*y(3); 0.04*y(1) - 1e4*y(2)*y(3) - 3e7*y(2)^2; y(1) + y(2) + y(3) - 1];
opts = odeset("Mass", diag([1 1 0]), "RelTol", 1e-6, "AbsTol", [1e-8 1e-12 1e-8]);
[t, y] = ode15s(f, [0 40], [1; 0; 0], opts);</pre>
<p><code>ode15i</code> takes the fully implicit form <code>F(t, y, yp) = 0</code> and initial values that satisfy it;
<code>decic</code> finds them, keeping the components you fix (1) and changing the others as little as possible.
Both use variable-order BDF formulas (orders 1–5, <code>"MaxOrder"</code>) and suit index-1 problems.</p>
<pre class="ex">% the pendulum angle with the rod tension F as an algebraic unknown
F = @(t, y, yp) [yp(1) - y(2); yp(2) + sin(y(1)); y(3) - cos(y(1)) - y(2)^2];
[y0, yp0] = decic(F, 0, [1; 0; 0], [1; 1; 0], [0; 0; 0], [0; 0; 0]);
[t, y] = ode15i(F, [0 10], y0, yp0);
plot(t, y)</pre>`,
    },
    {
      id: "pdes",
      title: "Sparse matrices & PDEs",
      html: `
<h3>Sparse matrices</h3>
<p>A sparse matrix stores only its non-zeros. Build one with <code>sparse(i, j, v, m, n)</code> (duplicates are summed),
<code>speye</code>, <code>spdiags</code> or <code>sparse(A)</code>; <code>full</code> converts back. Sparse matrices keep their form through
<code>+ - * .* '</code>, scaling, indexing, <code>kron</code>, <code>diag</code>, <code>tril</code>/<code>triu</code> and <code>sum</code>;
a sparse times a full matrix is full. <code>A\\b</code> factors a sparse <code>A</code> with a sparse Cholesky (symmetric, positive
diagonal), LU (square) or QR (tall, least squares). Other functions see the full matrix.
Complex sparse matrices (<code>A + 1i*B</code>, <code>sparse(Z)</code>, <code>sparse(i, j, v)</code> with complex v) keep their form through the same
operations and <code>real</code>, <code>imag</code>, <code>conj</code>, <code>abs</code>, <code>find</code>; <code>A\\b</code> solves the equivalent real system
[Re −Im; Im Re]. <code>pcg</code> (Hermitian A), <code>gmres</code>, <code>bicgstab</code>, <code>minres</code>, <code>lsqr</code> and <code>eigs</code>
(also with a complex sigma) take complex matrices the same way; preconditioners may be complex matrices, but not function handles.</p>
<pre class="ex" data-fig="sparse-poisson">n = 60; h = 1/(n+1); e = ones(n, 1);
T = spdiags([-e 2*e -e], -1:1, n, n) / h^2;   % -d²/dx²
A = kron(speye(n), T) + kron(T, speye(n));    % -∇² on an n×n grid
nnz(A)
[X, Y] = meshgrid((1:n)*h);
u = A \\ (2*pi^2*sin(pi*X(:)).*sin(pi*Y(:)));   % exact: sin(πx) sin(πy)
contourf(X, Y, reshape(u, n, n))</pre>
<p><code>numgrid("S", n)</code> numbers the points of a square (also <code>"L"</code>, <code>"D"</code>, <code>"C"</code>) and <code>delsq(G)</code> gives the
5-point Laplacian on them; <code>gallery("poisson", n)</code> and <code>gallery("tridiag", n)</code> are shortcuts.</p>
<h3>Iterative solvers and a few eigenvalues</h3>
<p><code>pcg</code> (symmetric positive definite), <code>gmres</code> and <code>bicgstab</code> take MATLAB's arguments
<code>(A, b, tol, maxit, M1, M2, x0)</code> (<code>gmres</code> has <code>restart</code> third) and return
<code>[x, flag, relres, iter, resvec]</code>. A and the preconditioner may be function handles. <code>minres</code> solves
symmetric indefinite systems (saddle points) and <code>lsqr</code> least-squares problems with any m×n A (a function handle takes
<code>afun(x, "notransp")</code> and <code>afun(x, "transp")</code>). Incomplete factorizations make good preconditioners:
<code>L = ichol(A)</code>, <code>[L, U] = ilu(A)</code> without fill-in, or with threshold dropping:
<code>ichol(A, struct("type", "ict", "droptol", 1e-3))</code>, <code>ilu(A, struct("type", "crout", "droptol", 1e-3))</code>
(smaller droptol: more fill-in, fewer iterations).</p>
<pre class="ex">b = ones(n^2, 1);
L = ichol(A);
[x, flag, relres, iter] = pcg(A, b, 1e-8, 500, L, L')
d = eigs(A, 4, "smallestabs")   % ≈ π²·[2 5 5 8]
s = svds(A, 3)</pre>
<p><code>eigs(A, k, sigma)</code>: sigma <code>"largestabs"</code> (default), <code>"smallestabs"</code>, <code>"largestreal"</code>,
<code>"smallestreal"</code> or a number (eigenvalues nearest it, by shift-invert with a sparse LU).
<code>eigs(K, M, k, sigma)</code> solves the generalized problem K·x = λ·M·x (Lanczos in the M inner product when K is
symmetric and M positive definite), and <code>eigs(afun, n, k, sigma)</code> takes a function: <code>afun(x)</code> = A·x, or
(A − σI)\\x when sigma is a number or <code>"smallestabs"</code>; add <code>"IsFunctionSymmetric", true</code> for a symmetric A.</p>
<pre class="ex">n = 200; h = 1/(n+1); e = ones(n, 1);
K = spdiags([-e 2*e -e], -1:1, n, n)/h;      % stiffness of linear elements
M = spdiags([e 4*e e], -1:1, n, n)*h/6;      % mass
sqrt(eigs(K, M, 3, "smallestabs"))/pi        % ≈ 1, 2, 3</pre>
<h3>1-D PDEs with pdepe</h3>
<p><code>sol = pdepe(m, pdefun, icfun, bcfun, xmesh, tspan)</code> solves
c·u<sub>t</sub> = x<sup>−m</sup>(x<sup>m</sup>f)<sub>x</sub> + s for x in [a, b] (m = 0 slab, 1 cylinder, 2 sphere), with
<code>[c, f, s] = pdefun(x, t, u, dudx)</code>, <code>u0 = icfun(x)</code> and boundary conditions p + q·f = 0 from
<code>[pl, ql, pr, qr] = bcfun(xl, ul, xr, ur, t)</code> (q = 0 fixes u). c = 0 makes an equation elliptic.
<code>sol(i, j, k)</code> is component k at <code>tspan(i)</code> and <code>xmesh(j)</code>.</p>
<pre class="ex" data-fig="pdepe">x = linspace(0, 1, 41); t = linspace(0, 0.5, 26);
sol = pdepe(0, @(x,t,u,dudx) deal(1, dudx, 0), @(x) sin(pi*x), ...
            @(xl,ul,xr,ur,t) deal(ul, 0, ur, 0), x, t);
max(max(abs(sol - exp(-pi^2*t') * sin(pi*x))))   % exact: exp(-π²t) sin(πx)
surf(x, t, sol)</pre>
<p><code>pdeval(m, xmesh, sol(i, :, k), xout)</code> interpolates a solution. Options from <code>odeset</code>: RelTol, AbsTol,
MaxStep, InitialStep and Events. For m &gt; 0 pdefun is evaluated at MATLAB's ξ-points, so steady solutions such as ln r
(m = 1) and 1/r (m = 2) are exact on any mesh. An events function <code>[value, isterminal, direction] = ev(m, t, xmesh, umesh)</code>
sees the solution at the mesh points; <code>[sol, tsol, sole, te, ie] = pdepe(…)</code> returns what it found.</p>
<pre class="ex">ev = @(m, t, xmesh, u) deal(u(21) - 0.5, 1, -1);      % centre cools to 0.5: stop
[sol, tsol, sole, te] = pdepe(0, @(x,t,u,dudx) deal(1, dudx, 0), @(x) sin(pi*x), ...
    @(xl,ul,xr,ur,t) deal(ul, 0, ur, 0), linspace(0, 1, 41), linspace(0, 1, 21), odeset("Events", ev));
te                                                   % ≈ log(2)/π²</pre>
<h3>2-D finite elements</h3>
<p>Equations m·u<sub>tt</sub> + d·u<sub>t</sub> − ∇·(c∇u) + a·u = f on 2-D regions, in the style of MATLAB's PDE Toolbox:
a model from <code>createpde()</code> holds the geometry, mesh, coefficients and boundary conditions (it is a handle: copies
share it). Geometry comes from <code>decsg(gd, sf, ns)</code> (circles, polygons, rectangles and ellipses joined by a set
formula such as <code>"R1-C1"</code>; shapes may be nested or apart, not crossing) and <code>geometryFromEdges</code>.
<code>generateMesh(model, "Hmax", h)</code> makes a Delaunay mesh of quadratic (default) or <code>"GeometricOrder", "linear"</code>
triangles, curved edges followed exactly.</p>
<ul>
<li><code>specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1)</code> — numbers, or functions
<code>@(location, state)</code> of <code>location.x</code>, <code>.y</code>, <code>.subdomain</code> and <code>state.u</code>,
<code>.ux</code>, <code>.uy</code>, <code>.time</code> (vectors); c may be 2×2 (<code>[c11 c21 c12 c22]</code>); <code>"Face", k</code> for one face.</li>
<li><code>applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", 0)</code>; Neumann/Robin n·(c∇u) + q·u = g with
<code>"neumann", "Edge", k, "g", g, "q", q</code>. Edges without a condition are insulated.</li>
<li><code>result = solvepde(model)</code> for static problems; with <code>setInitialConditions(model, u0)</code> (and u'(0) for
m ≠ 0) <code>solvepde(model, tlist)</code> integrates in time (L-stable third-order SDIRK with an embedded error estimate; <code>model.SolverOptions</code>).
<code>result.NodalSolution</code>, <code>XGradients</code>, <code>YGradients</code>; <code>interpolateSolution</code>,
<code>evaluateGradient</code>.</li>
<li>Structures and fields use the same general form. Elasticity: <code>createpde(2)</code> or <code>createpde(3)</code> for the
displacements with <code>"c", elasticityC(E, nu, "plane-stress")</code> (or <code>"plane-strain"</code>; 3-D: <code>elasticityC(E, nu)</code>),
a body force as f, a traction σ·n as <code>"neumann"</code> g, symmetry planes by <code>"dirichlet"</code> with
<code>"EquationIndex"</code>; stresses from <code>evaluateGradient</code>. Electrostatics: −∇·(ε∇V) = ρ with c = ε, conductors as
Dirichlet edges, surface charge as g; the field is −∇V. The function pages of <code>elasticityC</code> and <code>solvepde</code> work
a plate with a hole (Kirsch), a twisted shaft and a coaxial cable against their formulas.</li>
<li><code>solvepdeeig(model, [lo hi])</code> finds the eigenvalues of −∇·(c∇u) + a·u = λ·d·u in a range, or with m ≠ 0
(and d = 0) the λ ≥ 0 of −∇·(c∇u) + a·u = λ²·m·u: natural frequencies.</li>
<li><code>result = adaptmesh(model)</code> solves a static problem while refining the mesh where a residual error indicator
is large (longest-edge bisection; <code>"Ngen"</code>, <code>"Maxt"</code>, <code>"Tripick"</code>, <code>"Par"</code>, <code>"Toler"</code>); the refined mesh
becomes <code>model.Mesh</code>. Nonlinear problems (coefficients that depend on u) work too: each round's solution is the first
guess on the refined mesh (<code>"Toln"</code>, <code>"MaxIter"</code>, <code>"Init"</code>).</li>
<li><code>pdegplot(model, "EdgeLabels", "on")</code>, <code>pdemesh(model)</code>, <code>pdeplot(model, "XYData", u)</code> (also
<code>"ZData"</code>, <code>"Contour", "on"</code>, <code>"Mesh", "on"</code>).</li>
</ul>
<pre class="ex" data-fig="fem-hole">model = createpde();
gd = [3 4 -1 1 1 -1 -1 -1 1 1; 1 0 0 0.4 0 0 0 0 0 0]';   % a square with a round hole
geometryFromEdges(model, decsg(gd, "R1-C1", ["R1"; "C1"]'));
generateMesh(model, "Hmax", 0.15);
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
applyBoundaryCondition(model, "dirichlet", "Edge", 1:model.Geometry.NumEdges, "u", 0);
result = solvepde(model);
pdeplot(model, "XYData", result.NodalSolution, "Contour", "on")</pre>
<pre class="ex" data-fig="fem-adapt">model = createpde();
geometryFromEdges(model, decsg([2 6 -1 0 0 1 1 -1 -1 -1 0 0 1 1]', "L", 'L'));   % an L-shape
generateMesh(model, "Hmax", 0.5, "GeometricOrder", "linear");
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
applyBoundaryCondition(model, "dirichlet", "Edge", 1:model.Geometry.NumEdges, "u", 0);
result = adaptmesh(model, "Ngen", 8);    % refines towards the reentrant corner
pdemesh(model)</pre>
<p><b>Systems.</b> <code>createpde(N)</code> solves N coupled equations. Coefficients are then matrices: c as 1, N, 2N, 3N, 4N,
N(N+1)/2, N² or 4N² values per point (MATLAB's forms; block (i, j) couples ∇u<sub>j</sub> into equation i), a, d, m (and q, h)
as 1, N, N(N+1)/2 (symmetric, upper triangle by columns) or N² values, f and g as N-vectors; functions return them as
rows. Boundary conditions take <code>"EquationIndex", k</code> to apply to some equations only, and <code>"mixed"</code>
gives a Dirichlet condition on the EquationIndex equations and a Neumann one on the rest. Results are Np×N
(<code>NodalSolution(:, k)</code>), Np×N×Nt in time; <code>interpolateSolution(result, x, y, iU[, iT])</code>.</p>
<pre class="ex" data-fig="fem-system">model = createpde(2);
geometryFromEdges(model, decsg([3 4 0 1 1 0 0 0 1 1]', "R1", 'R1'));
generateMesh(model, "Hmax", 0.1);
% −Δu₁ + u₂ = 10,  −0.1·Δu₂ − u₁ + u₂ = 0  (a = [0 1; −1 1], column by column)
specifyCoefficients(model, "m", 0, "d", 0, "c", [1; 0.1], "a", [0; -1; 1; 1], "f", [10; 0]);
applyBoundaryCondition(model, "dirichlet", "Edge", 1:4, "u", [0; 0]);
result = solvepde(model);
pdeplot(model, "XYData", result.NodalSolution(:, 2), "Contour", "on")</pre>
<p>The legacy functions <code>initmesh</code>, <code>refinemesh</code> and <code>assema</code> work on <code>[p, e, t]</code> arrays (scalar
equations).</p>
<p><b>3-D.</b> <code>model.Geometry = multicuboid(W, D, H)</code>, <code>multicylinder(R, H)</code>, <code>multisphere(R)</code> or
<code>importGeometry(model, "part.stl")</code> (any closed, connected triangle surface, ASCII or binary STL) make a 3-D model with one cell.
<code>generateMesh</code> fills it with tetrahedra, quadratic (10-node, midside nodes on curved faces) unless <code>"GeometricOrder", "linear"</code>:
the three solids get structured meshes, imported ones a Delaunay mesh with quality refinement. Faces of an STL geometry are split where
neighbouring triangles meet at more than 30°, numbered in file order; every STL vertex becomes a mesh node, so an Hmax near the STL's
edge length gives the best-shaped mesh. Boundary conditions name faces (<code>"Face", ids</code>: block 1 bottom,
2 top, 3 y = −D/2, 4 x = W/2, 5 y = D/2, 6 x = −W/2; cylinder 1 bottom, 2 top, 3 side; sphere 1). Everything else works as in 2-D:
systems (<code>createpde(N)</code>, <code>EquationIndex</code>), m ≠ 0 and the λ² eigenproblem, coefficients as functions of location
(<code>.x</code>, <code>.y</code>, <code>.z</code>) and state (<code>.u</code>, <code>.ux</code>, <code>.uy</code>, <code>.uz</code>). c takes 1, 3 (diagonal),
6 (symmetric: c11 c12 c22 c13 c23 c33) or 9 values per equation, or N², 9N² for coupling. <code>interpolateSolution(result, x, y, z[, iU][, iT])</code>
and <code>evaluateGradient</code> (three outputs; <code>ZGradients</code> in the result).
<code>pdeplot3D(model, "ColorMapData", u)</code> colours the outside of the solid by a value per node (also
<code>pdeplot3D(result.Mesh, …)</code>; <code>"SliceX"</code>, <code>"SliceY"</code>, <code>"SliceZ"</code> cut through it instead, as in
<code>tetramesh</code>; <code>"Mesh", "on"</code> outlines the triangles), <code>pdegplot(model, "FaceLabels", "on")</code> shows the solid with
its faces numbered (labels of faces turned away are hidden, unless <code>"FaceAlpha"</code> makes them see-through), also
before <code>generateMesh</code>, and <code>pdemesh(model)</code> its mesh.</p>
<pre class="ex" data-fig="pde-3d">model = createpde();
model.Geometry = multicylinder(1, 2);
generateMesh(model, "Hmax", 0.25);
pdegplot(model, "FaceLabels", "on")
applyBoundaryCondition(model, "dirichlet", "Face", 1, "u", 0);   % the bottom held at 0
specifyCoefficients(model, "m", 0, "d", 0, "c", 1, "a", 0, "f", 1);
r = solvepde(model);
pdeplot3D(model, "ColorMapData", r.NodalSolution)</pre>
<pre class="ex">model = createpde();
model.Geometry = multicuboid(1, 1, 1);
generateMesh(model, "Hmax", 0.15);
applyBoundaryCondition(model, "dirichlet", "Face", 1:6, "u", 0);
specifyCoefficients(model, "m", 0, "d", 1, "c", 1, "a", 0, "f", 0);
r = solvepdeeig(model, [0 70]);
r.Eigenvalues' / pi^2      % ≈ 3 6 6 6 (exact: j² + k² + l²)

model = createpde();
importGeometry(model, "bracket.stl");   % a closed surface from CAD
generateMesh(model, "Hmax", 2);
model.Geometry.NumFaces                 % faces split at 30° edges</pre>
<h3>Finite differences on grids</h3>
<p>For the heat, wave and advection–diffusion equations on rectangular grids, write the spatial derivatives as sparse
matrices (the method of lines) and integrate in time with <code>ode15s</code> (stiff) or <code>ode45</code>; give a constant
Jacobian with <code>odeset("Jacobian", J)</code>. Poisson's equation is one sparse solve (above). For large systems give
<code>ode15s</code> a sparse Jacobian, or its sparsity with <code>odeset("JPattern", S)</code> (columns that share no row are
differenced together), and a sparse <code>"Mass"</code>: it then factors a sparse iteration matrix.</p>
<pre class="ex" data-fig="heat">n = 200; x = linspace(0, 1, n+2)'; xi = x(2:end-1); h = x(2) - x(1);
e = ones(n, 1); D = 2e-3; a = 1;
J = D*spdiags([e -2*e e], -1:1, n, n)/h^2 - a*spdiags([-e e], [-1 1], n, n)/(2*h);
[t, U] = ode15s(@(t, u) J*u, linspace(0, 0.5, 26), exp(-(xi - 0.2).^2/0.005), odeset("Jacobian", J));
surf(xi, t, U)</pre>
<p>The wave equation u<sub>tt</sub> = c²u<sub>xx</sub> becomes <code>[u; v]' = [0 I; c²L 0]·[u; v]</code>. See
<code>examples/pdes.nmd</code> for all of these checked against exact solutions.</p>`,
    },
    {
      id: "control",
      title: "Control systems",
      html: `
<pre class="ex" data-fig="control-step">s = tf("s");
P = 2 / (s * (0.5*s + 1))    % plant
T = feedback(4 * P, 1);      % unity feedback with gain 4
step(T)
stepinfo(T)</pre>
<pre class="ex" data-fig="control-margin">s = tf("s");
P = 2 / (s * (0.5*s + 1));
margin(4 * P)                % Bode plot with gain and phase margins</pre>
<pre class="ex" data-fig="control-delay">s = tf("s");
P = exp(-0.2*s) / (s + 1)^2;   % plant with a dead time
C = pidtune(P, "PID");         % loop shaping: 60° phase margin
step(feedback(C * P, 1))       % exact delay inside the loop
allmargin(C * P)</pre>
<p>Models: <code>tf</code>, <code>zpk</code>, <code>ss</code>, <code>pid</code>/<code>pidstd</code> (continuous or discrete, <code>c2d</code>/<code>d2c</code>;
<code>c2d(G, Ts, "foh")</code>, <code>"tustin"</code>, <code>"matched"</code>, <code>c2d(G, Ts, "prewarp", wc)</code>);
MIMO as <code>[G11 G12; G21 G22]</code> with <code>G(i, j)</code>; time delays with <code>exp(-T*s)</code> or <code>"InputDelay"</code>, exact
in loops too (<code>pade</code> approximates them).
Analysis: <code>pole</code>, <code>zero</code>, <code>tzero</code>, <code>dcgain</code>, <code>step</code>, <code>impulse</code>, <code>lsim</code>,
<code>bode</code>, <code>nyquist</code>, <code>nichols</code>, <code>sigma</code>, <code>pzmap</code>, <code>rlocus</code>, <code>margin</code>, <code>allmargin</code>, <code>loopsens</code>.
Design: <code>lqr</code>, <code>place</code>, <code>acker</code>, <code>kalman</code>, <code>lqe</code>, <code>pidtune</code>,
finite horizon <code>lqrfinite</code>/<code>dlqrfinite</code>; robust: <code>hinfsyn</code>, <code>h2syn</code>, <code>mixsyn</code>, <code>ncfsyn</code>
(<code>hinfnorm</code>, <code>norm(G, Inf)</code>, <code>icare</code>, <code>idare</code>, <code>lft</code>).
Models from data: <code>iddata</code>, <code>tfest</code> (with input delays, given or estimated), <code>arx</code>, <code>oe</code>, <code>armax</code> (MIMO data too); checking them: <code>compare</code> (fit in percent), <code>predict</code> (k steps ahead), <code>resid</code> (residual correlations). Reduction: <code>hsvd</code>, <code>balred</code>, <code>minreal</code>.</p>
<pre class="ex" data-fig="control-robust">k = ureal("k", 4, "PlusMinus", 1);   % uncertain gain 3…5
D = ultidyn("D", [1 1], "Bound", 0.2);  % unmodeled dynamics
s = tf("s");
T = feedback(k * (1 + D) / (s*(s+1)*(s+2)), 1);
robstab(T)                     % stability margin, destabilizing values
step(T)                        % nominal, random samples and the worst case</pre>
<p>Uncertainty: <code>ureal</code>, <code>ultidyn</code> and <code>uss</code> combine like numbers and systems (<code>tf(k, [1 k])</code>,
matrices with <code>k</code> in them); <code>usample</code>, <code>usubs</code>, <code>.NominalValue</code>. Analysis: <code>robstab</code>,
<code>robgain</code>, <code>wcgain</code> (μ upper bounds with mixed real/complex scalings, plus a verified worst perturbation),
<code>mussv</code> for matrices; disk margins <code>diskmargin</code> (loop at a time and all loops at once) and
<code>wcdiskmargin</code> (loop at a time, or <code>"mimo"</code> for all loops at once); μ-synthesis <code>musyn</code> (D–K iteration). A system used twice keeps one copy of its uncertainty.</p>
<pre class="ex">w = logspace(-1, 2, 150);
H = frd(P, w);                 % or frd(measured, w) from a sweep
bode(H)
[G, fit] = tfest(H, 2)         % a model from the frequency response
diskmargin(H)</pre>
<p>Frequency-response data: <code>frd</code>, <code>frdata</code>, <code>.ResponseData</code>/<code>.Frequency</code>; frd models plot,
give margins, combine with systems point by point and feed <code>tfest</code>. Noise: <code>rng</code>, <code>wgn</code>, <code>awgn</code>, <code>colorednoise</code>, <code>mvnrnd</code>, and
<code>lsim(..., "ProcessNoise", Q, "MeasurementNoise", R)</code>.
See <code>examples/control.nmd</code>.</p>
<h3>Response plots</h3>
<p>Each plots when called without outputs; with outputs it returns the numbers instead.</p>
<div class="gallery">
<div class="gal"><h4><a href="#" data-goto="fn:step"><code>step</code></a></h4>
<pre class="ex" data-fig="fn-step">G = tf(4, [1 1.2 4]);
step(G)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:impulse"><code>impulse</code></a></h4>
<pre class="ex" data-fig="fn-impulse">G = tf(4, [1 1.2 4]);
impulse(G)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:lsim"><code>lsim</code></a></h4>
<pre class="ex" data-fig="fn-lsim">G = tf(1, [1 1]);
t = 0:0.01:10;
lsim(G, sign(sin(t)), t)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:bode"><code>bode</code></a></h4>
<pre class="ex" data-fig="fn-bode">G = tf(10, [1 2 10]);
bode(G)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:margin"><code>margin</code></a></h4>
<pre class="ex" data-fig="fn-margin">G = tf(20, [1 6 8 0]);
margin(G)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:nyquist"><code>nyquist</code></a></h4>
<pre class="ex" data-fig="fn-nyquist">G = tf(20, [1 6 8 0]);
nyquist(G)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:nichols"><code>nichols</code></a></h4>
<pre class="ex" data-fig="fn-nichols">G = tf(20, [1 6 8 0]);
nichols(G)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:sigma"><code>sigma</code></a></h4>
<pre class="ex" data-fig="fn-sigma">G = ss([-1 2; 0 -3], eye(2), eye(2), 0);
sigma(G)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:rlocus"><code>rlocus</code></a></h4>
<pre class="ex" data-fig="fn-rlocus">G = tf([1 3], [1 6 8 0]);
rlocus(G)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:pzmap"><code>pzmap</code></a></h4>
<pre class="ex" data-fig="fn-pzmap">G = zpk([-1 -4], [-2, -3+2i, -3-2i], 1);
pzmap(G)</pre></div>
</div>`,
    },
    {
      id: "signals",
      title: "Signal processing",
      html: `
<pre class="ex" data-fig="signals-pwelch">fs = 1000; t = (0:999) / fs;
x = sin(2*pi*50*t) + 0.5*sin(2*pi*120*t) + 0.5*randn(size(t));
pwelch(x, 256, 128, 512, fs)          % power spectral density in dB/Hz</pre>
<pre class="ex" data-fig="signals-filter">[b, a] = butter(4, 0.2);             % cutoff as a fraction of Nyquist (fs/2)
freqz(b, a)                           % magnitude and phase
x = randn(1, 500);
y = filtfilt(b, a, x);                % zero-phase filtering
plot(1:500, x, 1:500, y)</pre>
<p>Transforms: <code>fft</code>/<code>ifft</code> of any length (fast for every length, not only powers of two),
<code>fft(x, n)</code> pads or truncates, <code>fft(x, n, dim)</code>; <code>fft2</code>/<code>ifft2</code>, <code>fftshift</code>/<code>ifftshift</code>, <code>nextpow2</code>.
Filtering: <code>filter</code> (direct form II transposed, <code>[y, zf] = filter(b, a, x, zi)</code>), <code>filtfilt</code>,
<code>conv(u, v, "same")</code>/<code>"valid"</code>, <code>deconv</code>, <code>xcorr</code>.</p>
<p>Design: <code>butter</code>, <code>cheby1</code>, <code>cheby2</code>, <code>ellip</code> (low pass by default; <code>"high"</code>, <code>[w1 w2]</code> for
band pass, <code>"stop"</code>; <code>"s"</code> for analog filters in rad/s; <code>[z, p, k]</code> outputs), <code>fir1</code> (windowed sinc),
<code>bilinear</code>; responses with <code>freqz</code> (digital) and <code>freqs</code> (analog). Use <code>tf(b, a, Ts)</code> to bring a design
into the control toolbox.</p>
<p>Spectra: <code>periodogram</code>, <code>pwelch</code>, <code>spectrogram</code> (each plots when called without outputs);
windows <code>hann</code>, <code>hamming</code>, <code>blackman</code>, <code>kaiser</code>, <code>rectwin</code>.
See <code>examples/signals.nmd</code>.</p>
<h3>Plots</h3>
<div class="gallery">
<div class="gal"><h4><a href="#" data-goto="fn:freqz"><code>freqz</code></a></h4>
<pre class="ex" data-fig="fn-freqz">[b, a] = butter(6, 0.3);
freqz(b, a)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:freqs"><code>freqs</code></a></h4>
<pre class="ex" data-fig="fn-freqs">[b, a] = butter(3, 10, "s");
freqs(b, a)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:periodogram"><code>periodogram</code></a></h4>
<pre class="ex" data-fig="fn-periodogram">fs = 1000; t = (0:999) / fs;
periodogram(sin(2*pi*80*t) + 0.3*randn(size(t)), [], 1024, fs)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:pwelch"><code>pwelch</code></a></h4>
<pre class="ex" data-fig="fn-pwelch">fs = 1000; t = (0:9999) / fs;
pwelch(sin(2*pi*80*t) + randn(size(t)), 512, 256, 512, fs)</pre></div>
<div class="gal"><h4><a href="#" data-goto="fn:spectrogram"><code>spectrogram</code></a></h4>
<pre class="ex" data-fig="fn-spectrogram">fs = 1000; t = (0:3999) / fs;
spectrogram(sin(2*pi*(50 + 50*t).*t), 256, 128, 256, fs)</pre></div>
</div>`,
    },
    {
      id: "simulation",
      title: "Simulation & C code",
      html: `
<p>Block diagrams (<code>.nsim</code>; older <code>.nmodel.json</code> files open too) open in the graphical editor: drag blocks from the palette,
wire ports together, set parameters, then <b>Simulate</b> or <b>Generate C</b>. Double-click a subsystem to open it.
Blocks snap so that their ports sit on the grid, so that ports of blocks next to each other line up and wires and links run straight;
<b>Grid</b> (by the zoom buttons) turns snapping off and on, and holding <kbd>Alt</kbd> while dragging places a block freely.
Drag a segment of a wire or a physical link to route it your way; <b>Automatic route</b> in its properties undoes that.
Resistors, capacitors, springs, masses and motors drawn as their symbols are in <a href="#" data-goto="guide:physical">Physical modelling</a>.</p>
<figure class="help-shot"><img src="help/app-simulation.png" alt="The block-diagram editor with simulation results" loading="lazy"><figcaption>The block-diagram editor: the palette on the left, the properties of the selection on the right, and the plots of the last simulation below.</figcaption></figure>
<p><b>Model</b> in the toolbar starts a new block model. While you work on a diagram (side by side: after a click in it), the
toolbar shows its buttons in place of the notebook's: <b>Undo</b> and <b>Redo</b>, <b>Save as</b>, <b>Simulate</b> (while a simulation
runs: <b>Stop</b>), <b>Real time</b> with its speed and end, <b>Generate C</b>, <b>Linearize</b>, <b>Live tuning</b> for a board that
supports it, <b>Window</b> and <b>Close</b>; what does not fit is under <b>More</b>. The toolbar's <b>Save</b> (<kbd>${MOD}</kbd>+<kbd>S</kbd>)
saves the diagram. Zoom and <b>Fit</b> are at the bottom right of the canvas. A diagram in a window of its own has these buttons at its top.</p>
<p><b>Notebook | Simulation</b> at the top (or <kbd>${MOD}</kbd>+<kbd>E</kbd>) switches between the two; the diagram and a running
simulation stay open. <b>Separate window</b> moves the diagram to a window of its own, and closing that window brings it back.
Settings can make diagrams always open in a separate window.</p>
<p><b>Copying and subsystems.</b> <kbd>${MOD}</kbd>+<kbd>C</kbd>, <kbd>X</kbd> and <kbd>V</kbd> copy, cut and paste the selected
blocks with the wires between them, also into another subsystem or another diagram tab: there they land where they were, or in the
middle of the view if that place is out of sight. <kbd>${MOD}</kbd>+<kbd>G</kbd> (<b>Make subsystem</b>) puts the selection in a new
subsystem; wires that cross its edge get inports and outports, top to bottom as the blocks they lead to. <kbd>${MOD}</kbd>+<kbd>Shift</kbd>+<kbd>G</kbd>
(<b>Expand subsystem</b>) does the opposite: the subsystem's blocks go back in its place, its wires joined up. Physical components
go in subsystems too: a link that crosses the edge gets a <b>connection port</b> (see Physical modelling).</p>
<p><b>Changes by the assistant.</b> Tick <b>Share</b> in the assistant panel with a diagram open and ask for a change
(“add a PI controller before the plant and simulate it”). The assistant lists each change — blocks added or removed, wires, parameters — checked
against the diagram; parameters holding code are marked. <b>Apply</b> makes the change as one undo step, <b>Reject</b> leaves the
diagram as it is. Nothing changes without that click. It can then simulate the diagram and read the result; see
<a href="#" data-goto="guide:assistant">AI assistant</a>.</p>
<p>Solvers: fixed-step Euler and RK4, adaptive Dormand–Prince, and stiff Rosenbrock and Rodas4, with
zero-crossing detection for switches, saturation and resets. The adaptive ones record every <b>dt</b>, or only at the model's
<b>Output times</b> (for example <code>logspace(-5, 8, 40)</code>, for a run over many decades); events are recorded too.
The stiff solvers (Rosenbrock, Rodas4, ROS2) build their Jacobian from the model's structure: states whose blocks feed
different blocks are perturbed together, and only the blocks a state reaches are evaluated again, so a model of many
separate loops costs a few evaluations per Jacobian instead of one per state (with the same numbers).</p>
<pre>[t, Y, names] = simulate("motor_speed.nsim");
plot(t, Y(:, 1))</pre>
<p><b>Linearizing.</b> Select a wire and set its <b>Linearization point</b>: an input, an output, or a loop transfer
(the loop is opened there, ready for <code>margin</code>). <b>Linearize</b> shows the Bode diagram, margins and poles at the
initial state, a steady state or a simulated time, and puts the system into the workspace as <code>linsys</code>. In code:</p>
<pre>op = findop("motor_speed.nsim");      % steady state; findop(model, t) takes a simulated time
L = linearize("motor_speed.nsim", op);  % between the model's linearization points
margin(L)
H = frestimate("motor_speed.nsim", logspace(-1, 2, 20));  % by simulation, at the same points
[Ls, grid] = linearize(model, 0, "params", struct("Kp", [1 2 4], "tau", [0.1 0.2]));  % one model per grid point
Lc = linearize(model, "charts");  % one model per chart-state combination the run visits</pre>
<p>A parameter sweep gives a cell array of systems, one per point of the grid of the struct's values (the first parameter
varies fastest), and the grid as the second output. With <code>"charts"</code>, a model with charts is simulated once and
linearized at the first moment each combination of active chart states is reached, with the charts held in those states.</p>
<figure class="help-shot"><img src="help/app-linearize.png" alt="The Linear tab after linearizing a model" loading="lazy"><figcaption>The <b>Linear</b> tab: the Bode diagram, the margins, the poles and the state-space matrices of the linearized model.</figcaption></figure>
<p><b>Conditional subsystems.</b> The <b>Conditional &amp; buses</b> palette has subsystems that run only some of the time;
their control ports sit on the top edge. An <b>enabled</b> subsystem runs while its <code>en</code> input is &gt; 0; a
<b>triggered</b> one runs once at each rising ↑, falling ↓ or either ↕ edge of its trigger (a sample and hold); <b>enabled &amp;
triggered</b> needs both; a <b>function-call</b> subsystem runs once each time a chart sends the output event wired to it. In its
properties choose what happens when it stops: states <b>held</b> or <b>reset</b> when it runs again, outputs held at their last
value or reset to the <b>initial outputs</b>. Integrators and other continuous states in a triggered subsystem keep integrating between
triggers, with the inputs held from the last trigger; transport and variable delays work in enabled and triggered subsystems (a reset
also clears their history). Charts, script blocks and derivative blocks run while their subsystem runs (in a triggered one once
per trigger, the derivative then the slope since the last trigger), keep their state while it does not and start again on a reset;
a chart with exact triggers also runs at its triggers while its subsystem runs (triggers passed while it is off are ignored).
An FMU block steps while its subsystem runs: a co-simulation catches up over the time it was off (in a triggered subsystem, one
step per trigger with the input from the trigger before), a Model Exchange FMU integrates only while it runs; in a triggered
subsystem it integrates between the triggers like an integrator (with its own events, the inputs held) and its outputs are taken
at the triggers. A chart with exact triggers cannot go in a triggered subsystem, whose blocks run only at its trigger.</p>
<p>An <b>If</b> block has one output per condition (<code>u1 &gt; 0.5</code>, <code>u1 &lt; -0.5 &amp;&amp; u2 == 1</code>, one per
line; the first true one wins) and an else output; a <b>Switch case</b> block picks an output by the whole-number value of its input
(cases such as <code>1</code> or <code>2 3</code>, then default). Wire each output to the <code>act</code> port of an action
subsystem, and their outputs into a <b>Merge</b>, which passes on the one that ran. See <code>examples/if_action.nsim</code>,
<code>switch_case.nsim</code>, <code>enabled_subsystem.nsim</code>, <code>triggered_subsystem.nsim</code> and
<code>function_call.nsim</code>.</p>
<p><b>Buses.</b> A <b>Bus creator</b> bundles signals into one thick wire with named elements (by default the source blocks'
names; a bus into a bus creator nests). A <b>Bus selector</b> picks elements out by name, <code>motion.speed</code> for a nested one.
Buses pass through subsystems and outports; a scope shows each element by name, and a logged bus becomes a struct.
See <code>examples/buses.nsim</code>.</p>
<p><b>Bus types.</b> In the model's settings, <b>Bus types</b> defines named buses: each element has a name, a width, a data type
(double, single, boolean, int8 … uint32) or another bus type, a unit and a description. Give a bus creator a <b>Bus type</b> and
it makes a bus of that type: its inputs in the type's order, each converted to its data type (integers are truncated and
saturated). A top-level inport or outport with a bus type takes or gives such a bus; subsystem ports check their bus is of the type.
Tick <b>Nonvirtual</b> on a typed bus creator to make the bus a real struct: the generated C then passes the model's inports and
outports of that type as C structs (a <code>typedef</code> per bus type). See <code>examples/bus_types.nsim</code>.</p>
<p><b>Block libraries.</b> Make your own blocks: select some blocks (or a subsystem) and press <b>Save as library block…</b>.
Give the block a name, a title, an icon text and its <b>parameters</b> (<code>Kp = 1  % gain</code>, one per line); the inner blocks'
parameters use those names. Each library is a section of the palette, below the built-in blocks: drag its blocks in like any other and
set the parameters of each instance (a number or an expression of workspace variables; empty takes the default).
Double-click an instance, or press <b>Edit library block</b>, to open the block itself; saving it updates the library, and models
pick up the change. A library is a folder of <code>.nblock</code> files (or one <code>.nlib</code> file): share it by copying it into
a library folder — <code>blocks</code> next to the model, the user library folder, or another folder set in
<b>Settings ▸ Block libraries</b>. A model keeps a copy of each library block it uses, so it still opens, runs and generates C
when the library is missing (the block shows ⚠). See <code>examples/library_demo.nsim</code>.</p>
<p>In a block file's properties, open a parameter to give it a <b>type</b> (whole number, on/off, one of a list), a <b>unit</b> and a
<b>range</b>: instances then show lists and the range, and a value out of range stops the simulation with a message.
<b>New version…</b> raises the block's version with a note on what changed; models made with an older version list the notes when
they open, and the instance shows them (↑) until you press <b>Mark as reviewed</b>. A library with <code>"locked": true</code> in its
<code>library.json</code> is read-only (🔒 in the palette). <b>Break link</b> gives one instance its own copy of the block (✎):
double-click it to change that copy in this model only; <b>Restore link</b> takes the library's block again.</p>
<p><b>State charts.</b> Double-click a state-machine block to edit it. Drop a state onto another (or drag it there) to make it a
substate; a state with substates has <b>exclusive</b> substates (one active, starting at the initial one) or <b>parallel</b> ones
(all active, dashed borders; a transition from one parallel state to another leaves their parent and enters it again, the
other regions starting over), and a <b>history</b> junction (H: resume the last substate, H*: all of them). Actions can
<code>send(name)</code> a <b>local</b> event, taken by the other states in the same step, or an <b>output</b> event, an output port that
another chart reads with a <b>count</b> input event. <b>Exact triggers</b> runs the chart at the instant an event, a guard or a timer
fires instead of the next sample. A transition's <b>after</b> waits until its state has been active that long, <b>before</b>
allows it only while the state has been active less than that (a press within 0.5 s), <b>every</b> fires periodically, and with an
event, <b>count</b> waits for its n-th time while the state is active (<code>after(3, press)</code>: the third press). In the guard of
a transition leaving a state, and in a state's own actions, <code>duration(C)</code> is how long the condition C has held in that
state, in seconds (0 while it does not): <code>duration(temp > 80) > 2</code> waits until the temperature has been above 80 for two
seconds. The clock starts when C first holds at an execution of the chart, or when the state is entered if C holds then; with
exact triggers, at the instant C starts to hold. On a segment leaving a junction it measures in the state the paths through
the junction leave (or the closest state that contains them all). After a simulation the chart shows the active states; the bar at its top plays the run.
See <code>examples/traffic_light.nsim</code>.</p>
<p>A <b>junction</b> (palette) branches a transition: the segments leaving it are tried in order, each with its own guard and action,
and the path is taken only when it reaches a state. Choose a junction as a state's <b>initial substate</b> (or the chart's initial
state) to pick it when the state is entered: the first path from the junction whose guards hold is taken, and the last one
needs no guard. A <b>function</b> (palette) is a flow of junctions with inputs and outputs that
actions and guards call by name, such as <code>y = sat(u, -1, 1)</code>; double-click it to draw it. Its code can read (not change) the
chart's inputs, outputs and variables and the time <code>t</code>, its inputs and outputs written as <code>x[3]</code> are vectors, and
renaming it renames its calls. A state's <b>flow</b> (<b>Add flow</b> in its properties) is a flow of junctions drawn inside
the state: each time its during action runs, the flow runs after it (or after the entry or exit action: <b>Runs after</b> in the
flow's properties), at each junction taking the first segment whose guard holds;
unlike a function, its actions change the chart's outputs and variables and send events. Write a chart's inputs and outputs as
<code>u, pos[3]</code> to make <code>pos</code> a vector of 3, and give a variable a vector value such as <code>[0 0 0]</code>; the code
indexes them as <code>pos(k)</code>.</p>
<p><b>Script blocks.</b> A <b>Script</b> block (in <b>Custom</b>) runs your own Numera code: its inputs, parameters and state
variables are variables of the code, which sets its outputs (give <b>Output widths</b> for vector outputs). With a <b>ts</b> it
runs at its sample hits and keeps its state variables between them; without one it is evaluated continuously. The simulator runs
the whole language; generated C takes a subset: numbers, arithmetic, comparisons, <code>if</code>, <code>for</code>,
<code>while</code>, <code>switch</code> and the common math functions, and vector inputs, outputs, parameters and states as C
arrays (<code>u(k)</code>, <code>u(end)</code>, <code>y = K .* u + 1</code> element by element, <code>sum</code>,
<code>min</code>, <code>max</code>, <code>numel</code> of a vector).</p>
<p><b>Sample-time offsets.</b> A discrete block (unit delay, zero-order hold, discrete integrator or transfer function, rate
limiter, random number, a script block, chart or table with a <b>ts</b>) runs at <code>0, ts, 2·ts, …</code>; its <b>ts
offset</b> moves that to <code>offset, offset + ts, …</code> (0 ≤ offset &lt; ts, in a model file <code>"ts_offset"</code>), so
blocks of one rate can run at staggered times. Before its first hit a block puts out its initial value. With a fixed-step
solver and in generated C the offset must be a whole number of steps <code>dt</code>; the adaptive solvers stop at the hits.</p>
<p><b>Heat conduction (a 1-D PDE).</b> The <b>Heat 1-D</b> block (in <b>Continuous</b>) is a rod of length <b>L</b> with conductivity
<b>k</b>, density <b>rho</b> and heat capacity <b>cp</b>: ρ·cp·∂T/∂t = ∂/∂x(k·∂T/∂x) + q. Its inputs are the two ends: a temperature,
or with <b>left</b> or <b>right</b> set to <b>flux</b> a heat flux into the rod in W/m² (0 is an insulated end); with <b>source</b>
a third input is heat generated inside, q in W/m³. Its output is the temperature at its <b>nodes</b> (evenly spaced, a vector), or
at the <b>points</b> you list, e.g. <code>0 0.25 0.5</code>. It is discretized in space by the finite volumes of
<code>pdepe</code>, so the solver integrates the nodes' temperatures, and energy is kept exactly. It linearizes exactly and
generates C. More nodes are finer but stiffer: a fixed-step <code>rk4</code> needs dt below about 0.7·h²·ρ·cp/k (h the node
spacing) and says so when it is too large; use <code>rodas4</code>, fewer nodes or a smaller step. See
<code>examples/heat_rod.nsim</code>. A <b>State space</b> block is checked the same way: under <code>euler</code> or <code>rk4</code>, a step
too large for its fastest decaying mode (an eigenvalue of A) is refused with the largest step that works, as happens with a
reduced PDE model of many modes.</p>
<p><b>A 2-D PDE as a block.</b> A <b>PDE 2-D</b> block (<code>pde2d</code>) runs a linear, time-dependent 2-D model of the PDE
functions (built by the model's <code>init</code> code with <code>createpde</code>, its geometry, mesh and constant coefficients)
reduced to its lowest modes by <code>pdeReduce</code>. <b>pde</b> names the model; <b>value inputs</b> (edges held at the input),
<b>flux inputs</b> (a flux into edges) and <b>source inputs</b> (a source on faces) are lists of sets, each a list of edge or face
numbers (<code>[[4], [1, 3]]</code>: two inputs), or an expression of a vector (one set) or a cell (several); <b>output points</b>
are [x, y] pairs (or a 2×n matrix), <b>output edges</b> and <b>output faces</b> give the mean of u over each set. The block has one
vector input, in the order value, flux, source, and one vector output, in the order points, edges, faces. <b>modes</b> (20,
at most 200 states) sets the size; with <b>static correction</b> (on) the steady state is exact, through a direct feedthrough.
When the model runs, the block becomes the state-space block of the reduced model, so it simulates, linearizes and generates
C like one (and a fixed step too large for its fastest mode is refused the same way). See <code>examples/heated_plate.nsim</code>.
The model may be 3-D: output points are then [x, y, z], <b>output faces</b> average over boundary faces and <b>output cells</b>
over cells (edges and faces of a 2-D model become faces and cells). For a system of equations (<code>createpde(2)</code>),
<b>input equations</b> and <b>output equations</b> give each input's and output's equation (one number for all; 1 by default).
The block's icon shows the mesh with its inputs and outputs numbered where they act.</p>
<p><b>Truth tables.</b> A <b>Truth table</b> block (in <b>Custom</b>) decides by a grid: conditions in rows (expressions of its
inputs and parameters, such as <code>temp &gt; hot</code>), decisions in columns with T, F or – (either) per condition (click a cell
to change it), and per decision the numbered actions it runs (<code>speed = 2;</code>). Each run the first decision whose column
matches is taken. The table is checked as you edit: cases no decision covers and decisions that can never be taken are errors,
decisions that share cases are noted (the first wins). Make the last decision all – as a default. It simulates and generates C like
a chart. See <code>examples/truth_table.nsim</code>.</p>
<p><b>State tables.</b> A <b>State table</b> block (in <b>Custom</b>) is a state machine written as a table: a row per state with its
<b>entry</b>, <b>during</b> and <b>exit</b> code, and under it the transitions that leave it, each with a condition (or <b>after</b>
seconds in the state), an action and the next state. It starts in the first state (▶); each run, the active state's transitions are
tried in order (↑ moves one earlier) and the first that holds is taken. Its <b>Events</b> are a chart's: an input event is a
port after the data inputs (⚡) and a transition can wait for it; <code>send(name)</code> in an action sends a local event or an
output event (a port after the outputs). Unknown states and events, and transitions that can never be taken, are
errors; states nothing leads to are noted. It simulates and generates C as a chart. See <code>examples/state_table.nsim</code>.</p>
<figure class="help-shot"><img src="help/app-codegen.png" alt="The C code tab" loading="lazy"><figcaption><b>Generate C</b> shows the generated files in the <b>C code</b> tab; <b>Save files…</b> writes them to a folder.</figcaption></figure>
<p>From the command line: <code>numera sim model.nsim --plot out.svg</code> and
<code>numera codegen model.nsim -o firmware/</code> (plain C99 for microcontrollers).</p>
<p><b>Programs for a board.</b> Choose a <b>Board</b> in the model's settings (click the background) and use the blocks of
the <b>Hardware</b> group: digital and analog inputs, digital and PWM outputs, encoders,
serial lines of numbers, CAN messages, and devices on the I²C and SPI buses such as converters and sensors. <b>Generate C</b> then makes a
complete project that builds with CMake: firmware for an STM32 board, or a Linux program for a Raspberry Pi. Its README says how to
build and start it. Clashes between
pins or timers show in the model's settings. Write your own code in <code>src/user.c</code>, which is never overwritten.
<b>Number format</b> <i>single</i> (STM32, Pico, ESP32; the STM32 and ESP32 compute float in hardware) makes the model's C compute in
<code>float</code> throughout: constants such as <code>0.5f</code> and the float functions <code>sqrtf</code>, <code>powf</code> and so on.
Time stays <code>double</code>, so sources and delays do not drift over long runs, as do the breakpoints of lookup tables.</p>
<p>Set <b>simulation input</b> on a hardware input to feed it from a model of your machine: the loop closes in the simulator,
and that part of the diagram stays out of the firmware. See <code>examples/motor_drive.nsim</code>.</p>
<p><b>Encoders.</b> An <b>Encoder</b> counts the two signals A and B of a quadrature encoder; its outputs are the angle in rad (0 at start-up)
and the speed in rad/s. Give it an <b>Index pin</b> for an encoder with an index signal (Z, one pulse per turn), and choose what the pulse does:
the angle starts again at 0 at <b>every pulse</b>, only at the <b>first pulse</b> (homing: drive slowly until <code>homed</code> is 1), or
the angle goes on and the angle at the last pulse is <b>latched</b> on the <code>at_index</code> output. The <code>homed</code> output
is 1 once a pulse has come. The STM32, the Pico and the Pi take the count at the moment of the pulse; the ESP32 takes it at the
next step, so there the index is up to one step's counts late when the shaft turns fast (exact when homing slowly). With <b>simulation input</b>,
the pulse comes where the simulated angle passes a whole turn (0, ±2π, …). STM32 index pins need different numbers (PB4 and PC4
share an interrupt).</p>
<p><b>I²C and SPI.</b> <b>I²C read</b> reads bytes from a device's address (after a register) every step; <b>SPI read</b> sends a command
while its chip select pin is low and reads the answer; the write blocks send their inputs. Signals are written as in a DBC file, with the
bytes numbered from the first; <b>Setup</b> holds bytes written once at start-up. See <code>examples/converters.nsim</code>.</p>
<p><b>Live tuning.</b> Set <b>Live tuning</b> to yes in the model's board settings, generate and flash the program, and press
<b>Live tuning</b> above the diagram. Choose the serial port (<code>/dev/cu.usb…</code> on macOS, <code>/dev/ttyACM0</code> on Linux,
<code>COM3</code> and the like on Windows, where it has not been tried on a real computer yet) and connect: from then on each change of a parameter in the diagram
goes to the board at once, and the plots show what the board computes. <b>Send the diagram's values</b> and <b>Keep the board's values</b>
appear when the two differ. A restarted board has the values it was flashed with, so flash again to keep changes. A model with serial blocks gives live tuning a serial port of its own:
choose <b>Live tuning pins</b> in the board settings (by default the board's first pair, on the Nucleo and ESP32 the one on the USB cable)
and other <b>Serial pins</b> for the blocks; ports or pins that clash are refused with a message. On the Raspberry Pi the program
takes live tuning's device with <code>--tuning DEVICE</code> (default <code>/dev/ttyUSB0</code>).
On the command line: <code>numera tune model.nsim</code>. Gains, limits, constants, PID settings and the coefficients of transfer
functions can be tuned (a transfer function keeps its order); lookup tables and charts cannot yet.</p>
<p><b>Desktop computer.</b> With the board <b>Desktop computer</b>, <b>Generate C</b> makes a program for macOS, Linux or Windows that runs
the model in a real-time loop, and a shared library with a step function. The model's inports and outports travel over UDP, the serial
blocks use a serial port of the computer, and CAN uses SocketCAN on Linux or UDP. The program counts the steps that end late (overruns);
it can log every step to a CSV file, run faster than real time or as fast as it can. With live tuning on it answers on UDP: press
<b>Live tuning</b> and connect to <code>udp://127.0.0.1:17725</code>. Its README.md lists the options.</p>
<p><b>Fixed point.</b> For a chip without a floating-point unit, set a subsystem's <b>Arithmetic in C</b> to fixed point: each signal
gets a Q format from its range in a simulation of the model, and the board computes in integers, rounded and saturated.
<b>Show the formats</b> lists them; give a signal its own word or fraction bits there. A nonvirtual bus keeps a format per element
(a row each, named <code>d.a</code>), with integer types in whole numbers. <code>numera codegen model.nsim --fixed control</code> writes
the subsystem on its own with a test that replays the simulation.</p>
<p><b>Test bench (hardware in the loop).</b> Put the controller in a subsystem and keep a model of the machine outside it.
<code>numera hil model.nsim --dut control -o bench</code> then makes two projects: <code>bench/board</code> runs the subsystem on the
model's board, and <code>bench/bench</code> runs the rest of the model in real time on this computer. The two exchange the subsystem's
inputs and outputs over the board's serial port, one line each way every step. Flash the board, start
<code>bench/bench/NAME --serial DEVICE --log run.csv</code>, and compare the log with <code>numera sim bench/expected.nsim</code>: the
whole model with a step of delay each way on the link, as the two clocks are not in step. Hardware blocks belong inside the subsystem;
live tuning is off on the board, whose serial port carries the link. If the link is too slow, raise the target's <b>serial baud</b>
or the step size. <code>--link can</code> uses CAN messages instead (two 32-bit signals each, a count times a scale:
<code>--scale duty=1e-6</code>). With <code>--lockstep</code> the board's timer paces both: run the bench with <code>--lockstep</code> and it takes
a step whenever the board's outputs arrive, so its log follows <code>expected.nsim</code> up to the resolution of the link.</p>
<p><b>Real time.</b> Press <b>Real time</b> next to Simulate to run a fixed-step model paced to the clock, at the speed chosen next to it,
to the stop time or until Stop. The plots scroll while it runs, and each change of a number in the diagram is taken between two
steps; other changes wait for the next run. The bar above the plots shows the overruns (steps that ended late) and the load of a step.
In code: <code>[t, y, names, info] = simulate("model.nsim", "RealTime", 1)</code>.</p>
<p><b>Live data and dashboard controls.</b> A <b>knob</b> or <b>slider</b> (a value between <b>min</b> and <b>max</b>, in steps of
<b>step</b>; 0 is any value), a <b>toggle</b> (<b>on</b> or <b>off</b>) and a <b>push button</b> (<b>on</b> while held, else <b>off</b>) are
sources set from the model's dashboard while it runs in real time; turning one is a write between two steps, not a new start. In a
simulation and in generated C they are constants (tunable on a board with live tuning). A <b>live in</b> block takes a value from a
live connection of the computer: <b>connection</b> is its name (its address and passwords are stored on the computer, never in the
model), <b>topic</b> the MQTT topic or HTTP path, <b>field</b> a field of a JSON message (<code>data.temp</code>). Until the first message it
puts out its <b>value</b>; with <b>status</b> it also has <b>new</b> (1 in the step that took a message) and <b>timed_out</b> (1 without a
message for <b>timeout</b> seconds), as the CAN receive block. A <b>live out</b> block sends its input when it changes, or every
<b>period</b>. Without a live connection (a simulation, or not connected) they run on their value or, with <b>sim input</b>, on their
input, and CAN and serial blocks get their live data the same way. The connection <code>loopback</code> needs no network: what a live
out sends to a topic, the live in blocks of that topic read one step later. See <code>examples/live_dashboard.nsim</code>, and in code
<code>[t, y, names, info] = simulate("live_dashboard.nsim", "RealTime", 1, "Duration", 60)</code>; <code>"Live", false</code> runs
without live connections, and <code>info</code> counts the live values taken, sent and timed out.</p>
<p><b>Recording and replay.</b> A real-time run can record what its live points gave it (the controls, live in, CAN and
serial receive blocks, each value with the step that took it) and the parameter changes made while it ran: start it with
<b>Record</b>, or in code <code>simulate("m.nsim", "RealTime", 1, "Record", "run.nrec")</code> (<code>"Record", true</code> puts the
recording in <code>info.recording</code>). <code>simulate("m.nsim", "Replay", "run.nrec")</code> (or <code>info.recording</code>) runs the
same model on the recording as fast as possible, without opening a connection or sending anything, and gives the signals of the
live run. A recording holds values, never a connection's address or passwords. It is written as the run goes (a <code>.nrec</code>
file is JSON Lines), so a long run does not fill the memory; one in <code>info.recording</code> stops at 64 MB.</p>
<p><b>Replaying a changed model.</b> A recording also replays a changed model, as long as its inputs still fit: every live
input of the model (by block name) must be in the recording, of the same kind and width; outputs and the order of the blocks
may change, a control that was not recorded keeps its setting, and a recorded input the model no longer has is left out (the
note says so). The parameter changes made during the recorded run apply to the blocks the model has as they were recorded;
a change to a block you changed yourself is left out. <code>[t, y, names, info] = simulate("new.nsim", "Replay", "run.nrec",
"Compare", true)</code> also replays the model the recording was made with (the recording keeps it, without the names of its
connections): <code>info.recorded</code> has its <code>t</code>, <code>y</code> and <code>names</code>, and <code>info.difference</code> the largest
difference of each of the new run's signals from the recorded run (NaN for a signal it did not have), to see what the change
did to the response to the same inputs.</p>
<p><code>rec = nrecread("run.nrec")</code> reads a
recording as data: <code>rec.t</code> and one column per recorded input, held between its messages, for <code>simfit</code> or
<code>iddata</code>.</p>
<p><b>Replaying a recording through the firmware's C.</b> <code>numera replay model.nsim run.nrec</code> runs a recorded run through the
model's own C, made as for its board (hardware blocks as inputs and outputs, fixed point where the model has it, <code>float</code> on a
single-precision board) and compiled on this computer with its C compiler: at every step each input of the C gets what the simulator's
block gave (the recorded control or <code>live_in</code> value, the CAN or serial signals with their <b>new</b> and <b>timed out</b>, a pin's
simulated value), and every output of the C (outports, the values for PWM, CAN and serial transmit, <code>live_out</code>) is compared with
the simulator's. It prints the largest difference of each output and where it is; within 1e-9 (double) or 1e-3 (single precision) of
the larger of 1 and the value it passes (<code>--tolerance</code> changes that). The C, its inputs and outputs stay in <code>-o DIR</code>
(default <code>replay</code>). <b>Parameter changes</b> made while the run was recorded reach the C as live tuning makes them on the
board: the C is made with its parameters as variables and takes the new values before the step after the change (the report lists
each change). A change that live tuning cannot make, such as a new block or connection, another step, or a parameter that is not
tunable, is refused. Inports and outports that carry a <b>nonvirtual bus</b> are filled and read field by field, in the bus type's
data types (whole numbers held in range, as on the board). Not covered: the board's drivers (pins, timers, decoding the CAN frames
and serial lines, which have tests of their own).</p>
<p><b>Units on signals.</b> Any block can say what its output is: <b>unit</b> in its properties (<code>"V"</code>, <code>"m/s"</code>,
<code>"°C"</code>, written as for <code>unit("km/h")</code>; for a block with several outputs a list, <code>["V", "A"]</code>). Units go along
the connections: a sum, switch, saturation, delay and the ports of subsystems pass theirs on, an integrator multiplies by s, a
derivative divides by s, a product multiplies; other blocks (a gain, a transfer function) have none unless they say so, which is
how a model converts (a gain with unit <code>K/s</code> after a heat flow in W). Where units do not fit the model stops with a
message naming the connection: a temperature into a sum of powers, or km into m (the same kind of quantity on another scale:
the simulator adds numbers, so it asks for a gain of 1000 rather than converting). A model without units runs exactly as
before. <code>info.units</code> of <code>simulate</code> has the unit of each signal that has one.</p>
<p><b>Connections.</b> Live data comes from and goes to <b>connections</b>: an MQTT broker, an HTTP server, a serial port,
UDP or a CAN bus. Open <b>Connections for live data</b> from the command palette (or from a live block's properties) to add,
change, test and remove them. A connection is a name, a kind and its settings, stored on this computer only (in
<code>connections.json</code> in Numera's settings folder, readable by you only). A model holds only the name, so it can be
shared without its addresses, passwords or tokens; on another computer, add a connection of the same name there.
Passwords and tokens are never shown again, and never go into a model, notebook, export, log or error message.</p>
<ul>
  <li><b>MQTT</b> (3.1.1): an address <code>mqtt://host:1883</code>, an optional user name and password, client id,
  keep-alive and clean session. Numera subscribes and publishes with QoS 0 or 1, takes retained messages, keeps the connection
  alive and connects again by itself when the broker goes away (it subscribes again and resends unacknowledged QoS 1
  messages).</li>
  <li><b>HTTP</b>: an address <code>http://host:8080/api</code>, with a user name and password (Basic) or a token
  (<code>Authorization: Bearer</code>). A live block reads with a GET at an interval, or sends with POST or PUT, to a path after the
  connection's address. A slow server never holds a run up: a value not sent yet is replaced by a newer one.</li>
  <li><b>Payloads.</b> A message or answer is read as a number (<code>21.5</code>), a text with a number in it
  (<code>21.5 °C</code>), <code>true</code>/<code>false</code>/<code>on</code>/<code>off</code>, or JSON with a <b>field</b> to pick:
  <code>temp</code>, <code>sensors.0.value</code> or <code>sensors[0].value</code>. Sent values are a plain number, or
  <code>{"field": value}</code> with a field.</li>
  <li><b>Encryption.</b> <code>mqtts://</code> (port 8883) and <code>https://</code> (443) are encrypted with TLS. The server's
  certificate and name are always checked, against this computer's own certificates; for a broker or server with a CA of its own
  (such as a Mosquitto with a self-made certificate), give that CA's PEM file as <b>CA file</b>, which is then trusted instead.
  There is no way to skip the check. For servers that want a client certificate, give <b>client cert.</b> and <b>client key</b>
  (PEM files; only their paths are stored). A password or token sent to another computer over plain <code>mqtt://</code> or
  <code>http://</code> can be read by anyone on the network between: the dialog warns before you save one, and before a run.</li>
  <li><b>Safety.</b> Opening a model never connects to anything. Before a run that uses connections, Numera shows what it will read and
  where it will write, and you allow <b>reading</b> and <b>writing</b> separately (writing is off until you tick it). A model from
  elsewhere (see Files from elsewhere) connects to nothing until you trust it. In <code>numera web</code> all of this goes through the
  session's token, like every other call. A point that is not allowed, or whose connection is missing, runs as in a
  simulation, and the run's status says why. A real-time run started from code
  (<code>simulate("model.nsim", "RealTime", 1)</code>) uses the stored connections and may read and write: code runs only when you
  run it, and a file from elsewhere only once you trust it.</li>
</ul>
<p><b>Live CAN and serial.</b> In a real-time run the CAN receive and transmit blocks use the computer's CAN connection chosen for the
run, and the serial blocks its serial connection: a serial port (<code>COM3</code> on Windows, where it has not been tried on a real
computer yet), an slcan USB adapter (the usual way to a CAN bus on macOS and Windows; classic CAN, not CAN FD), a SocketCAN
interface such as <code>can0</code> on Linux, or UDP (a line of numbers, or a CAN frame as the desktop program sends it, in each
datagram). The messages and lines are read and written exactly as on a board, with the same <b>new</b> and <b>timed out</b>
outputs; a block without a connection runs as in a simulation. A transmit block's <b>safe</b> (one number per signal) is sent once
when the run ends, is stopped or fails, before the port closes.</p>
<p><b>FMUs.</b> A Functional Mock-up Unit (<code>.fmu</code>, FMI 2.0 or 3.0) is a model from another tool. The <b>FMU</b> block
(under Custom) runs one: set its <b>file</b> (relative to the model file) and its Real, Integer and Boolean inputs and outputs become the block's ports (a Boolean is 0 or 1).
As a <b>co-simulation</b> the FMU takes a step every <b>ts</b> (by default its own step size) with the inputs held over the step,
and its outputs are those of its last step; with <b>Model Exchange</b> the model's solver integrates the FMU's states, so it
matches the FMU's model as closely as the solver allows (its state and time events included). An FMI 3.0 co-simulation with
an <b>event mode</b> (<code>hasEventMode</code>) runs in it: its steps stop at the FMU's time events, and the events it asks for at
the end of a step are handled before the next. Its <b>clocks</b> run there too: time-based input clocks tick at their times
with their clocked inputs, and clocked outputs change only when their clock ticks. A periodic clock has its interval from the
description; a <b>fixed</b> or <b>tunable</b> one without it takes it from the block, under parameters by the clock's name
(<code>tick = 0.2</code>, in seconds; set in its initialization); a <b>changing</b> clock ticks first at its shift and then
when the FMU says, asked after each tick (a tunable one may change its interval that way too); a <b>countdown</b> clock
ticks once after each interval the FMU sets, asked in each event mode. With <b>Model Exchange</b> the ticks are time
events: an adaptive solver stops at them; a fixed-step one needs a step size dt that the ticks' times are whole multiples
of (it says which clock ticks inside a step). An FMI 3.0
FMU with <b>Scheduled Execution</b> (interface <code>"se"</code>, the default when it has neither of the others) runs its model
partitions at the ticks of its input clocks, in time order and, at one time, by priority: periodic clocks at their times, a
<b>triggered</b> clock when its input of the block rises above 0 (it is a port, in the order of the FMU's inputs), and a
<b>countdown</b> clock when the FMU set it to tick. Each partition gets the inputs its clock clocks, and the outputs show what
the ticks before a sample did (those at the sample's own time run with its inputs, as the next step of a co-simulation).
Set its parameters by
name under <b>parameters</b>. The FMU's binary for this computer is used, or its C sources are compiled (cc, gcc or clang). An FMU runs
its own code: open FMUs only from people you trust. An FMU block has no generated C and cannot be linearized. When the FMU
ends the simulation (terminateSimulation), it is not called again and its outputs hold. FMUs with array variables are not
supported.</p>
<p><b>Exporting an FMU.</b> <code>numera fmu model.nsim -o model.fmu</code> (or <code>fmuexport("model.nsim", "model.fmu")</code> in code)
makes an FMU of a model from its generated C: its inports are the FMU's inputs, its outports its outputs, its step size <b>dt</b>.
<code>--fmi 3</code> (<code>"FMI", 3</code>) for FMI 3.0, <code>--me</code> (<code>"ModelExchange", true</code>) adds Model Exchange for
models without sampled blocks, modes or events; the FMU holds its C sources and, with a C compiler, a binary for this computer. A
co-simulation of it steps whole steps of <b>dt</b> from t = 0; one instance runs at a time. <code>examples/fmu_roundtrip.nm</code>
exports <code>fmu_plant.nsim</code> and runs it in <code>fmu_host.nsim</code>.</p>`,
    },
    {
      id: "dashboard",
      title: "Dashboards",
      html: `
<p>Every block diagram has a <b>dashboard</b>: dials, bars, numbers, lights and plots that show signals while the model runs, and
knobs, sliders, switches and buttons that change it. Switch between <b>Diagram</b> and <b>Dashboard</b> above the diagram. The dashboard
is saved in the <code>.nsim</code> file (under <code>dashboard</code>), so undo, copy and save take it along; older files simply have none.</p>
<figure class="help-shot help-dash"><svg viewBox="0 0 520 170" role="img" aria-label="A dashboard with a knob, a dial, a switch, a light and a plot">
  <g fill="none" stroke="var(--line)"><rect x="4" y="4" width="100" height="160" rx="9"/><rect x="112" y="4" width="140" height="160" rx="9"/><rect x="260" y="4" width="90" height="50" rx="9"/><rect x="260" y="62" width="90" height="102" rx="9"/><rect x="358" y="4" width="158" height="160" rx="9"/></g>
  <g font-family="var(--sans)" font-size="11" font-weight="600" fill="var(--muted)"><text x="14" y="22">Setpoint</text><text x="122" y="22">Room</text><text x="270" y="34">Heater</text><text x="270" y="80">Heating</text><text x="368" y="22">T</text></g>
  <path d="M33 118A30 30 0 1 1 75 118" fill="none" stroke="var(--line)" stroke-width="6" stroke-linecap="round"/>
  <path d="M33 118A30 30 0 0 1 70 70" fill="none" stroke="var(--accent)" stroke-width="6" stroke-linecap="round"/>
  <circle cx="54" cy="97" r="18" fill="var(--bg)" stroke="var(--line)"/><path d="M54 97l9-12" stroke="var(--accent)" stroke-width="3" stroke-linecap="round"/>
  <text x="54" y="150" text-anchor="middle" font-family="var(--mono)" font-size="13" font-weight="600" fill="var(--text)">21 °C</text>
  <path d="M146 124A42 42 0 1 1 218 124" fill="none" stroke="var(--line)" stroke-width="7" stroke-linecap="round"/>
  <path d="M207 63A42 42 0 0 1 218 124" fill="none" stroke="#e03131" stroke-opacity=".4" stroke-width="7"/>
  <path d="M146 124A42 42 0 0 1 196 56" fill="none" stroke="var(--accent)" stroke-width="7" stroke-linecap="round"/>
  <path d="M182 94L197 62" stroke="var(--text)" stroke-width="2.5" stroke-linecap="round"/><circle cx="182" cy="94" r="4" fill="var(--text)"/>
  <text x="182" y="152" text-anchor="middle" font-family="var(--mono)" font-size="13" font-weight="600" fill="var(--text)">22.6 °C</text>
  <rect x="312" y="18" width="30" height="18" rx="9" fill="var(--accent-soft)" stroke="var(--accent)"/><circle cx="333" cy="27" r="6" fill="var(--accent)"/>
  <circle cx="305" cy="118" r="17" fill="#2f9e44" style="filter: drop-shadow(0 0 6px #2f9e44)"/>
  <g fill="none" stroke="var(--line)"><path d="M372 40v108h136"/><path d="M372 70h136M372 100h136M372 130h136" stroke-opacity=".5"/></g>
  <path d="M372 60h136" stroke="#e03131" stroke-width="1.5"/><path d="M372 138C400 130 430 105 460 85S500 66 508 64" fill="none" stroke="var(--accent)" stroke-width="1.8"/>
</svg><figcaption>A dashboard: a knob sets the setpoint, a dial shows the room's temperature with a red zone, a switch and a light, and the live plot of a scope.</figcaption></figure>
<p><b>Widgets that show a signal</b>: <b>dial</b>, <b>bar</b> (a level that fills; upright or across, by its shape), <b>number</b>, <b>LED</b>
and <b>scope</b> (the live plot of a scope block). Any output of any block can be shown, also inside subsystems and also when it goes to
no scope. Each has a range, a unit, the number of digits and <b>coloured zones</b>, written as <code>70..90 yellow; 90.. red</code>:
<i>from..to colour</i>, an open end has no limit; colours are green, yellow, orange, red, blue, gray or <code>#rrggbb</code>. An LED is on
above its threshold (in the colour of its zone, if it has zones).</p>
<p><b>Widgets that control</b>: <b>knob</b>, <b>slider</b>, <b>switch</b>, <b>push button</b> (on while held) and <b>number entry</b>.
Link one to a <b>knob</b>, <b>slider</b>, <b>toggle</b> or <b>push button</b> block of the diagram (palette: Live data &amp; controls), or to
any number parameter of a block, such as the gain of a gain block. While the model runs in <b>Real time</b>, every change goes to the run
between two steps; otherwise it changes the model, as an edit would (one undo step per drag). The control blocks can also be turned,
slid, switched and pressed right in the diagram: drag a knob up or down, a slider sideways, click a toggle, hold a push button.</p>
<p><b>Edit layout</b> places the widgets on a grid of 12 columns: <b>Add</b> one, click it to set what it shows in the properties, drag it
to move it and its corner to resize it. With the keyboard, Tab to a widget: the arrow keys move it, Shift with the arrow keys resizes it,
Delete removes it. Press <b>Done</b> to use the widgets again.</p>
<p><b>Keyboard and screen readers.</b> Outside edit mode, <b>Tab</b> reaches the controls: arrow keys turn a knob or move a slider,
<b>Space</b> flips a switch or holds a button down. Dials and bars are read as meters, with their name, range and value. In edit mode,
<b>Tab</b> goes from widget to widget; the arrow keys move the one in focus, <b>Shift</b> and the arrow keys resize it, <b>Delete</b>
removes it, <b>Ctrl/⌘ D</b> duplicates it and <b>Escape</b> ends editing. A screen reader names each widget with its place and says
what each key did. Copied widgets go to the system clipboard as text, so they paste into a dashboard in another window or another
Numera too.</p>
<p><b>Quicker to build.</b> Select a block or a wire in the diagram and choose in <b>Show on dashboard</b> in its properties: a dial,
number, bar or LED for its output, a scope for a scope block, a knob, slider or number entry for a number parameter, and the matching
widget for a control block. In edit mode, <b>Ctrl/⌘ C</b>, <b>X</b> and <b>V</b> copy, cut and paste widgets (also to another page or
another model's dashboard) and <b>Ctrl/⌘ D</b> duplicates one. A <b>Text</b> widget (Add ▸ Text or heading) is a heading or a note, to
name parts of a panel.</p>
<p><b>Pages.</b> <b>+ Page</b> in edit mode adds a page; the pages then show as tabs above the dashboard (the arrow keys go from tab to
tab). With no widget selected, the properties name the page shown, move it left or right, or remove it with its widgets (undo brings
it back); a widget's properties move it to another page. A dashboard of one page is saved as before, so older files are not
changed.</p>
<p><b>Using the controls.</b> Knobs: drag up or right to turn up, or the mouse wheel; with the keyboard the arrows go one step, Page Up and
Page Down ten steps, Home and End to the ends. Sliders, switches, buttons and number entries work as usual with mouse, touch and keyboard,
and every widget has a name and value for screen readers.</p>
<p><b>Full screen</b> shows only the dashboard, for a control panel on a second screen or a tablet; Esc leaves it. In a narrow window the
widgets are stacked, at least half as wide as the window, in the order of the grid; move them in a wider window.</p>
<p>The dashboard is drawn at the screen's rate from the run's latest values (about ten times a second), never at every step, so it does
not slow the simulation. Live blocks (<b>Live in</b>, <b>Live out</b>) read and send values over a connection by its name, MQTT or HTTP
for example: choose it in the block's properties (<b>Connections…</b>); during a run a dot on the block shows whether it is live
(green), not live in this run (gray: it runs as in a simulation, for example when reading or writing was not allowed) or failed (red);
its properties say why. CAN and serial blocks use the connection chosen for real-time runs next to the speed (<b>CAN:</b> and
<b>serial:</b>, shown when the model has such blocks); kept on this computer, not in the model. With <b>simulated</b> they run as in a
simulation.</p>
<p><b>Record and replay.</b> With Real time on, press <b>● Record</b> before Simulate and choose a file (<code>.nrec</code>): the run then
records what it takes in, step by step (the dashboard's controls, live inputs, CAN and serial messages, parameter changes), never
addresses or passwords. While it runs the button shows <b>REC</b> and how many values it has; the bar above the plots names the file. Each
press records one run. <b>Replay…</b> opens a recording, shows what it holds (model, length, values, the blocks it fed) and runs the
model again with exactly those inputs, as fast as possible, with no connections and nothing sent; the model must have the same live
points. In code: <code>simulate(m, "RealTime", 1, "Record", "run.nrec")</code> and <code>simulate(m, "Replay", "run.nrec")</code>.</p>
<p><b>Units.</b> Any block can give the unit of its output in its properties (<b>Unit</b>: <code>V</code>, <code>m/s</code>,
<code>°C</code>; for several outputs one per output, separated by commas). Units are carried along the wires (through sums, delays,
switches and subsystems; an integrator multiplies by s, a product multiplies units) and checked when the model runs: units that do not
fit are an error with the blocks named, and km into m is one too (put a gain between them that declares the new unit). An empty Unit
field shows, greyed, the unit carried to that block; a selected wire shows its unit; a dashboard widget without a unit of its own shows
its signal's.</p>`,
    },
    {
      id: "physical",
      title: "Physical modelling",
      html: `
<p>Physical components are drawn and joined as in a schematic: a resistor, a capacitor, a spring or an inertia is a block of its own,
drawn as its symbol, and its ports are joined by <b>links</b> instead of signal wires. A link has no direction: it joins ports into a
node where the voltages (positions, angles, pressures, temperatures) are equal and the currents (forces, torques, flows, heat
flows) add up to zero. Numera writes the equations,
reduces them and solves them while the simulation runs, next to the ordinary blocks.</p>
<figure class="help-shot"><img src="help/app-physical.jpg" alt="An RC filter drawn with physical components, and its simulation" loading="lazy"><figcaption>examples/rc_filter.nsim: a square wave drives a voltage source; the voltmeter's output goes to a scope.</figcaption></figure>
<p><b>Components.</b> The palette has a group per domain:</p>
<ul>
<li><b>Electrical</b>: Ground, Resistor, Capacitor, Inductor, ConstantVoltage, ConstantCurrent, SignalVoltage, SignalCurrent,
SineVoltage and SineCurrent (<code>offset + V sin(2π f (t − startTime) + phase)</code> from <code>startTime</code>, the offset before),
StepVoltage and StepCurrent (the offset, then <code>offset + V</code> from <code>startTime</code>: the variable-step solvers land on the step),
Conductor (<code>i = G v</code>), VoltageSensor, CurrentSensor, PotentialSensor (a pin's voltage to ground), PowerSensor (the current
from <code>pc</code> to <code>nc</code> times the voltage between <code>pv</code> and <code>nv</code>), EMF (an ideal DC machine between a circuit and a shaft), Diode,
ZDiode (a Zener diode: it also conducts backwards once the reverse voltage reaches <code>Vz</code>), IdealSwitch (closed while its
control signal is above 0.5), VariableResistor (its resistance a signal), IdealOpAmp (no input current or voltage; use it with
feedback, as in an inverting amplifier or an integrator) and IdealTransformer (<code>v1 = n v2</code>, no losses).</li>
<li><b>Translational</b>: Fixed, Mass, Spring, Damper, SpringDamper, Force, Position, SpeedSource (follows its speed signal
through a first-order filter of cut-off <code>f_crit</code>), PositionSensor, SpeedSensor, ForceSensor,
HardStop (end stops between <code>s_min</code> and <code>s_max</code>), Friction (sticks until the force reaches <code>F_s</code>,
then slides against <code>F_c</code>; one that starts moving slides from the start) and SineForce and StepForce (as the voltage
sources, amplitude or height <code>F</code>).</li>
<li><b>Rotational</b>: RotationalFixed, Inertia, TorsionSpring, RotationalDamper, RotationalSpringDamper (a flexible shaft or coupling),
RotationalFriction (a bearing or a brake held on: sticks until the torque reaches <code>tau_s</code>, then slips against <code>tau_c</code>),
Brake (a shaft held against the housing by a normal force <code>fn_max f_normalized</code> from a signal: held until the torque reaches
<code>peak μ cgeo fn</code>, then slipping against <code>μ cgeo fn</code>, free with no force), Clutch (the same between two shafts: they turn
together, slip, or are apart), SineTorque and StepTorque (amplitude or height <code>tau0</code>),
Torque, LinearSpeedDependentTorque and QuadraticSpeedDependentTorque (<code>tau_nominal</code> at <code>w_nominal</code>, with the speed or its
square; negative is a load, such as a fan), AngularSpeedSource (as SpeedSource), AngleSensor, AngularSpeedSensor, TorqueSensor,
IdealGear (<code>ratio</code>) and RackPinion (a shaft driving a rack, radius <code>r</code>).</li>
<li><b>Hydraulic</b> (pressures in Pa above the tank, flows in m³/s, the liquid incompressible): Tank (the reference),
SignalPressure, SignalFlow, Pump (a shaft turns it: <code>D</code> m³ per radian), Pipe (laminar, <code>dp = R q</code>), Orifice
(turbulent, <code>q = Cd A √(2|dp|/ρ)</code>, laminar below <code>dp_tr</code>), Valve (an orifice opened by a signal 0…1),
ProportionalValve (three ports: <code>u</code> from 0 to 1 opens P to A, from 0 to −1 opens A to T), Cylinder (single-acting: the
chamber's pressure pushes the rod with <code>p A</code>; the oil in it is compressed by its bulk modulus <code>beta</code>),
DoubleActingCylinder (chambers A and B: the rod is pushed out with <code>p_a A_a − p_b A_b</code>; chamber B is empty at the
stroke <code>L</code>), DirectionalValve (a 4/3 valve, closed centre: <code>u</code> from 0 to 1 opens P to A and B to T, from 0 to −1
P to B and A to T), Accumulator, PressureSensor and FlowSensor.</li>
<li><b>Pneumatic</b> (an ideal gas, air by default: absolute pressures in Pa, temperatures in K; a port carries the mass flow and the
energy flow of the gas): GasReservoir (the atmosphere or a supply at <code>p0</code>, <code>T0</code>), GasPressureSource (a pressure
from a signal), GasMassFlowSource, GasVolume (a rigid tank holding mass and energy; its heat port exchanges heat with the thermal
library, and it is adiabatic when left open), GasOrifice (compressible flow, choked below the critical pressure ratio 0.528, laminar near
equal pressures below <code>pr_lam</code>), GasValve (an orifice opened by a signal 0…1), GasValve52 (a 5/2 valve: <code>u</code> = 1
connects P to A and B to the exhaust EB, <code>u</code> = 0 P to B and A to EA), GasValve43 (a 4/3 valve, closed centre: <code>u</code> from 0
to 1 connects P to A and B to the exhaust E, from 0 to −1 P to B and A to E), GasCylinder (double-acting, each chamber with its own
pressure and temperature; the rod's area sees the ambient pressure; the heat ports <code>heat_a</code> and <code>heat_b</code> exchange heat
with each chamber's gas, adiabatic when left open), GasPressureSensor (pressure and temperature) and GasFlowSensor.
Put a volume, a reservoir or a source at every node: a node of orifices alone has no temperature while nothing flows. A port left open
is sealed.</li>
<li><b>Thermal</b> (temperatures in kelvin, heat flows in W): HeatCapacitor (a thermal mass, starting at <code>T0</code>),
ThermalConductor, ThermalResistor (<code>dT = R Q</code>), Convection (<code>h A</code>), Radiation (<code>σ ε A (T_a⁴ − T_b⁴)</code>), FixedTemperature (the surroundings),
PrescribedTemperature, Heater (a heat flow from a signal), FixedHeatFlow (a constant one), HeatingResistor (an electrical resistor whose
power heats its heat port), TemperatureSensor, RelativeTemperatureSensor (<code>port_a.T − port_b.T</code>) and HeatFlowSensor. For °C, subtract 273.15 from a sensor's output.</li>
<li><b>Planar mechanics</b> (bodies moving in the x–y plane, gravity along −y): a <b>frame</b> port carries a point's position
<code>x</code>, <code>y</code> and angle <code>phi</code>, and the forces <code>fx</code>, <code>fy</code> (in the world's axes) and torque
<code>tau</code> there. PlanarFixed (the world), Body (mass <code>m</code> and inertia <code>J</code> at its centre of mass, its frame;
<code>g = 0</code> switches gravity off), FixedTranslation (a rigid bar without mass: frame_b at <code>(rx, ry)</code> from frame_a, in
frame_a's axes), Revolute (a pin: angle <code>phi</code> from <code>phi0</code>, speed <code>w0</code>, damping <code>d</code>), Prismatic
(a slide along <code>(ex, ey)</code>: travel <code>s</code> from <code>s0</code>), PlanarSpringDamper (along the line between two
points, unstretched length <code>L0</code>), PlanarDamper (a force <code>d</code> times the relative velocity of two frames and a
torque <code>dr</code> times their relative angular speed), RollingWheel (a wheel of radius <code>R</code> on its Body's frame, rolling
without slipping on straight ground at the angle <code>alpha</code>: travel <code>s</code> from <code>s0</code>; probe
<code>wheel.fn</code> for the normal force), WorldForce (forces and a torque from three signals), FrameSensor (<code>x</code>,
<code>y</code>, <code>phi</code>) and FrameSpeedSensor. The joints' angles and travels are the states, so a chain runs in joint
coordinates and closed loops (a slider-crank) are solved at every step; probe <code>joint.phi</code> for an angle. A body hangs where
its joints put it: set the joints' start values, not the body's.</li>
</ul>
<p>Components with ports of two domains join them: the EMF (a circuit and a shaft), the Pump (a shaft and oil), the Cylinder (oil and a
rod), the GasCylinder (air and a rod), the GasVolume (air and heat), the HeatingResistor (a circuit and heat) and the RackPinion (a shaft and a rack).</p>
<p><b>Linking.</b> Physical ports are small squares in the colour of their domain: blue for electrical, green for translational, orange for
rotational, cyan for hydraulic, grey for pneumatic, red for thermal, purple for planar frames. Drag from a square to another to link them; drop onto a link to join the node at its nearer end. A dot marks a port where
several links meet. A port cannot be linked to one of another domain: an EMF joins a circuit to a shaft. Select a link to delete it.
<kbd>R</kbd> turns the selected components a quarter turn.</p>
<p><b>Signals in and out.</b> Driven sources (SignalVoltage, SignalCurrent, Force, Torque, Position, SignalPressure, SignalFlow, Heater, PrescribedTemperature) and
valves have a round signal input, and
sensors a round signal output, wired with ordinary connections. That is how a controller drives a motor and how a scope shows a
voltage or a speed.</p>
<p><b>Parameters.</b> Select a component to set its parameters, a number or an expression of the workspace (<code>R = "Rload"</code>
with <code>Rload</code> set in the model's init code). Each shows its unit, and an empty field takes the default. The main value is
written beside the symbol: <code>10 µF</code>, <code>c = 2000 N/m</code>.</p>
<p><b>Rules.</b> Every circuit needs a Ground. Flows are positive into a component (Modelica's sign conventions); mechanical flanges
carry positions and angles. A Capacitor starts at <code>v0</code>, an Inductor at <code>i0</code>, a Mass at <code>s0</code> and
<code>v0</code>. In the model's properties, <b>Physical start</b> = steady state starts the components at rest instead (all
derivatives zero). Physical models are often stiff: Rodas4 suits them, and ROS2 is a fixed-step solver that stays stable
on stiff models, for <b>Real time</b>. A network that cannot be solved (a voltage source shorted
by another, a capacitor straight across a driven source) is reported with the components involved.</p>
<p><b>Switching.</b> A diode, a switch, a hard stop and friction change from one mode to another while the simulation runs: a
diode blocks or conducts, a mass touches the stop or leaves it, a block sticks or slides. Numera finds the moment of each change
(an event) with the variable-step solvers and goes on from there in the new mode; the number of events is in the statistics above the
plots. Use Rodas4 or Dormand–Prince; with a fixed-step solver the modes change at the steps.</p>
<figure class="help-shot"><img src="help/app-physical-events.jpg" alt="A buck converter with an ideal switch and a diode, and its output settling at 6 V" loading="lazy"><figcaption>examples/buck_converter.nsim: a 10 kHz PWM drives the switch; the output settles at the duty cycle times 12 V.</figcaption></figure>
<p>The diode and the switch are ideal: a small resistance <code>Ron</code> when they conduct and a small conductance <code>Goff</code>
when they block (both 1e-5 by default). The hard stop is a stiff spring <code>c</code> with a damper <code>d</code> while the flange is
past it: the stiffer it is, the smaller the steps while it touches.</p>
<p><b>Probes.</b> A <b>Probe</b> block (under Scopes &amp; ports) gives any variable of a component as a signal: the current
<code>La.i</code> through an inductor, a capacitor's voltage <code>C1.v</code>, a node voltage <code>R1.p.v</code> or a speed
<code>rotor.w</code>. Choose it from the list in its properties; wire it to a scope or a controller like a sensor's output.</p>
<p><b>Analysis.</b> <b>Linearize</b> works through physical components with their exact Jacobian: mark a loop point at the
controller output to get the loop transfer for <code>margin</code>, or an input and an output for the plant. <code>findop</code> holds
a state by its component: <code>spec.states.rotor = [NaN 50]</code> (the angle is free, the speed 50 rad/s); a shaft angle that
nothing depends on is left free automatically.</p>
<p><b>Examples.</b> <code>examples/rc_filter.nsim</code> (RC low-pass filter), <code>examples/dc_motor.nsim</code> (speed control of a
motor built from R, L, EMF, inertia and friction, with a probe of its current), <code>examples/quarter_car.nsim</code> (a quarter car over a bump),
<code>examples/buck_converter.nsim</code> (a switching converter), <code>examples/hard_stop.nsim</code> (a mass bouncing on a stop)
<code>examples/stick_slip.nsim</code> (dry friction), <code>examples/hydraulic_cylinder.nsim</code> (position control of a cylinder
through a proportional valve), <code>examples/pneumatic_cylinder.nsim</code> (a 5/2 valve driving a pneumatic cylinder between its end stops),
<code>examples/heated_room.nsim</code> (a room, a wall and a window with a thermostat over two days),
<code>examples/double_pendulum.nsim</code> (a chaotic double pendulum, its tip on an XY scope) and
<code>examples/slider_crank.nsim</code> (a motor turning a crank that drives a slider against a spring).</p>
<p><b>Fitting parameters to measurements.</b> <code>[p, info] = simfit("motor.nsim", data, struct("J", [1e-3 1e-6 1], "b", [1e-3 0 1]))</code>
fits workspace variables that the model's blocks use (here an inertia and a friction) to measured signals: <code>data</code> is a struct or a
table with <code>t</code> and a column per measured signal, named as the model's scope or outport; each parameter is
<code>[start lower upper]</code>. Inputs come from the workspace, for example a From Workspace block reading the measured voltage
<code>[t v]</code>. It minimizes the misfit with <code>lsqnonlin</code> and reports <code>info.fit</code> (the fit percentage of
<code>compare</code>), <code>info.std</code> and <code>info.ci95</code> (from the Jacobian and the residual), <code>info.correlation</code>,
and <code>info.determined</code> with <code>info.notes</code> saying which parameters the data cannot determine (two inertias on one
shaft, a parameter the outputs do not depend on) or determine poorly. <b>Several experiments</b> are a cell array of data, each with its
own inputs in a field <code>vars</code> (for example <code>vars.Vin = [t v]</code>, set for that run only); a parameter given as
<code>struct("start", 0, "lower", -10, "upper", 10, "each", true)</code> has one value per experiment, which is how an initial condition
(a model parameter such as an inertia's <code>w0</code>) is fitted. <code>opts.outputs</code> names the signals to fit, or maps a model
signal to the data column measuring it (<code>struct("w", "speed")</code>); <code>opts.weights</code> weighs them; other fields go to
<code>lsqnonlin</code>; an <code>OutputFcn</code> is called every iteration with the parameters in their own units (in the order of
<code>info.names</code>) and <code>optimValues.fval</code> the residual, and returning true stops with the values so far. A recorded live run read with <code>nrecread</code> is data like any other (a vector point's element
<code>block_2</code> matches the model's <code>block[2]</code>): samples that are NaN (a point before its first message) are left out, and a
column named after a knob, slider, toggle or push button drives that control in the fit as it was moved during the run. <code>info.notes</code> is a cell array of strings.</p>
<p><b>Fit in the block editor.</b> <b>Fit data</b> in the toolbar opens the same fit as a dialog. Tick the parameters to fit (the names the
blocks use; start values come from the init code or the workspace) and give limits if you like; tick <b>Each</b> for a parameter that
has one value per experiment, such as an initial speed. Choose the measured data, a struct or table in the workspace or a recorded
live run (<b>Recorded run (.nrec file)</b>; the knobs, sliders and switches moved during it are played back into the fit), its time column and, for each measured column, the model signal it matches (simulate once
first so the dialog knows the signals). <b>Add experiment</b> fits several measurements together; <b>Workspace values for this run</b>
sets what that run used, such as <code>Vin = Vin2</code> for the input it was measured with. <b>Weights</b> make a signal count more or
less. <b>Fit</b> runs it, showing each iteration and its residual (<b>Stop</b> ends it, keeping no values), and shows each value with
its standard deviation and 95 % interval, the fit percentage per signal and experiment, plots of measured and fitted, and which
parameters the data cannot determine. <b>Use these values</b> sets them in the workspace and in the model's init code where it assigns
them (a value per experiment stays out).</p>
<p><b>In the file</b> a component is <code>{"id": "C1", "type": "Capacitor", "C": 1e-5}</code> and the links are a list of port pairs:</p>
<pre>"links": [["R1.n", "C1.p"], ["C1.n", "GND1.p"]]</pre>
<p><b>Own components</b> are written in a Modelica-like language (see <code>docs/PHYSICAL-MODELLING.md</code>). Modes are
<code>Boolean</code> and <code>Integer</code> variables with one equation each (<code>off = s &lt; 0;</code>, with <code>pre(x)</code>
for the value before the event), used in if-expressions (<code>v = s * (if off then 1 else Ron)</code>) and if-equations.
Equations may read <code>time</code> (<code>v = if time &lt; t0 then 0 else V;</code>): a comparison with it is an event the solver lands on.
A <code>constant Real unit_tau(unit = "N.m") = 1;</code> is a fixed value with a unit that the block does not show or let you set.</p>
<p><b>When a network cannot be solved</b> the message names the components and equations that cause it and what to change: two
sources across the same points (or current sources in series, or a rigid part fixed at two places) are named with the fix (remove one,
or put a resistor, spring or conductor between them); a circuit without a Ground says so; start values that cannot all hold name the
parameters to change (<code>C1.v0</code>); and a network that becomes singular as it switches (closed ideal switches with
<code>Ron = 0</code> in a loop with a source, an open one with <code>Goff = 0</code> against a current source) names the switches, their modes
and the parameter, at the time it happens.</p>
<p><b>C code.</b> <b>Generate C</b> works with physical components: the network becomes C functions with the same steps as the
simulator (and Newton's method where an own component needs it), the switching of diodes, switches and stops happens at the steps,
and the result matches the simulation step by step; a network that changes its choice of states as it moves (a pendulum written in
x and y) switches them in C too. Use RK4, or ROS2 for stiff models (a diode's tiny on-resistance): it stays
stable at a step a board can keep. Components that only make up the simulated plant (behind an analog input and a PWM output) stay
out of the firmware.</p>
<p><b>In subsystems.</b> Components can sit in subsystems, at any depth. A <b>Connection port</b> block (under Scopes &amp; ports)
in a subsystem is one of its physical ports: link the components inside to it, and outside link to the port of that name on the
subsystem's block (its <b>side</b> puts it on the left or right). What is linked to it inside and outside is one node, so a network
can spread over several levels and is simulated, linearized and generated to C as one. <b>Make subsystem</b> adds the connection
ports itself. A network in an enabled or action subsystem pauses while the subsystem is off and holds its states, or starts again from its start values when the subsystem resets its states; all of the network must be in that one subsystem. In a triggered subsystem a network is a continuous system sampled at the triggers, like an integrator there: it runs all the time with its inputs held from the latest trigger (switching modes when it must), and its outputs are taken at the triggers. A library block made from a subsystem with connection ports has them as its physical ports too. In the file a subsystem has its own
<code>"links"</code>, and outside its ports are <code>"plant.p"</code>.</p>
<p><b>From Modelica.</b> <code>importmodelica("circuit.mo", "circuit.nsim")</code> (or <code>numera modelica circuit.mo</code>)
reads a Modelica model built from Standard Library components that Numera has — resistors, capacitors, sources and sensors,
masses, springs, inertias, gears, heat capacitors, a few signal sources — joined by <code>connect</code> equations, and writes it as
a block model: its <code>parameter</code>s go into the model's init code, start values such as <code>Mass m(s(start = 0.1))</code>
into the components, the placement and the experiment's stop time along. <code>initial equation</code>s such as
<code>C1.v = 0.5</code> give start values; arrays of components such as <code>Resistor R[3](R = {1, 2, 3})</code> become
R_1, R_2, R_3. A model can use other models as components or extend them, from the same file or the other <code>.mo</code> files
of its folder (and package folders there, with <code>within</code> and <code>import</code>): their contents are joined in, named
<code>sub_R1</code>, through their connectors (pins, flanges, heat ports, <code>RealInput</code>, <code>input Real</code>). Arrays of
variables, parameters and connectors (<code>Real x[3]</code>) are used element by element, also in <code>for</code> loops
(<code>for i in 1:n - 1 loop connect(R[i].n, R[i + 1].p); end for;</code>); <code>when h &lt;= 0 then reinit(v, -e*pre(v)); end when;</code>
resets a state at the event; <code>initial equation der(C.v) = 0;</code> starts the physical components in a steady state.
Arrays connect element by element, whole (<code>connect(P.n, Q.p)</code>) or by ranges (<code>connect(R[1:n-1].n, R[2:n].p)</code>).
An equation linear in one unknown is solved for it: <code>C*der(v) = i</code>, <code>v = der(s)</code>, <code>der(L*i) = u</code>,
<code>y1 + y2 + y3 = 1</code>; equations linear in several unknowns (also an algebraic loop) are solved together.
If-expressions (<code>u = if time &lt; 1 then 1 else 0</code>, with <code>elseif</code>, <code>and</code>, <code>or</code>, <code>not</code>),
<code>if</code> equations whose branches give the same variables, and <code>algorithm</code> sections of assignments
(<code>y := 0; if c then y := 1; end if;</code>, and <code>for i in 1:n loop s := s + x[i]; end for;</code>) work; they switch without events.
Whole arrays work in equations and assignments, element by element: <code>der(x) = -k .* x</code>, <code>v = {1, 2, 3} + x</code>,
<code>total = sum(x)</code>. Of <code>Modelica.Blocks</code>: the sources Constant, Step, Sine, Ramp, TimeTable and Pulse, Gain, Add, Add3, Feedback, Product, Max, Min,
Abs, Sign, Limiter, DeadZone, SlewRateLimiter, FixedDelay, and FirstOrder, SecondOrder, TransferFunction, Derivative, PI, PID, Integrator and LimIntegrator, with their start values (<code>y_start</code>, <code>x_start</code>, <code>initType = InitialState</code> or <code>InitialOutput</code>; a transfer function starts from rest). <code>when</code> conditions may join comparisons
with <code>and</code>, <code>or</code> and <code>not</code>, with <code>elsewhen</code> branches. <code>record</code>s group parameters and variables (<code>parameter Data d(R = 200)</code>,
<code>d.R</code>). What is not in this subset is refused with its line. FMUs from other tools run in the <b>FMU</b> block (see Simulation &amp; C code).</p>
<p>Not yet: live tuning of component parameters; in imported Modelica, nonlinear systems of equations, <code>while</code> loops, matrices and user-defined connectors.
The design is in <code>docs/PHYSICAL-MODELLING.md</code>.</p>`,
    },
    {
      id: "assistant",
      title: "AI assistant",
      html: `
<p>The <b>Assistant</b> button (or <kbd>${MOD}</kbd>+<kbd>Shift</kbd>+<kbd>L</kbd>) opens a chat panel on the right. It talks to a model of
your choice: a server on this computer such as Ollama or LM Studio, any OpenAI-compatible service, or Anthropic. Choose the provider,
model and API key in <b>Settings › AI assistant</b>; the key stays in a settings file on this computer, is sent only to that
address, and is forgotten when you change the address. Plain <code>http</code> is allowed only to a server on this computer.</p>
<p><b>Sharing.</b> Nothing about your work is sent unless <b>Share</b> is ticked. Then the open notebook, script or block diagram goes
with your question, and the assistant can also work on your open files itself:</p>
<ul>
  <li><b>Look</b>: list the open notebooks, scripts and diagrams and read them, with the output and errors of cells that ran.
  A line in the chat shows each file it read.</li>
  <li><b>Change</b>: edit cells of a notebook or sections of a script, insert or delete cells, and add, remove, wire or set
  blocks of a diagram. Each change shows first as a card: a diff of the cells for notebooks and scripts, a checked list for
  diagrams. <b>Apply</b> makes it in the editor, where the tab is marked as unsaved; <b>Reject</b> leaves the file as it is, and the
  assistant is told which you chose. After applying, <b>Undo</b> on the card takes the whole change back, and
  <kbd>${MOD}</kbd>+<kbd>Z</kbd> works in each changed cell and in the diagram. Saving is up to you.</li>
  <li><b>Run</b>: run code in the console, run cells of a notebook or script, or simulate a diagram, and read the output, the
  errors or a summary of the signals, so it can check its work and fix what fails. By default each run asks first and
  shows the code it wants to run (<b>Run</b>, <b>Don't run</b>, or <b>Run all in this chat</b>, which stops asking until you
  start a new chat); <b>Settings › AI assistant</b> can let it run without asking.</li>
</ul>
<p>The send button turns into <b>Stop</b> while the assistant works; it also answers any card still waiting, as rejected.
Code blocks in answers have <b>Insert as cell</b>, <b>Run in console</b> and <b>Copy</b>.</p>
<p>Tools need a model that supports them (most recent cloud models, and local ones such as Qwen 2.5 or Llama 3.1 and later).
With a model that does not, the assistant says so and answers without reading or changing your files. A block diagram in a
separate window is out of its reach: bring it back to the main window first.</p>`,
    },
    {
      id: "export",
      title: "Export",
      html: `
<p>The <b>Export</b> button opens the Export dialog, where you pick the format and whether the code of code cells goes in;
text, results and plots always do. Numera remembers the choice for the next export. The notebook is saved with all its results as:</p>
<ul>
  <li><b>PDF</b>: typeset with Typst, built in (no TeX needed), with real formulas, highlighted code and vector plots.</li>
  <li><b>ODT</b>: OpenDocument text for LibreOffice or Word; formulas stay editable.</li>
  <li><b>HTML</b>: a single web page.</li>
  <li><b>LaTeX</b>: a <code>.zip</code> with a <code>.tex</code> file and its figures (plots as PDF), to upload to Overleaf or
  compile with pdflatex or lualatex. Figure, table and equation numbers and references are the same as in the
  other formats. Choose how citations are written under <b>Citations (LaTeX)</b>:
  <ul>
    <li><b>BibTeX</b> (the default): <code>\\citep</code> and <code>\\citet</code> commands (natbib), and the zip holds
    the notebook's <code>.bib</code> file. Overleaf runs BibTeX by itself; on your own computer run pdflatex, bibtex,
    then pdflatex twice.</li>
    <li><b>biblatex</b>: <code>\\parencite</code> and <code>\\textcite</code> with Biber; run pdflatex, biber,
    pdflatex.</li>
    <li><b>Self-contained</b>: the citations and the reference list are written out in the <code>.tex</code>, as in
    the PDF, so one pdflatex run is enough and no <code>.bib</code> is needed.</li>
  </ul></li>
</ul>
<p>Run the notebook first: cells that have not run are exported without results. On the command line,
<code>numera notebook export</code> picks the format from the file extension; add <code>--no-code</code> to leave the code out
and <code>--template report</code> to choose the layout. Code and its output stay on the page of the figure that follows them.
An animation (<code>movie</code>) shows its last frame in PDF and ODF and plays in HTML.</p>
<p>Tables, from the text or printed by the code, become real tables in every format. A long one breaks over pages with its
heading row repeated; a wide one is set smaller, and one too wide for that goes on a landscape page of its own (in
two-column layouts it spans both columns instead). Figures carry their plot's title (else its axis labels) as
alternative text for screen readers, and headings are real headings in the PDF's structure, the ODF outline and HTML.</p>
<h3>Title, layout and bibliography</h3>
<p>Front matter at the very top of the first text cell gives the export a title block, chooses the layout and names a
bibliography. In the notebook it shows as the title block:</p>
<pre>---
title: Step response of a damped system
subtitle: Lab report
author: [Ada Lovelace, Charles Babbage]
date: 22 December 2026
abstract: |
  We compute the step response and compare it with [@ogata2010].
template: two-column
bibliography: refs.bib
citation-style: ieee
lang: en-GB
---</pre>
<ul>
  <li><b>Layout</b> (<code>template</code>, or the Export dialog, which wins): <b>article</b> puts the title block above the text;
  <b>report</b> gives a title page, a table of contents and numbered sections; <b>two-column</b> sets the text in two columns
  under a title block across the page. HTML always has one column.</li>
  <li><b>Bibliography</b>: a BibTeX file (<code>.bib</code>) next to the notebook. Cite with <code>[@key]</code>,
  <code>[@key, p. 12]</code> or <code>[@a; @b]</code>, or in the sentence with <code>@key</code> ("as @ogata2010 shows").
  The cited entries are listed under <i>References</i> at the end. A key that is not in the file stays as written with a
  question mark.</li>
  <li><b>Citation style</b>: the PDF accepts any style Typst knows, such as <code>ieee</code> (the default), <code>apa</code>,
  <code>chicago-author-date</code> or <code>nature</code>. ODT and HTML follow it: numbered styles give <code>[1]</code> and a list in
  order of citation; author-year styles (<code>apa</code>, <code>chicago-author-date</code>, <code>harvard-cite-them-right</code>, …)
  give "(Kalman, 1960)" or "Kalman (1960)" and an alphabetical list.
  <code>reference-section-title</code> renames the <i>References</i> heading.</li>
  <li><b>Language</b> (<code>lang</code>, such as <code>en</code>, <code>nl</code> or <code>de-CH</code>; English when left out):
  the document's language for screen readers, hyphenation and spelling, written into the PDF, ODF, HTML and LaTeX.</li>
  <li><b>Figure, table and equation numbers</b> work in every format: see <i>Figures, tables, equations and references</i> under Notebooks.</li>
</ul>`,
    },
    {
      id: "keys",
      title: "Keyboard shortcuts",
      html: `
<table class="keys">
<tr><th colspan="2">Anywhere</th></tr>
<tr><td><kbd>F1</kbd></td><td>Open this help</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>N</kbd> / <kbd>${MOD}</kbd>+<kbd>Shift</kbd>+<kbd>N</kbd></td><td>New notebook / new script</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>O</kbd></td><td>Open</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>S</kbd> / <kbd>${MOD}</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd></td><td>Save / save as</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>E</kbd></td><td>Switch between the notebook and the simulation</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>K</kbd></td><td>All commands</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>,</kbd></td><td>Settings</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>.</kbd></td><td>Stop the running code (also the <b>Stop</b> button)</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>F</kbd> / ${MOD === "⌘" ? "<kbd>⌘</kbd>+<kbd>Alt</kbd>+<kbd>F</kbd>" : "<kbd>Ctrl</kbd>+<kbd>H</kbd>"}</td><td>Find / find and replace in the notebook or script</td></tr>
<tr><th colspan="2">Editing a cell</th></tr>
<tr><td><kbd>Shift</kbd>+<kbd>Enter</kbd></td><td>Run and go to the next cell</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>Enter</kbd></td><td>Run and stay</td></tr>
<tr><td><kbd>Alt</kbd>+<kbd>Enter</kbd></td><td>Run and insert a cell below</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>Shift</kbd>+<kbd>Enter</kbd></td><td>Run all cells</td></tr>
<tr><td><kbd>Enter</kbd></td><td>New line, indented like this one (one step more after <code>if</code>, <code>for</code>, <code>function</code>…)</td></tr>
<tr><td><kbd>Tab</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd></td><td>Indent / outdent (the selected lines)</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>]</kbd> / <kbd>${MOD}</kbd>+<kbd>[</kbd></td><td>Indent / outdent the lines</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>/</kbd></td><td>Comment or uncomment the lines</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>Z</kbd> / <kbd>${MOD}</kbd>+<kbd>Shift</kbd>+<kbd>Z</kbd></td><td>Undo / redo, step by step</td></tr>
<tr><td><kbd>Esc</kbd></td><td>Stop the running code; otherwise leave the text, the cell stays selected (command mode)</td></tr>
<tr><th colspan="2">Command mode (a cell selected, not editing)</th></tr>
<tr><td><kbd>Enter</kbd></td><td>Edit the cell</td></tr>
<tr><td><kbd>↑</kbd> <kbd>↓</kbd> or <kbd>K</kbd> <kbd>J</kbd>, <kbd>Home</kbd> <kbd>End</kbd></td><td>Previous / next cell, first / last</td></tr>
<tr><td><kbd>Shift</kbd>+<kbd>Enter</kbd> / <kbd>${MOD}</kbd>+<kbd>Enter</kbd></td><td>Run and go to the next cell / run</td></tr>
<tr><td><kbd>A</kbd> / <kbd>B</kbd></td><td>Insert a code cell above / below</td></tr>
<tr><td><kbd>Alt</kbd>+<kbd>↑</kbd> / <kbd>Alt</kbd>+<kbd>↓</kbd></td><td>Move the cell up / down</td></tr>
<tr><td><kbd>M</kbd> / <kbd>Y</kbd></td><td>Make it a text / code cell</td></tr>
<tr><td><kbd>D</kbd> <kbd>D</kbd></td><td>Delete the cell</td></tr>
<tr><td><kbd>Z</kbd></td><td>Bring back the deleted cell</td></tr>
<tr><th colspan="2">Console</th></tr>
<tr><td><kbd>Enter</kbd> / <kbd>Shift</kbd>+<kbd>Enter</kbd></td><td>Run / new line</td></tr>
<tr><td><kbd>↑</kbd> <kbd>↓</kbd></td><td>Command history</td></tr>
<tr><td><kbd>Ctrl</kbd>+<kbd>C</kbd></td><td>Stop the running code</td></tr>
<tr><th colspan="2">Find bar</th></tr>
<tr><td><kbd>Enter</kbd> / <kbd>Shift</kbd>+<kbd>Enter</kbd>, <kbd>F3</kbd></td><td>Next / previous result</td></tr>
<tr><td><kbd>Enter</kbd> in Replace / <kbd>${MOD}</kbd>+<kbd>Enter</kbd></td><td>Replace this one and go on / replace all</td></tr>
<tr><td><kbd>Esc</kbd></td><td>Close; the cursor goes to the result</td></tr>
<tr><th colspan="2">Block diagram</th></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>C</kbd> / <kbd>X</kbd> / <kbd>V</kbd> / <kbd>D</kbd></td><td>Copy / cut / paste / duplicate the selected blocks (also into another subsystem or tab)</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>A</kbd></td><td>Select all blocks</td></tr>
<tr><td><kbd>${MOD}</kbd>+<kbd>G</kbd> / <kbd>${MOD}</kbd>+<kbd>Shift</kbd>+<kbd>G</kbd></td><td>Make the selection a subsystem / expand the selected subsystem</td></tr>
<tr><td><kbd>R</kbd> / <kbd>Shift</kbd>+<kbd>R</kbd></td><td>Turn the selected blocks a quarter turn</td></tr>
<tr><td><kbd>Esc</kbd></td><td>Out of a subsystem or chart</td></tr>
<tr><th colspan="2">Files</th></tr>
<tr><td><kbd>↑</kbd> <kbd>↓</kbd>, <kbd>Enter</kbd></td><td>Select, open</td></tr>
<tr><td><kbd>Backspace</kbd></td><td>Parent folder</td></tr>
</table>`,
    },
  ];

  // site: making the pages of the web version (scripts/help-site.mjs), with no app behind them
  const st = { functions: [], byName: new Map(), root: null, current: "guide:start", runInConsole: null, site: false };
  const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  const $ = (s, el = document) => el.querySelector(s);

  // Function files on the search path come first, grouped by package.
  const MINE = "Your functions";
  function groupOf(name) {
    const f = st.byName.get(name);
    if (f && f.user) return f.package ? `Package ${f.package}` : MINE;
    for (const g of GROUPS) if (g.names.includes(name)) return g.name;
    return "Other";
  }
  function allGroups() {
    const pk = [...new Set(st.functions.filter((f) => f.user && f.package).map((f) => `Package ${f.package}`))].sort();
    return [MINE, ...pk, ...GROUPS.map((g) => g.name), "Other"];
  }

  // "sig — description\n  more lines" → parts
  function parse(f) {
    const [first, ...rest] = f.help.split("\n");
    const i = first.indexOf(" — ");
    // the console's help is wrapped by hand, the lines after the first two spaces in: they
    // join up again (the page wraps them), except where a line ends on purpose (the next one
    // is another form of the call, or a new sentence after a line without punctuation); lines
    // further in stay lines of code
    const self = new RegExp(`^(\\[[^\\]]*\\]\\s*=\\s*|\\w+\\s*=\\s*)?${f.name.replace(/[.$]/g, "\\$&")}\\(`);
    const soft = /[,(–-]$|\b(and|or|the|a|an|of|to|in|on|with|for|by|at|as|is|are|from|its|than|into|per|each|be|not|if|when|where|that|which|then|its)$/i;
    const ends = (prev, next) => !soft.test(prev) && (self.test(next) || (!/[.,;:!?)\]…"']$/.test(prev) && /^[A-Z][a-z]/.test(next)));
    const lines = [i > 0 ? first.slice(i + 3) : first];
    let prose = true;
    for (const l of rest) {
      const s = l.replace(/^ {2}/, "");
      const code = /^\s/.test(s) || !s.trim();
      if (!code && prose && !ends(lines[lines.length - 1].trimEnd(), s)) lines[lines.length - 1] += " " + s;
      else lines.push(s);
      prose = !code;
    }
    // the description is the first sentence; the rest follows it
    let k = -1;
    for (const m of lines[0].matchAll(/\.\s/g)) {
      if (!/\b(e\.g|i\.e|etc|vs|approx)$/.test(lines[0].slice(0, m.index))) { k = m.index; break; }
    }
    const desc = k > 0 ? lines[0].slice(0, k + 1) : lines[0];
    if (k > 0) lines[0] = lines[0].slice(k + 2);
    else lines.shift();
    return { sig: i > 0 ? first.slice(0, i) : f.name, desc, more: lines.join("\n").trim() };
  }

  // Link other functions mentioned as `name(` or `name ` in help text.
  function linkify(text, self) {
    return esc(text).replace(/\b([A-Za-z][A-Za-z0-9_]*)(?=\()/g, (m, n) =>
      n !== self && st.byName.has(n) ? `<a href="#" data-goto="fn:${n}">${n}</a>` : m,
    );
  }

  function build() {
    const root = document.createElement("div");
    root.id = "helpWindow";
    root.className = "help-window hidden";
    root.setAttribute("role", "dialog");
    root.setAttribute("aria-modal", "true");
    root.setAttribute("aria-label", "Numera help");
    root.innerHTML = `
      <div class="help-backdrop" data-close></div>
      <div class="help-box">
        <div class="help-head">
          <svg class="icon" aria-hidden="true"><use href="#i-help"/></svg>
          <span class="help-title">Help</span>
          <input id="helpSearch" type="search" placeholder="Search functions and guides…" autocomplete="off" spellcheck="false" aria-label="Search help">
          <button class="icon-btn" data-close title="Close (Esc)" aria-label="Close help"><svg class="icon" aria-hidden="true"><use href="#i-close"/></svg></button>
        </div>
        <div class="help-body">
          <nav class="help-nav" aria-label="Help contents"></nav>
          <article class="help-page" tabindex="-1"></article>
        </div>
      </div>`;
    document.body.appendChild(root);
    root.addEventListener("click", (e) => {
      if (e.target.closest("[data-close]")) return close();
      const go = e.target.closest("[data-goto]");
      if (go) {
        e.preventDefault();
        show(go.dataset.goto);
        return;
      }
      // a picture opens full size over the help; a click closes it
      const zoom = e.target.closest(".help-zoom");
      if (zoom) { zoom.remove(); return; }
      const pic = e.target.closest(".help-fig img, .help-shot img");
      if (pic) {
        const z = document.createElement("div");
        z.className = "help-zoom" + (pic.closest(".help-fig") ? " plot" : "");
        z.title = "Click to close";
        z.innerHTML = `<img src="${pic.getAttribute("src")}" alt="${esc(pic.alt)}">`;
        $(".help-box", st.root).appendChild(z);
        return;
      }
      const runBtn = e.target.closest("[data-run]");
      if (runBtn && st.runInConsole) {
        st.runInConsole(runBtn.closest(".ex-wrap").querySelector("pre").textContent);
        close();
      }
      const opener = e.target.closest("[data-open]");
      if (opener) {
        close();
        window.NumeraApp?.openFile?.(opener.dataset.open);
        return;
      }
      const ins = e.target.closest("[data-insert]");
      if (ins) {
        const cin = document.getElementById("consoleInput");
        if (cin) {
          cin.value = ins.dataset.insert;
          close();
          cin.focus();
          cin.setSelectionRange(cin.value.length, cin.value.length);
        }
      }
    });
    root.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        if ($("#helpSearch").value) {
          $("#helpSearch").value = "";
          renderNav();
        } else close();
      }
    });
    $("#helpSearch", root).addEventListener("input", renderNav);
    $("#helpSearch", root).addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        const first = $(".help-nav [data-goto]", root);
        if (first) show(first.dataset.goto);
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        $(".help-nav [data-goto]", root)?.focus();
      }
    });
    $(".help-nav", root).addEventListener("keydown", (e) => {
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      const links = [...root.querySelectorAll(".help-nav [data-goto]")];
      const i = links.indexOf(document.activeElement);
      if (i < 0) return;
      e.preventDefault();
      const j = i + (e.key === "ArrowDown" ? 1 : -1);
      if (j < 0) $("#helpSearch").focus();
      else links[Math.min(j, links.length - 1)].focus();
    });
    st.root = root;
  }

  function renderNav() {
    const q = $("#helpSearch").value.trim().toLowerCase();
    const nav = $(".help-nav", st.root);
    nav.innerHTML = q ? "" : contentsHtml(st.current);
    st.navTutorial = !q && inTutorial(st.current);
    if (!q) return markCurrent();
    const guides = GUIDES.filter((g) => g.title.toLowerCase().includes(q) || g.html.toLowerCase().includes(q));
    const parts = TUTORIAL.filter((p) => p.title.toLowerCase().includes(q) || p.html.toLowerCase().includes(q));
    // matching functions first (exact and prefix matches on top), then guides
    const fns = st.functions.filter((f) => f.name.toLowerCase().includes(q) || f.help.toLowerCase().includes(q));
    fns.sort((a, b) => rank(a, q) - rank(b, q) || a.name.localeCompare(b.name));
    let html = "";
    if (fns.length) html += `<div class="help-group">Functions</div>` + fns.map((f) => `<a href="#" class="fn" data-goto="fn:${f.name}">${f.name}</a>`).join("");
    if (guides.length || parts.length) html += guideLinks(guides, parts);
    nav.innerHTML = html || `<p class="help-none">Nothing matches “${esc(q)}”.</p>`;
    markCurrent();
  }

  // the tutorial's parts are listed in the contents while one of its pages is open
  const inTutorial = (target) => target === "guide:tutorial" || target.startsWith("tut:");

  function guideLinks(guides, parts) {
    const partLinks = parts.map((p) => `<a href="#" class="sub" data-goto="tut:${p.id}">${esc(p.title)}</a>`).join("");
    return `<div class="help-group">Guides</div>` + guides.map((g) => `<a href="#" data-goto="guide:${g.id}">${esc(g.title)}</a>` +
      (g.id === "tutorial" ? partLinks : "")).join("") + (guides.some((g) => g.id === "tutorial") ? "" : partLinks);
  }

  // The contents beside the page `target`.
  function contentsHtml(target) {
    return guideLinks(GUIDES, inTutorial(target) ? TUTORIAL : []) +
      `<div class="help-group">Function reference</div><a href="#" data-goto="fn:">All functions by topic</a>` +
      allGroups().filter((g) => st.functions.some((f) => groupOf(f.name) === g))
        .map((g) => `<a href="#" class="sub" data-goto="group:${esc(g)}">${esc(g)}</a>`).join("");
  }

  function rank(f, q) {
    const n = f.name.toLowerCase();
    return n === q ? 0 : n.startsWith(q) ? 1 : n.includes(q) ? 2 : 3;
  }

  function markCurrent() {
    st.root.querySelectorAll(".help-nav [data-goto]").forEach((a) => a.classList.toggle("active", a.dataset.goto === st.current));
  }

  // The pictures the examples draw: ui/help/*.svg, listed in ui/help/index.js by
  // scripts/help-figures.mjs (run it again after changing an example with data-fig).
  function figures(name) {
    const files = (name && window.NUMERA_HELP_FIGURES?.[name]) || [];
    return files.length
      ? `<div class="help-fig">${files.map((f) => `<img src="help/${f}" alt="${name.startsWith("fn-") ? `Plot drawn by the ${name.split("-")[1]} example` : "The plot this example draws"}" loading="lazy">`).join("")}</div>`
      : "";
  }

  function exampleBlocks(html) {
    // wrap runnable examples with a button, and show what they draw
    return html.replace(/<pre class="ex"(?: data-fig="([\w-]+)")?>([\s\S]*?)<\/pre>/g, (m, fig, code) =>
      `<div class="ex-wrap"><pre class="ex">${code}</pre>` +
      (st.site
        ? `<button class="run-ex" data-copy title="Copy this example">Copy</button></div>`
        : `<button class="run-ex" data-run title="Run this example in the console"><svg class="icon" aria-hidden="true"><use href="#i-play"/></svg>Run</button></div>`) +
      figures(fig),
    );
  }

  // Examples of single functions: from the galleries in the guides and from ui/help/examples/*.js.
  // An example written data-fig="fn-…" draws a picture, one written data-fn="…" does not;
  // a <pre class="out"> right after one shows what it prints. A function may have several.
  let fnExamples = null;
  function fnExample(name) {
    if (!fnExamples) {
      fnExamples = new Map();
      const sources = GUIDES.map((g) => g.html).concat(window.NUMERA_FN_EXAMPLES || []);
      const re = /<pre class="ex" data-(?:fig="fn-([\w-]+)"|fn="([\w.]+)")>[\s\S]*?<\/pre>(?:\s*<pre class="out">[\s\S]*?<\/pre>)?/g;
      for (const html of sources)
        for (const m of String(html).matchAll(re)) {
          // a second picture of one function is data-fig="fn-name-2" (names have no hyphens)
          const fn = m[1] ? m[1].split("-")[0] : m[2];
          if (!fnExamples.has(fn)) fnExamples.set(fn, []);
          fnExamples.get(fn).push(m[0].replace(/ data-fn="[\w.]+"/, ""));
        }
    }
    const ex = fnExamples.get(name);
    return ex ? `<h3>${ex.length > 1 ? "Examples" : "Example"}</h3>${ex.map(exampleBlocks).join("")}` : "";
  }

  function fnCard(f, full) {
    const p = parse(f);
    return `<section class="fn-card" id="fn-${f.name}">
      <h3>${full ? "" : `<a href="#" data-goto="fn:${f.name}">`}<code>${esc(f.name)}</code>${full ? "" : "</a>"}</h3>
      <pre class="sig">${linkify(p.sig, f.name)}</pre>
      <p>${linkify(p.desc, f.name)}</p>
      ${p.more ? `<pre class="more">${linkify(p.more, f.name)}</pre>` : ""}
    </section>`;
  }

  // The page `target` ("guide:plots", "tut:pde", "group:Plotting", "fn:plot", "fn:" for all functions).
  function pageHtml(target) {
    const [kind, arg] = [target.slice(0, target.indexOf(":")), target.slice(target.indexOf(":") + 1)];
    if (kind === "guide") {
      const g = GUIDES.find((x) => x.id === arg) || GUIDES[0];
      return `<h2>${esc(g.title)}</h2>${exampleBlocks(g.html)}`;
    } else if (kind === "tut") {
      const i = TUTORIAL.findIndex((p) => p.id === arg);
      const p = TUTORIAL[i], prev = TUTORIAL[i - 1], next = TUTORIAL[i + 1];
      const step = (x, cls, label) => x ? `<a href="#" class="${cls}" data-goto="tut:${x.id}"><span>${label}</span>${esc(x.title)}</a>` : "";
      return p
        ? `<div class="crumb"><a href="#" data-goto="guide:tutorial">Tutorial</a> · part ${i + 1} of ${TUTORIAL.length}</div>
          <h2>${esc(p.title)}</h2>${exampleBlocks(p.html)}
          <nav class="tut-steps" aria-label="Tutorial parts">${step(prev, "prev", "Previous")}${step(next, "next", "Next")}</nav>`
        : `<h2>Tutorial</h2>${tutorialHtml()}`;
    } else if (kind === "group") {
      const fns = st.functions.filter((f) => groupOf(f.name) === arg);
      const intro = arg === MINE ? `<p>Function files on your search path: your library folder, your <code>addpath</code> folders and the current folder. Their help is the comment right after the <code>function</code> line.</p>` : "";
      return `<h2>${esc(arg)}</h2>${intro}` + fns.map((f) => fnCard(f, false)).join("");
    } else if (kind === "fn" && arg) {
      const f = st.byName.get(arg);
      if (!f) {
        return `<h2>${esc(arg)}</h2><p>There is no function called <code>${esc(arg)}</code>, built in or as <code>${esc(arg)}.nm</code> on the search path.
          Try searching, or see <a href="#" data-goto="fn:">all functions</a>. To add your own, save <code>${esc(arg)}.nm</code> in your library folder (<code>userpath</code>); see <a href="#" data-goto="guide:path">Your functions and packages</a>.</p>`;
      } else {
        const g = groupOf(f.name);
        const related = st.functions.filter((x) => x.name !== f.name && groupOf(x.name) === g).slice(0, 40);
        return `<div class="crumb"><a href="#" data-goto="group:${esc(g)}">${esc(g)}</a></div>
          <h2><code>${esc(f.name)}</code></h2>${fnCard(f, true).replace(/<h3>[\s\S]*?<\/h3>/, "")}${f.user ? "" : fnExample(f.name)}
          ${f.user ? `<p class="fn-file">${f.script ? "Script" : "Function"} file <code>${esc(f.file)}</code>${f.package ? ` in package <b>${esc(f.package)}</b>` : ""}</p>` : ""}
          ${st.site ? "" : `<p><button class="insert" data-insert="${esc(f.name)}${f.script ? "" : "("}">Use in the console</button>${f.user && window.NumeraApp?.openFile ? ` <button class="insert" data-open="${esc(f.file)}">Open the file</button>` : ""}</p>`}
          ${related.length ? `<h3 class="related">Related</h3><p class="related-list">${related
            .map((x) => `<a href="#" data-goto="fn:${x.name}"><code>${x.name}</code></a>`).join(" ")}</p>` : ""}`;
      }
    } else {
      const mine = st.functions.filter((f) => f.user).length;
      let html = `<h2>Function reference</h2><p>${st.functions.length - mine} built-in functions${mine ? ` and ${mine} of your own` : ""}. Click a name for details.</p>`;
      for (const g of allGroups()) {
        const fns = st.functions.filter((f) => groupOf(f.name) === g);
        if (!fns.length) continue;
        html += `<h3><a href="#" data-goto="group:${esc(g)}">${esc(g)}</a></h3><dl class="fn-index">` +
          fns.map((f) => `<dt><a href="#" data-goto="fn:${f.name}"><code>${f.name}</code></a></dt><dd>${esc(parse(f).desc)}</dd>`).join("") + "</dl>";
      }
      return html;
    }
  }

  function show(target) {
    st.current = target;
    const page = $(".help-page", st.root);
    page.innerHTML = pageHtml(target);
    page.scrollTop = 0;
    if (inTutorial(target) !== !!st.navTutorial && !$("#helpSearch").value.trim()) renderNav();
    markCurrent();
  }

  function open(topic) {
    if (!st.root) build();
    renderNav();
    st.root.classList.remove("hidden");
    if (topic) show(st.byName.has(topic) || topic === "" ? `fn:${topic}` : topic.includes(":") ? topic : `fn:${topic}`);
    else show(st.current);
    $("#helpSearch").focus();
    $("#helpSearch").select();
  }

  function close() {
    st.root?.classList.add("hidden");
  }

  const isOpen = () => !!st.root && !st.root.classList.contains("hidden");

  function setFunctions(list) {
    st.functions = [...list].sort((a, b) => a.name.localeCompare(b.name));
    st.byName = new Map(st.functions.map((f) => [f.name, f]));
    if (isOpen()) renderNav();
  }

  window.addEventListener("keydown", (e) => {
    if (e.key === "F1") {
      e.preventDefault();
      isOpen() ? close() : open();
    }
  });

  // The web version (scripts/help-site.mjs): every page as plain HTML, so search engines can
  // read it. Gives the pages in the order of the contents; the links in `html` and `nav` are
  // still data-goto="<target>", for the script to turn into addresses.
  function staticPages(functions) {
    st.site = true;
    setFunctions(functions);
    const text = (html) => html.replace(/<pre[\s\S]*?<\/pre>|<svg[\s\S]*?<\/svg>/g, " ").replace(/<[^>]+>/g, "").replace(/\s+/g, " ").trim();
    const groups = allGroups().map((g) => [g, st.functions.filter((f) => groupOf(f.name) === g)]).filter(([, fns]) => fns.length);
    const list = [
      ...GUIDES.map((g) => ({ target: `guide:${g.id}`, title: g.title, about: text(g.html), search: g.html })),
      ...TUTORIAL.map((p) => ({ target: `tut:${p.id}`, title: p.title, about: text(p.html), search: p.html })),
      { target: "fn:", title: "Function reference", about: `All ${st.functions.length} built-in functions of Numera by topic, with examples.`, search: "" },
      ...groups.map(([g, fns]) => ({ target: `group:${g}`, title: g, about: `${g} functions in Numera: ${fns.map((f) => f.name).join(", ")}.`, search: "" })),
      ...st.functions.map((f) => {
        const p = parse(f);
        return { target: `fn:${f.name}`, title: f.name, about: `${p.sig}: ${p.desc}`, search: esc(f.help) };
      }),
    ];
    return list.map((p) => ({ ...p, html: pageHtml(p.target), nav: contentsHtml(p.target) }));
  }

  window.NumeraHelp = { open, close, isOpen, setFunctions, staticPages, onRun: (fn) => (st.runInConsole = fn), groups: GROUPS };
})();
