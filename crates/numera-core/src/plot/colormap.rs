//! The viridis colormap: perceptually uniform, readable in grey scale and by
//! people with the common forms of colour blindness.

/// viridis sampled at 0, 0.1, …, 1 (from matplotlib's table); values in between
/// are interpolated linearly, which stays within a few levels of the full table.
const VIRIDIS: [(u8, u8, u8); 11] = [
    (0x44, 0x01, 0x54),
    (0x48, 0x24, 0x75),
    (0x41, 0x44, 0x87),
    (0x35, 0x5f, 0x8d),
    (0x2a, 0x78, 0x8e),
    (0x21, 0x91, 0x8c),
    (0x22, 0xa8, 0x84),
    (0x44, 0xbf, 0x70),
    (0x7a, 0xd1, 0x51),
    (0xbd, 0xdf, 0x26),
    (0xfd, 0xe7, 0x25),
];

/// RGB of viridis at `t` in [0, 1] (clamped; NaN gives the low end).
pub fn viridis_rgb(t: f64) -> (u8, u8, u8) {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    let p = t * 10.0;
    let i = (p.floor() as usize).min(9);
    let f = p - i as f64;
    let (a, b) = (VIRIDIS[i], VIRIDIS[i + 1]);
    let mix = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * f).round() as u8;
    (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// viridis at `t` in [0, 1] as `#rrggbb`.
pub fn viridis(t: f64) -> String {
    let (r, g, b) = viridis_rgb(t);
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// True when text on this colour should be white.
pub(crate) fn is_dark(t: f64) -> bool {
    let (r, g, b) = viridis_rgb(t);
    (0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64) < 140.0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ends_and_middle() {
        assert_eq!(viridis(0.0), "#440154");
        assert_eq!(viridis(1.0), "#fde725");
        assert_eq!(viridis(0.5), "#21918c");
        assert_eq!(viridis(f64::NAN), "#440154");
        assert!(is_dark(0.0) && !is_dark(1.0));
    }
}
