//! N-dimensional arrays: indexing and indexed assignment with any number of indices,
//! broadcasting, reductions along a dimension, `permute`, `cat`, `squeeze` and the
//! page-by-page display (`A(:,:,1) = …`).
//!
//! The shape lives on [`Matrix`] (see [`Matrix::nd`]); a matrix is the 2-D case, so the
//! functions here also do the work for ordinary matrices.

use crate::error::{Error, Result};
use crate::matrix::Matrix;

/// Resolved index along one dimension.
pub(crate) enum Idx {
    All,
    /// 0-based positions and the shape of the index value.
    List(Vec<usize>, Vec<usize>),
}

impl Idx {
    fn list(&self, extent: usize) -> Vec<usize> {
        match self {
            Idx::All => (0..extent).collect(),
            Idx::List(l, _) => l.clone(),
        }
    }
}

/// The sizes seen by `k` indices: the last index spans all remaining dimensions.
pub(crate) fn folded(dims: &[usize], k: usize) -> Vec<usize> {
    if k == 1 {
        return vec![dims.iter().product()];
    }
    let mut out: Vec<usize> = (0..k).map(|i| dims.get(i).copied().unwrap_or(1)).collect();
    if dims.len() > k {
        out[k - 1] = dims[k - 1..].iter().product();
    }
    out
}

fn shape_str(d: &[usize]) -> String {
    d.iter().map(usize::to_string).collect::<Vec<_>>().join("×")
}

/// Column-major strides of a shape.
fn strides(d: &[usize]) -> Vec<usize> {
    let mut s = Vec::with_capacity(d.len());
    let mut acc = 1;
    for &n in d {
        s.push(acc);
        acc *= n;
    }
    s
}

/// Visit every combination of the lists (first one fastest), giving the linear position
/// in an array with strides `st`.
fn for_each_pos(lists: &[Vec<usize>], st: &[usize], mut f: impl FnMut(usize)) {
    if lists.iter().any(|l| l.is_empty()) {
        return;
    }
    let k = lists.len();
    let mut ctr = vec![0usize; k];
    loop {
        f((0..k).map(|i| lists[i][ctr[i]] * st[i]).sum());
        let mut i = 0;
        loop {
            if i == k {
                return;
            }
            ctr[i] += 1;
            if ctr[i] < lists[i].len() {
                break;
            }
            ctr[i] = 0;
            i += 1;
        }
    }
}

/// Element-wise `f` with N-D broadcasting: each size must be equal or 1.
pub(crate) fn broadcast(a: &Matrix, b: &Matrix, op: &str, f: impl Fn(f64, f64) -> f64) -> Result<Matrix> {
    let (da, db) = (a.dims(), b.dims());
    let n = da.len().max(db.len());
    let get = |d: &[usize], i: usize| d.get(i).copied().unwrap_or(1);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (x, y) = (get(&da, i), get(&db, i));
        if x != y && x != 1 && y != 1 {
            return Err(Error::msg(format!("Size mismatch in `{op}`: {} and {}", shape_str(&da), shape_str(&db)))
                .hint("operands must have equal sizes, or sizes of 1 where they differ"));
        }
        out.push(if x == 1 { y } else { x });
    }
    let (sa, sb) = (strides(&da), strides(&db));
    let total = crate::alloc::numel(&out)?;
    let mut data = crate::alloc::reserve(total)?;
    let mut ctr = vec![0usize; n];
    for k in 0..total {
        if k % (1 << 24) == (1 << 24) - 1 {
            crate::interrupt::check()?;
        }
        let (mut ia, mut ib) = (0, 0);
        for i in 0..n {
            if get(&da, i) != 1 {
                ia += ctr[i] * sa[i];
            }
            if get(&db, i) != 1 {
                ib += ctr[i] * sb[i];
            }
        }
        data.push(f(a.data[ia], b.data[ib]));
        for i in 0..n {
            ctr[i] += 1;
            if ctr[i] < out[i] {
                break;
            }
            ctr[i] = 0;
        }
    }
    Ok(Matrix::nd(&out, data))
}

