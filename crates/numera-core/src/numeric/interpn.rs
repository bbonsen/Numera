//! Interpolation on grids of any dimension: `interpn` (ndgrid layout), `interp3` (meshgrid
//! layout) and the N-D case of `griddedInterpolant`.
//!
//! The methods are tensor products of the 1-D ones in [`super::interp1d`]: "linear",
//! "nearest" and "cubic" (cubic convolution on uniform grids, spline otherwise, as MATLAB)
//! combine per-dimension weights on the neighbouring samples; "spline", "pchip" and
//! "makima" interpolate along the first dimension, then along the second on those values,
//! and so on, which gives the same result as MATLAB's tensor-product splines.

use super::interp1d::{check_points, interp_column, uniform, weights, Extrap, Method};
use super::{mat, num};
use crate::error::{Error, Result};
use crate::matrix::Matrix;
use crate::value::Value;
use crate::Interpreter;

pub fn register(it: &mut Interpreter) {
    it.register(
        "interpn",
        "Vq = interpn(X1, X2, ..., Xn, V, Xq1, Xq2, ..., Xqn) — interpolate the n-dimensional gridded data V (V(i, j, k, ...) at X1(i), X2(j), X3(k), ...) at the query points.\n  X1..Xn are grid vectors or ndgrid arrays. Query arrays of one size give one value per point; vectors of different sizes or orientations span a grid (ndgrid order).\n  interpn(..., method): \"linear\" (default), \"nearest\", \"pchip\", \"cubic\", \"spline\" or \"makima\". interpn(..., method, extrapval) sets the value outside the grid (NaN by default).\n  interpn(V, Xq1, ..., Xqn) takes the grid 1:size(V, k); interpn(V, k) refines the grid k times (default 1).\n  Example: [X, Y, Z] = ndgrid(0:3); V = X + 2*Y + 3*Z; interpn(X, Y, Z, V, 1.5, 0.5, 2) gives 8.5.",
        interpn,
    );
    it.register(
        "interp3",
        "Vq = interp3(X, Y, Z, V, Xq, Yq, Zq) — interpolate the 3-D gridded data V in meshgrid layout (V(i, j, k) at x = X(j), y = Y(i), z = Z(k)) at the query points.\n  X, Y, Z are grid vectors or meshgrid arrays; query vectors of different orientations span a grid, the result in meshgrid layout.\n  interp3(..., method): \"linear\" (default), \"nearest\", \"cubic\", \"spline\" or \"makima\". interp3(..., method, extrapval) sets the value outside the grid (NaN by default).\n  interp3(V, Xq, Yq, Zq) takes X = 1:columns, Y = 1:rows, Z = 1:pages; interp3(V, k) refines the grid k times.\n  Example: [X, Y, Z] = meshgrid(1:4, 1:3, 1:2); V = X + 10*Y + 100*Z; interp3(X, Y, Z, V, 2.5, 1.5, 1.25) gives 142.5.",
        interp3,
    );
    it.register(
        "ndgrid",
        "[X1, X2, ..., Xn] = ndgrid(x1, x2, ..., xn) — n-dimensional grid arrays: Xk varies along dimension k and holds xk; each has size numel(x1)×numel(x2)×…×numel(xn).\n  ndgrid(x) with n outputs uses x for every dimension. Unlike meshgrid, the first dimension follows x1 (the layout of interpn and griddedInterpolant).\n  Example: [X, Y] = ndgrid(1:3, 1:2) gives X = [1 1; 2 2; 3 3], Y = [1 2; 1 2; 1 2].",
        ndgrid,
    );
}

fn ndgrid(_: &mut Interpreter, a: Vec<Value>, nargout: usize) -> Result<Vec<Value>> {
    if a.is_empty() {
        return Err(Error::msg("ndgrid needs at least one grid vector"));
    }
    let n = if a.len() == 1 { nargout.max(1) } else { a.len() };
    if a.len() > 1 && nargout > a.len() {
        return Err(Error::msg(format!("ndgrid has {} inputs but {nargout} outputs were asked for", a.len())));
    }
    let vecs: Vec<Matrix> = (0..n).map(|k| mat(&a, if a.len() == 1 { 0 } else { k })).collect::<Result<_>>()?;
    let mut dims: Vec<usize> = vecs.iter().map(Matrix::numel).collect();
    if dims.len() == 1 {
        dims.push(1);
    }
    let total = crate::alloc::numel(&dims)?;
    let st = strides(&dims);
    Ok(vecs.iter().enumerate().map(|(k, g)| Value::Num(Matrix::nd(&dims, (0..total).map(|p| g.data[(p / st[k]) % dims[k]]).collect()))).collect())
}

