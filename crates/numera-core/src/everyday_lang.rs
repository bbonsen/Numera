//! Everyday language builtins: comparing with NaN (`isequaln`), calling builtins and
//! functions in other ways (`builtin`, `colon`, `nthargout`), cells and structs
//! (`celldisp`, `orderfields`), checking arguments (`validateattributes`), errors and
//! warnings (`MException`, `throw`, `getReport`, `lastwarn`), the system (`getenv`,
//! `setenv`, `ispc`, `isunix`, `ismac`, `computer`, `version`) and the clock (`now`,
//! `date`, `clock`, `etime`).

use crate::containers::{CellArray, StructArray};
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;

type BuiltinFn = fn(&mut Interpreter, Vec<Value>, usize) -> Result<Vec<Value>>;

struct Spec {
    name: &'static str,
    max: Option<usize>,
    help: &'static str,
    f: BuiltinFn,
}

const fn spec(name: &'static str, max: Option<usize>, help: &'static str, f: BuiltinFn) -> Spec {
    Spec { name, max, help, f }
}

const SPECS: &[Spec] = &[
    spec("isequaln", None, "isequaln(a, b, …) — like isequal, but NaN equals NaN (and a missing string another missing string)", isequaln),
    spec("builtin", None, "builtin(name, args…) — call the builtin function name, even where a function file or a class method of that name hides it", builtin),
    spec("colon", Some(3), "colon(a, b) — a:b; colon(a, step, b) — a:step:b", colon),
    spec("nthargout", None, "nthargout(n, f, args…) — the n-th output of f(args…), e.g. nthargout(2, @max, [3 9 4]) gives 2;\n  with several n (a vector), a cell array of those outputs", nthargout),
    spec("celldisp", Some(2), "celldisp(c) — show every element of the cell array c, named c{1}, c{2}, …; celldisp(c, name) uses name", celldisp),
    spec("orderfields", Some(2), "orderfields(s) — the struct s with its fields in alphabetical order; orderfields(s, order) in the order of\n  a cell or string array of names, a permutation vector, or another struct's fields. [t, p] = orderfields(…) also gives the permutation", orderfields),
    spec("validateattributes", Some(6), "validateattributes(A, classes, attributes) — an error unless A is of one of the classes and has every attribute;\n  validateattributes(A, classes, attributes, funcName, varName, argIndex) names them in the message.\n  Classes: \"numeric\", \"double\", \"single\", \"logical\", \"char\", \"string\", \"cell\", \"struct\", \"function_handle\", integer types ({} for any).\n  Attributes: \"positive\", \"nonnegative\", \"nonzero\", \"integer\", \"finite\", \"nonnan\", \"real\", \"nonempty\", \"scalar\", \"vector\", \"row\",\n  \"column\", \"2d\", \"square\", \"binary\", \"even\", \"odd\", \"increasing\", \"decreasing\", \"nondecreasing\", \"nonincreasing\", \"nonsparse\",\n  and with a value: \">\", \">=\", \"<\", \"<=\", \"numel\", \"nrows\", \"ncols\", \"ndims\", \"size\" (NaN for any size along a dimension)", validateattributes),
    spec("MException", None, "ME = MException(id, msg, values…) — an error to throw later with throw(ME); msg is formatted like sprintf.\n  ME has the fields identifier, message and stack, as an error caught with try/catch", mexception),
    spec("throw", Some(1), "throw(ME) — raise the error ME (from MException or try/catch)", throw),
    spec("throwAsCaller", Some(1), "throwAsCaller(ME) — raise the error ME, as throw does", throw),
    spec("addCause", Some(2), "ME = addCause(ME, cause) — the error ME with the error cause added to ME.cause (getReport lists the causes)", add_cause),
    spec("getReport", Some(3), "getReport(ME) — the text of the error ME: its message, then where it happened", get_report),
    spec("lastwarn", Some(2), "[msg, id] = lastwarn — the last warning's message and identifier; lastwarn(msg, id) sets them (lastwarn('') clears)", lastwarn),
    spec("getenv", Some(1), "getenv(name) — the value of the environment variable name ('' when it is not set)", getenv),
    spec("setenv", Some(2), "setenv(name, value) — set the environment variable name for this session and the programs it starts; setenv(name) sets it to ''", setenv),
    spec("ispc", Some(0), "ispc — true on Windows", ispc),
    spec("isunix", Some(0), "isunix — true on Linux and macOS", isunix),
    spec("ismac", Some(0), "ismac — true on macOS", ismac),
    spec("computer", Some(1), "computer — the platform: 'MACA64', 'MACI64', 'GLNXA64' or 'PCWIN64'; [c, maxsize, endian] = computer", computer),
    spec("version", Some(1), "version — Numera's version as text", version),
    spec("now", Some(0), "now — the current date and time as a serial date number (days since year 0, local time)", now),
    spec("date", Some(0), "date — today's date as text, dd-mmm-yyyy, e.g. 31-Dec-2026", date),
    spec("clock", Some(0), "clock — the current local date and time as [year month day hour minute seconds]", clock),
    spec("typecast", Some(2), "typecast(X, type) — the bytes of the numbers in X read as another numeric type, without changing them:\n  typecast(single(1), \"uint32\") gives 1065353216, typecast(uint8([1 0]), \"uint16\") gives 1 (the byte order of this computer).\n  type: \"int8\" … \"uint64\", \"single\" or \"double\". X is a vector; a row gives a row", typecast),
    spec("etime", Some(2), "etime(t1, t0) — the seconds from clock vector t0 to t1", etime),
];

