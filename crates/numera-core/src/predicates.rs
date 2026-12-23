//! Exact geometric predicates in 3-D: the sign of the orientation and in-sphere
//! determinants, right for every input (Shewchuk's approach: a floating-point evaluation
//! with a forward error bound, and when the bound cannot vouch for the sign, the
//! determinant computed exactly in expansion arithmetic). Delaunay codes need these on
//! degenerate inputs — many coplanar points on the planar facets of an STL surface, grids
//! of cospherical points — where plain floating point gives inconsistent answers and the
//! triangulation folds over itself.
//!
//! Conventions: `orient(a, b, c, d)` is det(b − a, c − a, d − a), six times the signed volume
//! (positive for a positively oriented tetrahedron); `insphere(a, b, c, d, e)` is positive
//! when e lies inside the sphere through a, b, c, d and that tetrahedron is positive.
//! Only the sign of either result is exact; its magnitude is approximate.

type P3 = [f64; 3];

const EPS: f64 = f64::EPSILON / 2.0; // 2⁻⁵³
const ORIENT_BOUND: f64 = (7.0 + 56.0 * EPS) * EPS;
const INSPHERE_BOUND: f64 = (16.0 + 224.0 * EPS) * EPS;

/// det(b − a, c − a, d − a), with the right sign.
pub fn orient(a: P3, b: P3, c: P3, d: P3) -> f64 {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let w = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
    let m0 = v[1] * w[2] - v[2] * w[1];
    let m1 = v[2] * w[0] - v[0] * w[2];
    let m2 = v[0] * w[1] - v[1] * w[0];
    let det = u[0] * m0 + u[1] * m1 + u[2] * m2;
    let perm = u[0].abs() * ((v[1] * w[2]).abs() + (v[2] * w[1]).abs()) + u[1].abs() * ((v[2] * w[0]).abs() + (v[0] * w[2]).abs()) + u[2].abs() * ((v[0] * w[1]).abs() + (v[1] * w[0]).abs());
    // the differences themselves are rounded: the bound covers that too (one more ε per
    // factor, inside the 7ε of Shewchuk's first stage)
    if det.abs() > ORIENT_BOUND * perm || !det.is_finite() {
        return det;
    }
    orient_exact(a, b, c, d)
}

/// Positive when e is inside the sphere through a, b, c, d (for a positive tetrahedron).
pub fn insphere(a: P3, b: P3, c: P3, d: P3, e: P3) -> f64 {
    let r = [a, b, c, d].map(|p| [p[0] - e[0], p[1] - e[1], p[2] - e[2]]);
    let l = r.map(|q| q[0] * q[0] + q[1] * q[1] + q[2] * q[2]);
    // det [r_i, l_i] expanded along the lift column
    let m3 = |i: usize, j: usize, k: usize| -> (f64, f64) {
        let (p, q, s) = (r[i], r[j], r[k]);
        let v = p[0] * (q[1] * s[2] - q[2] * s[1]) - p[1] * (q[0] * s[2] - q[2] * s[0]) + p[2] * (q[0] * s[1] - q[1] * s[0]);
        let pm = p[0].abs() * ((q[1] * s[2]).abs() + (q[2] * s[1]).abs()) + p[1].abs() * ((q[0] * s[2]).abs() + (q[2] * s[0]).abs()) + p[2].abs() * ((q[0] * s[1]).abs() + (q[1] * s[0]).abs());
        (v, pm)
    };
    let (d0, p0) = m3(1, 2, 3);
    let (d1, p1) = m3(0, 2, 3);
    let (d2, p2) = m3(0, 1, 3);
    let (d3, p3) = m3(0, 1, 2);
    // det of rows (r_i, l_i) = −l0·d0 + l1·d1 − l2·d2 + l3·d3; inside a positive
    // tetrahedron's sphere that is negative, so the result is its negation
    let det = l[0] * d0 - l[1] * d1 + l[2] * d2 - l[3] * d3;
    let perm = l[0] * p0 + l[1] * p1 + l[2] * p2 + l[3] * p3;
    if det.abs() > INSPHERE_BOUND * perm || !det.is_finite() {
        return det;
    }
    insphere_exact(a, b, c, d, e)
}