/// A grid of sorted, distinct points in each dimension and values in column-major order.
pub(super) struct Grid {
    pub pts: Vec<Vec<f64>>,
    pub v: Vec<f64>,
}

impl Grid {
    /// Sort the points of each dimension (and the values with them) and check them.
    pub fn new(pts: Vec<Vec<f64>>, v: &Matrix) -> Result<Grid> {
        let dims: Vec<usize> = pts.iter().map(Vec::len).collect();
        let total = crate::alloc::numel(&dims)?;
        if total != v.numel() {
            let shape = |d: &[usize]| d.iter().map(usize::to_string).collect::<Vec<_>>().join("×");
            return Err(Error::msg(format!("V is {} but the grid is {}", shape(&v.dims()), shape(&dims))).hint("V(i, j, k, ...) is the value at (x1(i), x2(j), x3(k), ...)"));
        }
        let orders: Vec<Vec<usize>> = pts
            .iter()
            .map(|g| {
                let mut o: Vec<usize> = (0..g.len()).collect();
                o.sort_by(|&i, &j| g[i].total_cmp(&g[j]));
                o
            })
            .collect();
        let sorted: Vec<Vec<f64>> = pts.iter().zip(&orders).map(|(g, o)| o.iter().map(|&i| g[i]).collect()).collect();
        for g in &sorted {
            check_points(g)?;
        }
        let strides = strides(&dims);
        let mut data = Vec::with_capacity(total);
        let mut ctr = vec![0usize; dims.len()];
        for _ in 0..total {
            data.push(v.data[(0..dims.len()).map(|k| orders[k][ctr[k]] * strides[k]).sum::<usize>()]);
            for k in 0..dims.len() {
                ctr[k] += 1;
                if ctr[k] < dims[k] {
                    break;
                }
                ctr[k] = 0;
            }
        }
        Ok(Grid { pts: sorted, v: data })
    }

    fn dims(&self) -> Vec<usize> {
        self.pts.iter().map(Vec::len).collect()
    }

    /// Values at the points q (one slice of coordinates per dimension, all the same length).
    pub fn eval(&self, q: &[Vec<f64>], m: Method, ex: Extrap) -> Vec<f64> {
        let nd = self.pts.len();
        let count = q.first().map_or(0, Vec::len);
        let m = if m == Method::Cubic && !self.pts.iter().all(|g| uniform(g)) { Method::Spline } else { m };
        let local = matches!(m, Method::Linear | Method::Nearest | Method::Cubic);
        let strides = strides(&self.dims());
        let outside = |p: usize| (0..nd).any(|k| q[k][p] < self.pts[k][0] || q[k][p] > *self.pts[k].last().expect("points"));
        let mut out = vec![f64::NAN; count];
        let mut todo: Vec<usize> = Vec::with_capacity(count);
        for (p, o) in out.iter_mut().enumerate() {
            if (0..nd).any(|k| q[k][p].is_nan()) {
                continue;
            }
            if let (true, Extrap::Value(v)) = (outside(p), ex) {
                *o = v;
                continue;
            }
            todo.push(p);
        }
        if local {
            for &p in &todo {
                let w: Vec<Vec<(usize, f64)>> = (0..nd).map(|k| weights(&self.pts[k], q[k][p], m)).collect();
                // sum over every combination of the per-dimension neighbours
                let mut ctr = vec![0usize; nd];
                let mut s = 0.0;
                'combos: loop {
                    let (mut pos, mut wt) = (0, 1.0);
                    for k in 0..nd {
                        let (i, wk) = w[k][ctr[k]];
                        pos += i * strides[k];
                        wt *= wk;
                    }
                    s += wt * self.v[pos];
                    for k in 0..nd {
                        ctr[k] += 1;
                        if ctr[k] < w[k].len() {
                            continue 'combos;
                        }
                        ctr[k] = 0;
                    }
                    break;
                }
                out[p] = s;
            }
            return out;
        }
        // separable: along dimension 1 for a block of points at once, then one dimension
        // at a time for each point
        let dims = self.dims();
        let n0 = dims[0];
        let fibers = self.v.len() / n0;
        for block in todo.chunks(256) {
            let q0: Vec<f64> = block.iter().map(|&p| q[0][p]).collect();
            // first[f][b]: fiber f at the block's point b
            let first: Vec<Vec<f64>> = (0..fibers).map(|f| interp_column(&self.pts[0], &self.v[f * n0..(f + 1) * n0], &q0, m, Extrap::Extend)).collect();
            for (b, &p) in block.iter().enumerate() {
                let mut cur: Vec<f64> = first.iter().map(|f| f[b]).collect();
                for k in 1..nd {
                    let nk = dims[k];
                    cur = cur.chunks(nk).map(|line| interp_column(&self.pts[k], line, &[q[k][p]], m, Extrap::Extend)[0]).collect();
                }
                out[p] = cur[0];
            }
        }
        out
    }
}

