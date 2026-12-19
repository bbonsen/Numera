//! Linear algebra timings through the `Matrix` API (faer backend).
//!
//!     cargo run --release -p numera-core --example bench_linalg
//!     cargo run --release -p numera-core --example bench_linalg -- 100 500
//!
//! Sizes default to 100, 300 and 1000. Each operation is repeated until about
//! 0.3 s has passed (at least once) and the fastest run is reported. For matmul
//! and A\b the hand-written loops that faer replaced are timed too, as a baseline.
//! No dependencies beyond numera-core and std.

use numera_core::matrix::Matrix;
use std::hint::black_box;
use std::time::{Duration, Instant};

/// Deterministic xorshift values in [-1, 1).
fn random(rows: usize, cols: usize, seed: u64) -> Matrix {
    let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let data = (0..rows * cols)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 52) as f64 - 1.0
        })
        .collect();
    Matrix::new(rows, cols, data)
}

fn time<T>(mut f: impl FnMut() -> T) -> Duration {
    let start = Instant::now();
    let mut best = Duration::MAX;
    loop {
        let t = Instant::now();
        black_box(f());
        best = best.min(t.elapsed());
        if start.elapsed() > Duration::from_millis(300) {
            return best;
        }
    }
}

fn fmt(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s < 1e-3 {
        format!("{:.1} µs", s * 1e6)
    } else if s < 1.0 {
        format!("{:.2} ms", s * 1e3)
    } else {
        format!("{s:.2} s")
    }
}

// ---- baseline: the hand-written loops from before the faer switch ----

fn naive_matmul(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = Matrix::zeros(a.rows, b.cols);
    for j in 0..b.cols {
        for k in 0..a.cols {
            let bkj = b.get(k, j);
            if bkj == 0.0 {
                continue;
            }
            for i in 0..a.rows {
                out.data[j * a.rows + i] += a.get(i, k) * bkj;
            }
        }
    }
    out
}

fn naive_solve(a: &Matrix, b: &Matrix) -> Matrix {
    let n = a.rows;
    let mut lu = a.clone();
    let mut perm: Vec<usize> = (0..n).collect();
    for k in 0..n {
        let (p, maxv) = (k..n).map(|i| (i, lu.get(i, k).abs())).fold((k, -1.0), |acc, x| if x.1 > acc.1 { x } else { acc });
        if maxv == 0.0 {
            continue;
        }
        if p != k {
            for c in 0..n {
                let t = lu.get(k, c);
                lu.set(k, c, lu.get(p, c));
                lu.set(p, c, t);
            }
            perm.swap(k, p);
        }
        let pivot = lu.get(k, k);
        for i in k + 1..n {
            let f = lu.get(i, k) / pivot;
            lu.set(i, k, f);
            for c in k + 1..n {
                lu.set(i, c, lu.get(i, c) - f * lu.get(k, c));
            }
        }
    }
    let mut x = Matrix::zeros(n, b.cols);
    for col in 0..b.cols {
        let mut y: Vec<f64> = perm.iter().map(|&p| b.get(p, col)).collect();
        for i in 0..n {
            for k in 0..i {
                y[i] -= lu.get(i, k) * y[k];
            }
        }
        for i in (0..n).rev() {
            for k in i + 1..n {
                y[i] -= lu.get(i, k) * y[k];
            }
            y[i] /= lu.get(i, i);
        }
        for (i, v) in y.into_iter().enumerate() {
            x.set(i, col, v);
        }
    }
    x
}

fn residual(a: &Matrix, x: &Matrix, b: &Matrix) -> f64 {
    let r = a.matmul(x).unwrap();
    r.data.iter().zip(&b.data).map(|(p, q)| (p - q).abs()).fold(0.0, f64::max)
}

fn main() {
    let sizes: Vec<usize> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let sizes = if sizes.is_empty() { vec![100, 300, 1000] } else { sizes };

    println!("| n | operation | faer | naive (before) | speed-up |");
    println!("|---:|---|---:|---:|---:|");
    for &n in &sizes {
        let a = random(n, n, 1);
        let b = random(n, n, 2);
        let rhs = random(n, 1, 3);
        let sym = a.zip(&a.transpose(), "+", |x, y| x + y).unwrap();

        let row = |op: &str, fast: Duration, slow: Option<Duration>| match slow {
            Some(s) => println!("| {n} | {op} | {} | {} | {:.1}× |", fmt(fast), fmt(s), s.as_secs_f64() / fast.as_secs_f64()),
            None => println!("| {n} | {op} | {} | | |", fmt(fast)),
        };

        let fast = time(|| a.matmul(&b).unwrap());
        let slow = time(|| naive_matmul(&a, &b));
        row("A*B", fast, Some(slow));

        let fast = time(|| a.solve(&rhs).unwrap());
        let slow = time(|| naive_solve(&a, &rhs));
        row("A\\b", fast, Some(slow));
        let (rf, rn) = (residual(&a, &a.solve(&rhs).unwrap(), &rhs), residual(&a, &naive_solve(&a, &rhs), &rhs));
        assert!(rf < 1e-8 && rn < 1e-8, "residuals {rf:e} {rn:e}");

        row("inv(A)", time(|| a.inv().unwrap()), None);
        row("det(A)", time(|| a.det().unwrap()), None);
        row("eig(A), symmetric", time(|| sym.eig_symmetric().unwrap()), None);
        row("eig(A), general", time(|| a.eigenvalues().unwrap()), None);
        row("svd(A), values", time(|| a.singular_values().unwrap()), None);
        row("[U,S,V] = svd(A)", time(|| a.svd().unwrap()), None);
    }
}