// ------------------------------------------------------------------ expansion arithmetic

/// a + b = s + e exactly.
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bv = s - a;
    let av = s - bv;
    (s, (a - av) + (b - bv))
}

/// a·b = p + e exactly.
fn two_prod(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    (p, a.mul_add(b, -p))
}

/// An expansion: a sum of nonoverlapping components in increasing magnitude.
type Exp = Vec<f64>;

/// a − b exactly.
fn diff(a: f64, b: f64) -> Exp {
    let (s, e) = two_sum(a, -b);
    let mut out = Vec::with_capacity(2);
    if e != 0.0 {
        out.push(e);
    }
    if s != 0.0 {
        out.push(s);
    }
    out
}

/// e + b (Shewchuk's GROW-EXPANSION, zeros dropped).
fn grow(e: &[f64], b: f64) -> Exp {
    let mut q = b;
    let mut out = Vec::with_capacity(e.len() + 1);
    for &x in e {
        let (s, h) = two_sum(q, x);
        if h != 0.0 {
            out.push(h);
        }
        q = s;
    }
    if q != 0.0 || out.is_empty() {
        out.push(q);
    }
    out.retain(|&x| x != 0.0);
    out
}

fn add(e: &[f64], f: &[f64]) -> Exp {
    let mut out = e.to_vec();
    for &x in f {
        out = grow(&out, x);
    }
    out
}

fn neg(e: &[f64]) -> Exp {
    e.iter().map(|x| -x).collect()
}

/// e·b (Shewchuk's SCALE-EXPANSION, zeros dropped).
fn scale(e: &[f64], b: f64) -> Exp {
    if e.is_empty() || b == 0.0 {
        return vec![];
    }
    let mut out = Vec::with_capacity(2 * e.len());
    let (mut q, h) = two_prod(e[0], b);
    if h != 0.0 {
        out.push(h);
    }
    for &x in &e[1..] {
        let (t1, t0) = two_prod(x, b);
        let (s, h) = two_sum(q, t0);
        if h != 0.0 {
            out.push(h);
        }
        let (s2, h2) = two_sum(t1, s);
        if h2 != 0.0 {
            out.push(h2);
        }
        q = s2;
    }
    if q != 0.0 {
        out.push(q);
    }
    out
}

fn mul(e: &[f64], f: &[f64]) -> Exp {
    let mut out = vec![];
    for &x in f {
        out = add(&out, &scale(e, x));
    }
    out
}

/// The sign of an expansion, as ±(its approximate value) or 0.
fn value(e: &[f64]) -> f64 {
    // the largest component carries the sign; the sum gives a magnitude
    match e.iter().rev().find(|&&x| x != 0.0) {
        None => 0.0,
        Some(&top) => {
            let s: f64 = e.iter().sum();
            if s != 0.0 && s.signum() == top.signum() { s } else { top }
        }
    }
}

/// The exact 3×3 determinant of expansion entries (rows).
fn det3(m: &[[Exp; 3]; 3]) -> Exp {
    let minor = |j: usize, k: usize| add(&mul(&m[1][j], &m[2][k]), &neg(&mul(&m[1][k], &m[2][j])));
    let t0 = mul(&m[0][0], &minor(1, 2));
    let t1 = mul(&m[0][1], &minor(0, 2));
    let t2 = mul(&m[0][2], &minor(0, 1));
    add(&add(&t0, &neg(&t1)), &t2)
}

