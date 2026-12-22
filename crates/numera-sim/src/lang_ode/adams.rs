//! `ode113`: a variable-step, variable-order Adams–Bashforth–Moulton PECE method of orders
//! 1 to 12, like MATLAB's (Shampine and Gordon's design, written here in Lagrange form).
//!
//! Each step from t_n predicts with the Adams–Bashforth formula of order k through the last k
//! derivatives, evaluates f at the prediction, corrects with the Adams–Moulton formula of
//! order k through that new derivative and the last k − 1, and evaluates f again at the
//! corrected value (PECE: two evaluations a step). The local error of the corrector follows
//! from the difference of the two (Milne's device); the same difference at orders k − 1 and
//! k + 1 picks the order of the next step. The polynomials are integrated exactly on the
//! actual, unequal step sizes, so the history needs no restarting when the step changes;
//! step changes are limited to a factor of two at a time, as in variable-step Adams codes.

use crate::ode::{err_norm, Rhs};

/// Highest order used (MATLAB's ode113 goes to 13; 12 keeps the history well-conditioned).
pub const MAX_ORDER: usize = 12;

/// The past steps: times and derivatives, oldest first.
#[derive(Default)]
pub struct History {
    pub t: Vec<f64>,
    pub f: Vec<Vec<f64>>,
    pub order: usize,
    /// Rejected steps in a row.
    pub fails: usize,
}

/// One accepted or rejected attempt.
pub struct AdamsStep {
    pub y1: Vec<f64>,
    pub f1: Vec<f64>,
    pub err: f64,
    /// Order and step factor proposed for the next step.
    pub next_order: usize,
    pub factor: f64,
    /// The corrector's nodes (in units of the step, 0 at t_n) and derivatives, for dense output.
    pub nodes: Vec<f64>,
    pub fs: Vec<Vec<f64>>,
}

/// Weights w_i = ∫_0^s L_i(σ) dσ of the Lagrange basis on the nodes, for each upper limit in `s`.
fn weights(nodes: &[f64], s: f64) -> Vec<f64> {
    let m = nodes.len();
    (0..m)
        .map(|i| {
            // coefficients of prod_{j≠i} (σ − s_j), lowest power first
            let mut c = vec![1.0];
            let mut den = 1.0;
            for (j, &sj) in nodes.iter().enumerate() {
                if j == i {
                    continue;
                }
                let mut nc = vec![0.0; c.len() + 1];
                for (p, &cp) in c.iter().enumerate() {
                    nc[p + 1] += cp;
                    nc[p] -= sj * cp;
                }
                c = nc;
                den *= nodes[i] - sj;
            }
            let mut sp = s;
            let mut v = 0.0;
            for (p, &cp) in c.iter().enumerate() {
                v += cp * sp / (p + 1) as f64;
                sp *= s;
            }
            v / den
        })
        .collect()
}

/// y0 + h Σ w_i f_i.
fn combine(y0: &[f64], h: f64, w: &[f64], fs: &[&[f64]]) -> Vec<f64> {
    (0..y0.len()).map(|r| y0[r] + h * w.iter().zip(fs).map(|(w, f)| w * f[r]).sum::<f64>()).collect()
}

/// Milne's factor |C_AM| / |C_AB − C_AM| for formulas of order k (constant steps).
fn milne(k: usize) -> f64 {
    // error constants of Adams–Bashforth and Adams–Moulton of orders 1..13
    const AB: [f64; 13] = [
        1.0 / 2.0,
        5.0 / 12.0,
        3.0 / 8.0,
        251.0 / 720.0,
        95.0 / 288.0,
        19087.0 / 60480.0,
        5257.0 / 17280.0,
        1070017.0 / 3628800.0,
        25713.0 / 89600.0,
        26842253.0 / 95800320.0,
        4777223.0 / 17418240.0,
        703604254357.0 / 2615348736000.0,
        106364763817.0 / 402361344000.0,
    ];
    const AM: [f64; 13] = [
        1.0 / 2.0,
        1.0 / 12.0,
        1.0 / 24.0,
        19.0 / 720.0,
        3.0 / 160.0,
        863.0 / 60480.0,
        275.0 / 24192.0,
        33953.0 / 3628800.0,
        8183.0 / 1036800.0,
        3250433.0 / 479001600.0,
        4671.0 / 788480.0,
        13695779093.0 / 2615348736000.0,
        2224234463.0 / 475517952000.0,
    ];
    AM[k - 1] / (AB[k - 1] + AM[k - 1])
}