pub(crate) fn max_args(name: &str) -> Option<Option<usize>> {
    SPECS.iter().find(|s| s.name == name).map(|s| s.max)
}

pub(crate) fn register(it: &mut Interpreter) {
    for s in SPECS {
        it.register(s.name, s.help, s.f);
    }
    // datenum(y, m, d, …) and datenum of date vectors, in front of datenum(datetime)
    if let Some(old) = it.builtin_fn("datenum") {
        it.register("datenum", DATENUM_HELP, move |it, a, nargout| {
            if a.len() >= 2 && a.iter().all(|v| matches!(v, Value::Num(_) | Value::Bool(_))) || a.len() == 1 && is_date_vectors(&a[0]) {
                return datenum_parts(&a);
            }
            old(it, a, nargout)
        });
    }
}

const DATENUM_HELP: &str = "datenum(t) — MATLAB serial day number of a datetime (days since year 0)\n  datenum(y, m, d) and datenum(y, m, d, h, mi, s) from numbers (arrays of the same size, or scalars); datenum(V) from date vectors,\n  one per row [y m d] or [y m d h mi s]. Months and days out of range carry over: datenum(2024, 1, 32) is 1 February 2024";

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn with_id(mut e: Error, id: &str) -> Error {
    if !id.is_empty() {
        e.info.identifier = Some(id.to_string());
    }
    e
}

fn text_arg(a: &[Value], i: usize, what: &str) -> Result<String> {
    arg(a, i)?.text().map(str::to_string).ok_or_else(|| Error::msg(format!("{what} must be text")))
}

// ---------------------------------------------------------------- isequaln

/// [`crate::containers::values_equal`], with NaN equal to NaN.
fn equal_n(a: &Value, b: &Value) -> bool {
    let same = |x: &[f64], y: &[f64]| x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p == q || (p.is_nan() && q.is_nan()));
    match (a, b) {
        (Value::Num(x) | Value::Bool(x), Value::Num(y) | Value::Bool(y)) => x.dims() == y.dims() && same(&x.data, &y.data),
        (Value::Complex(x), Value::Complex(y)) => x.re.dims() == y.re.dims() && same(&x.re.data, &y.re.data) && same(&x.im.data, &y.im.data),
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Strs(x), Value::Strs(y)) => x.rows == y.rows && x.cols == y.cols && x.data == y.data,
        (Value::Cell(x), Value::Cell(y)) => x.rows == y.rows && x.cols == y.cols && x.data.iter().zip(&y.data).all(|(p, q)| equal_n(p, q)),
        (Value::Struct(x), Value::Struct(y)) => {
            x.rows == y.rows
                && x.cols == y.cols
                && x.fields.len() == y.fields.len()
                && x.fields.iter().all(|f| y.field_index(f).is_some())
                && (0..x.numel()).all(|k| x.fields.iter().all(|f| match (x.get(k, f), y.get(k, f)) {
                    (Some(p), Some(q)) => equal_n(p, q),
                    _ => false,
                }))
        }
        (Value::Typed(_), _) | (_, Value::Typed(_)) => match (a.as_matrix(), b.as_matrix()) {
            (Ok(x), Ok(y)) => x.dims() == y.dims() && same(&x.data, &y.data),
            _ => false,
        },
        _ => crate::containers::values_equal(a, b),
    }
}

