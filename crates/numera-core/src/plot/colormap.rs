//! Colormaps for fields, surfaces and colorbars.
//!
//! viridis is the default: perceptually uniform, readable in grey scale and by people with
//! the common forms of colour blindness. plasma, inferno, magma and cividis are its
//! siblings from matplotlib; `RdBu` and `BrBG` are ColorBrewer's diverging maps (low values
//! blue/brown, high red/green, white in the middle) for signed data; gray, hot, cool and
//! jet are the classic formula maps. A name ending in `_r` reverses a map.

/// A sequential or diverging map from [0, 1] to colours.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Colormap {
    pub kind: MapKind,
    pub reversed: bool,
    /// The colours of `colormap(M)`, an N×3 matrix: value t takes colour floor(t·N), as
    /// MATLAB does (no blending). Overrides `kind`.
    pub custom: Option<std::sync::Arc<Vec<Rgb>>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapKind {
    #[default]
    Viridis,
    Plasma,
    Inferno,
    Magma,
    Cividis,
    RdBu,
    BrBG,
    Gray,
    Hot,
    Cool,
    Jet,
}

pub type Rgb = (u8, u8, u8);

/// Tables sampled at 0, 0.1, …, 1 (matplotlib and ColorBrewer); values in between are
/// interpolated linearly, which stays within a few levels of the full tables.
const VIRIDIS: [Rgb; 11] = [
    (0x44, 0x01, 0x54), (0x48, 0x24, 0x75), (0x41, 0x44, 0x87), (0x35, 0x5f, 0x8d), (0x2a, 0x78, 0x8e), (0x21, 0x91, 0x8c),
    (0x22, 0xa8, 0x84), (0x44, 0xbf, 0x70), (0x7a, 0xd1, 0x51), (0xbd, 0xdf, 0x26), (0xfd, 0xe7, 0x25),
];
const PLASMA: [Rgb; 11] = [
    (0x0d, 0x08, 0x87), (0x41, 0x04, 0x9d), (0x6a, 0x00, 0xa8), (0x8f, 0x0d, 0xa4), (0xb1, 0x2a, 0x90), (0xcc, 0x47, 0x78),
    (0xe1, 0x64, 0x62), (0xf2, 0x84, 0x4b), (0xfc, 0xa6, 0x36), (0xfc, 0xce, 0x25), (0xf0, 0xf9, 0x21),
];
const INFERNO: [Rgb; 11] = [
    (0x00, 0x00, 0x04), (0x16, 0x0b, 0x39), (0x42, 0x0a, 0x68), (0x6a, 0x17, 0x6e), (0x93, 0x26, 0x67), (0xbc, 0x37, 0x54),
    (0xdd, 0x51, 0x3a), (0xf3, 0x78, 0x19), (0xfc, 0xa5, 0x0a), (0xf6, 0xd7, 0x46), (0xfc, 0xff, 0xa4),
];
const MAGMA: [Rgb; 11] = [
    (0x00, 0x00, 0x04), (0x14, 0x0e, 0x36), (0x3b, 0x0f, 0x70), (0x64, 0x1a, 0x80), (0x8c, 0x29, 0x81), (0xb7, 0x37, 0x79),
    (0xde, 0x49, 0x68), (0xf7, 0x70, 0x5c), (0xfe, 0x9f, 0x6d), (0xfe, 0xcf, 0x92), (0xfc, 0xfd, 0xbf),
];
const CIVIDIS: [Rgb; 11] = [
    (0x00, 0x22, 0x4e), (0x12, 0x35, 0x70), (0x3b, 0x49, 0x6c), (0x57, 0x5d, 0x6d), (0x70, 0x71, 0x73), (0x8a, 0x86, 0x78),
    (0xa5, 0x9c, 0x74), (0xc3, 0xb3, 0x69), (0xe1, 0xcc, 0x55), (0xfe, 0xe8, 0x38), (0xfe, 0xe8, 0x38),
];
const RDBU: [Rgb; 11] = [
    (0x05, 0x30, 0x61), (0x21, 0x66, 0xac), (0x43, 0x93, 0xc3), (0x92, 0xc5, 0xde), (0xd1, 0xe5, 0xf0), (0xf7, 0xf7, 0xf7),
    (0xfd, 0xdb, 0xc7), (0xf4, 0xa5, 0x82), (0xd6, 0x60, 0x4d), (0xb2, 0x18, 0x2b), (0x67, 0x00, 0x1f),
];
const BRBG: [Rgb; 11] = [
    (0x54, 0x30, 0x05), (0x8c, 0x51, 0x0a), (0xbf, 0x81, 0x2d), (0xdf, 0xc2, 0x7d), (0xf6, 0xe8, 0xc3), (0xf5, 0xf5, 0xf5),
    (0xc7, 0xea, 0xe5), (0x80, 0xcd, 0xc1), (0x35, 0x97, 0x8f), (0x01, 0x66, 0x5e), (0x00, 0x3c, 0x30),
];

/// Names accepted by `colormap` and the `"colormap"` option.
pub const NAMES: &[&str] = &["viridis", "plasma", "inferno", "magma", "cividis", "RdBu", "BrBG", "gray", "hot", "cool", "jet"];