fn strides(d: &[usize]) -> Vec<usize> {
    let mut s = Vec::with_capacity(d.len());
    let mut acc = 1;
    for &n in d {
        s.push(acc);
        acc *= n;
    }
    s
}

/// The number of dimensions of V as interpn sees it: a vector is 1-D, trailing ones dropped.
fn data_ndims(v: &Matrix) -> usize {
    let d = v.dims();
    if d.len() == 2 && (d[0] == 1 || d[1] == 1) {
        return 1;
    }
    d.len()
}

/// V's sizes for an n-dimensional grid (a vector is one long dimension).
fn data_dims(v: &Matrix, n: usize) -> Vec<usize> {
    if n == 1 {
        return vec![v.numel()];
    }
    let mut d = v.dims();
    d.resize(n.max(d.len()), 1);
    d
}

/// The grid vector of dimension k from a vector or an ndgrid/meshgrid array that varies along `along`.
fn grid_vector(g: &Matrix, along: usize, len: usize) -> Result<Vec<f64>> {
    if g.rows == 1 || g.cols == 1 {
        if g.numel() != len {
            return Err(Error::msg(format!("a grid vector has {} points but V has {len} along that dimension", g.numel())));
        }
        return Ok(g.data.to_vec());
    }
    let d = g.dims();
    if d.get(along).copied().unwrap_or(1) != len {
        return Err(Error::msg(format!("a grid array has {} points along dimension {} but V has {len}", d.get(along).copied().unwrap_or(1), along + 1)));
    }
    let stride: usize = d[..along].iter().product();
    Ok((0..len).map(|i| g.data[i * stride]).collect())
}

/// Query points: same-size arrays give points (and the output shape); vectors of different
/// shapes span a grid in ndgrid order.
fn query(q: &[Matrix]) -> Result<(Vec<Vec<f64>>, Vec<usize>)> {
    let same = q.iter().all(|m| m.dims() == q[0].dims());
    if same {
        return Ok((q.iter().map(|m| m.data.to_vec()).collect(), q[0].dims()));
    }
    if !q.iter().all(|m| m.rows == 1 || m.cols == 1) {
        return Err(Error::msg("the query points must be arrays of one size, or grid vectors"));
    }
    Ok(span(q))
}

/// Every combination of the grid vectors' values (ndgrid order) and the grid's shape.
fn span(q: &[Matrix]) -> (Vec<Vec<f64>>, Vec<usize>) {
    let lens: Vec<usize> = q.iter().map(Matrix::numel).collect();
    let total: usize = lens.iter().product();
    let st = strides(&lens);
    let pts = q.iter().enumerate().map(|(k, m)| (0..total).map(|p| m.data[(p / st[k]) % lens[k]]).collect()).collect();
    let mut shape = lens;
    if shape.len() == 1 {
        shape.push(1);
    }
    (pts, shape)
}

pub(super) fn parse_method(s: &str, name: &str) -> Result<Method> {
    let low = s.to_ascii_lowercase();
    match low.trim_start_matches('*') {
        "cubic" => Ok(Method::Cubic),
        "pchip" if name == "interpn" => Ok(Method::Pchip),
        _ => Method::parse(s, true).map_err(|e| e.hint(if name == "interpn" { "use \"linear\", \"nearest\", \"pchip\", \"cubic\", \"spline\" or \"makima\"" } else { "use \"linear\", \"nearest\", \"cubic\", \"spline\" or \"makima\"" })),
    }
}