fn isequaln(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    if a.len() < 2 {
        return Err(Error::msg("isequaln needs at least two values"));
    }
    Ok(vec![Value::boolean(a.windows(2).all(|w| equal_n(&w[0], &w[1])))])
}

// ---------------------------------------------------------------- calling

fn builtin(it: &mut Interpreter, mut a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    let name = text_arg(&a, 0, "the function name")?;
    let f = it.builtin_fn(&name).ok_or_else(|| Error::msg(format!("builtin: `{name}` is not a builtin function")))?;
    a.remove(0);
    f(it, a, nargout)
}

fn colon(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let (start, step, stop) = match a.as_slice() {
        [s, e] => (s.as_scalar()?, 1.0, e.as_scalar()?),
        [s, d, e] => (s.as_scalar()?, d.as_scalar()?, e.as_scalar()?),
        _ => return Err(Error::msg("colon takes (a, b) or (a, step, b)")),
    };
    let _ = it;
    Ok(vec![Value::Num(crate::interp::make_range(start, step, stop)?)])
}

fn nthargout(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let ns: Vec<usize> = arg(&a, 0)?
        .to_matrix()?
        .data
        .iter()
        .map(|&n| if n >= 1.0 && n.fract() == 0.0 { Ok(n as usize) } else { Err(Error::msg(format!("nthargout: {n} is not an output number (1, 2, …)"))) })
        .collect::<Result<_>>()?;
    let f = arg(&a, 1)?.clone();
    let most = ns.iter().copied().max().unwrap_or(1);
    let outs = match &f {
        Value::Func(h) => it.call_function(h, a[2..].to_vec(), most)?,
        v => {
            let name = v.text().ok_or_else(|| Error::msg("nthargout: give the function as a handle, @name, or its name"))?.to_string();
            it.call_named(&name, a[2..].to_vec(), most)?
        }
    };
    let pick = |n: usize| outs.get(n - 1).cloned().ok_or_else(|| Error::msg(format!("nthargout: the function gave {} outputs, not {n}", outs.len())));
    if ns.len() == 1 {
        return Ok(vec![pick(ns[0])?]);
    }
    let vals = ns.iter().map(|&n| pick(n)).collect::<Result<Vec<_>>>()?;
    Ok(vec![crate::containers::cell_val(CellArray::new(1, vals.len(), vals))])
}

// ---------------------------------------------------------------- cells and structs

fn celldisp(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let Value::Cell(c) = arg(&a, 0)? else { return Err(Error::msg("celldisp needs a cell array")) };
    let name = match a.get(1) {
        Some(v) => v.text().map(str::to_string).ok_or_else(|| Error::msg("celldisp: the name must be text"))?,
        None => it.input_name(0).map(str::to_string).unwrap_or_else(|| "ans".into()),
    };
    let vector = c.rows == 1 || c.cols == 1;
    let mut out = String::new();
    for k in 0..c.data.len() {
        let label = if vector { format!("{name}{{{}}}", k + 1) } else { format!("{name}{{{},{}}}", k % c.rows + 1, k / c.rows + 1) };
        out.push_str(&c.data[k].display(&label));
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }
    it.print(&out);
    Ok(vec![])
}

