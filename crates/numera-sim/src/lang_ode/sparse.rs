//! `ode15s` with a sparse iteration matrix, for large method-of-lines systems.
//!
//! It is used when the options say the problem is sparse: `JPattern` (a sparse or full
//! matrix whose non-zeros mark where ∂f/∂y may be non-zero), a sparse `Jacobian` (a sparse
//! matrix, or a function returning one) or a sparse `Mass`. The Jacobian is then sparse:
//! the user's, or central differences over groups of columns that share no row (a greedy
//! colouring of the pattern, so a banded n×n system costs a few evaluations instead of
//! 2n). Each Rodas4 step factors M/(hγ) − J with faer's sparse LU.
//!
//! A sparse mass matrix keeps the form M y' = f (Rosenbrock methods for constant M): f is
//! evaluated without M⁻¹ and y' for the dense output and `deval` comes from one sparse
//! solve with M per step.

use super::{col, Jac, Sys};
use crate::ode::{self, Rhs, Step};
use numera_core::sparse::SparseMatrix;
use numera_core::{Error, Result, Value};
use std::rc::Rc;

type Lu = faer::sparse::linalg::solvers::Lu<usize, f64>;

/// Sparse options read by `read_opts`.
#[derive(Default)]
pub(super) struct SparseOpts {
    pub pattern: Option<Rc<SparseMatrix>>,
    pub jac: Option<Rc<SparseMatrix>>,
    pub mass: Option<Rc<SparseMatrix>>,
}

impl SparseOpts {
    pub fn active(&self) -> bool {
        self.pattern.is_some() || self.jac.is_some() || self.mass.is_some()
    }
}

/// What a run needs, in the scaled variables z = y ./ s.
pub(super) struct Ctx {
    /// S⁻¹ M S
    mass: Option<SparseMatrix>,
    mass_lu: Option<Lu>,
    /// column groups for finite differences
    groups: Option<(Vec<Vec<usize>>, SparseMatrix)>,
    /// S⁻¹ J S for a constant user Jacobian
    jac: Option<SparseMatrix>,
}

fn scaled(a: &SparseMatrix, s: &[f64]) -> SparseMatrix {
    let trip: Vec<_> = a.triplets().into_iter().map(|(r, c, v)| (r, c, v * s[c] / s[r])).collect();
    SparseMatrix::from_triplets(a.rows, a.cols, &trip)
}

fn check(a: &SparseMatrix, n: usize, what: &str) -> Result<()> {
    if a.rows != n || a.cols != n {
        return Err(Error::msg(format!("{what} must be {n}×{n}, got {}×{}", a.rows, a.cols)));
    }
    Ok(())
}

/// Greedy colouring: columns in one group touch disjoint rows.
fn colour(p: &SparseMatrix) -> Vec<Vec<usize>> {
    let n = p.cols;
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut used: Vec<Vec<bool>> = Vec::new(); // rows taken by each group
    for c in 0..n {
        let rows = &p.rowind[p.colptr[c]..p.colptr[c + 1]];
        let g = (0..groups.len()).find(|&g| rows.iter().all(|&r| !used[g][r]));
        let g = match g {
            Some(g) => g,
            None => {
                groups.push(Vec::new());
                used.push(vec![false; p.rows]);
                groups.len() - 1
            }
        };
        groups[g].push(c);
        for &r in rows {
            used[g][r] = true;
        }
    }
    groups
}

pub(super) fn setup(o: &SparseOpts, scale: &[f64]) -> Result<Ctx> {
    let n = scale.len();
    let mass = match &o.mass {
        Some(m) => {
            check(m, n, "the mass matrix")?;
            Some(scaled(m, scale))
        }
        None => None,
    };
    let mass_lu = match &mass {
        Some(m) => Some(m.to_faer().sp_lu().map_err(|_| Error::msg("ode15s: the sparse mass matrix is singular").hint("singular (differential-algebraic) mass matrices are supported as full matrices: Mass = full(M)"))?),
        None => None,
    };
    let groups = match &o.pattern {
        Some(p) => {
            check(p, n, "JPattern")?;
            // the diagonal is always included: M/(hγ) − J needs it
            let mut trip: Vec<_> = p.triplets().into_iter().map(|(r, c, _)| (r, c, 1.0)).collect();
            trip.extend((0..n).map(|i| (i, i, 1.0)));
            let pat = SparseMatrix::from_triplets(n, n, &trip).map_nz(|_| 1.0);
            Some((colour(&pat), pat))
        }
        None => None,
    };
    let jac = match &o.jac {
        Some(j) => {
            check(j, n, "the Jacobian")?;
            Some(scaled(j, scale))
        }
        None => None,
    };
    Ok(Ctx { mass, mass_lu, groups, jac })
}

impl Ctx {
    pub fn has_mass(&self) -> bool {
        self.mass.is_some()
    }

    /// M z (z itself without a mass matrix).
    fn mass_mul(&self, z: &[f64]) -> Vec<f64> {
        match &self.mass {
            Some(m) => {
                let mut y = vec![0.0; z.len()];
                m.mul_vec(z, &mut y);
                y
            }
            None => z.to_vec(),
        }
    }