/// `m(idx...)`.
pub(crate) fn index(m: &Matrix, idx: &[Idx]) -> Result<Matrix> {
    match idx {
        [] => Ok(m.clone()),
        [one] => {
            let n = m.numel();
            let list = one.list(n);
            if let Some(&i) = list.iter().find(|&&i| i >= n) {
                return Err(Error::msg(format!("Index {} out of bounds; value has {n} elements", i + 1)));
            }
            let data: Vec<f64> = list.iter().map(|&i| m.data[i]).collect();
            let len = data.len();
            Ok(match one {
                Idx::All => Matrix::col_vec(data),
                Idx::List(_, ishape) => {
                    let ivec = ishape.iter().filter(|&&d| d != 1).count() <= 1;
                    if !m.is_nd() && m.rows == 1 && ivec {
                        Matrix::row_vec(data)
                    } else if !m.is_nd() && m.cols == 1 && ivec {
                        Matrix::col_vec(data)
                    } else if ishape.iter().product::<usize>() == len {
                        Matrix::nd(ishape, data)
                    } else {
                        Matrix::col_vec(data)
                    }
                }
            })
        }
        _ => {
            let k = idx.len();
            let fd = folded(&m.dims(), k);
            let lists: Vec<Vec<usize>> = idx.iter().zip(&fd).map(|(i, &n)| i.list(n)).collect();
            for (p, (l, &n)) in lists.iter().zip(&fd).enumerate() {
                if let Some(&bad) = l.iter().find(|&&x| x >= n) {
                    let what = match (p, k) {
                        (0, _) => format!("Row index {} out of bounds; value has {n} rows", bad + 1),
                        (1, 2) => format!("Column index {} out of bounds; value has {n} columns", bad + 1),
                        _ => format!("Index {} in position {} out of bounds; size {} there is {n}", bad + 1, p + 1, p + 1),
                    };
                    return Err(Error::msg(what));
                }
            }
            let st = strides(&fd);
            let mut data = Vec::with_capacity(lists.iter().map(Vec::len).product());
            for_each_pos(&lists, &st, |p| data.push(m.data[p]));
            let shape: Vec<usize> = lists.iter().map(Vec::len).collect();
            Ok(Matrix::nd(&shape, data))
        }
    }
}

fn check_rhs(r: &Matrix, n: usize) -> Result<()> {
    if r.is_scalar() || r.numel() == n {
        Ok(())
    } else {
        Err(Error::msg(format!("Cannot assign {} values to {n} positions", r.numel())))
    }
}