fn orderfields(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let Value::Struct(s) = arg(&a, 0)? else { return Err(Error::msg("orderfields needs a struct")) };
    let n = s.fields.len();
    let order: Vec<usize> = match a.get(1) {
        None => {
            let mut p: Vec<usize> = (0..n).collect();
            p.sort_by(|&i, &j| s.fields[i].cmp(&s.fields[j]));
            p
        }
        Some(Value::Struct(t)) => names_order(s, &t.fields)?,
        Some(v @ (Value::Cell(_) | Value::Strs(_))) => names_order(s, &crate::strings::to_strings(v)?.2)?,
        Some(v) => {
            let p: Vec<usize> = v.to_matrix()?.data.iter().map(|&k| k as usize).collect();
            let mut seen = p.clone();
            seen.sort_unstable();
            if seen != (1..=n).collect::<Vec<_>>() {
                return Err(Error::msg(format!("orderfields: the order must be a permutation of 1 to {n}")));
            }
            p.into_iter().map(|k| k - 1).collect()
        }
    };
    let fields = order.iter().map(|&k| s.fields[k].clone()).collect();
    let elems = s.elems.iter().map(|e| order.iter().map(|&k| e[k].clone()).collect()).collect();
    let mut t: StructArray = (**s).clone();
    t.fields = fields;
    t.elems = elems;
    let perm = Value::Num(Matrix::col_vec(order.iter().map(|&k| (k + 1) as f64).collect()));
    Ok(vec![crate::containers::struct_val(t), perm])
}

fn names_order(s: &StructArray, names: &[String]) -> Result<Vec<usize>> {
    if names.len() != s.fields.len() {
        return Err(Error::msg(format!("orderfields: give all {} field names, not {}", s.fields.len(), names.len())));
    }
    names.iter().map(|n| s.field_index(n).ok_or_else(|| Error::msg(format!("orderfields: the struct has no field `{n}`")))).collect()
}

// ---------------------------------------------------------------- validateattributes

