//! Units: each equation of a component must have the same dimension on both sides.
//!
//! A unit is written as in Modelica: `"V"`, `"N.m"`, `"m/s2"`, `"kg.m2"`, `"1/s"`, with SI
//! prefixes (`"mm"`, `"kOhm"`, `"uF"`). Dimensions are exponents of metre, kilogram, second,
//! ampere and kelvin. Numbers in equations fit any dimension (as `0` and `2` do in practice),
//! and so do variables declared without a unit.

use super::lang::Ex;
use std::fmt;

/// Exponents of m, kg, s, A, K.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dim(pub [i8; 5]);

pub const ONE: Dim = Dim([0; 5]);
const SECOND: Dim = Dim([0, 0, 1, 0, 0]);

impl Dim {
    fn mul(self, o: Dim) -> Dim {
        let mut d = self.0;
        for (a, b) in d.iter_mut().zip(o.0) {
            *a += b;
        }
        Dim(d)
    }
    fn pow(self, k: i8) -> Dim {
        Dim(self.0.map(|a| a * k))
    }
    fn div(self, o: Dim) -> Dim {
        self.mul(o.pow(-1))
    }
}

impl fmt::Display for Dim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if *self == ONE {
            return f.write_str("1");
        }
        let names = ["m", "kg", "s", "A", "K"];
        let parts: Vec<String> = names
            .iter()
            .zip(self.0)
            .filter(|(_, e)| *e != 0)
            .map(|(n, e)| if e == 1 { n.to_string() } else { format!("{n}^{e}") })
            .collect();
        f.write_str(&parts.join("·"))
    }
}

/// The named units: symbol, dimension, scale to SI.
fn base(sym: &str) -> Option<(Dim, f64)> {
    let d = |m, kg, s, a, k| Dim([m, kg, s, a, k]);
    Some(match sym {
        "m" => (d(1, 0, 0, 0, 0), 1.0),
        "kg" => (d(0, 1, 0, 0, 0), 1.0),
        "g" => (d(0, 1, 0, 0, 0), 1e-3),
        "s" => (d(0, 0, 1, 0, 0), 1.0),
        "min" => (d(0, 0, 1, 0, 0), 60.0),
        "h" => (d(0, 0, 1, 0, 0), 3600.0),
        "A" => (d(0, 0, 0, 1, 0), 1.0),
        "K" => (d(0, 0, 0, 0, 1), 1.0),
        "rad" | "1" => (ONE, 1.0),
        "deg" => (ONE, std::f64::consts::PI / 180.0),
        "rev" => (ONE, 2.0 * std::f64::consts::PI),
        "Hz" => (d(0, 0, -1, 0, 0), 1.0),
        "N" => (d(1, 1, -2, 0, 0), 1.0),
        "J" => (d(2, 1, -2, 0, 0), 1.0),
        "W" => (d(2, 1, -3, 0, 0), 1.0),
        "Pa" => (d(-1, 1, -2, 0, 0), 1.0),
        "bar" => (d(-1, 1, -2, 0, 0), 1e5),
        "L" | "l" => (d(3, 0, 0, 0, 0), 1e-3),
        "C" => (d(0, 0, 1, 1, 0), 1.0),
        "V" => (d(2, 1, -3, -1, 0), 1.0),
        "Ohm" => (d(2, 1, -3, -2, 0), 1.0),
        "S" => (d(-2, -1, 3, 2, 0), 1.0),
        "F" => (d(-2, -1, 4, 2, 0), 1.0),
        "H" => (d(2, 1, -2, -2, 0), 1.0),
        "Wb" => (d(2, 1, -2, -1, 0), 1.0),
        "T" => (d(0, 1, -2, -1, 0), 1.0),
        _ => return None,
    })
}

fn prefix(c: char) -> Option<f64> {
    Some(match c {
        'p' => 1e-12,
        'n' => 1e-9,
        'u' | 'µ' => 1e-6,
        'm' => 1e-3,
        'c' => 1e-2,
        'k' => 1e3,
        'M' => 1e6,
        'G' => 1e9,
        _ => return None,
    })
}