/// `m(idx...) = r`, or `m(idx...) = []` when `deleting`.
pub(crate) fn assign(mut m: Matrix, idx: &[Idx], r: &Matrix, deleting: bool) -> Result<Matrix> {
    match idx {
        [] => Ok(m),
        [one] => {
            let list = one.list(m.numel());
            if deleting {
                if (!m.is_vector() || m.is_nd()) && !m.is_empty() {
                    if matches!(one, Idx::All) {
                        return Ok(Matrix::zeros(0, 0));
                    }
                    return Err(Error::msg("Deleting elements with one index requires a vector"));
                }
                let gone = marks(&list, m.data.len());
                let keep: Vec<f64> = m.data.iter().zip(&gone).filter(|(_, g)| !**g).map(|(&x, _)| x).collect();
                return Ok(if m.cols == 1 && m.rows > 1 { Matrix::col_vec(keep) } else { Matrix::row_vec(keep) });
            }
            check_rhs(r, list.len())?;
            let need = list.iter().max().map_or(0, |&x| x + 1);
            if need > m.numel() {
                crate::alloc::numel(&[need])?;
                let mut d = crate::alloc::reserve(need)?;
                d.extend_from_slice(&m.data);
                d.resize(need, 0.0);
                m = if m.is_nd() {
                    return Err(Error::msg(format!("Index {need} out of bounds for a {} array", shape_str(&m.dims())))
                        .hint("use one index per dimension to grow an array"));
                } else if m.is_empty() || m.rows == 1 {
                    Matrix::row_vec(d)
                } else if m.cols == 1 {
                    Matrix::col_vec(d)
                } else {
                    return Err(Error::msg(format!("Index {need} out of bounds for a {}×{} matrix", m.rows, m.cols))
                        .hint("use two indices, A(row, col), to grow a matrix"));
                };
            }
            for (k, &i) in list.iter().enumerate() {
                m.data[i] = if r.is_scalar() { r.data[0] } else { r.data[k] };
            }
            Ok(m)
        }
        _ if deleting => delete(m, idx),
        _ => {
            let k = idx.len();
            let dims = m.dims();
            let fd = folded(&dims, k);
            // `:` on an empty array takes its size from the right side
            let colons: Vec<usize> = (0..k).filter(|&i| matches!(idx[i], Idx::All)).collect();
            let rd: Vec<usize> = r.dims().into_iter().filter(|&d| d != 1).collect();
            let mut colon_size = vec![0usize; k];
            if m.is_empty() {
                for (j, &i) in colons.iter().enumerate() {
                    colon_size[i] = if rd.len() == colons.len() { rd[j] } else { r.dim(i) };
                }
            }
            let lists: Vec<Vec<usize>> = (0..k)
                .map(|i| match &idx[i] {
                    Idx::All => (0..fd[i].max(colon_size[i])).collect(),
                    Idx::List(l, _) => l.clone(),
                })
                .collect();
            check_rhs(r, lists.iter().map(Vec::len).product())?;
            let nd: Vec<usize> = (0..k).map(|i| fd[i].max(lists[i].iter().max().map_or(0, |x| x + 1))).collect();
            if nd != fd {
                if k < dims.len() && !m.is_empty() {
                    return Err(Error::msg(format!(
                        "Cannot grow a {} array with {k} indices",
                        shape_str(&dims)
                    ))
                    .hint("use one index per dimension to grow an array"));
                }
                // copy into the larger array
                let mut g = crate::alloc::filled(crate::alloc::numel(&nd)?, 0.0)?;
                let old_lists: Vec<Vec<usize>> = fd.iter().map(|&n| (0..n).collect()).collect();
                let st = strides(&nd);
                let mut src = m.data.iter();
                for_each_pos(&old_lists, &st, |p| g[p] = *src.next().unwrap());
                m = Matrix::nd(&nd, g);
            }
            let shape = if nd != fd || k >= dims.len() { nd.clone() } else { dims.clone() };
            let st = strides(&nd);
            let mut j = 0;
            for_each_pos(&lists, &st, |p| {
                m.data[p] = if r.is_scalar() { r.data[0] } else { r.data[j] };
                j += 1;
            });
            Ok(m.with_dims(&shape))
        }
    }
}

/// Which of `n` positions `list` names: one mark per position, so deleting by a long
/// mask does not search the list once per element.
fn marks(list: &[usize], n: usize) -> Vec<bool> {
    let mut gone = vec![false; n];
    for &i in list {
        if let Some(g) = gone.get_mut(i) {
            *g = true;
        }
    }
    gone
}

/// `m(idx...) = []` with two or more indices: all but one must be `:` (or cover the
/// whole dimension).
fn delete(m: Matrix, idx: &[Idx]) -> Result<Matrix> {
    let k = idx.len();
    let dims = m.dims();
    let fd = folded(&dims, k);
    let full = |i: usize| match &idx[i] {
        Idx::All => true,
        Idx::List(l, _) => marks(l, fd[i]).iter().all(|&g| g),
    };
    let partial: Vec<usize> = (0..k).filter(|&i| !full(i)).collect();
    let d = match partial.as_slice() {
        [d] => *d,
        [] => {
            let mut z = fd.clone();
            z[k - 1] = 0;
            return Ok(Matrix::nd(&z, vec![]));
        }
        _ if k == 2 => return Err(Error::msg("Deletion needs `:` in one of the two indices, e.g. A(2, :) = []")),
        _ => return Err(Error::msg("Deletion needs `:` in all but one index, e.g. A(:, :, 2) = []")),
    };
    let gone = marks(&idx[d].list(fd[d]), fd[d]);
    let lists: Vec<Vec<usize>> = (0..k).map(|i| if i == d { (0..fd[i]).filter(|&x| !gone[x]).collect() } else { (0..fd[i]).collect() }).collect();
    let st = strides(&fd);
    let mut data = Vec::new();
    for_each_pos(&lists, &st, |p| data.push(m.data[p]));
    let mut shape: Vec<usize> = lists.iter().map(Vec::len).collect();
    if k < dims.len() && d < k - 1 {
        // the dimensions folded into the last index keep their sizes
        shape.truncate(k - 1);
        shape.extend_from_slice(&dims[k - 1..]);
    }
    Ok(Matrix::nd(&shape, data))
}

