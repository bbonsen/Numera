//! How many arguments each builtin takes.
//!
//! A builtin reads the arguments it knows; one too many used to be ignored, so a call such
//! as `lyap(A, B, C)` quietly answered a different question. [`check`] runs before every
//! builtin. A new builtin must be listed here, with its largest number of arguments or as
//! one that checks its arguments itself (a test compares the lists with the registry).

use crate::error::{Error, Result};

/// The most arguments a builtin takes; None for a function that checks them itself.
/// `Some(None)` is a listed function without a limit, `None` an unlisted one.
fn max_args(name: &str) -> Option<Option<usize>> {
    if let Some(n) = crate::stats::max_args(name) {
        return Some(n);
    }
    if let Some(n) = crate::everyday::max_args(name) {
        return Some(n);
    }
    if let Some(n) = crate::everyday_numeric::max_args(name) {
        return Some(n);
    }
    if let Some(n) = crate::everyday_data::max_args(name) {
        return Some(n);
    }
    if let Some(n) = crate::everyday_more::max_args(name) {
        return Some(n);
    }
    if let Some(n) = crate::everyday_text::max_args(name) {
        return Some(n);
    }
    if let Some(n) = crate::everyday_lang::max_args(name) {
        return Some(n);
    }
    if let Some(n) = crate::deltri::max_args(name) {
        return Some(n);
    }
    if let Some(n) = crate::scattered::max_args(name) {
        return Some(n);
    }
    if let Some(n) = crate::data::reshape::max_args(name) {
        return Some(n);
    }
    Some(Some(match name {
        // fitting, interpolation and integration (numeric/)
        "unmkpp" => 1,
        "deconv" | "polyder" | "polyint" | "ppval" => 2,
        "polyfit" | "residue" | "spline" | "pchip" | "makima" | "mkpp" | "trapz" | "cumtrapz" => 3,
        "polyval" => 4,
        // ODE solvers of the language (numera-sim's lang_ode)
        "odeget" | "deval" => 3,
        "ode45" | "ode23" | "ode113" | "ode23s" | "ode15s" => 4,
        "ode15i" => 5,
        "decic" => 7,
        "odeset" | "c2dOptions" | "stepinfo" => return Some(None),
        // search path and packages (search_path.rs): pkg checks its own words
        "userpath" => 0,
        "genpath" | "savepath" | "doc" => 1,
        "pkg" => return Some(None),
        // image colour scales and files, maps (imaging.rs, geo_cmds.rs, numera-data)
        "imfinfo" | "readgeojson" | "geobasemap" => 1,
        "geolimits" => 2,
        "colorbar" => 16,
        "georasterinfo" => 1,
        "geotiffwrite" => 3,
        "fill" | "patch" | "addCustomBasemap" => return Some(None),
        "removeCustomBasemap" | "parquetinfo" => 1,
        "parquetread" | "scantable" | "lazytable" | "featherread" => return Some(None),
        "parquetwrite" | "featherwrite" => 2,
        // lazy tables (numera-data lazytable.rs)
        "gather" | "explain" => 1,
        "where" | "select" => 2,
        // timetables (data/rowtimes.rs)
        "timetable" | "readtimetable" => return Some(None),
        "istable" | "istabular" | "istimetable" | "timetable2table" => 1,
        "isregular" => 2,
        "table2timetable" | "timerange" => 3,
        "varfun" | "rowfun" | "outerjoin" | "innerjoin" | "join" => return Some(None),
        "convertvars" => 3,
        "lag" => 2,
        "calyears" | "calquarters" | "calmonths" | "calweeks" | "caldays" | "iscalendarduration" => 1,
        "between" => 3,
        "time" => 1,
        "caldiff" => 2,
        "calendarDuration" => 6,
        "categorical" => return Some(None),
        "categories" | "countcats" | "iscategorical" | "isundefined" | "isordinal" => 1,
        "removecats" => 2,
        "iscategory" | "addcats" | "reordercats" => 2,
        "renamecats" | "mergecats" => 3,
        // files by identifier, paths and JSON (fileio.rs, numera-data json.rs)
        "fclose" | "fgetl" | "feof" | "frewind" | "ftell" | "fileparts" | "jsondecode" => 1,
        "fgets" => 2,
        "fscanf" => 3,
        "datenum" => 6,
        "insert" | "configureDictionary" => 3,
        "lookup" => 4,
        "numEntries" | "isConfigured" | "types" | "entries" | "onCleanup" => 1,
        "fread" | "fwrite" => 5,
        // dictionaries (dict.rs) and patterns (pattern.rs)
        "dictionary" => return Some(None),
        "pattern" | "optionalPattern" | "textBoundary" | "lineBoundary" | "letterBoundary" | "lookAheadBoundary" | "lookBehindBoundary" => 1,
        "regexpPattern" | "caseInsensitivePattern" | "caseSensitivePattern" => 1,
        "digitsPattern" | "lettersPattern" | "alphanumericsPattern" | "whitespacePattern" | "wildcardPattern" => 2,
        "characterListPattern" | "extract" => 2,
        "asManyOfPattern" | "asFewOfPattern" => 3,
        "fseek" => 3,
        "fopen" => 4,
        "fullfile" | "jsonencode" => return Some(None),
        "geoplot" | "geoscatter" | "geodensityplot" | "geodensity" | "geoshow" | "mapshow" | "readgeoraster" | "geotiffread" | "georefcells"
        | "georefpostings" | "maprefcells" | "maprefpostings" => return Some(None),
        // 1-D PDEs (numera-sim's pdepe)
        "pdeval" => 4,
        "pdepe" => return Some(None),
        "meshgrid" => 3,
        "interp3" | "interpn" | "ndgrid" => return Some(None),
        "interp1" | "interp2" | "griddedInterpolant" | "integral" | "quadgk" | "integral2" | "integral3" => return Some(None),
        "pi" | "e" | "i" | "j" | "clc" | "who" | "whos" | "pwd" | "tic" | "lasterr" | "path" | "gcf" | "gca" | "inputParser" => 0,
        "clf" | "toc" => 1,
        // containers.Map, inputParser and type checks (language)
        "keys" | "isnumeric" | "islogical" | "isfloat" | "isinteger" | "isscalar" | "isvector" | "isrow" | "iscolumn" | "ismatrix" | "isobject" |
        "mustBeNumeric" | "mustBeNumericOrLogical" | "mustBePositive" | "mustBeNonnegative" | "mustBeInteger" | "mustBeFinite" | "mustBeNonempty" |
        "mustBeText" | "mustBeTextScalar" | "mustBeNonzeroLengthText" => 1,
        "values" | "isKey" | "remove" | "isa" | "mustBeMember" => 2,
        // N-D arrays, integer and single classes (ndarray)
        "ndims" | "squeeze" | "int8" | "int16" | "int32" | "int64" | "uint8" | "uint16" | "uint32" | "uint64" | "single" | "flintmax" | "realmax" |
        "realmin" => 1,
        "permute" | "ipermute" | "cumprod" | "intmax" | "intmin" | "bitand" | "bitor" | "bitxor" | "bitshift" => 2,
        "cast" | "idivide" => 3,
        "cat" | "vertcat" => return Some(None),
        "addRequired" | "assignin" | "evalin" => 3,
        "narginchk" | "nargoutchk" | "eval" => 2,
        "nargin" | "nargout" | "cellstr" => 1,
        "addOptional" => 4,
        "eps" | "abs" | "sqrt" | "exp" | "log" | "log10" | "log2" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "sinh" | "cosh" | "tanh" | "floor" |
        "ceil" | "fix" | "sign" | "deg2rad" | "rad2deg" | "isnan" | "length" | "numel" | "isempty" | "inv" | "det" | "trace" | "transpose" | "svd" | "cond" |
        "pinv" | "chol" | "lu" | "expm" | "poly" | "rng" | "disp" | "mat2str" | "str2num" | "class" | "run" | "cd" | "help" | "real" | "imag" | "conj"
        | "angle" | "isreal" | "iscomplex" | "fieldnames" | "isstruct" | "struct2cell" | "iscell" | "iscellstr" | "num2cell" | "cell2mat" | "rethrow" |
        "string" | "isstring" | "upper" | "lower" | "strtrim" | "strlength" | "str2double" | "which" | "milliseconds" | "seconds" | "minutes" | "hours" |
        "days" | "years" | "year" | "month" | "day" | "hour" | "minute" | "second" | "weekday" | "posixtime" | "tzoffset" | "timezones" | "exceltime" | "isdatetime" |
        "isduration" | "isnat" | "table2array" | "height" | "width" | "colnames" | "summary" | "xlim" | "ylim" | "zlim" | "clim" | "caxis" | "hold" |
        "grid" | "str2sym" | "expand" | "factor" | "cancel" | "numden" | "symvar" | "lhs" | "rhs" | "harmonic" | "double" | "sym2poly" | "isAlways" | "assumptions" |
        "heaviside" | "dirac" | "tfdata" | "zpkdata" | "ssdata" | "pole" | "zero" | "dcgain" | "isstable" | "margin" | "piddata" | "pidstddata" |
        "hsvd" | "allmargin" | "acosh" | "asinh" | "atanh" | "erf" | "erfc" | "sinint" | "cosint" | "ischar" | "isfinite" | "isinf" | "digits" |
        "hankelsv" | "hinfnorm" | "colormap" | "theme" | "im2double" | "rgb2gray" | "imread" | "viridis" | "plasma" | "inferno" | "magma" | "cividis" | "gray" | "hot" | "cool" | "jet" | "robstab" | "wcgain" | "frdata" => 1,
        "findop" | "trim" => 2,
        "yyaxis" | "xticks" | "yticks" | "sphere" | "ginput" | "drawnow" => 1,
        "cylinder" => 2,
        "ellipsoid" => 7,
        // sparse matrices and iterative solvers (phase 8)
        "full" | "issparse" | "nnz" | "nzmax" | "nonzeros" | "spones" | "delsq" => 1,
        "speye" | "spfun" | "numgrid" | "ilu" | "sprandsym" => 2,
        "spalloc" | "sprand" | "sprandn" | "find" => 3,
        "spdiags" => 4,
        "sparse" => 6,
        "ichol" => 2,
        "gallery" => 5,
        "pcg" | "bicgstab" | "minres" | "lsqr" => 7,
        "gmres" => 8,
        "eigs" | "svds" => return Some(None),
        // 2-D finite elements (pde/)
        "createpde" | "adaptmesh" | "multicuboid" | "multicylinder" | "multisphere" | "importGeometry" | "pdegplot" => return Some(None),
        "decsg" | "initmesh" | "refinemesh" => return Some(None),
        "csgdel" => 3,
        "geometryFromEdges" | "setInitialConditions" => 3,
        "generateMesh" | "applyBoundaryCondition" | "specifyCoefficients" | "pdeplot" | "pdemesh" => return Some(None),
        "solvepde" | "solvepdeeig" => 2,
        "pdeReduce" => return Some(None),
        "elasticityC" => 3,
        // animations (plot_frames.rs)
        "getframe" => 1,
        "movie" => 3,
        "findNodes" => 4,
        "interpolateSolution" | "evaluateGradient" => 5,
        "assema" => 5,
        // the model, then the options "RealTime", "Duration", "Live" and "Record" with their values
        "simulate" => 9,
        // a recording's file (or text)
        "nrecread" => 1,
        // show(x), show(x, format), show(name, x, format)
        "show" => 3,
        "typeset" => 1,
        // cell2struct(c, fields, dim)
        "cell2struct" => 3,
        // classdef: properties(obj), methods(obj), ismethod(obj, name), isprop(obj, name)
        "properties" | "methods" => 1,
        "ismethod" | "isprop" => 2,
        "enumeration" => 1,
        "addlistener" | "listener" => 4,
        "notify" => 3,
        "isvalid" | "copy" | "metaclass" => 1,
        "addprop" | "findprop" => 2,
        "findobj" => return Some(None),
        // delete(lh) of a listener
        "delete" => 1,
        // units: unit("km/h"), convert(x, "m/s"), unitof(x), isquantity(x)
        "unit" | "unitof" | "isquantity" => 1,
        "convert" => 2,
        // linear algebra (phase 1b)
        "sqrtm" | "logm" | "vander" | "compan" | "hilb" | "magic" => 1,
        "pascal" => 2,
        "rcond" => 1,
        "ordschur" => 3,
        "ordqz" => 5,
        "triu" | "tril" | "null" | "orth" | "rref" | "schur" | "hess" | "ldl" | "balance" | "funm" | "givens" | "subspace" | "lsqnonneg" | "toeplitz" | "hankel" => 2,
        "qr" | "qz" | "sylvester" | "linsolve" | "lsqminnorm" | "circshift" => 3,
        "linearize" => 5,
        "frestimate" => 4,
        "round" | "size" | "diag" | "cumsum" | "prod" | "any" | "all" | "xor" | "mod" | "rem" | "atan2" | "hypot" |
        "dot" | "cross" | "norm" | "rank" | "roots" | "latex" | "num2str" | "strcmp" | "exist" | "complex" | "isfield"
        | "rmfield" | "getfield" | "startsWith" | "endsWith" | "split" | "strsplit" | "strjoin" | "datestr" | "array2table" | "head" | "tail" | "removevars" |
        "histcounts" | "sym" | "collect" | "jacobian" | "hessian" | "partfrac" | "poly2sym" | "assume" | "assumeAlso" |
        "imhist" | "kroneckerDelta" | "vpa" | "rewrite" | "divergence" | "curl" | "laplacian" | "series" | "parallel" | "minreal" | "d2c" | "rlocus" | "lyap" | "pade" | "ctrb" | "obsv" | "lft" | "usample" | "robgain" | "mussv" => 2,
        "linspace" | "sum" | "mean" | "median" | "eig" | "replace" | "strrep" | "setfield" | "sortrows" | "matches" | "dateshift" |
        "saveas" | "subplot" | "subs" | "coeffs" | "laplace" | "ilaplace" | "ztrans" | "iztrans" | "feedback" | "balred" | "loopsens" | "place" |
        "acker" | "conv2" | "fspecial" | "imresize" | "hinfsyn" | "h2syn" | "ncfsyn" | "colorednoise" | "mvnrnd" | "logspace" | "diskmargin" => 3,
        "combine" | "symsum" | "gbasis" | "contains" | "int" | "limit" | "lqr" | "ureal" | "awgn" | "wgn" | "dlqr" | "care" | "dare" | "tzero" | "pidtune" | "c2d" | "max" | "min" | "std" | "var" |
        "kalman" | "mixsyn" | "frd" | "imrotate" => 4,
        "sort" | "pid" | "pidstd" | "simplify" | "uss" | "imfilter" | "groupsummary" => 5,
        "lqe" | "idare" | "ultidyn" | "dlqrfinite" | "solve" | "exportgraphics" => 6,
        "icare" | "lqrfinite" | "musyn" => 7,
        "lsim" => 8,
        "evalfr" | "freqresp" => 2,
        // signal processing
        "nextpow2" | "rectwin" => 1,
        "fftshift" | "ifftshift" | "hann" | "hamming" | "blackman" | "kaiser" => 2,
        "fft" | "fft2" | "filtfilt" | "conv" | "freqs" => 3,
        "ifft" | "ifft2" | "xcorr" | "butter" | "bilinear" => 4,
        "filter" | "cheby1" | "cheby2" | "fir1" | "freqz" | "periodogram" => 5,
        "ellip" | "pwelch" | "spectrogram" => 6,
        // root finding and optimization
        "optimget" | "fzero" | "fminsearch" | "fminunc" | "fsolve" => 3,
        "fminbnd" => 4,
        "lsqnonlin" => 5,
        "lsqcurvefit" => 7,
        "linprog" => 8,
        "intlinprog" => 10,
        "fminimax" => 10,
        "fgoalattain" => 12,
        "quadprog" | "fmincon" => 10,
        "optimset" | "optimoptions" => return Some(None),
        "Inf" | "inf" | "NaN" | "nan" | "true" | "false" | "zeros" | "ones" | "eye" | "rand" | "randn" | "cell" | "strings" | "NaT" | "reshape" | "repmat" |
        "horzcat" | "sprintf" | "fprintf" | "printf" | "error" | "feval" | "clear" | "struct" | "cellfun" | "arrayfun" | "isequal" | "deal" | "strcat" |
        "addpath" | "rmpath" | "datetime" | "duration" | "save" | "load" | "readtable" | "writetable" | "table" | "plot" | "scatter" | "bar" | "stairs" |
        "area" | "stem" | "semilogx" | "semilogy" | "loglog" | "polarplot" | "histogram" | "errorbar" | "pie" | "boxplot" | "contour" | "contourf" | "imagesc"
        | "imshow" | "image" | "imwrite" | "heatmap" | "violin" | "surf" | "mesh" | "plot3" | "scatter3" | "quiver" | "quiver3" | "contour3" | "triplot" | "trisurf" | "trimesh" | "tetramesh" | "pdeplot3D" | "xline" | "yline" | "xregion" | "yregion" | "text" | "gtext" | "annotation" | "title" | "xlabel" | "ylabel" | "zlabel" | "subtitle" | "sgtitle" | "plotyy" | "xticklabels" | "yticklabels" | "triangulation" | "figure" | "close" | "legend" | "axis" | "set" | "get" | "view" | "print" | "syms" | "diff" | "taylor" | "matlabFunction" | "dsolve" | "pdsolve"
        | "char" | "containers.Map" | "global" | "persistent" | "addParameter" | "addParamValue" | "parse" | "tf" | "zpk" | "ss" | "step" | "impulse" | "bode" | "nyquist" | "sigma" | "nichols" | "pzmap" | "usubs" => return Some(None),
        "blkdiag" | "kron" => return Some(None),
        "arx" | "iddata" | "tfest" | "oe" | "armax" | "bj" | "ar" | "recursiveARX" | "recursiveLS" | "rarx" | "reset" | "nlarx" | "idSigmoidNetwork" | "idLinear" | "compare" | "predict" | "resid" | "wcdiskmargin" => return Some(None),
        "compose" | "textscan" => return Some(None),
        _ => return None,
    }))
}