fn validateattributes(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let v = arg(&a, 0)?;
    let classes = crate::strings::to_strings(arg(&a, 1)?).map(|t| t.2).unwrap_or_default();
    let attrs: Vec<Value> = match arg(&a, 2)? {
        Value::Cell(c) => c.data.clone(),
        other => vec![other.clone()],
    };
    let func = a.get(3).and_then(Value::text).filter(|s| !s.is_empty()).map(str::to_string);
    let var = a.get(4).and_then(Value::text).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| "input".into());
    let index = a.get(5).map(|v| v.as_scalar()).transpose()?;
    let fail = |what: String, id: &str| {
        let who = match index {
            Some(k) => format!("input number {k}, {var},"),
            None => var.clone(),
        };
        let msg = format!("Expected {who} to be {what}.");
        let msg = match &func {
            Some(f) => format!("Error using {f}\n{msg}"),
            None => msg,
        };
        Err(with_id(Error::msg(msg), &format!("MATLAB:{id}")))
    };
    // the class
    let class = v.type_name().to_string();
    let numeric = matches!(v, Value::Num(_) | Value::Complex(_) | Value::Typed(_) | Value::Sparse(_) | Value::SparseComplex(_));
    if !classes.is_empty() && !classes.iter().any(|c| c == &class || (c == "numeric" && numeric) || (c == "float" && matches!(class.as_str(), "double" | "single"))) {
        return fail(format!("one of these types:\n\n{}\n\nInstead its type was {class}", classes.join(", ")), "invalidType");
    }
    let dims = v.dims();
    let m = if numeric || matches!(v, Value::Bool(_) | Value::Char(_) | Value::CharMat(_)) { v.as_matrix().ok() } else { None };
    let vals: Vec<f64> = m.as_ref().map(|m| m.data.to_vec()).unwrap_or_default();
    let all = |f: &dyn Fn(f64) -> bool| vals.iter().all(|&x| f(x));
    let real = !matches!(v, Value::Complex(_) | Value::SparseComplex(_));
    let numel: usize = dims.iter().product();
    let mut i = 0;
    while i < attrs.len() {
        let name = attrs[i].text().ok_or_else(|| Error::msg("validateattributes: the attributes must be names (with a value after some)"))?.to_ascii_lowercase();
        let value = |i: usize| -> Result<Matrix> { attrs.get(i + 1).ok_or_else(|| Error::msg(format!("validateattributes: \"{name}\" needs a value after it")))?.to_matrix() };
        let (ok, what): (bool, String) = match name.as_str() {
            "positive" => (all(&|x| x > 0.0), "positive".into()),
            "nonnegative" => (all(&|x| x >= 0.0), "nonnegative".into()),
            "nonzero" => (all(&|x| x != 0.0), "nonzero".into()),
            "integer" => (all(&|x| x.is_finite() && x.fract() == 0.0), "integer-valued".into()),
            "finite" => (all(&|x| x.is_finite()), "finite".into()),
            "nonnan" => (all(&|x| !x.is_nan()), "non-NaN".into()),
            "real" => (real, "real".into()),
            "nonempty" => (numel > 0, "nonempty".into()),
            "nonsparse" => (!matches!(v, Value::Sparse(_) | Value::SparseComplex(_)), "nonsparse".into()),
            "scalar" => (numel == 1, "a scalar".into()),
            "vector" => (dims.len() == 2 && (dims[0] == 1 || dims[1] == 1), "a vector".into()),
            "row" => (dims.len() == 2 && dims[0] == 1, "a row vector".into()),
            "column" => (dims.len() == 2 && dims[1] == 1, "a column vector".into()),
            "2d" => (dims.len() == 2, "two-dimensional".into()),
            "square" => (dims.len() == 2 && dims[0] == dims[1], "a square matrix".into()),
            "binary" => (all(&|x| x == 0.0 || x == 1.0), "binary".into()),
            "even" => (all(&|x| x % 2.0 == 0.0), "even".into()),
            "odd" => (all(&|x| x.abs() % 2.0 == 1.0), "odd".into()),
            "increasing" => (vals.windows(2).all(|w| w[1] > w[0]), "increasing".into()),
            "decreasing" => (vals.windows(2).all(|w| w[1] < w[0]), "decreasing".into()),
            "nondecreasing" => (vals.windows(2).all(|w| w[1] >= w[0]), "nondecreasing".into()),
            "nonincreasing" => (vals.windows(2).all(|w| w[1] <= w[0]), "nonincreasing".into()),
            ">" | ">=" | "<" | "<=" => {
                let b = value(i)?.data.first().copied().unwrap_or(f64::NAN);
                i += 1;
                let ok = match name.as_str() {
                    ">" => all(&|x| x > b),
                    ">=" => all(&|x| x >= b),
                    "<" => all(&|x| x < b),
                    _ => all(&|x| x <= b),
                };
                let word = match name.as_str() {
                    ">" => "greater than",
                    ">=" => "greater than or equal to",
                    "<" => "less than",
                    _ => "less than or equal to",
                };
                (ok, format!("an array with all of the values {word} {}", crate::strings::short_num(b)))
            }
            "numel" | "nrows" | "ncols" | "ndims" => {
                let want = value(i)?.data.first().copied().unwrap_or(f64::NAN) as usize;
                i += 1;
                let (got, word) = match name.as_str() {
                    "numel" => (numel, "an array with"),
                    "nrows" => (dims[0], "an array with"),
                    "ncols" => (dims.get(1).copied().unwrap_or(1), "an array with"),
                    _ => (dims.len(), "an array with"),
                };
                let unit = match name.as_str() {
                    "numel" => "elements",
                    "nrows" => "rows",
                    "ncols" => "columns",
                    _ => "dimensions",
                };
                (got == want, format!("{word} {want} {unit}"))
            }
            "size" => {
                let want = value(i)?.data.to_vec();
                i += 1;
                let ok = want.len() == dims.len().max(2) && want.iter().zip(dims.iter().chain(std::iter::repeat(&1))).all(|(w, &d)| w.is_nan() || *w as usize == d);
                let text: Vec<String> = want.iter().map(|w| if w.is_nan() { "N".into() } else { crate::strings::short_num(*w) }).collect();
                (ok, format!("of size {}", text.join("x")))
            }
            other => return Err(Error::msg(format!("validateattributes: unknown attribute \"{other}\""))),
        };
        if !ok {
            let id = format!("expected{}", what.split_whitespace().last().map(|w| {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }).unwrap_or_default());
            return fail(what, &id);
        }
        i += 1;
    }
    Ok(vec![])
}

// ---------------------------------------------------------------- errors and warnings

fn mexception(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let id = text_arg(&a, 0, "MException: the identifier")?;
    if !id.is_empty() && !id.contains(':') {
        return Err(Error::msg(format!("MException: the identifier \"{id}\" needs at least one colon, as in \"myTool:badInput\"")));
    }
    let msg = match a.len() {
        1 => String::new(),
        2 => text_arg(&a, 1, "MException: the message")?,
        _ => crate::builtins::sprintf(&a[1..])?,
    };
    let e = with_id(Error::msg(msg), &id);
    Ok(vec![crate::interp::error_struct(&e)])
}

fn throw(it: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    it.call_named("rethrow", a, nargout)
}

