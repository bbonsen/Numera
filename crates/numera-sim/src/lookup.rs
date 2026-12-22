//! # Lookup tables, for the simulator and the generated C
//!
//! An [`Axis`] splits its input range into regions; in a region the value is a fixed
//! formula, so the simulator keeps the region as the block's mode and the region bounds are its
//! zero crossings. [`Axis::at`] and [`at2`] are the formulas of the `lookup1d`, `lookup2d`,
//! `from_workspace` and `from_file` blocks, and [`C_LOOKUP`] is the same in C: the
//! breakpoints are `double` (they are times for the blocks that play a signal), and the same
//! operations in the same order give the same bits (checked in `tests/sil.rs`).

use crate::model::{Extrap, Interp};

/// Interpolation rule of one lookup-table axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisKind {
    LinearClip,
    LinearExtrap,
    Nearest,
    Previous,
}

impl AxisKind {
    /// Code for the generated C helper.
    pub fn code(self) -> u8 {
        match self {
            AxisKind::LinearClip => 0,
            AxisKind::LinearExtrap => 1,
            AxisKind::Nearest => 2,
            AxisKind::Previous => 3,
        }
    }
}

/// One axis of a lookup table. The input range is split into regions at `bounds`; within a
/// region the output is a fixed formula (a segment or a constant), so the region is the
/// block's mode and the bounds are its zero crossings.
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub bp: Vec<f64>,
    pub bounds: Vec<f64>,
    pub kind: AxisKind,
}

impl Axis {
    pub fn new(bp: &[f64], interp: Interp, extrap: Extrap, what: &str) -> Result<Axis, String> {
        let n = bp.len();
        if n == 0 || bp.iter().any(|v| !v.is_finite()) || bp.windows(2).any(|w| w[1] <= w[0]) {
            return Err(format!("{what} must be finite and strictly increasing"));
        }
        let kind = match (interp, extrap) {
            (Interp::Linear, _) if n < 2 => return Err(format!("linear interpolation needs at least 2 {what}")),
            (Interp::Linear, Extrap::Clip) => AxisKind::LinearClip,
            (Interp::Linear, Extrap::Linear) => AxisKind::LinearExtrap,
            (Interp::Nearest, _) => AxisKind::Nearest,
            (Interp::Previous, _) => AxisKind::Previous,
        };
        let bounds = match kind {
            AxisKind::LinearClip => bp.to_vec(),
            AxisKind::LinearExtrap => bp[1..n - 1].to_vec(),
            AxisKind::Nearest => bp.windows(2).map(|w| w[0] + 0.5 * (w[1] - w[0])).collect(),
            AxisKind::Previous => bp[1..].to_vec(),
        };
        Ok(Axis { bp: bp.to_vec(), bounds, kind })
    }

    /// Region of x: the number of bounds at or below it.
    pub fn region(&self, x: f64) -> usize {
        let mut r = 0;
        while r < self.bounds.len() && x >= self.bounds[r] {
            r += 1;
        }
        r
    }

    /// Table indices and weight in region r: the value is `T[j0] + w·(T[j1] − T[j0])`.
    pub fn weights(&self, r: usize, x: f64) -> (usize, usize, f64) {
        let n = self.bp.len();
        let seg = |j: usize| (j, j + 1, (x - self.bp[j]) / (self.bp[j + 1] - self.bp[j]));
        match self.kind {
            AxisKind::LinearClip if r == 0 => (0, 0, 0.0),
            AxisKind::LinearClip if r == n => (n - 1, n - 1, 0.0),
            AxisKind::LinearClip => seg(r - 1),
            AxisKind::LinearExtrap => seg(r),
            AxisKind::Nearest | AxisKind::Previous => (r, r, 0.0),
        }
    }

    /// Bounds of region r (None: unbounded).
    pub fn region_bounds(&self, r: usize) -> (Option<f64>, Option<f64>) {
        (r.checked_sub(1).map(|j| self.bounds[j]), self.bounds.get(r).copied())
    }
}

impl Axis {
    /// The value of `table` (one entry per breakpoint) at x in region r.
    pub fn at(&self, r: usize, x: f64, table: &[f64]) -> f64 {
        let (j0, j1, w) = self.weights(r, x);
        table[j0] + w * (table[j1] - table[j0])
    }
}

/// The value of a 2-D table (`table[row][col]`) at (xr, xc) in regions (rr, rc).
pub fn at2(rows: &Axis, cols: &Axis, rr: usize, rc: usize, xr: f64, xc: f64, table: &[Vec<f64>]) -> f64 {
    let (r0, r1, wr) = rows.weights(rr, xr);
    let (c0, c1, wc) = cols.weights(rc, xc);
    let v0 = table[r0][c0] + wc * (table[r0][c1] - table[r0][c0]);
    let v1 = table[r1][c0] + wc * (table[r1][c1] - table[r1][c0]);
    v0 + wr * (v1 - v0)
}

/// The C side: `nm_region`, `nm_weights`, `nm_lookup1` and `nm_lookup2`, with the kinds of
/// [`AxisKind::code`].
pub const C_LOOKUP: &str = r#"/* Lookup tables: region of x among the bounds B, then the table indices and weight in that
 * region (kind 0: linear, clipped; 1: linear, extrapolated; 2: nearest; 3: previous).
 * Breakpoints and bounds are double (they may be times); the table values are real_t. */
static int nm_region(double x, const double *B, int nb)
{
    int r = 0;
    while (r < nb && x >= B[r]) ++r;
    return r;
}

static void nm_weights(double x, const double *bp, int n, int kind, int r, int *j0, int *j1, real_t *w)
{
    int j;
    if (kind == 0) {
        if (r == 0) { *j0 = 0; *j1 = 0; *w = 0.0; return; }
        if (r == n) { *j0 = n - 1; *j1 = n - 1; *w = 0.0; return; }
        j = r - 1;
    } else if (kind == 1) {
        j = r;
    } else {
        *j0 = r; *j1 = r; *w = 0.0; return;
    }
    *j0 = j; *j1 = j + 1;
    *w = (real_t)((x - bp[j]) / (bp[j + 1] - bp[j]));
}

static real_t nm_lookup1(double x, const double *bp, int n, const double *B, int nb, int kind, const real_t *T)
{
    int j0, j1;
    real_t w;
    nm_weights(x, bp, n, kind, nm_region(x, B, nb), &j0, &j1, &w);
    return T[j0] + w * (T[j1] - T[j0]);
}

static real_t nm_lookup2(double xr, double xc, const double *rbp, int nr, const double *RB, int nrb,
                         const double *cbp, int nc, const double *CB, int ncb, int kind, const real_t *T)
{
    int r0, r1, c0, c1;
    real_t wr, wc, v0, v1;
    nm_weights(xr, rbp, nr, kind, nm_region(xr, RB, nrb), &r0, &r1, &wr);
    nm_weights(xc, cbp, nc, kind, nm_region(xc, CB, ncb), &c0, &c1, &wc);
    v0 = T[r0 * nc + c0] + wc * (T[r0 * nc + c1] - T[r0 * nc + c0]);
    v1 = T[r1 * nc + c0] + wc * (T[r1 * nc + c1] - T[r1 * nc + c0]);
    return v0 + wr * (v1 - v0);
}
"#;
