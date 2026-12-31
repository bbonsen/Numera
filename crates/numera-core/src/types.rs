//! Type and shape predicates (`isnumeric`, `isscalar`, `isa`, …) and MATLAB's argument
//! validators (`mustBePositive`, `mustBeMember`, …), as used in `inputParser` validators.

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::value::Value;

fn arg(a: &[Value], i: usize) -> Result<&Value> {
    a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
}

fn is_numeric(v: &Value) -> bool {
    matches!(v, Value::Num(_) | Value::Complex(_) | Value::Typed(_))
}

fn is_float(v: &Value) -> bool {
    match v {
        Value::Typed(t) => !t.class.is_int(),
        v => matches!(v, Value::Num(_) | Value::Complex(_)),
    }
}

fn is_integer(v: &Value) -> bool {
    matches!(v, Value::Typed(t) if t.class.is_int())
}

/// The numbers in a numeric or logical value (complex values by magnitude are not used).
fn numbers(v: &Value) -> Option<Vec<f64>> {
    match v {
        Value::Num(m) | Value::Bool(m) => Some(m.data.to_vec()),
        Value::Typed(t) => Some(t.m.data.to_vec()),
        _ => None,
    }
}

/// Does `v` belong to the class or category `class` (`isa`)?
pub fn is_a(v: &Value, class: &str) -> bool {
    match class {
        "numeric" => is_numeric(v),
        "float" => is_float(v),
        "integer" => is_integer(v),
        _ => v.type_name() == class,
    }
}


/// Text as the text validators take it: a string, string array, character row, or a cell
/// array whose elements are all text (character rows reach builtins as strings).
fn all_text(v: &Value) -> bool {
    match v {
        Value::Str(_) | Value::Strs(_) | Value::Char(_) => true,
        Value::Cell(c) => c.data.iter().all(|x| matches!(x, Value::Str(_) | Value::Char(_))),
        _ => false,
    }
}