/// One factor such as `m2`, `kOhm` or `s-1`: the symbol, then an optional integer exponent.
fn factor(f: &str) -> Result<(Dim, f64), String> {
    let split = f.find(|c: char| c.is_ascii_digit() || c == '-').unwrap_or(f.len());
    let (sym, exp) = f.split_at(split);
    let k: i8 = if exp.is_empty() { 1 } else { exp.parse().map_err(|_| format!("`{f}` has an exponent that is not a whole number"))? };
    if sym.is_empty() && exp == "1" {
        return Ok((ONE, 1.0));
    }
    let (d, s) = base(sym)
        .or_else(|| {
            let mut cs = sym.chars();
            let p = prefix(cs.next()?)?;
            let (d, s) = base(cs.as_str())?;
            Some((d, s * p))
        })
        .ok_or_else(|| format!("`{sym}` is not a unit Numera knows"))?;
    Ok((d.pow(k), s.powi(k as i32)))
}

/// Parse a unit: factors joined by `.` or `*`, one `/` for the denominator.
pub fn parse(unit: &str) -> Result<(Dim, f64), String> {
    let unit = unit.trim();
    if unit.is_empty() || unit == "1" {
        return Ok((ONE, 1.0));
    }
    let (num, den) = match unit.split_once('/') {
        Some((n, d)) => (n, Some(d)),
        None => (unit, None),
    };
    let mut dim = ONE;
    let mut scale = 1.0;
    for f in num.split(['.', '*']).filter(|f| !f.is_empty()) {
        let (d, s) = factor(f)?;
        dim = dim.mul(d);
        scale *= s;
    }
    if let Some(den) = den {
        let den = den.trim_start_matches('(').trim_end_matches(')');
        for f in den.split(['.', '*']).filter(|f| !f.is_empty()) {
            let (d, s) = factor(f)?;
            dim = dim.div(d);
            scale /= s;
        }
    }
    Ok((dim, scale))
}

