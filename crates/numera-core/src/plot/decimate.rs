//! Fewer points for very long series, with the same picture.
//!
//! A line with more points than about four per pixel column is reduced to the first,
//! lowest, highest and last point of every pixel column it crosses (min–max
//! decimation), after dropping the points outside the visible x range. The drawn shape is
//! the same to within a pixel, so a 10⁶-point signal makes an SVG of a few thousand
//! points and stays quick to zoom and pan (each view is decimated again). Lines whose x
//! is not sorted (a Nyquist curve) and scatter plots drop points that land on the same
//! pixel as the point drawn before them.

/// Above this many points a series is decimated.
pub(crate) const LIMIT: usize = 4000;

/// Pixel points of a line, decimated for a plot area spanning `[left, right]` in x.
pub(crate) fn line(pts: Vec<(f64, f64)>, left: f64, right: f64) -> Vec<(f64, f64)> {
    if pts.len() <= LIMIT {
        return pts;
    }
    if pts.windows(2).all(|w| w[0].0 <= w[1].0) {
        min_max(&pts, left, right)
    } else {
        same_pixel(pts)
    }
}

/// Markers (scatter, line markers): at most one per 2×2 pixels (they are 6 px wide), and
/// none far outside the area.
pub(crate) fn markers(pts: Vec<(f64, f64)>, area: (f64, f64, f64, f64)) -> Vec<(f64, f64)> {
    if pts.len() <= LIMIT {
        return pts;
    }
    let (l, t, r, b) = area;
    let mut seen = std::collections::HashSet::new();
    pts.into_iter()
        .filter(|&(x, y)| x >= l - 5.0 && x <= r + 5.0 && y >= t - 5.0 && y <= b + 5.0)
        .filter(|&(x, y)| seen.insert(((x / 2.0).round() as i64, (y / 2.0).round() as i64)))
        .collect()
}

/// Sorted x: keep the points in view (plus one on each side), then first/min/max/last per
/// pixel column, in their original order.
fn min_max(pts: &[(f64, f64)], left: f64, right: f64) -> Vec<(f64, f64)> {
    let start = pts.partition_point(|p| p.0 < left).saturating_sub(1);
    let end = (pts.partition_point(|p| p.0 <= right) + 1).min(pts.len());
    let pts = &pts[start..end];
    let mut out = Vec::with_capacity(4 * ((right - left).max(1.0) as usize + 2));
    let mut k = 0;
    while k < pts.len() {
        let col = pts[k].0.floor();
        let mut j = k;
        let (mut lo, mut hi) = (k, k);
        while j < pts.len() && pts[j].0.floor() == col {
            if pts[j].1 < pts[lo].1 {
                lo = j;
            }
            if pts[j].1 > pts[hi].1 {
                hi = j;
            }
            j += 1;
        }
        let mut keep = [k, lo, hi, j - 1];
        keep.sort_unstable();
        let mut last = usize::MAX;
        for i in keep {
            if i != last {
                out.push(pts[i]);
                last = i;
            }
        }
        k = j;
    }
    out
}

/// Unsorted x: skip points on the same half pixel as the previous point kept.
fn same_pixel(pts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    let cell = |p: (f64, f64)| ((p.0 * 2.0).round() as i64, (p.1 * 2.0).round() as i64);
    let n = pts.len();
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (i, p) in pts.into_iter().enumerate() {
        if i + 1 == n || out.last().is_none_or(|&q| cell(q) != cell(p)) {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn min_max_keeps_the_envelope() {
        // 100 000 points over 100 pixel columns
        let pts: Vec<(f64, f64)> = (0..100_000).map(|i| (i as f64 / 1000.0, ((i * 7919) % 1000) as f64)).collect();
        let d = line(pts.clone(), 0.0, 100.0);
        assert!(d.len() <= 400, "{}", d.len());
        for c in 0..100 {
            let col: Vec<f64> = pts.iter().filter(|p| p.0.floor() == c as f64).map(|p| p.1).collect();
            let dcol: Vec<f64> = d.iter().filter(|p| p.0.floor() == c as f64).map(|p| p.1).collect();
            let mm = |v: &[f64]| v.iter().fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
            assert_eq!(mm(&col), mm(&dcol));
        }
        assert_eq!(d[0], pts[0]);
        assert_eq!(*d.last().unwrap(), pts[pts.len() - 1]);
    }

    #[test]
    fn out_of_view_points_are_dropped() {
        let pts: Vec<(f64, f64)> = (0..50_000).map(|i| (i as f64 / 100.0, 1.0)).collect();
        let d = line(pts, 100.0, 110.0);
        assert!(d.iter().all(|p| p.0 >= 99.0 && p.0 <= 111.0));
        assert!(d.len() < 60);
    }

    #[test]
    fn unsorted_and_markers() {
        let circle: Vec<(f64, f64)> = (0..20_000).map(|i| (i as f64 * 0.001).sin_cos()).map(|(s, c)| (50.0 + 40.0 * c, 50.0 + 40.0 * s)).collect();
        let d = line(circle, 0.0, 100.0);
        assert!(d.len() < 2500, "{}", d.len());
        let cloud: Vec<(f64, f64)> = (0..10_000).map(|i| ((i % 100) as f64 * 0.1, (i / 100) as f64 * 0.1)).collect();
        assert_eq!(markers(cloud, (0.0, 0.0, 100.0, 100.0)).len(), 36);
    }
}