// ---------------- reductions ----------------

/// The most dimensions an array may have. Dimension arguments past it act as it (every size
/// past the last dimension is 1), so `sum(x, 1e18)` does not try to make 1e18 sizes.
pub const MAX_DIMS: usize = 64;

/// The first dimension (0-based) whose size is not 1, as MATLAB picks for `sum(A)`.
pub fn default_dim(m: &Matrix) -> usize {
    m.dims().iter().position(|&d| d != 1).unwrap_or(0)
}

/// `f` over each line along dimension `dim` (0-based); that dimension becomes 1.
pub fn reduce_along(m: &Matrix, dim: usize, f: impl Fn(&[f64]) -> f64) -> Matrix {
    // along a dimension beyond the last (`sum(x, 1e308)`) every line is one element
    if dim >= m.ndims() {
        return m.map(|x| f(&[x]));
    }
    let mut dims = m.dims();
    while dims.len() <= dim {
        dims.push(1);
    }
    let n = dims[dim];
    let stride: usize = dims[..dim].iter().product();
    let outer: usize = dims[dim + 1..].iter().product();
    let mut out = Vec::with_capacity(stride * outer);
    let mut line = Vec::with_capacity(n);
    for o in 0..outer {
        for i in 0..stride {
            line.clear();
            line.extend((0..n).map(|k| m.data[i + stride * (k + n * o)]));
            out.push(f(&line));
        }
    }
    dims[dim] = 1;
    Matrix::nd(&dims, out)
}

/// Replace each line along `dim` by `f(line)` (same length), e.g. a running sum.
pub fn along(m: &Matrix, dim: usize, mut f: impl FnMut(&mut [f64])) -> Matrix {
    let dims = m.dims();
    let n = dims.get(dim).copied().unwrap_or(1);
    let stride: usize = dims[..dim.min(dims.len())].iter().product();
    let outer = m.numel() / (n * stride).max(1);
    let mut out = m.data.clone();
    let mut line = vec![0.0; n];
    for o in 0..outer {
        for i in 0..stride {
            for (k, x) in line.iter_mut().enumerate() {
                *x = m.data[i + stride * (k + n * o)];
            }
            f(&mut line);
            for (k, &x) in line.iter().enumerate() {
                out[i + stride * (k + n * o)] = x;
            }
        }
    }
    m.same_shape(out.to_vec())
}

// ---------------- reshaping ----------------

/// `permute(A, order)`: dimension `order[i]` of A becomes dimension i (0-based order).
pub fn permute(m: &Matrix, order: &[usize]) -> Result<Matrix> {
    let n = order.len();
    let mut seen = vec![false; n];
    for &o in order {
        if o >= n || seen[o] {
            return Err(Error::msg("the order must contain each dimension 1..n exactly once").hint("e.g. permute(A, [2 1 3])"));
        }
        seen[o] = true;
    }
    if n < m.ndims() {
        return Err(Error::msg(format!("the order needs at least {} dimensions for a {} array", m.ndims(), shape_str(&m.dims()))));
    }
    let dims: Vec<usize> = (0..n).map(|i| m.dim(i)).collect();
    let st = strides(&dims);
    let new_dims: Vec<usize> = order.iter().map(|&o| dims[o]).collect();
    let lists: Vec<Vec<usize>> = new_dims.iter().map(|&d| (0..d).collect()).collect();
    let pst: Vec<usize> = order.iter().map(|&o| st[o]).collect();
    let mut data = Vec::with_capacity(m.numel());
    for_each_pos(&lists, &pst, |p| data.push(m.data[p]));
    Ok(Matrix::nd(&new_dims, data))
}

/// The inverse order of a permutation.
pub fn inverse_order(order: &[usize]) -> Vec<usize> {
    let mut inv = vec![0; order.len()];
    for (i, &o) in order.iter().enumerate() {
        if o < inv.len() {
            inv[o] = i;
        }
    }
    inv
}