fn get_report(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let Value::Struct(s) = arg(&a, 0)? else { return Err(Error::msg("getReport needs an error (from MException or try/catch)")) };
    let field = |f: &str| s.get(0, f).and_then(Value::text).unwrap_or_default().to_string();
    let mut text = field("message");
    if let Some(Value::Cell(c)) = s.get(0, "stack") {
        for frame in c.data.iter().filter_map(Value::text) {
            text.push_str(&format!("\n  in {frame}"));
        }
    }
    if let Some(Value::Cell(c)) = s.get(0, "cause") {
        if !c.data.is_empty() {
            text.push_str("\n\nCaused by:");
            for cause in &c.data {
                let msg = match cause {
                    Value::Struct(cs) => cs.get(0, "message").and_then(Value::text).unwrap_or_default().to_string(),
                    _ => String::new(),
                };
                text.push_str(&format!("\n    {msg}"));
            }
        }
    }
    Ok(vec![Value::Char(text)])
}

fn add_cause(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let Value::Struct(s) = arg(&a, 0)? else { return Err(Error::msg("addCause needs an MException")) };
    let cause = arg(&a, 1)?;
    if !matches!(cause, Value::Struct(c) if c.get(0, "message").is_some()) {
        return Err(Error::msg("addCause: the cause must be an MException"));
    }
    let mut t: StructArray = (**s).clone();
    let old: Vec<Value> = match t.get(0, "cause") {
        Some(Value::Cell(c)) => c.data.clone(),
        _ => vec![],
    };
    let mut causes = old;
    causes.push(cause.clone());
    let cell = crate::containers::cell_val(CellArray::column(causes));
    match t.field_index("cause") {
        Some(k) => t.elems[0][k] = cell,
        None => {
            t.fields.push("cause".into());
            t.elems[0].push(cell);
        }
    }
    Ok(vec![crate::containers::struct_val(t)])
}

fn lastwarn(it: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let (msg, id) = it.last_warning.clone();
    if !a.is_empty() {
        let new_msg = text_arg(&a, 0, "lastwarn: the message")?;
        let new_id = if a.len() > 1 { text_arg(&a, 1, "lastwarn: the identifier")? } else { String::new() };
        it.last_warning = (new_msg, new_id);
    }
    Ok(vec![Value::Char(msg), Value::Char(id)])
}

// ---------------------------------------------------------------- the system

fn getenv(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let name = text_arg(&a, 0, "getenv: the name")?;
    Ok(vec![Value::Char(std::env::var(&name).unwrap_or_default())])
}

fn setenv(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let name = text_arg(&a, 0, "setenv: the name")?;
    if name.is_empty() || name.contains('=') || name.contains('\0') {
        return Err(Error::msg(format!("setenv: \"{name}\" is not a name for an environment variable")));
    }
    let value = if a.len() > 1 { text_arg(&a, 1, "setenv: the value")? } else { String::new() };
    if value.contains('\0') {
        return Err(Error::msg("setenv: the value cannot hold a null character"));
    }
    // SAFETY: the interpreter runs on one thread; nothing reads the environment while
    // this changes it.
    unsafe { std::env::set_var(name, value) };
    Ok(vec![])
}

fn ispc(_: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![Value::boolean(cfg!(windows))])
}
fn isunix(_: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![Value::boolean(cfg!(unix))])
}
fn ismac(_: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![Value::boolean(cfg!(target_os = "macos"))])
}

fn computer(_: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let name = if cfg!(windows) {
        "PCWIN64"
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") { "MACA64" } else { "MACI64" }
    } else if cfg!(target_arch = "aarch64") {
        "GLNXA64ARM"
    } else {
        "GLNXA64"
    };
    let endian = if cfg!(target_endian = "little") { "L" } else { "B" };
    Ok(vec![Value::Char(name.into()), Value::scalar((usize::MAX >> 16) as f64), Value::Char(endian.into())])
}

fn version(_: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![Value::Char(env!("CARGO_PKG_VERSION").into())])
}

// ---------------------------------------------------------------- the clock

/// Local time now: (days since 1970-01-01, seconds into that day).
fn local_now(it: &mut Interpreter) -> f64 {
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    unix + crate::everyday_text::local_offset(it)
}