/// One PECE step of the current order from (t, y), the last entry of `hist` being (t, f(t, y)).
pub fn step(f: &mut dyn Rhs, hist: &History, t: f64, y: &[f64], h: f64, rtol: f64, atol: f64) -> AdamsStep {
    let n = y.len();
    let avail = hist.t.len();
    let k = hist.order.clamp(1, avail.min(MAX_ORDER));
    // nodes of the last j points, oldest first, in units of h relative to t
    let past = |j: usize| -> (Vec<f64>, Vec<&[f64]>) {
        let lo = avail - j;
        ((lo..avail).map(|i| (hist.t[i] - t) / h).collect(), (lo..avail).map(|i| hist.f[i].as_slice()).collect())
    };
    // predictions at orders k − 1, k, k + 1 (as far as the history allows)
    let orders: Vec<usize> = [k.saturating_sub(1), k, k + 1].into_iter().filter(|&j| j >= 1 && j <= avail && j <= MAX_ORDER).collect();
    let preds: Vec<(usize, Vec<f64>)> = orders
        .iter()
        .map(|&j| {
            let (nodes, fs) = past(j);
            (j, combine(y, h, &weights(&nodes, 1.0), &fs))
        })
        .collect();
    let yp = &preds.iter().find(|(j, _)| *j == k).expect("order k").1;
    let mut fp = vec![0.0; n];
    f.f(t + h, yp, &mut fp);
    // correct at each order with f(t + h, y_p) and the last j − 1 derivatives
    let correct = |j: usize| -> (Vec<f64>, Vec<&[f64]>, Vec<f64>) {
        let (mut nodes, mut fs) = past(j - 1);
        nodes.push(1.0);
        fs.push(&fp);
        let yc = combine(y, h, &weights(&nodes, 1.0), &fs);
        (nodes, fs, yc)
    };
    let mut errs: Vec<(usize, f64)> = Vec::new();
    // the order-k corrector: its nodes, derivatives and value
    type Corrector = (Vec<f64>, Vec<Vec<f64>>, Vec<f64>);
    let mut chosen: Option<Corrector> = None;
    for (j, pred) in &preds {
        let (nodes, fs, yc) = correct(*j);
        let e: Vec<f64> = (0..n).map(|r| milne(*j) * (yc[r] - pred[r])).collect();
        errs.push((*j, err_norm(&e, y, &yc, rtol, atol)));
        if *j == k {
            chosen = Some((nodes, fs.iter().map(|v| v.to_vec()).collect(), yc));
        }
    }
    let (nodes, fs, y1) = chosen.expect("order k corrected");
    let err = errs.iter().find(|(j, _)| *j == k).expect("order k").1;
    let mut f1 = vec![0.0; n];
    if err <= 1.0 {
        f.f(t + h, &y1, &mut f1);
    }
    // the order whose error allows the largest next step
    let fac = |e: f64, j: usize| if e == 0.0 { 2.0 } else { (0.9 * e.powf(-1.0 / (j as f64 + 1.0))).clamp(0.1, 2.0) };
    let mut next_order = k;
    let mut factor = fac(err, k);
    if err <= 1.0 {
        let lower = errs.iter().find(|(j, _)| *j + 1 == k).map(|e| e.1);
        if avail <= k && k < MAX_ORDER && lower.is_none_or(|el| err < el) {
            // still building the history and the higher order pays: go up one order
            next_order = k + 1;
        } else {
            for &(j, e) in &errs {
                let fj = fac(e, j);
                if fj > factor * 1.05 || (j < k && fj >= factor) {
                    factor = fj;
                    next_order = j;
                }
            }
        }
        // a step may not grow by more than 2, and growth by less than 20 % is not worth it
        factor = if factor < 1.2 { factor.min(1.0) } else { factor.min(2.0) };
    } else {
        factor = factor.min(0.9);
        if hist.fails >= 1 {
            next_order = (k - 1).max(1);
        }
    }
    AdamsStep { y1, f1, err, next_order, factor, nodes, fs }
}

/// The corrector polynomial integrated to the fraction s of the step: y0 + h ∫_0^s P.
pub fn dense(y0: &[f64], h: f64, nodes: &[f64], fs: &[Vec<f64>], s: f64, out: &mut [f64]) {
    let w = weights(nodes, s);
    for (r, o) in out.iter_mut().enumerate() {
        *o = y0[r] + h * w.iter().zip(fs).map(|(w, f)| w * f[r]).sum::<f64>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_are_the_adams_coefficients() {
        // equal steps: AB3 = (23, −16, 5)/12 in the order f_n, f_{n−1}, f_{n−2}
        let w = weights(&[-2.0, -1.0, 0.0], 1.0);
        for (a, b) in w.iter().zip([5.0 / 12.0, -16.0 / 12.0, 23.0 / 12.0]) {
            assert!((a - b).abs() < 1e-14);
        }
        // AM3 = (−1, 8, 5)/12 on f_{n−1}, f_n, f_{n+1}
        let w = weights(&[-1.0, 0.0, 1.0], 1.0);
        for (a, b) in w.iter().zip([-1.0 / 12.0, 8.0 / 12.0, 5.0 / 12.0]) {
            assert!((a - b).abs() < 1e-14);
        }
    }

    #[test]
    fn milne_factors() {
        assert!((milne(1) - 0.5).abs() < 1e-15);
        assert!((milne(2) - 1.0 / 6.0).abs() < 1e-15);
        assert!((milne(4) - 19.0 / 270.0).abs() < 1e-15);
    }
}