pub fn register(it: &mut Interpreter) {
    type Pred = fn(&Value) -> bool;
    let preds: [(&str, &'static str, Pred); 9] = [
        ("isnumeric", "isnumeric(x) — true for numbers (double, complex); false for logical, text and containers", is_numeric),
        ("islogical", "islogical(x) — true for logical values (results of comparisons, true, false)", |v| matches!(v, Value::Bool(_))),
        ("isfloat", "isfloat(x) — true for floating-point numbers (double and single)", is_float),
        ("isinteger", "isinteger(x) — true for the integer classes int8 … int64 and uint8 … uint64 (use x == round(x) for whole doubles)", is_integer),
        ("isscalar", "isscalar(x) — true if x has exactly one element", |v| v.dims().iter().all(|&d| d == 1)),
        ("isvector", "isvector(x) — true for a 1×n or n×1 array", |v| {
            let d = v.dims();
            d.len() == 2 && (d[0] == 1 || d[1] == 1) && d[0] * d[1] >= 1
        }),
        ("isrow", "isrow(x) — true for a 1×n array", |v| matches!(v.dims()[..], [1, _])),
        ("iscolumn", "iscolumn(x) — true for an n×1 array", |v| matches!(v.dims()[..], [_, 1])),
        ("ismatrix", "ismatrix(x) — true for a two-dimensional array (false for 3-D and higher)", |v| v.dims().len() == 2),
    ];
    for (name, help, f) in preds {
        it.register(name, help, move |_, a, _| Ok(vec![Value::boolean(f(arg(&a, 0)?))]));
    }
    it.register("isobject", "isobject(x) — true for objects such as containers.Map and inputParser", |_, a, _| {
        Ok(vec![Value::boolean(matches!(arg(&a, 0)?, Value::Handle(_)))])
    });
    it.register(
        "isa",
        "isa(x, class) — true if x is of the class (\"double\", \"char\", \"cell\", \"containers.Map\", …) or category (\"numeric\", \"float\")",
        |_, a, _| {
            let class = arg(&a, 1)?.text().ok_or_else(|| Error::msg("isa needs the class name as text"))?.to_string();
            Ok(vec![Value::boolean(is_a(arg(&a, 0)?, &class))])
        },
    );

    // validators: return nothing, raise an error when the value does not qualify
    type Check = fn(&Value) -> bool;
    let checks: [(&str, &'static str, &'static str, Check); 10] = [
        ("mustBeNumeric", "mustBeNumeric(x) — error unless x is numeric", "Value must be numeric.", is_numeric),
        ("mustBeNumericOrLogical", "mustBeNumericOrLogical(x) — error unless x is numeric or logical", "Value must be numeric or logical.", |v| {
            is_numeric(v) || matches!(v, Value::Bool(_))
        }),
        ("mustBePositive", "mustBePositive(x) — error unless every element of x is greater than zero", "Value must be positive.", |v| {
            numbers(v).is_some_and(|d| d.iter().all(|&x| x > 0.0))
        }),
        ("mustBeNonnegative", "mustBeNonnegative(x) — error unless every element of x is zero or more", "Value must be nonnegative.", |v| {
            numbers(v).is_some_and(|d| d.iter().all(|&x| x >= 0.0))
        }),
        ("mustBeInteger", "mustBeInteger(x) — error unless every element of x is a whole number", "Value must be integer.", |v| {
            numbers(v).is_some_and(|d| d.iter().all(|&x| x.is_finite() && x == x.round()))
        }),
        ("mustBeFinite", "mustBeFinite(x) — error unless every element of x is finite", "Value must be finite.", |v| {
            numbers(v).is_some_and(|d| d.iter().all(|x| x.is_finite()))
        }),
        ("mustBeNonempty", "mustBeNonempty(x) — error if x is empty", "Value must not be empty.", |v| {
            let (r, c) = v.size();
            r * c > 0
        }),
        ("mustBeText", "mustBeText(x) — error unless x is text: a string, string array, character row or cell array of character rows", "Value must be text.", |v| {
            all_text(v)
        }),
        ("mustBeTextScalar", "mustBeTextScalar(x) — error unless x is one text: a string or a character row", "Value must be a character vector or string scalar.", |v| {
            matches!(v, Value::Str(_) | Value::Char(_))
        }),
        ("mustBeNonzeroLengthText", "mustBeNonzeroLengthText(x) — error unless x is text and every element has at least one character", "Value must be text with one or more characters.", |v| {
            all_text(v)
                && match v {
                    Value::Str(s) | Value::Char(s) => !s.is_empty(),
                    Value::Strs(a) => a.data.iter().all(|s| !s.is_empty()),
                    Value::Cell(c) => c.data.iter().all(|x| x.text().is_some_and(|s| !s.is_empty())),
                    _ => false,
                }
        }),
    ];
    for (name, help, msg, f) in checks {
        it.register(name, help, move |_, a, _| if f(arg(&a, 0)?) { Ok(vec![]) } else { Err(Error::msg(msg)) });
    }
    it.register("mustBeMember", "mustBeMember(x, allowed) — error unless x is one of the allowed values (numbers, or texts in a cell or string array)", |_, a, _| {
        let x = arg(&a, 0)?;
        let allowed = arg(&a, 1)?;
        let ok = match (x.text(), allowed) {
            (Some(t), Value::Cell(c)) => c.data.iter().any(|v| v.text() == Some(t)),
            (Some(t), Value::Strs(s)) => s.data.iter().any(|v| v == t),
            (Some(t), v) => v.text() == Some(t),
            (None, v) => match (numbers(x), numbers(v)) {
                (Some(xs), Some(vs)) => xs.iter().all(|p| vs.contains(p)),
                _ => false,
            },
        };
        if ok {
            Ok(vec![])
        } else {
            Err(Error::msg("Value must be a member of the allowed values."))
        }
    });
}