/// Civil date from days since 1970-01-01 (proleptic Gregorian).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn now(it: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    // datenum: day 1 is 1 January of year 0; 719529 is 1970-01-01
    Ok(vec![Value::scalar(719_529.0 + local_now(it) / 86_400.0)])
}

fn clock_parts(it: &mut Interpreter) -> [f64; 6] {
    let t = local_now(it);
    let days = (t / 86_400.0).floor();
    let secs = t - days * 86_400.0;
    let (y, m, d) = civil(days as i64);
    let h = (secs / 3600.0).floor();
    let mi = ((secs - h * 3600.0) / 60.0).floor();
    [y as f64, m as f64, d as f64, h, mi, secs - h * 3600.0 - mi * 60.0]
}

fn date(it: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let c = clock_parts(it);
    Ok(vec![Value::Char(format!("{:02}-{}-{}", c[2], MONTHS[c[1] as usize - 1], c[0]))])
}

fn clock(it: &mut Interpreter, _: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![Value::Num(Matrix::row_vec(clock_parts(it).to_vec()))])
}

/// Seconds since 1970 of a clock vector [y m d h mi s].
fn clock_secs(v: &Value) -> Result<f64> {
    let m = v.to_matrix()?;
    if m.data.len() != 6 {
        return Err(Error::msg("etime: give clock vectors [year month day hour minute seconds]"));
    }
    let (y, mo, d) = (m.data[0], m.data[1], m.data[2]);
    // days from civil (the inverse of `civil`)
    let y2 = if mo <= 2.0 { y - 1.0 } else { y };
    let era = (y2 / 400.0).floor();
    let yoe = y2 - era * 400.0;
    let mp = if mo > 2.0 { mo - 3.0 } else { mo + 9.0 };
    let doy = ((153.0 * mp + 2.0) / 5.0).floor() + d - 1.0;
    let doe = yoe * 365.0 + (yoe / 4.0).floor() - (yoe / 100.0).floor() + doy;
    let days = era * 146_097.0 + doe - 719_468.0;
    Ok(days * 86_400.0 + m.data[3] * 3600.0 + m.data[4] * 60.0 + m.data[5])
}

fn etime(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    Ok(vec![Value::scalar(clock_secs(arg(&a, 0)?)? - clock_secs(arg(&a, 1)?)?)])
}

// ---------------------------------------------------------------- typecast, datenum of numbers

fn typecast(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    use crate::fileio::Precision;
    let x = arg(&a, 0)?;
    let to = crate::numtype::class_by_name(&text_arg(&a, 1, "typecast: the type")?)?;
    let (from, m, exact) = match x {
        Value::Typed(t) => (Precision::Num(Some(t.class)), t.m.clone(), t.exact.clone()),
        Value::Num(m) => (Precision::Num(None), m.clone(), None),
        other => return Err(Error::msg(format!("typecast needs numbers (double, single or an integer type), got a {}", other.type_name()))),
    };
    let dims = m.dims();
    if dims.len() > 2 || (dims[0] != 1 && dims[1] != 1 && !m.data.is_empty()) {
        return Err(Error::msg("typecast needs a vector (or a scalar)"));
    }
    let row = dims[0] == 1;
    let big = cfg!(target_endian = "big");
    let mut bytes = Vec::with_capacity(m.data.len() * from.bytes());
    for (k, &v) in m.data.iter().enumerate() {
        crate::fileio::encode(from, exact.as_ref().map(|e| e[k]), v, big, &mut bytes);
    }
    let to_p = Precision::Num(to);
    let w = to_p.bytes();
    if bytes.len() % w != 0 {
        return Err(Error::msg(format!("typecast: {} bytes do not make a whole number of {} values ({} bytes each)", bytes.len(), to.map_or("double", |c| c.name()), w)));
    }
    let (vals, ex): (Vec<f64>, Vec<Option<i128>>) = bytes.chunks(w).map(|b| crate::fileio::decode(to_p, b, big)).unzip();
    let n = vals.len();
    let (r, c) = if row { (1, n) } else { (n, 1) };
    Ok(vec![match to {
        None => Value::Num(Matrix::new(r, c, vals)),
        Some(cl) if cl.is_wide() && ex.iter().flatten().any(|v| v.abs() > (1 << 53)) => {
            let e: Vec<i128> = ex.into_iter().zip(&vals).map(|(e, &v)| e.unwrap_or(v as i128)).collect();
            Value::Typed(std::rc::Rc::new(crate::numtype::TypedArray::from_exact(cl, &[r, c], e)))
        }
        // NaN patterns of single stay NaN; everything else is already a value of the class
        Some(cl) => Value::Typed(std::rc::Rc::new(crate::numtype::TypedArray { class: cl, m: Matrix::new(r, c, vals), exact: None })),
    }])
}