fn extrap_of(v: Option<&Value>) -> Result<Extrap> {
    Ok(match v {
        None => Extrap::Value(f64::NAN),
        Some(Value::Str(s) | Value::Char(s)) if s.eq_ignore_ascii_case("extrap") => Extrap::Extend,
        Some(e) => Extrap::Value(e.as_scalar().map_err(|_| Error::msg("the extrapolation value must be a number"))?),
    })
}

/// interpn(V) and interpn(V, k): the grid 1:n in each dimension, refined k times.
fn refined(v: &Matrix, n: usize, k: f64) -> Result<(Vec<Vec<f64>>, Vec<Matrix>)> {
    if !(0.0..=60.0).contains(&k) || k.fract() != 0.0 {
        return Err(Error::msg(format!("the refinement k must be a whole number from 0 to 60, got {}", crate::value::fmt_num(k))));
    }
    let step = 0.5f64.powi(k as i32);
    let dims = data_dims(v, n);
    if dims.iter().any(|&d| d < 2) {
        return Err(Error::msg("interpolation needs at least two sample points in each dimension").hint("V must be at least 2×2 (2×2×2 for interp3)"));
    }
    let sizes: Vec<usize> = dims.iter().map(|&d| ((d - 1) as f64 / step).round() as usize + 1).collect();
    crate::alloc::numel(&sizes)?;
    let pts: Vec<Vec<f64>> = dims.iter().map(|&d| (1..=d).map(|i| i as f64).collect()).collect();
    let q = sizes
        .iter()
        .enumerate()
        .map(|(j, &m)| {
            let g: Vec<f64> = (0..m).map(|i| 1.0 + i as f64 * step).collect();
            // alternate orientations so that the vectors always span a grid
            if j % 2 == 0 { Matrix::col_vec(g) } else { Matrix::row_vec(g) }
        })
        .collect();
    Ok((pts, q))
}

fn run(grid: Grid, q: &[Matrix], m: Method, ex: Extrap, force_grid: bool) -> Result<Vec<Value>> {
    let (pts, shape) = if force_grid { span(q) } else { query(q)? };
    num(Matrix::nd(&shape, grid.eval(&pts, m, ex)))
}

fn interpn(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let nnum = a.iter().take_while(|v| v.text().is_none()).count();
    let rest = &a[nnum..];
    crate::arity::at_most("interpn", nnum + 2, a.len())?;
    let method = match rest.first() {
        Some(s) => parse_method(s.as_str()?, "interpn")?,
        None => Method::Linear,
    };
    let ex = extrap_of(rest.get(1))?;
    if nnum == 0 {
        return Err(Error::msg("interpn needs (X1, ..., Xn, V, Xq1, ..., Xqn) or (V, Xq1, ..., Xqn)"));
    }
    if let Value::Cell(c) = &a[0] {
        // interpn({x1, ..., xn}, V, queries), as griddedInterpolant uses it: the queries are
        // n arrays, one cell of grid vectors, or one matrix with a point per row
        let v = mat(&a, 1)?;
        let n = c.numel();
        let dims = data_dims(&v, n);
        if dims.len() != n {
            return Err(Error::msg(format!("the values have {} dimensions but the grid has {n}", dims.len())));
        }
        let pts = c.data.iter().enumerate().map(|(k, g)| grid_vector(&g.to_matrix()?, k, dims[k])).collect::<Result<_>>()?;
        let grid = Grid::new(pts, &v)?;
        return match (nnum, a.get(2)) {
            (3, Some(Value::Cell(q))) => {
                let q: Vec<Matrix> = q.data.iter().map(Value::to_matrix).collect::<Result<_>>()?;
                if q.len() != n {
                    return Err(Error::msg(format!("give {n} grid vectors, got {}", q.len())));
                }
                run(grid, &q, method, ex, true)
            }
            (3, Some(p)) if n > 1 => {
                let p = p.to_matrix()?;
                if p.cols != n || p.ndims() > 2 {
                    return Err(Error::msg(format!("query points as one matrix need {n} columns (one point per row), got {}×{}", p.rows, p.cols)));
                }
                let cols: Vec<Vec<f64>> = (0..n).map(|k| p.data[k * p.rows..(k + 1) * p.rows].to_vec()).collect();
                num(Matrix::col_vec(grid.eval(&cols, method, ex)))
            }
            _ if nnum == n + 2 => {
                let q: Vec<Matrix> = (2..nnum).map(|i| mat(&a, i)).collect::<Result<_>>()?;
                run(grid, &q, method, ex, false)
            }
            _ => Err(Error::msg(format!("give {n} query arrays, a cell of {n} grid vectors, or a matrix with {n} columns"))),
        };
    }
    let first = mat(&a, 0)?;
    let d0 = data_ndims(&first);
    if nnum == 1 || (nnum == 2 && d0 > 1) {
        // interpn(V) or interpn(V, k)
        let k = if nnum == 2 { a[1].as_scalar()? } else { 1.0 };
        let (pts, q) = refined(&first, d0, k)?;
        return run(Grid::new(pts, &first)?, &q, method, ex, true);
    }
    if nnum == d0 + 1 {
        // interpn(V, Xq1, ..., Xqn)
        let dims = data_dims(&first, d0);
        let pts = dims.iter().map(|&d| (1..=d).map(|i| i as f64).collect()).collect();
        let q: Vec<Matrix> = (1..nnum).map(|i| mat(&a, i)).collect::<Result<_>>()?;
        return run(Grid::new(pts, &first)?, &q, method, ex, false);
    }
    if nnum % 2 == 1 && nnum >= 3 {
        let n = (nnum - 1) / 2;
        let v = mat(&a, n)?;
        let dims = data_dims(&v, n);
        if dims.len() != n {
            return Err(Error::msg(format!("V has {} dimensions but {n} grid vectors were given", dims.len())));
        }
        let pts = (0..n).map(|k| grid_vector(&mat(&a, k)?, k, dims[k])).collect::<Result<_>>()?;
        let q: Vec<Matrix> = (n + 1..nnum).map(|i| mat(&a, i)).collect::<Result<_>>()?;
        return run(Grid::new(pts, &v)?, &q, method, ex, false);
    }
    Err(Error::msg("interpn needs (X1, ..., Xn, V, Xq1, ..., Xqn) or (V, Xq1, ..., Xqn), then optionally a method and an extrapolation value"))
}