fn table(t: &[Rgb; 11], x: f64) -> Rgb {
    let p = x * 10.0;
    let i = (p.floor() as usize).min(9);
    let f = p - i as f64;
    let (a, b) = (t[i], t[i + 1]);
    let mix = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * f).round() as u8;
    (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

fn byte(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl Colormap {
    /// The map with this name (case is ignored; `_r` reverses it).
    pub fn parse(name: &str) -> Option<Colormap> {
        let lower = name.trim().to_lowercase();
        let (base, reversed) = match lower.strip_suffix("_r") {
            Some(b) => (b.to_string(), true),
            None => (lower, false),
        };
        let kind = match base.as_str() {
            "viridis" | "default" => MapKind::Viridis,
            "plasma" => MapKind::Plasma,
            "inferno" => MapKind::Inferno,
            "magma" => MapKind::Magma,
            "cividis" => MapKind::Cividis,
            "rdbu" | "redblue" | "coolwarm" => MapKind::RdBu,
            "brbg" => MapKind::BrBG,
            "gray" | "grey" => MapKind::Gray,
            "hot" => MapKind::Hot,
            "cool" => MapKind::Cool,
            "jet" => MapKind::Jet,
            _ => return None,
        };
        Some(Colormap { kind, reversed, custom: None })
    }

    /// A map of these colours, from the lowest value to the highest.
    pub fn from_colors(colors: Vec<Rgb>) -> Colormap {
        Colormap { custom: Some(std::sync::Arc::new(colors)), ..Colormap::default() }
    }

    /// The colours of a custom map.
    pub fn colors(&self) -> Option<&[Rgb]> {
        self.custom.as_deref().map(Vec::as_slice)
    }

    pub fn name(&self) -> String {
        if self.custom.is_some() {
            return "custom".into();
        }
        let base = NAMES[self.kind as usize];
        if self.reversed { format!("{base}_r") } else { base.to_string() }
    }

    /// RGB at `t` in [0, 1] (clamped; NaN gives the low end).
    pub fn rgb(&self, t: f64) -> Rgb {
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        let t = if self.reversed { 1.0 - t } else { t };
        if let Some(c) = self.colors().filter(|c| !c.is_empty()) {
            return c[((t * c.len() as f64).floor() as usize).min(c.len() - 1)];
        }
        match self.kind {
            MapKind::Viridis => table(&VIRIDIS, t),
            MapKind::Plasma => table(&PLASMA, t),
            MapKind::Inferno => table(&INFERNO, t),
            MapKind::Magma => table(&MAGMA, t),
            MapKind::Cividis => table(&CIVIDIS, t),
            MapKind::RdBu => table(&RDBU, t),
            MapKind::BrBG => table(&BRBG, t),
            MapKind::Gray => (byte(t), byte(t), byte(t)),
            MapKind::Hot => (byte(3.0 * t), byte(3.0 * t - 1.0), byte(3.0 * t - 2.0)),
            MapKind::Cool => (byte(t), byte(1.0 - t), 255),
            // MATLAB's jet: dark blue, blue, cyan, yellow, red, dark red
            MapKind::Jet => {
                let ramp = |c: f64| (1.5 - (4.0 * t - c).abs()).clamp(0.0, 1.0);
                (byte(ramp(3.0)), byte(ramp(2.0)), byte(ramp(1.0)))
            }
        }
    }

    /// `#rrggbb` at `t` in [0, 1].
    pub fn hex(&self, t: f64) -> String {
        let (r, g, b) = self.rgb(t);
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    /// True when text on this colour should be white.
    pub(crate) fn is_dark(&self, t: f64) -> bool {
        let (r, g, b) = self.rgb(t);
        (0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64) < 140.0
    }
}

/// RGB of viridis at `t` in [0, 1] (clamped; NaN gives the low end).
pub fn viridis_rgb(t: f64) -> Rgb {
    Colormap::default().rgb(t)
}

/// viridis at `t` in [0, 1] as `#rrggbb`.
pub fn viridis(t: f64) -> String {
    Colormap::default().hex(t)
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
        let v = Colormap::default();
        assert!(v.is_dark(0.0) && !v.is_dark(1.0));
    }

    #[test]
    fn other_maps() {
        let m = |n: &str| Colormap::parse(n).unwrap();
        assert_eq!(m("gray").hex(0.5), "#808080");
        assert_eq!(m("hot").hex(1.0), "#ffffff");
        assert_eq!(m("hot").hex(0.0), "#000000");
        assert_eq!(m("jet").hex(0.5), "#80ff80");
        assert_eq!(m("jet").hex(0.0), "#000080");
        assert_eq!(m("RdBu").hex(0.5), "#f7f7f7");
        assert_eq!(m("viridis_r").hex(0.0), "#fde725");
        assert_eq!(m("PLASMA").hex(1.0), "#f0f921");
        assert_eq!(m("magma_r").name(), "magma_r");
        assert!(Colormap::parse("rainbowish").is_none());
        for n in NAMES {
            assert_eq!(&m(n).name(), n);
        }
    }
}