/// A numeric matrix of date vectors: 3 or 6 columns, with whole years in the first.
fn is_date_vectors(v: &Value) -> bool {
    match v {
        Value::Num(m) => (m.cols == 3 || m.cols == 6) && m.rows >= 1 && (0..m.rows).all(|r| m.get(r, 0).fract() == 0.0 && m.get(r, 0).abs() < 1e5),
        _ => false,
    }
}

/// Days since year 0 (datenum) of a proleptic Gregorian date; months and days carry over.
fn serial_day(y: f64, mo: f64, d: f64) -> f64 {
    // fold the month into 1…12, carrying whole years
    let m0 = mo.floor() - 1.0;
    let y = y + (m0 / 12.0).floor();
    let mo = m0.rem_euclid(12.0) + 1.0;
    let y2 = if mo <= 2.0 { y - 1.0 } else { y };
    let era = (y2 / 400.0).floor();
    let yoe = y2 - era * 400.0;
    let mp = if mo > 2.0 { mo - 3.0 } else { mo + 9.0 };
    let doy = ((153.0 * mp + 2.0) / 5.0).floor() + d - 1.0;
    let doe = yoe * 365.0 + (yoe / 4.0).floor() - (yoe / 100.0).floor() + doy;
    // days since 1970-01-01, then shifted: datenum(1970, 1, 1) is 719529
    era * 146_097.0 + doe - 719_468.0 + 719_529.0
}

fn datenum_parts(a: &[Value]) -> Result<Vec<Value>> {
    // columns y, m, d, h, mi, s (missing ones are 0)
    let (cols, rows, cols_n): (Vec<Matrix>, usize, usize) = if a.len() == 1 {
        let m = a[0].to_matrix()?;
        let cols = (0..m.cols).map(|c| Matrix::col_vec((0..m.rows).map(|r| m.get(r, c)).collect())).collect();
        (cols, m.rows, 1)
    } else {
        if a.len() > 6 {
            return Err(Error::msg("datenum takes at most six parts: year, month, day, hour, minute, seconds"));
        }
        let ms: Vec<Matrix> = a.iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
        // scalars expand to the size of the arrays
        let big = ms.iter().find(|m| m.data.len() != 1).map_or((1, 1), |m| (m.rows, m.cols));
        if ms.iter().any(|m| m.data.len() != 1 && (m.rows, m.cols) != big) {
            return Err(Error::msg("datenum: the parts must be the same size (or scalars)"));
        }
        (ms, big.0, big.1)
    };
    let n = rows * cols_n;
    let part = |k: usize, i: usize| cols.get(k).map_or(0.0, |m| if m.data.len() == 1 { m.data[0] } else { m.data[i] });
    let out = (0..n).map(|i| serial_day(part(0, i), part(1, i), part(2, i)) + (part(3, i) * 3600.0 + part(4, i) * 60.0 + part(5, i)) / 86_400.0).collect();
    Ok(vec![Value::Num(Matrix::new(rows, cols_n, out))])
}

#[cfg(test)]
mod tests {
    use super::civil;

    #[test]
    fn civil_dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(20_819), (2027, 1, 1));
        assert_eq!(civil(-1), (1969, 12, 31));
    }

    #[test]
    fn serial_days() {
        assert_eq!(super::serial_day(1970.0, 1.0, 1.0), 719_529.0);
        assert_eq!(super::serial_day(2000.0, 1.0, 1.0), 730_486.0);
        // month 13 is January of the next year; day 32 carries into February
        assert_eq!(super::serial_day(2023.0, 13.0, 1.0), super::serial_day(2024.0, 1.0, 1.0));
        assert_eq!(super::serial_day(2024.0, 1.0, 32.0), super::serial_day(2024.0, 2.0, 1.0));
    }
}