fn interp3(_: &mut Interpreter, a: Vec<Value>, _: usize) -> Result<Vec<Value>> {
    let nnum = a.iter().take_while(|v| v.text().is_none()).count();
    let rest = &a[nnum..];
    crate::arity::at_most("interp3", nnum + 2, a.len())?;
    let method = match rest.first() {
        Some(s) => parse_method(s.as_str()?, "interp3")?,
        None => Method::Linear,
    };
    let ex = extrap_of(rest.get(1))?;
    let three = |v: &Matrix| -> Result<Vec<usize>> {
        let mut d = v.dims();
        if d.len() > 3 {
            return Err(Error::msg(format!("interp3 needs a 3-D array V, got {} dimensions", d.len())).hint("use interpn for more dimensions"));
        }
        d.resize(3, 1);
        Ok(d)
    };
    // meshgrid layout: rows follow y, columns x, pages z; interpn's order is (y, x, z)
    let swap = |mut q: Vec<Matrix>| {
        q.swap(0, 1);
        q
    };
    match nnum {
        1 | 2 => {
            let v = mat(&a, 0)?;
            three(&v)?;
            let k = if nnum == 2 { a[1].as_scalar()? } else { 1.0 };
            let (pts, q) = refined(&v, 3, k)?;
            run(Grid::new(pts, &v)?, &q, method, ex, true)
        }
        4 => {
            let v = mat(&a, 0)?;
            let d = three(&v)?;
            let pts = d.iter().map(|&n| (1..=n).map(|i| i as f64).collect()).collect();
            let q = swap((1..4).map(|i| mat(&a, i)).collect::<Result<_>>()?);
            run(Grid::new(pts, &v)?, &q, method, ex, false)
        }
        7 => {
            let v = mat(&a, 3)?;
            let d = three(&v)?;
            let x = grid_vector(&mat(&a, 0)?, 1, d[1])?;
            let y = grid_vector(&mat(&a, 1)?, 0, d[0])?;
            let z = grid_vector(&mat(&a, 2)?, 2, d[2])?;
            let q = swap((4..7).map(|i| mat(&a, i)).collect::<Result<_>>()?);
            run(Grid::new(vec![y, x, z], &v)?, &q, method, ex, false)
        }
        _ => Err(Error::msg("interp3 needs (X, Y, Z, V, Xq, Yq, Zq) or (V, Xq, Yq, Zq), then optionally a method and an extrapolation value")),
    }
}