/// The dimension of an expression; `None` when it fits any (a number, or a name with no unit).
/// `dim_of` gives the dimension of a name. An error names the mismatch.
pub fn infer(e: &Ex, dim_of: &dyn Fn(&str) -> Option<Dim>) -> Result<Option<Dim>, String> {
    Ok(match e {
        Ex::Num(_) => None,
        Ex::Name(n) if n == "time" => Some(SECOND),
        Ex::Name(n) => dim_of(n),
        Ex::Neg(a) => infer(a, dim_of)?,
        Ex::Bin(op, a, b) => {
            let (da, db) = (infer(a, dim_of)?, infer(b, dim_of)?);
            match op {
                '+' | '-' => match (da, db) {
                    (Some(x), Some(y)) if x != y => return Err(format!("`{a}` is in {x} but `{b}` is in {y}")),
                    (Some(x), _) | (_, Some(x)) => Some(x),
                    _ => None,
                },
                '*' => match (da, db) {
                    (Some(x), Some(y)) => Some(x.mul(y)),
                    // a number times a value keeps the value's unit; a name without one hides it
                    (Some(x), None) if matches!(**b, Ex::Num(_)) => Some(x),
                    (None, Some(y)) if matches!(**a, Ex::Num(_)) => Some(y),
                    _ => None,
                },
                '/' => match (da, db) {
                    (Some(x), Some(y)) => Some(x.div(y)),
                    (Some(x), None) if matches!(**b, Ex::Num(_)) => Some(x),
                    (None, Some(y)) if matches!(**a, Ex::Num(_)) => Some(ONE.div(y)),
                    _ => None,
                },
                _ => match (da, &**b) {
                    (Some(x), Ex::Num(k)) if k.fract() == 0.0 && k.abs() < 10.0 => Some(x.pow(*k as i8)),
                    (Some(x), _) if x != ONE => return Err(format!("`{a}` (in {x}) is raised to a power that is not a whole number")),
                    _ => da,
                },
            }
        }
        Ex::If(c, a, b) => {
            infer(c, dim_of)?;
            match (infer(a, dim_of)?, infer(b, dim_of)?) {
                (Some(x), Some(y)) if x != y => return Err(format!("the branches of `{e}` are in {x} and in {y}")),
                (Some(x), _) | (_, Some(x)) => Some(x),
                _ => None,
            }
        }
        Ex::Rel(_, a, b) => {
            if let (Some(x), Some(y)) = (infer(a, dim_of)?, infer(b, dim_of)?) {
                if x != y {
                    return Err(format!("`{a}` is in {x} but `{b}` is in {y}"));
                }
            }
            None
        }
        Ex::And(a, b) | Ex::Or(a, b) => {
            infer(a, dim_of)?;
            infer(b, dim_of)?;
            None
        }
        Ex::Not(a) => {
            infer(a, dim_of)?;
            None
        }
        Ex::Bool(_) => None,
        Ex::Call(f, args) => match (f.as_str(), args.as_slice()) {
            ("der", [x]) => infer(x, dim_of)?.map(|d| d.div(SECOND)),
            ("pre", [x]) => infer(x, dim_of)?,
            ("abs", [x]) => infer(x, dim_of)?,
            ("sqrt", [x]) => match infer(x, dim_of)? {
                Some(d) if d.0.iter().all(|e| e % 2 == 0) => Some(Dim(d.0.map(|e| e / 2))),
                Some(d) => return Err(format!("the square root of `{x}` (in {d}) has no unit")),
                None => None,
            },
            (_, args) => {
                for a in args {
                    if let Some(d) = infer(a, dim_of)? {
                        if d != ONE {
                            return Err(format!("`{f}` takes a number without a unit, but `{a}` is in {d}"));
                        }
                    }
                }
                Some(ONE)
            }
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_units_with_prefixes_and_powers() {
        assert_eq!(parse("V").unwrap().0, parse("W/A").unwrap().0);
        assert_eq!(parse("Ohm").unwrap().0, parse("V/A").unwrap().0);
        assert_eq!(parse("N.m").unwrap().0, parse("J").unwrap().0);
        assert_eq!(parse("m/s2").unwrap().0, Dim([1, 0, -2, 0, 0]));
        let (d, s) = parse("kOhm").unwrap();
        assert_eq!((d, s), (parse("Ohm").unwrap().0, 1e3));
        assert!((parse("uF").unwrap().1 - 1e-6).abs() < 1e-18);
        assert_eq!(parse("mm").unwrap(), (Dim([1, 0, 0, 0, 0]), 1e-3));
        assert_eq!(parse("1/s").unwrap().0, Dim([0, 0, -1, 0, 0]));
        assert_eq!(parse("rad/s").unwrap().0, Dim([0, 0, -1, 0, 0]));
        assert!(parse("furlong").is_err());
    }

    #[test]
    fn checks_equations() {
        let units = |n: &str| match n {
            "v" => Some(parse("V").unwrap().0),
            "i" => Some(parse("A").unwrap().0),
            "R" => Some(parse("Ohm").unwrap().0),
            "C" => Some(parse("F").unwrap().0),
            _ => None,
        };
        let ex = |s: &str| super::super::lang::parse(&format!("model A equation {s} = 0; end A;")).unwrap()[0].equations[0].lhs.clone();
        assert_eq!(infer(&ex("v - R*i"), &units).unwrap(), Some(parse("V").unwrap().0));
        assert_eq!(infer(&ex("C*der(v) - i"), &units).unwrap(), Some(parse("A").unwrap().0));
        assert!(infer(&ex("v - i"), &units).unwrap_err().contains("is in"));
        assert!(infer(&ex("sin(v)"), &units).is_err());
        assert_eq!(infer(&ex("2*v"), &units).unwrap(), Some(parse("V").unwrap().0));
    }
}
