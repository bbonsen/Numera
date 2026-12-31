//! Shapes as parametric surfaces: `sphere`, `cylinder`, `ellipsoid`. Each gives the matrices
//! X, Y and Z (rows of points, as `surf` takes them), or draws them with `surf` when no output
//! is asked for, as in MATLAB.

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::value::Value;
use std::f64::consts::PI;

/// The number of faces around (MATLAB's `n`, 20 by default): a whole number from 3 to 1000.
fn faces_of(v: Option<&Value>) -> Result<usize> {
    let Some(v) = v else { return Ok(20) };
    let n = v.as_scalar()?;
    if !(3.0..=1000.0).contains(&n) || n.fract() != 0.0 {
        return Err(Error::msg(format!("the number of faces must be a whole number from 3 to 1000, got {}", crate::value::fmt_num(n))));
    }
    Ok(n as usize)
}

/// A unit sphere of n × n faces: (n+1) × (n+1) points from the south pole (row 1) to the north.
fn sphere(n: usize) -> [Matrix; 3] {
    let m = n + 1;
    let (mut x, mut y, mut z) = (Matrix::zeros(m, m), Matrix::zeros(m, m), Matrix::zeros(m, m));
    for i in 0..m {
        let phi = (2.0 * i as f64 - n as f64) / n as f64 * PI / 2.0;
        for j in 0..m {
            let theta = (2.0 * j as f64 - n as f64) / n as f64 * PI;
            x.set(i, j, phi.cos() * theta.cos());
            y.set(i, j, phi.cos() * theta.sin());
            z.set(i, j, phi.sin());
        }
    }
    // exact poles and seam, as MATLAB's
    for j in 0..m {
        for i in [0, n] {
            x.set(i, j, 0.0);
            y.set(i, j, 0.0);
        }
    }
    [x, y, z]
}

/// A surface of revolution with radii `r` at heights 0 to 1 (one row each), n faces around.
fn cylinder(r: &[f64], n: usize) -> [Matrix; 3] {
    let m = r.len();
    let (mut x, mut y, mut z) = (Matrix::zeros(m, n + 1), Matrix::zeros(m, n + 1), Matrix::zeros(m, n + 1));
    for (i, &ri) in r.iter().enumerate() {
        let h = if m > 1 { i as f64 / (m - 1) as f64 } else { 0.0 };
        for j in 0..=n {
            let theta = j as f64 / n as f64 * 2.0 * PI;
            // the seam closes exactly
            let (s, c) = if j == n { (0.0, 1.0) } else { theta.sin_cos() };
            x.set(i, j, ri * c);
            y.set(i, j, ri * s);
            z.set(i, j, h);
        }
    }
    [x, y, z]
}

/// The matrices as outputs, or a surf of them.
fn give(it: &mut Interpreter, m: [Matrix; 3], nargout: usize) -> Result<Vec<Value>> {
    if nargout == 0 {
        let fig = crate::plot_cmds::surf_figure(m.into_iter().map(Value::Num).collect())?;
        it.check_hold_units(&fig)?;
        it.push_figure(fig);
        return Ok(vec![]);
    }
    Ok(m.into_iter().map(Value::Num).collect())
}

pub(crate) fn register(it: &mut Interpreter) {
    it.register(
        "sphere",
        "[X, Y, Z] = sphere / sphere(n) — a unit sphere as (n+1)×(n+1) points (n = 20 faces around by default), for surf(X, Y, Z)\n  or mesh; scale and shift it, surf(2*X + 1, 2*Y, 2*Z). sphere alone draws it",
        |it, a, nargout| {
            let n = faces_of(a.first())?;
            give(it, sphere(n), nargout)
        },
    );
    it.register(
        "cylinder",
        "[X, Y, Z] = cylinder / cylinder(r) / cylinder(r, n) — a surface of revolution: radius r (one value, or a profile from\n  height 0 to 1, e.g. cylinder(2 + cos(t)) for a vase), n = 20 faces around; for surf(X, Y, Z). cylinder alone draws it",
        |it, a, nargout| {
            let r = match a.first() {
                Some(v) => v.to_matrix()?.data,
                None => vec![1.0, 1.0].into(),
            };
            if r.is_empty() || r.iter().any(|v| !v.is_finite()) {
                return Err(Error::msg("the radii of cylinder must be finite numbers"));
            }
            // one radius is a straight cylinder
            let r = if r.len() == 1 { vec![r[0], r[0]] } else { r.to_vec() };
            let n = faces_of(a.get(1))?;
            give(it, cylinder(&r, n), nargout)
        },
    );
    it.register(
        "ellipsoid",
        "[X, Y, Z] = ellipsoid(xc, yc, zc, xr, yr, zr) / ellipsoid(..., n) — an ellipsoid centred at (xc, yc, zc) with semi-axes\n  xr, yr, zr, as (n+1)×(n+1) points (n = 20); for surf(X, Y, Z). Without outputs it is drawn",
        |it, a, nargout| {
            if a.len() < 6 {
                return Err(Error::msg("give ellipsoid(xc, yc, zc, xr, yr, zr)").hint("e.g. ellipsoid(0, 0, 0, 3, 2, 1)"));
            }
            let p: Vec<f64> = a[..6].iter().map(Value::as_scalar).collect::<Result<_>>()?;
            let n = faces_of(a.get(6))?;
            let [mut x, mut y, mut z] = sphere(n);
            for (m, c, r) in [(&mut x, p[0], p[3]), (&mut y, p[1], p[4]), (&mut z, p[2], p[5])] {
                m.data.iter_mut().for_each(|v| *v = c + r * *v);
            }
            give(it, [x, y, z], nargout)
        },
    );
}
