//! int64 and uint64 in `sum`, `prod`, `cumsum`, `cumprod`, `max`, `min` and `sort`,
//! computed on exact values (`i128`), so values beyond 2^53 and sums that pass 2^53 keep
//! every digit. Results saturate to the class, as integer arithmetic does.
//!
//! [`call`] is tried first by the class-keeping wrapper of these builtins (see
//! `numtype::wrap_class_preserving`); a form it does not handle (an option it does not
//! know, broadcasting between different shapes, an empty array) returns None and goes to
//! the builtin's double code as before.

use crate::error::Result;
use crate::matrix::Matrix;
use crate::numtype::{NumClass, TypedArray};
use crate::value::Value;
use std::rc::Rc;

/// An int64/uint64 array as exact values.
struct Wide {
    class: NumClass,
    dims: Vec<usize>,
    vals: Vec<i128>,
}

fn wide(v: &Value) -> Option<Wide> {
    match v {
        Value::Typed(t) if t.class.is_wide() && !t.m.data.is_empty() => {
            Some(Wide { class: t.class, dims: t.m.dims(), vals: (0..t.m.data.len()).map(|k| t.exact_at(k)).collect() })
        }
        _ => None,
    }
}

fn value(class: NumClass, dims: &[usize], vals: Vec<i128>) -> Value {
    Value::Typed(Rc::new(TypedArray::from_exact(class, dims, vals)))
}

/// A whole positive scalar: a dimension argument (0-based).
fn dim_of(v: &Value) -> Option<usize> {
    let x = v.as_scalar().ok()?;
    (x >= 1.0 && x.fract() == 0.0 && x < 1e9).then(|| x as usize - 1)
}

/// The dimension a reduction runs along when none is given: the first that is not 1.
fn default_dim(dims: &[usize]) -> usize {
    dims.iter().position(|&n| n != 1).unwrap_or(0)
}

/// The lines along dimension `d`: each line's first position, the step between its
/// elements and its length.
fn lines(dims: &[usize], d: usize) -> (Vec<usize>, usize, usize) {
    let len = dims.get(d).copied().unwrap_or(1);
    let step: usize = dims.iter().take(d).product();
    let after: usize = dims.iter().skip(d + 1).product();
    let starts = (0..after).flat_map(|o| (0..step).map(move |i| o * step * len + i)).collect();
    (starts, step, len)
}

/// `dims` with dimension `d` set to `n`.
fn with_dim(dims: &[usize], d: usize, n: usize) -> Vec<usize> {
    let mut out = dims.to_vec();
    while out.len() <= d {
        out.push(1);
    }
    out[d] = n;
    out
}

/// A text argument, lower-cased.
fn word(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) | Value::Char(s) => Some(s.to_lowercase()),
        _ => None,
    }
}

/// The builtin `name` on an int64/uint64 first argument, exactly; None to use doubles.
pub(crate) fn call(name: &str, a: &[Value], nargout: usize) -> Option<Result<Vec<Value>>> {
    let x = wide(a.first()?)?;
    let out = match name {
        "sum" | "prod" => reduce(name, x, &a[1..])?,
        "cumsum" | "cumprod" => cumulative(name, x, &a[1..])?,
        "max" | "min" => extreme(name == "max", x, &a[1..], nargout)?,
        "sort" => sort(x, &a[1..])?,
        _ => return None,
    };
    Some(Ok(out.into_iter().take(nargout.max(1)).collect()))
}

/// `sum(x)`, `sum(x, dim)`, `sum(x, "all")`, `prod(…)`; "native" and "default" give the
/// class itself, "double" the exact result as the nearest double.
fn reduce(name: &str, x: Wide, rest: &[Value]) -> Option<Vec<Value>> {
    let mut d = None;
    let mut all = false;
    let mut double = false;
    for v in rest {
        match word(v).as_deref() {
            Some("native" | "default") => double = false,
            Some("double") => double = true,
            Some("all") => all = true,
            Some(_) => return None,
            None => d = Some(dim_of(v)?),
        }
    }
    let f = |acc: i128, v: i128| if name == "sum" { acc.saturating_add(v) } else { acc.saturating_mul(v) };
    let init = (name == "prod") as i128;
    let finish = |dims: &[usize], vals: Vec<i128>| match double {
        true => Value::Num(Matrix::nd(dims, vals.into_iter().map(|v| v as f64).collect())),
        false => value(x.class, dims, vals),
    };
    if all {
        return Some(vec![finish(&[1, 1], vec![x.vals.iter().fold(init, |acc, &v| f(acc, v))])]);
    }
    let d = d.unwrap_or_else(|| default_dim(&x.dims));
    let (starts, step, len) = lines(&x.dims, d);
    let vals = starts.iter().map(|&s| (0..len).fold(init, |acc, i| f(acc, x.vals[s + i * step]))).collect();
    Some(vec![finish(&with_dim(&x.dims, d, 1), vals)])
}