/// An error if `name` is called with more arguments than it can use.
/// The argument limit of `name`, if it has one (looked up once per builtin).
pub(crate) fn limit(name: &str) -> Option<usize> {
    max_args(name).flatten()
}

pub(crate) fn check(name: &str, given: usize) -> Result<()> {
    match max_args(name) {
        Some(Some(max)) if given > max => Err(too_many(name, max, given)),
        _ => Ok(()),
    }
}

/// The same check for a limit that depends on the other arguments.
pub(crate) fn at_most(name: &str, max: usize, given: usize) -> Result<()> {
    if given > max { Err(too_many(name, max, given)) } else { Ok(()) }
}

fn too_many(name: &str, max: usize, given: usize) -> Error {
    let takes = match max {
        0 => "no arguments".to_string(),
        1 => "one argument".to_string(),
        n => format!("at most {n} arguments"),
    };
    Error::msg(format!("{name} takes {takes}, got {given}")).hint(format!("see help(\"{name}\")"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_builtin_declares_its_arguments() {
        let it = crate::Interpreter::new();
        let missing: Vec<_> = it.builtin_names().into_iter().filter(|n| super::max_args(n).is_none()).collect();
        assert!(missing.is_empty(), "add these to max_args in arity.rs: {missing:?}");
    }
}