/// `squeeze(A)`: drop dimensions of size 1 (a matrix stays as it is).
pub fn squeeze(m: &Matrix) -> Matrix {
    if !m.is_nd() {
        return m.clone();
    }
    let mut d: Vec<usize> = m.dims().into_iter().filter(|&x| x != 1).collect();
    while d.len() < 2 {
        // squeeze(ones(1,1,3)) is 3×1
        d.push(1);
    }
    m.clone().with_dims(&d)
}

/// `cat(dim, A, B, …)` along dimension `dim` (0-based). Empty 0×0 arrays are skipped.
pub fn cat(dim: usize, ms: &[Matrix]) -> Result<Matrix> {
    let ms: Vec<&Matrix> = ms.iter().filter(|m| !(m.rows == 0 && m.cols == 0 && !m.is_nd())).collect();
    let Some(first) = ms.first() else { return Ok(Matrix::empty()) };
    let n = ms.iter().map(|m| m.ndims()).max().unwrap_or(2).max(dim + 1);
    let base: Vec<usize> = (0..n).map(|i| first.dim(i)).collect();
    for m in &ms[1..] {
        for i in (0..n).filter(|&i| i != dim) {
            if m.dim(i) != base[i] {
                let a: Vec<usize> = (0..n).map(|j| first.dim(j)).collect();
                let b: Vec<usize> = (0..n).map(|j| m.dim(j)).collect();
                return Err(Error::msg(format!("cat: sizes differ outside dimension {} ({} and {})", dim + 1, shape_str(&a), shape_str(&b)))
                    .hint("all arrays must have the same size in every other dimension"));
            }
        }
    }
    let inner: usize = base[..dim].iter().product();
    let outer: usize = base[dim + 1..].iter().product();
    let mut data = Vec::with_capacity(ms.iter().map(|m| m.numel()).sum());
    for o in 0..outer {
        for m in &ms {
            let chunk = inner * m.dim(dim);
            data.extend_from_slice(&m.data[o * chunk..(o + 1) * chunk]);
        }
    }
    let mut dims = base;
    dims[dim] = ms.iter().map(|m| m.dim(dim)).sum();
    Ok(Matrix::nd(&dims, data))
}

// ---------------- builtins ----------------

fn order_arg(v: &crate::value::Value) -> Result<Vec<usize>> {
    let m = v.to_matrix()?;
    m.data
        .iter()
        .map(|&x| if x >= 1.0 && x.fract() == 0.0 { Ok(x as usize - 1) } else { Err(Error::msg("the order must list dimensions 1, 2, … each once").hint("e.g. permute(A, [2 1 3])")) })
        .collect()
}

pub(crate) fn register(it: &mut crate::Interpreter) {
    use crate::value::Value;
    fn arg(a: &[Value], i: usize) -> Result<&Value> {
        a.get(i).ok_or_else(|| Error::msg(format!("missing argument {}", i + 1)))
    }
    it.register("permute", "permute(A, order) — rearrange dimensions: dimension order(k) of A becomes dimension k, e.g. permute(A, [2 1 3])", |_, a, _| {
        Ok(vec![Value::Num(permute(&arg(&a, 0)?.to_matrix()?, &order_arg(arg(&a, 1)?)?)?)])
    });
    it.register("ipermute", "ipermute(B, order) — undo permute: ipermute(permute(A, order), order) is A", |_, a, _| {
        let order = order_arg(arg(&a, 1)?)?;
        let m = arg(&a, 0)?.to_matrix()?;
        // check the order the same way permute does
        permute(&Matrix::nd(&vec![1; order.len()], vec![0.0]), &order)?;
        Ok(vec![Value::Num(permute(&m, &inverse_order(&order))?)])
    });
    it.register("squeeze", "squeeze(A) — remove dimensions of size 1 (a 1×1×3 array becomes 3×1); matrices are unchanged", |_, a, _| {
        let v = arg(&a, 0)?;
        let m = v.to_matrix()?;
        Ok(vec![if matches!(v, Value::Bool(_)) { Value::Bool(squeeze(&m)) } else { Value::Num(squeeze(&m)) }])
    });
    it.register("cat", "cat(dim, A, B, …) — join arrays along dimension dim: cat(1, …) stacks rows, cat(2, …) columns, cat(3, …) pages", |_, a, _| {
        let d = arg(&a, 0)?.as_scalar()?;
        if d < 1.0 || d.fract() != 0.0 {
            return Err(Error::msg("the dimension must be a positive whole number").hint("e.g. cat(3, A, B)"));
        }
        if d > MAX_DIMS as f64 {
            return Err(Error::msg(format!("arrays have at most {MAX_DIMS} dimensions, so cat joins along dimensions 1 to {MAX_DIMS}")));
        }
        let ms: Vec<Matrix> = a[1..].iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
        let out = cat(d as usize - 1, &skip_empties(ms))?;
        let all_bool = a.len() > 1 && a[1..].iter().all(|v| matches!(v, Value::Bool(_)));
        Ok(vec![if all_bool { Value::Bool(out) } else { Value::Num(out) }])
    });
    it.register("vertcat", "vertcat(a, b, ...) — same as [a; b; ...]; stacks tables with the same columns", |_, a, _| {
        if let Some(r) = crate::data::combine::concat(&a.iter().map(|v| vec![v.clone()]).collect::<Vec<_>>()) {
            return r.map(|v| vec![v]);
        }
        let ms: Vec<Matrix> = a.iter().map(|v| v.to_matrix()).collect::<Result<_>>()?;
        Ok(vec![Value::Num(crate::interp::vcat(&skip_empties(ms))?)])
    });
}