/// `cumsum(x)`, `cumsum(x, dim)`, `cumprod(…)`. Each partial result saturates, as the
/// class's own arithmetic does.
fn cumulative(name: &str, x: Wide, rest: &[Value]) -> Option<Vec<Value>> {
    let d = match rest {
        [] => default_dim(&x.dims),
        [v] => dim_of(v)?,
        _ => return None,
    };
    let (lo, hi) = x.class.int_range();
    let (starts, step, len) = lines(&x.dims, d);
    let mut vals = x.vals;
    for s in starts {
        for i in 1..len {
            let (p, q) = (vals[s + (i - 1) * step], vals[s + i * step]);
            let r = if name == "cumsum" { p.saturating_add(q) } else { p.saturating_mul(q) };
            vals[s + i * step] = r.clamp(lo, hi);
        }
    }
    Some(vec![value(x.class, &x.dims, vals)])
}

/// `max(x)`, `[m, i] = max(x, [], dim)`, `max(x, [], "all")`, and `max(x, y)` element by
/// element with y of the same class or whole doubles (same size, or one of them a scalar).
fn extreme(is_max: bool, x: Wide, rest: &[Value], nargout: usize) -> Option<Vec<Value>> {
    let better = |p: i128, q: i128| if is_max { p > q } else { p < q };
    // "omitnan" and "includenan" change nothing for integers
    let rest: Vec<&Value> = rest.iter().filter(|v| !matches!(word(v).as_deref(), Some("omitnan" | "includenan"))).collect();
    match rest.as_slice() {
        [y] => {
            if nargout > 1 {
                return None;
            }
            let (ydims, yvals) = other_operand(x.class, y)?;
            let n = x.vals.len().max(yvals.len());
            let dims = if x.vals.len() >= yvals.len() { x.dims.clone() } else { ydims.clone() };
            if !(x.vals.len() == 1 || yvals.len() == 1 || x.dims == ydims) {
                return None;
            }
            let at = |v: &[i128], k: usize| if v.len() == 1 { v[0] } else { v[k] };
            let vals = (0..n).map(|k| if better(at(&yvals, k), at(&x.vals, k)) { at(&yvals, k) } else { at(&x.vals, k) }).collect();
            Some(vec![value(x.class, &dims, vals)])
        }
        [] | [_, _] => {
            let (d, all) = match rest.as_slice() {
                [] => (default_dim(&x.dims), false),
                [Value::Num(e), how] if e.data.is_empty() => match word(how).as_deref() {
                    Some("all") => (0, true),
                    Some(_) => return None,
                    None => (dim_of(how)?, false),
                },
                _ => return None,
            };
            let (dims, starts, step, len) = if all {
                (vec![1, 1], vec![0], 1, x.vals.len())
            } else {
                let (starts, step, len) = lines(&x.dims, d);
                (with_dim(&x.dims, d, 1), starts, step, len)
            };
            let mut vals = Vec::with_capacity(starts.len());
            let mut idx = Vec::with_capacity(starts.len());
            for s in starts {
                // ties keep the first
                let best = (1..len).fold(0, |b, i| if better(x.vals[s + i * step], x.vals[s + b * step]) { i } else { b });
                vals.push(x.vals[s + best * step]);
                idx.push(best as f64 + 1.0);
            }
            let mut out = vec![value(x.class, &dims, vals)];
            if nargout > 1 {
                out.push(Value::Num(Matrix::nd(&dims, idx)));
            }
            Some(out)
        }
        _ => None,
    }
}

/// The second operand of `max(x, y)` as exact values of `class`: the same class, or
/// whole doubles (no NaN). None for anything else.
fn other_operand(class: NumClass, y: &Value) -> Option<(Vec<usize>, Vec<i128>)> {
    match y {
        Value::Typed(t) if t.class == class => Some((t.m.dims(), (0..t.m.data.len()).map(|k| t.exact_at(k)).collect())),
        Value::Num(m) | Value::Bool(m) if !m.data.is_empty() && m.data.iter().all(|x| x.is_finite()) => {
            Some((m.dims(), m.data.iter().map(|&x| class.convert_exact(x)).collect()))
        }
        _ => None,
    }
}

/// `sort(x)`, `sort(x, dim)`, `sort(x, "descend")`, `sort(x, dim, mode)`, with the
/// positions as a second output. Equal values keep their order.
fn sort(x: Wide, rest: &[Value]) -> Option<Vec<Value>> {
    let mut d = None;
    let mut descend = false;
    for v in rest {
        match word(v).as_deref() {
            Some("ascend") => descend = false,
            Some("descend") => descend = true,
            Some(_) => return None,
            None => d = Some(dim_of(v)?),
        }
    }
    let d = d.unwrap_or_else(|| default_dim(&x.dims));
    let (starts, step, len) = lines(&x.dims, d);
    let mut vals = x.vals.clone();
    let mut idx = vec![0.0; x.vals.len()];
    for s in starts {
        let mut order: Vec<usize> = (0..len).collect();
        order.sort_by(|&i, &j| {
            let (p, q) = (x.vals[s + i * step], x.vals[s + j * step]);
            if descend { q.cmp(&p) } else { p.cmp(&q) }
        });
        for (r, &i) in order.iter().enumerate() {
            vals[s + r * step] = x.vals[s + i * step];
            idx[s + r * step] = i as f64 + 1.0;
        }
    }
    Some(vec![value(x.class, &x.dims, vals), Value::Num(Matrix::nd(&x.dims, idx))])
}