fn orient_exact(a: P3, b: P3, c: P3, d: P3) -> f64 {
    let row = |p: P3| [diff(p[0], a[0]), diff(p[1], a[1]), diff(p[2], a[2])];
    value(&det3(&[row(b), row(c), row(d)]))
}

fn insphere_exact(a: P3, b: P3, c: P3, d: P3, e: P3) -> f64 {
    let r: Vec<[Exp; 3]> = [a, b, c, d].iter().map(|p| [diff(p[0], e[0]), diff(p[1], e[1]), diff(p[2], e[2])]).collect();
    let l: Vec<Exp> = r.iter().map(|q| add(&add(&mul(&q[0], &q[0]), &mul(&q[1], &q[1])), &mul(&q[2], &q[2]))).collect();
    let m3 = |i: usize, j: usize, k: usize| det3(&[r[i].clone(), r[j].clone(), r[k].clone()]);
    let t0 = mul(&l[0], &m3(1, 2, 3));
    let t1 = mul(&l[1], &m3(0, 2, 3));
    let t2 = mul(&l[2], &m3(0, 1, 3));
    let t3 = mul(&l[3], &m3(0, 1, 2));
    let det = add(&add(&t0, &neg(&t1)), &add(&t2, &neg(&t3)));
    value(&det)
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! { static NAIVE_WRONG: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        *seed >> 33
    }

    /// Exact references on integer coordinates (scaled by 2⁻²⁰, so exact as floats).
    fn orient_i(a: [i64; 3], b: [i64; 3], c: [i64; 3], d: [i64; 3]) -> i128 {
        let s = |p: [i64; 3]| [(p[0] - a[0]) as i128, (p[1] - a[1]) as i128, (p[2] - a[2]) as i128];
        let (u, v, w) = (s(b), s(c), s(d));
        u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0]) + u[2] * (v[0] * w[1] - v[1] * w[0])
    }
    fn insphere_i(a: [i64; 3], b: [i64; 3], c: [i64; 3], d: [i64; 3], e: [i64; 3]) -> i128 {
        let r: Vec<[i128; 4]> = [a, b, c, d]
            .iter()
            .map(|p| {
                let q = [(p[0] - e[0]) as i128, (p[1] - e[1]) as i128, (p[2] - e[2]) as i128];
                [q[0], q[1], q[2], q[0] * q[0] + q[1] * q[1] + q[2] * q[2]]
            })
            .collect();
        let m3 = |i: usize, j: usize, k: usize| -> i128 {
            let (p, q, s) = (r[i], r[j], r[k]);
            p[0] * (q[1] * s[2] - q[2] * s[1]) - p[1] * (q[0] * s[2] - q[2] * s[0]) + p[2] * (q[0] * s[1] - q[1] * s[0])
        };
        -(-r[0][3] * m3(1, 2, 3) + r[1][3] * m3(0, 2, 3) - r[2][3] * m3(0, 1, 3) + r[3][3] * m3(0, 1, 2))
    }
    fn f(p: [i64; 3]) -> P3 {
        p.map(|x| x as f64 / (1u64 << 20) as f64)
    }

    #[test]
    fn signs_match_exact_integer_arithmetic_on_near_degenerate_points() {
        let mut seed = 11;
        let mut checked = (0, 0);
        for trial in 0..20000 {
            let mut r = || (lcg(&mut seed) % (1 << 20)) as i64;
            // points on the plane x + 2y − 3z = k, then one nudged by −1, 0 or +1
            let on_plane = |x: i64, y: i64, k: i64| -> [i64; 3] { [3 * x + k, 3 * y + k, x + 2 * y + (4 * k) / 3] };
            let k = 3 * (trial % 5) as i64;
            let a = on_plane(r() / 4, r() / 4, k);
            let b = on_plane(r() / 4, r() / 4, k);
            let c = on_plane(r() / 4, r() / 4, k);
            let mut d = on_plane(r() / 4, r() / 4, k);
            d[(trial % 3) as usize] += (trial % 3) as i64 - 1;
            let want = orient_i(a, b, c, d).signum();
            let got = orient(f(a), f(b), f(c), f(d));
            {
                let (a, b, c, d) = (f(a), f(b), f(c), f(d));
                let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let w = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
                let naive = u[0] * (v[1] * w[2] - v[2] * w[1]) + u[1] * (v[2] * w[0] - v[0] * w[2]) + u[2] * (v[0] * w[1] - v[1] * w[0]);
                if naive.partial_cmp(&0.0).map(|o| o as i128) != Some(want) { NAIVE_WRONG.with(|n| n.set(n.get() + 1)); }
            }
            assert_eq!(got.partial_cmp(&0.0).map(|o| o as i128), Some(want), "orient {a:?} {b:?} {c:?} {d:?}");
            checked.0 += 1;
            // cospherical: lattice points of a sphere (and nudged)
            let sph: [[i64; 3]; 8] = [[5, 0, 0], [0, 5, 0], [0, 0, 5], [3, 4, 0], [0, 3, -4], [-4, 0, 3], [-5, 0, 0], [0, -3, 4]];
            let s = 1 + (r() % 1000);
            let o = [r() / 8, r() / 8, r() / 8];
            let pick = |i: usize| -> [i64; 3] { [o[0] + s * sph[i][0], o[1] + s * sph[i][1], o[2] + s * sph[i][2]] };
            let idx: Vec<usize> = (0..5).map(|k| ((trial as usize) * 7 + k * 3) % 8).collect();
            let mut uniq = idx.clone();
            uniq.sort_unstable();
            uniq.dedup();
            if uniq.len() < 5 {
                continue;
            }
            let (a, b, c, d) = (pick(idx[0]), pick(idx[1]), pick(idx[2]), pick(idx[3]));
            if orient_i(a, b, c, d) == 0 {
                continue;
            }
            let (a, b) = if orient_i(a, b, c, d) > 0 { (a, b) } else { (b, a) };
            let mut e = pick(idx[4]);
            e[(trial % 3) as usize] += (trial % 3) as i64 - 1;
            let want = insphere_i(a, b, c, d, e).signum();
            let got = insphere(f(a), f(b), f(c), f(d), f(e));
            assert_eq!(got.partial_cmp(&0.0).map(|o| o as i128), Some(want), "insphere {a:?} {b:?} {c:?} {d:?} {e:?}");
            checked.1 += 1;
        }
        assert!(checked.0 > 10000 && checked.1 > 1000, "{checked:?}");
        // the inputs do defeat plain floating point
        assert!(NAIVE_WRONG.with(|n| n.get()) > 100);
    }

    #[test]
    fn conventions() {
        let (a, b, c, d) = ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        assert_eq!(orient(a, b, c, d), 1.0);
        assert!(orient(a, c, b, d) < 0.0);
        assert!(insphere(a, b, c, d, [0.25, 0.25, 0.25]) > 0.0);
        assert!(insphere(a, b, c, d, [2.0, 2.0, 2.0]) < 0.0);
        assert_eq!(insphere(a, b, c, d, [1.0, 1.0, 0.0]), 0.0);
        assert_eq!(orient(a, b, c, [0.3, 0.7, 0.0]), 0.0);
        // the exact path agrees with the filtered one where the filter is sure
        let p = [[0.1, 0.7, 0.3], [0.9, 0.2, 0.4], [0.3, 0.3, 0.8], [0.6, 0.6, 0.1], [0.5, 0.4, 0.45]];
        assert_eq!(orient(p[0], p[1], p[2], p[3]).signum(), orient_exact(p[0], p[1], p[2], p[3]).signum());
        assert_eq!(insphere(p[0], p[1], p[2], p[3], p[4]).signum(), insphere_exact(p[0], p[1], p[2], p[3], p[4]).signum());
        assert_eq!(value(&[]), 0.0);
    }
}