    /// z' from f: M⁻¹ f (f itself without a mass matrix).
    pub fn rate(&self, f: &[f64]) -> Vec<f64> {
        use faer::linalg::solvers::Solve;
        match &self.mass_lu {
            Some(lu) => {
                let mut b = faer::Mat::<f64>::from_fn(f.len(), 1, |i, _| f[i]);
                lu.solve_in_place(b.as_mut());
                (0..f.len()).map(|i| b[(i, 0)]).collect()
            }
            None => f.to_vec(),
        }
    }
}

/// ∂f/∂z (sparse) and ∂f/∂t at (t, z), with f0 = f(t, z) (f without M⁻¹).
pub(super) fn jacobian(sys: &mut Sys, ctx: &Ctx, jac: &Jac, t: f64, z: &[f64], f0: &[f64]) -> Result<(SparseMatrix, Vec<f64>)> {
    let n = z.len();
    let j = if let Some(j) = &ctx.jac {
        j.clone()
    } else if let Jac::Func(fun) = jac {
        let y = sys.y_of(z);
        let v = sys.it.call_function(fun, vec![Value::scalar(t), col(&y)], 1)?.into_iter().next().ok_or_else(|| Error::msg("Jacobian returned nothing"))?;
        let s = match &v {
            Value::Sparse(s) => (**s).clone(),
            other => SparseMatrix::from_dense(&other.to_matrix()?),
        };
        check(&s, n, "the Jacobian function's result")?;
        scaled(&s, &sys.scale)
    } else if let Jac::Const(m) = jac {
        scaled(&SparseMatrix::from_dense(m), &sys.scale)
    } else {
        // central differences, a group of columns at a time
        let rel = f64::EPSILON.cbrt();
        let (groups, pat) = match &ctx.groups {
            Some((g, p)) => (g.clone(), Some(p)),
            None => ((0..n).map(|c| vec![c]).collect(), None),
        };
        let mut trip: Vec<(usize, usize, f64)> = Vec::new();
        let mut zp = z.to_vec();
        let mut fp = vec![0.0; n];
        let mut fm = vec![0.0; n];
        let mut d = vec![0.0; n];
        for g in &groups {
            for &c in g {
                d[c] = rel * z[c].abs().max(1e-3);
                zp[c] = z[c] + d[c];
            }
            sys.f(t, &zp, &mut fp);
            for &c in g {
                zp[c] = z[c] - d[c];
            }
            sys.f(t, &zp, &mut fm);
            if let Some(e) = sys.err.take() {
                return Err(e);
            }
            for &c in g {
                zp[c] = z[c];
                match pat {
                    Some(p) => {
                        for k in p.colptr[c]..p.colptr[c + 1] {
                            let r = p.rowind[k];
                            trip.push((r, c, (fp[r] - fm[r]) / (2.0 * d[c])));
                        }
                    }
                    None => {
                        for r in 0..n {
                            let v = (fp[r] - fm[r]) / (2.0 * d[c]);
                            if v != 0.0 {
                                trip.push((r, c, v));
                            }
                        }
                    }
                }
            }
        }
        SparseMatrix::from_triplets(n, n, &trip)
    };
    let dt = f64::EPSILON.cbrt() * t.abs().max(1.0);
    let mut fp = vec![0.0; n];
    let mut fm = vec![0.0; n];
    sys.f(t + dt, z, &mut fp);
    sys.f(t - dt, z, &mut fm);
    if let Some(e) = sys.err.take() {
        return Err(e);
    }
    let _ = f0;
    let ft = (0..n).map(|i| (fp[i] - fm[i]) / (2.0 * dt)).collect();
    Ok((j, ft))
}

/// One Rodas4 step with the sparse iteration matrix M/(hγ) − J. `f0` is z' at (t, z) (M⁻¹ f);
/// the step's `f1` is z' too.
#[allow(clippy::too_many_arguments)]
pub(super) fn rodas4_step(sys: &mut Sys, ctx: &Ctx, t: f64, z: &[f64], f0: &[f64], j: &SparseMatrix, ft: &[f64], h: f64, rtol: f64) -> Result<Option<Step>> {
    use faer::linalg::solvers::Solve;
    let n = z.len();
    let g = 1.0 / (h * ode::rodas4_gamma());
    let w = match &ctx.mass {
        Some(m) => m.add(j, g, -1.0),
        None => SparseMatrix::eye(n, n).add(j, g, -1.0),
    };
    let lu = match w.to_faer().sp_lu() {
        Ok(lu) => lu,
        Err(_) => return Ok(None),
    };
    let solve = |r: &[f64]| -> Option<Vec<f64>> {
        let mut b = faer::Mat::<f64>::from_fn(n, 1, |i, _| r[i]);
        lu.solve_in_place(b.as_mut());
        let v: Vec<f64> = (0..n).map(|i| b[(i, 0)]).collect();
        v.iter().all(|x| x.is_finite()).then_some(v)
    };
    let mul = |v: &[f64]| ctx.mass_mul(v);
    let f0raw = ctx.mass_mul(f0);
    let step = ode::rodas4_matrix_mass_step(sys, t, z, &f0raw, &mul, &solve, ft, h, rtol, 1.0);
    if let Some(e) = sys.err.take() {
        return Err(e);
    }
    Ok(step.map(|mut s| {
        s.f1 = ctx.rate(&s.f1);
        s
    }))
}