/// The arrays to join, without the 0×0 ones: `[]` joins anything, as in `[a, [], b]`.
pub(crate) fn skip_empties(ms: Vec<Matrix>) -> Vec<Matrix> {
    if ms.iter().all(|m| m.rows == 0 && m.cols == 0) {
        return ms;
    }
    ms.into_iter().filter(|m| !(m.rows == 0 && m.cols == 0 && !m.is_nd())).collect()
}

// ---------------- display ----------------

/// The pages of an N-D array, `name(:,:,k) = …` each, as Octave shows them. `cell`
/// formats one number; all pages share one column width.
pub fn display_pages(m: &Matrix, name: &str, cell: impl Fn(f64) -> String) -> String {
    let cells: Vec<String> = m.data.iter().map(|&x| cell(x)).collect();
    display_page_cells(&m.dims(), &cells, name)
}

/// Page display of an N-D array whose elements are already text (complex values too),
/// in column-major order.
pub fn display_page_cells(dims: &[usize], cells: &[String], name: &str) -> String {
    use std::fmt::Write;
    let width = cells.iter().map(|s| s.chars().count()).max().unwrap_or(1);
    let dims = dims.to_vec();
    let (r, c) = (dims[0], dims[1]);
    let page = r * c;
    let npages: usize = dims[2..].iter().product();
    if page == 0 || npages == 0 {
        return format!("{name} = []({})\n", shape_str(&dims));
    }
    let mut out = format!("{name} =\n\n");
    let mut sub = vec![0usize; dims.len() - 2];
    for p in 0..npages {
        let label: Vec<String> = sub.iter().map(|s| (s + 1).to_string()).collect();
        let _ = writeln!(out, "ans(:,:,{}) =\n", label.join(","));
        for i in 0..r {
            for j in 0..c {
                let _ = write!(out, "   {:>width$}", cells[p * page + j * r + i]);
            }
            out.push('\n');
        }
        out.push('\n');
        for (s, &d) in sub.iter_mut().zip(&dims[2..]) {
            *s += 1;
            if *s < d {
                break;
            }
            *s = 0;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permute_round_trip() {
        let m = Matrix::nd(&[2, 3, 4], (0..24).map(f64::from).collect());
        let p = permute(&m, &[2, 0, 1]).unwrap();
        assert_eq!(p.dims(), vec![4, 2, 3]);
        let back = permute(&p, &inverse_order(&[2, 0, 1])).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn reduce_third_dim() {
        let m = Matrix::nd(&[2, 2, 2], (1..=8).map(f64::from).collect());
        let s = reduce_along(&m, 2, |v| v.iter().sum());
        assert_eq!(s.dims(), vec![2, 2]);
        assert_eq!(s.data, vec![6.0, 8.0, 10.0, 12.0]);
    }
}
