//! Images: showing them (`imshow`, `image`) and basic processing (`imresize`, `rgb2gray`,
//! `conv2`, `imfilter`, `fspecial`, `imrotate`, `imhist`, `im2double`).
//!
//! As in MATLAB, a grey image is an H×W array and a colour image an H×W×3 array, of
//! class `uint8` or `uint16` as `imread` gives them (0–255 / 0–65535), or `double`/`single`
//! with values 0–1, or `logical`. The class decides what full white is, and functions that
//! compute new pixel values give the input's class back (rounded and saturated for
//! integers). Old notebooks may still hold a colour image as a 1×3 cell `{R, G, B}`: it is
//! read as uint8 (uint16) when its values are whole numbers up to 255 (65535), as double
//! otherwise. [`channels`] and [`image_value`] are the only places that know the layout.

use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::numtype::{as_class, NumClass};
use crate::plot::{Colormap, Figure, Hist, Layer, Pixels, Raster};
use crate::value::Value;

/// An image split into channels (one for grey, three for colour), with its class.
#[derive(Clone, Debug)]
pub struct Image {
    pub ch: Vec<Matrix>,
    /// `None` for double (and logical, see `logical`).
    pub class: Option<NumClass>,
    pub logical: bool,
}

impl Image {
    pub fn new(ch: Vec<Matrix>, class: Option<NumClass>) -> Image {
        Image { ch, class, logical: false }
    }
    pub fn rows(&self) -> usize {
        self.ch[0].rows
    }
    pub fn cols(&self) -> usize {
        self.ch[0].cols
    }
    /// The value of black and of full white: 0 and 1 for double, single and logical
    /// images, the class range for integers.
    pub fn range(&self) -> (f64, f64) {
        match self.class {
            Some(c) if c.is_int() => c.range(),
            _ => (0.0, 1.0),
        }
    }
    pub fn white(&self) -> f64 {
        self.range().1
    }
    /// The same kind of image with new channels: rounded and saturated into an integer
    /// class, as MATLAB's functions do for uint8/uint16 images.
    pub fn with(&self, ch: Vec<Matrix>) -> Image {
        let ch = match self.class {
            Some(c) => ch.into_iter().map(|m| m.map(|v| c.convert(v))).collect(),
            None => ch,
        };
        Image { ch, class: self.class, logical: false }
    }
    pub fn value(self) -> Value {
        image_value(self.ch, self.class)
    }
}

/// A grey (one channel) or colour (three channels: an H×W×3 array) image as a value of
/// `class` (None: double).
pub fn image_value(mut ch: Vec<Matrix>, class: Option<NumClass>) -> Value {
    let m = if ch.len() == 1 {
        ch.remove(0)
    } else {
        let (h, w) = (ch[0].rows, ch[0].cols);
        let mut data = Vec::with_capacity(h * w * ch.len());
        for m in &ch {
            data.extend_from_slice(&m.data);
        }
        Matrix::nd(&[h, w, ch.len()], data)
    };
    as_class(class, &m)
}

/// The channels of an image: an H×W (grey) or H×W×3 (colour) array, or an old-style
/// `{R, G, B}` cell.
pub fn channels(v: &Value, what: &str) -> Result<Image> {
    let (m, class, logical) = match v {
        Value::Cell(c) => {
            let ch: Vec<Matrix> = c.data.iter().map(Value::to_matrix).collect::<Result<_>>().map_err(|_| colour_error(what))?;
            if ch.len() != 3 || ch.iter().any(|m| m.rows != ch[0].rows || m.cols != ch[0].cols || m.is_nd()) {
                return Err(colour_error(what));
            }
            let class = legacy_class(&ch);
            return Ok(Image::new(ch, class));
        }
        Value::Str(_) | Value::Char(_) => return Err(Error::msg(format!("{what} must be an image, got text")).hint("read a file first: I = imread(\"photo.png\")")),
        Value::Typed(t) => (t.m.clone(), Some(t.class), false),
        Value::Bool(m) => (m.clone(), None, true),
        v => (v.to_matrix()?, None, false),
    };
    let dims = m.dims();
    let ch = match dims.as_slice() {
        [_, _] => vec![m],
        [h, w, 3] => {
            let n = h * w;
            (0..3).map(|k| Matrix::new(*h, *w, m.data[k * n..(k + 1) * n].to_vec())).collect()
        }
        _ => return Err(colour_error(what)),
    };
    Ok(Image { ch, class, logical })
}

/// The class an old `{R, G, B}` image stands for: whole numbers up to 255 were uint8,
/// up to 65535 uint16.
fn legacy_class(ch: &[Matrix]) -> Option<NumClass> {
    let vals = || ch.iter().flat_map(|m| m.data.iter());
    if !vals().all(|v| *v >= 0.0 && v.fract() == 0.0) {
        return None;
    }
    let max = vals().fold(0.0f64, |a, &b| a.max(b));
    if max <= 1.0 {
        None
    } else if max <= 255.0 {
        Some(NumClass::UInt8)
    } else if max <= 65535.0 {
        Some(NumClass::UInt16)
    } else {
        None
    }
}

fn colour_error(what: &str) -> Error {
    let dims = "an H×W (grey) or H×W×3 (colour) array";
    Error::msg(format!("{what} must be {dims}")).hint("as imread gives it; build one with cat(3, R, G, B)")
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) | Value::Char(s) => Some(s.to_lowercase()),
        _ => None,
    }
}

/// A matrix with entry (i, j) from `f`.
fn from_fn(rows: usize, cols: usize, f: impl Fn(usize, usize) -> f64) -> Matrix {
    let mut data = Vec::with_capacity(rows * cols);
    for j in 0..cols {
        for i in 0..rows {
            data.push(f(i, j));
        }
    }
    Matrix::new(rows, cols, data)
}

// ---------------------------------------------------------------- resampling

#[derive(Clone, Copy, PartialEq, Debug)]
enum Method {
    Nearest,
    Bilinear,
    Bicubic,
}

fn method(s: &str, what: &str) -> Result<Method> {
    match s {
        "nearest" => Ok(Method::Nearest),
        "bilinear" | "linear" => Ok(Method::Bilinear),
        "bicubic" | "cubic" => Ok(Method::Bicubic),
        _ => Err(Error::msg(format!("unknown {what} method \"{s}\"")).hint("use \"nearest\", \"bilinear\" or \"bicubic\"")),
    }
}

impl Method {
    fn support(self) -> f64 {
        match self {
            Method::Nearest => 0.5,
            Method::Bilinear => 1.0,
            Method::Bicubic => 2.0,
        }
    }
    fn weight(self, x: f64) -> f64 {
        let x = x.abs();
        match self {
            Method::Nearest => f64::from(x < 0.5),
            Method::Bilinear => (1.0 - x).max(0.0),
            // Keys' cubic with a = -0.5, as MATLAB
            Method::Bicubic => {
                if x <= 1.0 {
                    1.5 * x * x * x - 2.5 * x * x + 1.0
                } else if x < 2.0 {
                    -0.5 * x * x * x + 2.5 * x * x - 4.0 * x + 2.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// Weights of the input samples for each of `out_n` outputs along one axis of `in_n`
/// samples; shrinking widens the kernel (antialiasing, as MATLAB's imresize).
fn axis_weights(in_n: usize, out_n: usize, m: Method) -> Vec<Vec<(usize, f64)>> {
    let s = out_n as f64 / in_n as f64;
    (0..out_n)
        .map(|i| {
            let u = (i as f64 + 0.5) / s - 0.5;
            if m == Method::Nearest {
                return vec![((u + 0.5).floor().clamp(0.0, in_n as f64 - 1.0) as usize, 1.0)];
            }
            let k = s.min(1.0);
            let width = m.support() / k;
            let (lo, hi) = ((u - width).floor() as i64, (u + width).ceil() as i64);
            let mut w: Vec<(usize, f64)> = Vec::new();
            for j in lo..=hi {
                let wt = k * m.weight(k * (u - j as f64));
                if wt != 0.0 {
                    let jj = j.clamp(0, in_n as i64 - 1) as usize;
                    match w.iter_mut().find(|(idx, _)| *idx == jj) {
                        Some(e) => e.1 += wt,
                        None => w.push((jj, wt)),
                    }
                }
            }
            let sum: f64 = w.iter().map(|e| e.1).sum();
            if sum != 0.0 {
                w.iter_mut().for_each(|e| e.1 /= sum);
            }
            w
        })
        .collect()
}

fn resize(m: &Matrix, rows: usize, cols: usize, meth: Method) -> Matrix {
    if m.rows == 0 || m.cols == 0 {
        return Matrix::zeros(rows, cols);
    }
    let wr = axis_weights(m.rows, rows, meth);
    let wc = axis_weights(m.cols, cols, meth);
    // rows first: rows × m.cols
    let mut tmp = vec![0.0; rows * m.cols];
    for c in 0..m.cols {
        for (i, w) in wr.iter().enumerate() {
            tmp[c * rows + i] = w.iter().map(|&(j, wt)| wt * m.data[c * m.rows + j]).sum();
        }
    }
    let mut out = vec![0.0; rows * cols];
    for (c, w) in wc.iter().enumerate() {
        for i in 0..rows {
            out[c * rows + i] = w.iter().map(|&(j, wt)| wt * tmp[j * rows + i]).sum();
        }
    }
    Matrix::new(rows, cols, out)
}

/// The value at (x, y) in pixel coordinates (0-based centres), `fill` outside the image.
fn sample(m: &Matrix, x: f64, y: f64, meth: Method, fill: f64) -> f64 {
    let (w, h) = (m.cols as f64, m.rows as f64);
    if !(x >= -0.5 && x <= w - 0.5 && y >= -0.5 && y <= h - 0.5) {
        return fill;
    }
    let at = |r: i64, c: i64| m.data[c.clamp(0, m.cols as i64 - 1) as usize * m.rows + r.clamp(0, m.rows as i64 - 1) as usize];
    if meth == Method::Nearest {
        return at((y + 0.5).floor() as i64, (x + 0.5).floor() as i64);
    }
    let n = meth.support() as i64;
    let (x0, y0) = (x.floor() as i64, y.floor() as i64);
    let mut acc = 0.0;
    for r in y0 - n + 1..=y0 + n {
        let wy = meth.weight(y - r as f64);
        if wy == 0.0 {
            continue;
        }
        for c in x0 - n + 1..=x0 + n {
            acc += wy * meth.weight(x - c as f64) * at(r, c);
        }
    }
    acc
}

fn rotate(m: &Matrix, deg: f64, meth: Method, crop: bool) -> Matrix {
    // quarter turns exactly
    let q = deg / 90.0;
    if q.fract() == 0.0 {
        let turns = (q as i64).rem_euclid(4);
        let (r, c) = (m.rows, m.cols);
        let get = |i: usize, j: usize| m.data[j * r + i];
        let out = match turns {
            0 => return m.clone(),
            1 => from_fn(c, r, |i, j| get(j, c - 1 - i)),
            2 => from_fn(r, c, |i, j| get(r - 1 - i, c - 1 - j)),
            _ => from_fn(c, r, |i, j| get(r - 1 - j, i)),
        };
        return if crop && turns % 2 == 1 { resize_crop(&out, r, c) } else { out };
    }
    let (s, co) = deg.to_radians().sin_cos();
    let (h, w) = (m.rows as f64, m.cols as f64);
    let (oh, ow) = if crop {
        (m.rows, m.cols)
    } else {
        (((h * co.abs() + w * s.abs()) - 1e-9).ceil() as usize, ((w * co.abs() + h * s.abs()) - 1e-9).ceil() as usize)
    };
    let (cx, cy) = ((w - 1.0) / 2.0, (h - 1.0) / 2.0);
    let (ocx, ocy) = ((ow as f64 - 1.0) / 2.0, (oh as f64 - 1.0) / 2.0);
    from_fn(oh, ow, |i, j| {
        let (xo, yu) = (j as f64 - ocx, ocy - i as f64);
        let xi = xo * co + yu * s;
        let yi = -(-xo * s + yu * co);
        sample(m, cx + xi, cy + yi, meth, 0.0)
    })
}

/// The central `rows × cols` part (zero padded where `m` is smaller).
fn resize_crop(m: &Matrix, rows: usize, cols: usize) -> Matrix {
    let (dr, dc) = (m.rows as i64 - rows as i64, m.cols as i64 - cols as i64);
    from_fn(rows, cols, |i, j| {
        let (r, c) = (i as i64 + dr / 2, j as i64 + dc / 2);
        if r >= 0 && c >= 0 && (r as usize) < m.rows && (c as usize) < m.cols { m.data[c as usize * m.rows + r as usize] } else { 0.0 }
    })
}

// ---------------------------------------------------------------- filtering

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Full,
    Same,
    Valid,
}

fn shape(s: &str) -> Result<Shape> {
    match s {
        "full" => Ok(Shape::Full),
        "same" => Ok(Shape::Same),
        "valid" => Ok(Shape::Valid),
        _ => Err(Error::msg(format!("unknown shape \"{s}\"")).hint("use \"full\", \"same\" or \"valid\"")),
    }
}

/// 2-D convolution, MATLAB's `conv2(A, B, shape)`.
fn conv2(a: &Matrix, b: &Matrix, sh: Shape) -> Matrix {
    let (ra, ca, rb, cb) = (a.rows, a.cols, b.rows, b.cols);
    if ra == 0 || ca == 0 || rb == 0 || cb == 0 {
        return Matrix::zeros(0, 0);
    }
    let (fr, fc) = (ra + rb - 1, ca + cb - 1);
    let mut full = vec![0.0; fr * fc];
    for q in 0..ca {
        for p in 0..ra {
            let av = a.data[q * ra + p];
            if av == 0.0 {
                continue;
            }
            for l in 0..cb {
                let base = (q + l) * fr + p;
                for k in 0..rb {
                    full[base + k] += av * b.data[l * rb + k];
                }
            }
        }
    }
    let full = Matrix::new(fr, fc, full);
    let part = |r0: usize, c0: usize, r: usize, c: usize| from_fn(r, c, |i, j| full.data[(j + c0) * fr + i + r0]);
    match sh {
        Shape::Full => full,
        Shape::Same => part(rb / 2, cb / 2, ra, ca),
        Shape::Valid => part(rb - 1, cb - 1, (ra + 1).saturating_sub(rb), (ca + 1).saturating_sub(cb)),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Boundary {
    Value(f64),
    Symmetric,
    Replicate,
    Circular,
}

/// MATLAB's `imfilter` on one channel: correlation (or convolution) with `h`, the centre
/// of `h` at floor((size+1)/2).
fn filter(m: &Matrix, h: &Matrix, conv: bool, bound: Boundary, full: bool) -> Matrix {
    let h = if conv { from_fn(h.rows, h.cols, |i, j| h.data[(h.cols - 1 - j) * h.rows + h.rows - 1 - i]) } else { h.clone() };
    let (rh, chh) = (h.rows, h.cols);
    let (cr, cc) = (rh.div_ceil(2) - 1, chh.div_ceil(2) - 1);
    let (top, left, orows, ocols) = if full { (rh - 1, chh - 1, m.rows + rh - 1, m.cols + chh - 1) } else { (cr, cc, m.rows, m.cols) };
    let (r, c) = (m.rows as i64, m.cols as i64);
    let fetch = |i: i64, j: i64| -> f64 {
        let fold = |k: i64, n: i64| -> Option<i64> {
            if (0..n).contains(&k) {
                return Some(k);
            }
            match bound {
                Boundary::Value(_) => None,
                Boundary::Replicate => Some(k.clamp(0, n - 1)),
                Boundary::Circular => Some(k.rem_euclid(n)),
                Boundary::Symmetric => {
                    let p = k.rem_euclid(2 * n);
                    Some(if p < n { p } else { 2 * n - 1 - p })
                }
            }
        };
        match (fold(i, r), fold(j, c)) {
            (Some(a), Some(b)) => m.data[(b * r + a) as usize],
            _ => match bound {
                Boundary::Value(v) => v,
                _ => 0.0,
            },
        }
    };
    from_fn(orows, ocols, |i, j| {
        let mut acc = 0.0;
        for q in 0..chh {
            for p in 0..rh {
                let hv = h.data[q * rh + p];
                if hv != 0.0 {
                    acc += hv * fetch(i as i64 + p as i64 - top as i64, j as i64 + q as i64 - left as i64);
                }
            }
        }
        acc
    })
}

fn gaussian(rows: usize, cols: usize, sigma: f64) -> Matrix {
    let (cy, cx) = ((rows as f64 - 1.0) / 2.0, (cols as f64 - 1.0) / 2.0);
    let g = from_fn(rows, cols, |i, j| (-((i as f64 - cy).powi(2) + (j as f64 - cx).powi(2)) / (2.0 * sigma * sigma)).exp());
    let sum: f64 = g.data.iter().sum();
    g.map(|v| v / sum)
}

fn fspecial(a: &[Value]) -> Result<Matrix> {
    let kind = a.first().and_then(text).ok_or_else(|| Error::msg("give a filter type, e.g. fspecial(\"gaussian\", 5, 1)"))?;
    let num = |k: usize, default: f64| -> Result<f64> { a.get(k).map(|v| v.as_scalar()).transpose().map(|v| v.unwrap_or(default)) };
    let size = |k: usize, default: usize| -> Result<(usize, usize)> {
        match a.get(k) {
            None => Ok((default, default)),
            Some(v) => {
                let m = v.to_matrix()?;
                let n = |x: f64| -> Result<usize> {
                    if x >= 1.0 && x.fract() == 0.0 { Ok(x as usize) } else { Err(Error::msg("the filter size must be a positive whole number").hint("e.g. fspecial(\"average\", 5) or [3 5]")) }
                };
                match m.data.as_slice() {
                    [s] => Ok((n(*s)?, n(*s)?)),
                    [r, c] => Ok((n(*r)?, n(*c)?)),
                    _ => Err(Error::msg("the filter size is one number or [rows cols]")),
                }
            }
        }
    };
    let alpha = |k: usize| -> Result<f64> {
        let al = num(k, 0.2)?;
        if (0.0..=1.0).contains(&al) { Ok(al) } else { Err(Error::msg("alpha must be between 0 and 1")) }
    };
    Ok(match kind.as_str() {
        "average" => {
            let (r, c) = size(1, 3)?;
            Matrix::new(r, c, vec![1.0 / (r * c) as f64; r * c])
        }
        "gaussian" => {
            let (r, c) = size(1, 3)?;
            gaussian(r, c, num(2, 0.5)?)
        }
        "log" => {
            let (r, c) = size(1, 5)?;
            let sigma = num(2, 0.5)?;
            let g = gaussian(r, c, sigma);
            let (cy, cx) = ((r as f64 - 1.0) / 2.0, (c as f64 - 1.0) / 2.0);
            let h = from_fn(r, c, |i, j| {
                let d2 = (i as f64 - cy).powi(2) + (j as f64 - cx).powi(2);
                g.data[j * r + i] * (d2 - 2.0 * sigma * sigma) / sigma.powi(4)
            });
            let mean = h.data.iter().sum::<f64>() / (r * c) as f64;
            h.map(|v| v - mean)
        }
        "sobel" => Matrix::new(3, 3, vec![1.0, 0.0, -1.0, 2.0, 0.0, -2.0, 1.0, 0.0, -1.0]),
        "prewitt" => Matrix::new(3, 3, vec![1.0, 0.0, -1.0, 1.0, 0.0, -1.0, 1.0, 0.0, -1.0]),
        "laplacian" => {
            let al = alpha(1)?;
            let (c, e) = (al / 4.0, (1.0 - al) / 4.0);
            let k = 4.0 / (al + 1.0);
            Matrix::new(3, 3, [c, e, c, e, -1.0, e, c, e, c].iter().map(|v| v * k).collect())
        }
        "unsharp" => {
            let al = alpha(1)?;
            let k = 1.0 / (al + 1.0);
            let (c, e) = (-al, al - 1.0);
            Matrix::new(3, 3, [c, e, c, e, al + 5.0, e, c, e, c].iter().map(|v| v * k).collect())
        }
        _ => return Err(Error::msg(format!("unknown filter type \"{kind}\"")).hint("use average, gaussian, log, sobel, prewitt, laplacian or unsharp")),
    })
}

// ---------------------------------------------------------------- showing

/// A raster layer for `ch` scaled from `lo` to `hi` (grey: through the colormap).
pub(crate) fn raster(ch: &[Matrix], lo: f64, hi: f64, x: (f64, f64), y: (f64, f64)) -> Raster {
    let (h, w) = (ch[0].rows, ch[0].cols);
    let span = if hi > lo { hi - lo } else { 1.0 };
    let pixels = if ch.len() == 1 {
        let mut values = Vec::with_capacity(h * w);
        for r in 0..h {
            for c in 0..w {
                values.push(ch[0].data[c * h + r]);
            }
        }
        Pixels::Scaled { values, lo, hi }
    } else {
        let byte = |v: f64| if v.is_finite() { ((v - lo) / span * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
        let mut rgba = Vec::with_capacity(h * w * 4);
        for r in 0..h {
            for c in 0..w {
                let k = c * h + r;
                rgba.extend([byte(ch[0].data[k]), byte(ch[1].data[k]), byte(ch[2].data[k]), 255]);
            }
        }
        Pixels::Rgba(rgba)
    };
    Raster { width: w, height: h, pixels, x, y, colorbar: false }
}

/// Map an N×3 colormap (0–1) to a figure colormap.
pub fn colormap_of(m: &Matrix) -> Result<Colormap> {
    if m.cols != 3 || m.rows == 0 {
        return Err(Error::msg(format!("a colormap matrix is N×3, got {}×{}", m.rows, m.cols)).hint("one row [r g b] per colour, values 0–1, e.g. colormap([0 0 0; 1 0 0; 1 1 0])"));
    }
    if m.data.iter().any(|v| !(0.0..=1.0).contains(v)) {
        return Err(Error::msg("colormap values must be between 0 and 1").hint("divide 0–255 colours by 255"));
    }
    let byte = |v: f64| (v * 255.0).round() as u8;
    Ok(Colormap::from_colors((0..m.rows).map(|r| (byte(m.data[r]), byte(m.data[m.rows + r]), byte(m.data[2 * m.rows + r]))).collect()))
}

/// The colours of `map` sampled at n points, as an n×3 matrix (`jet(64)`).
fn colormap_matrix(map: &Colormap, n: usize) -> Matrix {
    let rgb: Vec<(u8, u8, u8)> = (0..n).map(|k| map.rgb(if n > 1 { k as f64 / (n - 1) as f64 } else { 0.0 })).collect();
    from_fn(n, 3, |i, j| {
        let c = rgb[i];
        [c.0, c.1, c.2][j] as f64 / 255.0
    })
}

fn image_figure() -> Figure {
    Figure { yreverse: true, axis_equal: true, axes_off: true, ..Default::default() }
}

/// `imshow(I)`, `imshow(I, [lo hi])`, `imshow(I, [])`, `imshow(X, map)`.
fn imshow(a: &[Value]) -> Result<Figure> {
    let Some(first) = a.first() else {
        return Err(Error::msg("give an image: imshow(I)").hint("e.g. I = imread(\"photo.png\"); imshow(I)"));
    };
    let img = channels(first, "imshow's image")?;
    let mut ch = img.ch.clone();
    let mut fig = image_figure();
    let mut rest = &a[1..];
    let mut range: Option<(f64, f64)> = None;
    if let Some(v @ (Value::Num(_) | Value::Bool(_))) = rest.first() {
        let m = v.to_matrix()?;
        if m.numel() == 0 {
            let (lo, hi) = finite_range(&ch);
            range = Some((lo, hi));
        } else if m.numel() == 2 {
            range = Some((m.data[0], m.data[1]));
        } else if m.cols == 3 {
            // an indexed image: values 1..N pick rows of the map
            if ch.len() != 1 {
                return Err(Error::msg("a colormap goes with an indexed (one-channel) image"));
            }
            fig.colormap = colormap_of(&m)?;
            ch[0] = ch[0].map(|v| v.round().clamp(1.0, m.rows as f64));
            range = Some((0.5, m.rows as f64 + 0.5));
        } else {
            return Err(Error::msg("the second argument of imshow is [low high], [] or an N×3 colormap"));
        }
        rest = &rest[1..];
    }
    let (lo, hi) = range.unwrap_or(img.range());
    if ch.len() == 1 && fig.colormap.colors().is_none() {
        fig.colormap = Colormap::parse("gray").expect("gray is a colormap");
    }
    let (h, w) = (ch[0].rows as f64, ch[0].cols as f64);
    fig.layers.push(Layer::Raster(raster(&ch, lo, hi, (1.0, w), (1.0, h))));
    crate::plot_cmds::apply_image_options(&mut fig, rest)?;
    Ok(fig)
}

fn finite_range(ch: &[Matrix]) -> (f64, f64) {
    let (lo, hi) = ch.iter().flat_map(|m| m.data.iter()).filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
    if lo.is_finite() { (lo, hi) } else { (0.0, 1.0) }
}

/// `image(C)`, `image(x, y, C)`: values pick colours of the colormap directly (1 is the
/// first); a colour image is shown in true colour. The axes stay.
fn image(a: &[Value]) -> Result<Figure> {
    let split = a.iter().position(|v| matches!(v, Value::Str(_) | Value::Char(_))).unwrap_or(a.len());
    let (xs, c) = match &a[..split] {
        [c] => (None, c),
        [x, y, c] => (Some((x.to_matrix()?, y.to_matrix()?)), c),
        _ => return Err(Error::msg("give image(C) or image(x, y, C)")),
    };
    let img = channels(c, "image's colours")?;
    let ch = &img.ch;
    let (h, w) = (ch[0].rows as f64, ch[0].cols as f64);
    let ends = |m: &Matrix, n: f64| -> (f64, f64) {
        match m.data.as_slice() {
            [] => (1.0, n),
            [a] => (*a, *a + n - 1.0),
            d => (d[0], d[d.len() - 1]),
        }
    };
    let (x, y) = match &xs {
        Some((xm, ym)) => (ends(xm, w), ends(ym, h)),
        None => ((1.0, w), (1.0, h)),
    };
    let mut fig = Figure { yreverse: true, ..Default::default() };
    let (lo, hi) = img.range();
    let mut r = raster(ch, lo, hi, x, y);
    if let Pixels::Scaled { values, .. } = r.pixels {
        r.pixels = Pixels::Indexed(values);
    }
    fig.layers.push(Layer::Raster(r));
    crate::plot_cmds::apply_image_options(&mut fig, &a[split..])?;
    Ok(fig)
}

/// Histogram counts of an image's values over `n` bins centred from black (`lo`) to full
/// white (`top`).
fn imhist(ch: &Matrix, n: usize, lo: f64, top: f64) -> (Vec<f64>, Vec<f64>) {
    let mut counts = vec![0.0; n];
    for &v in &ch.data {
        if v.is_finite() {
            let k = (((v - lo) / (top - lo)).clamp(0.0, 1.0) * (n - 1) as f64).round() as usize;
            counts[k] += 1.0;
        }
    }
    let x = (0..n).map(|k| if n > 1 { lo + (top - lo) * k as f64 / (n - 1) as f64 } else { lo }).collect();
    (counts, x)
}

// ---------------------------------------------------------------- builtins

fn per_channel(v: &Value, what: &str, f: impl Fn(&Matrix) -> Matrix) -> Result<Value> {
    let img = channels(v, what)?;
    let out = img.ch.iter().map(f).collect();
    Ok(img.with(out).value())
}

pub fn register(it: &mut Interpreter) {
    it.register(
        "imshow",
        "imshow(I) — show an image: H×W grey or H×W×3 colour, uint8 (0–255) or uint16 as imread gives them, or double 0–1\n  imshow(I, [lo hi]) — grey from lo (black) to hi (white); imshow(I, []) uses I's own range\n  imshow(X, map) — indexed image: values 1..N pick rows of an N×3 colormap",
        |it, a, _| {
            let fig = imshow(&a)?;
            it.push_figure(fig);
            Ok(vec![])
        },
    );
    it.register(
        "image",
        "image(C) / image(x, y, C) — matrix values pick colours of the colormap (1 is the first; colormap(M) sets them); an H×W×3 colour image shows in true colour",
        |it, a, _| {
            let fig = image(&a)?;
            it.push_figure(fig);
            Ok(vec![])
        },
    );
    it.register(
        "imresize",
        "imresize(I, scale) / imresize(I, [rows cols]) — resize an image (bicubic, antialiased when shrinking);\n  imresize(..., \"nearest\" | \"bilinear\" | \"bicubic\"); NaN in [rows cols] keeps the aspect ratio",
        |_, a, _| {
            let Some(first) = a.first() else { return Err(Error::msg("give imresize(I, scale) or imresize(I, [rows cols])")) };
            let img = channels(first, "imresize's image")?;
            let size = a.get(1).ok_or_else(|| Error::msg("give a scale or a size: imresize(I, 0.5) or imresize(I, [100 200])"))?.to_matrix()?;
            let meth = match a.get(2) {
                Some(v) => method(&text(v).ok_or_else(|| Error::msg("the method must be a string"))?, "imresize")?,
                None => Method::Bicubic,
            };
            let (r, c) = (img.rows() as f64, img.cols() as f64);
            let (nr, nc) = match size.data.as_slice() {
                [s] if *s > 0.0 => ((r * s).ceil(), (c * s).ceil()),
                [a, b] if a.is_nan() && *b > 0.0 => ((r * b / c).ceil(), *b),
                [a, b] if b.is_nan() && *a > 0.0 => (*a, (c * a / r).ceil()),
                [a, b] if *a >= 1.0 && *b >= 1.0 => (a.round(), b.round()),
                _ => return Err(Error::msg("the scale must be positive, the size [rows cols] whole numbers ≥ 1").hint("e.g. imresize(I, 0.5), imresize(I, [240 NaN])")),
            };
            if nr * nc > 1e8 {
                return Err(Error::msg(format!("{nr}×{nc} pixels is too large an image")));
            }
            let out = img.ch.iter().map(|m| resize(m, nr as usize, nc as usize, meth)).collect();
            Ok(vec![img.with(out).value()])
        },
    );
    it.register(
        "rgb2gray",
        "rgb2gray(RGB) — grey image from an H×W×3 colour image: 0.2989 R + 0.5870 G + 0.1140 B, same class; rgb2gray(map) turns an N×3 colormap grey",
        |_, a, _| {
            let Some(first) = a.first() else { return Err(Error::msg("give rgb2gray(RGB)")) };
            const W: [f64; 3] = [0.298936021293775, 0.587043074451121, 0.114020904255103];
            if let Value::Num(m) = first {
                if m.cols == 3 {
                    colormap_of(m)?;
                    let g: Vec<f64> = (0..m.rows).map(|r| (0..3).map(|k| W[k] * m.data[k * m.rows + r]).sum()).collect();
                    return Ok(vec![Value::Num(from_fn(m.rows, 3, |i, _| g[i]))]);
                }
            }
            let img = channels(first, "rgb2gray's image")?;
            let ch = &img.ch;
            if ch.len() != 3 {
                return Err(Error::msg("rgb2gray needs an H×W×3 colour image").hint("this image is already grey"));
            }
            let g = Matrix::new(ch[0].rows, ch[0].cols, (0..ch[0].data.len()).map(|k| (0..3).map(|c| W[c] * ch[c].data[k]).sum()).collect());
            Ok(vec![img.with(vec![g]).value()])
        },
    );
    it.register(
        "im2double",
        "im2double(I) — image values as doubles 0–1: uint8 divides by 255, uint16 by 65535 (int16 shifts first); a double image is unchanged",
        |_, a, _| {
            let img = channels(a.first().ok_or_else(|| Error::msg("give im2double(I)"))?, "im2double's image")?;
            let (lo, hi) = img.range();
            Ok(vec![image_value(img.ch.into_iter().map(|m| m.map(|v| (v - lo) / (hi - lo))).collect(), None)])
        },
    );
    it.register(
        "conv2",
        "conv2(A, B) — 2-D convolution; conv2(A, B, \"same\" | \"valid\" | \"full\"); conv2(u, v, A) convolves the columns with u, then the rows with v",
        |_, a, _| {
            let sh = match a.last().and_then(text) {
                Some(s) => shape(&s)?,
                None => Shape::Full,
            };
            let nums: Vec<Matrix> = a.iter().filter(|v| text(v).is_none()).map(Value::to_matrix).collect::<Result<_>>()?;
            let out = match nums.as_slice() {
                [x, y] => conv2(x, y, sh),
                [u, v, x] => {
                    // conv2(u, v, A) is A convolved with the outer product u(:) * v(:).'
                    let k = from_fn(u.numel(), v.numel(), |i, j| u.data[i] * v.data[j]);
                    conv2(x, &k, sh)
                }
                _ => return Err(Error::msg("give conv2(A, B) or conv2(u, v, A)")),
            };
            Ok(vec![Value::Num(out)])
        },
    );
    it.register(
        "imfilter",
        "imfilter(I, h) — filter an image with kernel h (correlation, zero outside, same size and class; colour images per channel);\n  options: \"symmetric\" | \"replicate\" | \"circular\" or a number for outside values, \"full\", \"conv\"",
        |_, a, _| {
            let (Some(img), Some(h)) = (a.first(), a.get(1)) else {
                return Err(Error::msg("give imfilter(I, h)").hint("e.g. imfilter(I, fspecial(\"gaussian\", 5, 1), \"replicate\")"));
            };
            let h = h.to_matrix()?;
            let (mut conv, mut full, mut bound) = (false, false, Boundary::Value(0.0));
            for v in &a[2..] {
                match text(v).as_deref() {
                    Some("conv") => conv = true,
                    Some("corr") => conv = false,
                    Some("full") => full = true,
                    Some("same") => full = false,
                    Some("symmetric") => bound = Boundary::Symmetric,
                    Some("replicate") => bound = Boundary::Replicate,
                    Some("circular") => bound = Boundary::Circular,
                    Some(s) => {
                        return Err(Error::msg(format!("unknown imfilter option \"{s}\"")).hint("use symmetric, replicate, circular, a number, full, same, conv or corr"));
                    }
                    None => bound = Boundary::Value(v.as_scalar()?),
                }
            }
            if h.numel() == 0 {
                return Err(Error::msg("the filter kernel is empty").hint("e.g. h = fspecial(\"average\", 3)"));
            }
            Ok(vec![per_channel(img, "imfilter's image", |m| filter(m, &h, conv, bound, full))?])
        },
    );
    it.register(
        "fspecial",
        "fspecial(type, ...) — filter kernels: \"average\" (size 3), \"gaussian\" (size 3, sigma 0.5), \"log\" (size 5, sigma 0.5),\n  \"sobel\", \"prewitt\", \"laplacian\" (alpha 0.2), \"unsharp\" (alpha 0.2)",
        |_, a, _| Ok(vec![Value::Num(fspecial(&a)?)]),
    );
    it.register(
        "imrotate",
        "imrotate(I, angle) — rotate an image counterclockwise by angle degrees (nearest neighbour, enlarged to fit, black outside);\n  imrotate(I, angle, \"bilinear\" | \"bicubic\", \"crop\") keeps the size",
        |_, a, _| {
            let (Some(img), Some(ang)) = (a.first(), a.get(1)) else { return Err(Error::msg("give imrotate(I, angle)")) };
            let deg = ang.as_scalar()?;
            let (mut meth, mut crop) = (Method::Nearest, false);
            for v in &a[2..] {
                match text(v).as_deref() {
                    Some("crop") => crop = true,
                    Some("loose") => crop = false,
                    Some(s) => meth = method(s, "imrotate")?,
                    None => return Err(Error::msg("imrotate's options are a method and \"crop\" or \"loose\"")),
                }
            }
            if !deg.is_finite() {
                return Err(Error::msg("the angle must be a finite number of degrees"));
            }
            Ok(vec![per_channel(img, "imrotate's image", |m| rotate(m, deg, meth, crop))?])
        },
    );
    it.register(
        "imhist",
        "imhist(I) — histogram of a grey image's values in 256 bins (2 for a logical image);\n  imhist(I, n) uses n bins; [counts, x] = imhist(I) gives the counts and bin centres instead of a plot",
        |it, a, nargout| {
            let Some(img) = a.first() else { return Err(Error::msg("give imhist(I)")) };
            let im = channels(img, "imhist's image")?;
            if im.ch.len() != 1 {
                return Err(Error::msg("imhist needs a grey image").hint("use imhist(rgb2gray(RGB)), or one channel: imhist(RGB(:, :, 1))"));
            }
            let n = match a.get(1) {
                Some(v) => {
                    let n = v.as_scalar()?;
                    if n < 1.0 || n.fract() != 0.0 || n > 1e6 {
                        return Err(Error::msg("the number of bins must be a whole number ≥ 1"));
                    }
                    n as usize
                }
                None if matches!(img, Value::Bool(_)) => 2,
                None => 256,
            };
            let (lo, top) = im.range();
            let (counts, x) = imhist(&im.ch[0], n, lo, top);
            if nargout > 0 {
                return Ok(vec![Value::Num(Matrix::new(n, 1, counts)), Value::Num(Matrix::new(n, 1, x.clone()))]);
            }
            let half = if n > 1 { (top - lo) / (n - 1) as f64 / 2.0 } else { 0.5 };
            let mut edges: Vec<f64> = x.iter().map(|c| c - half).collect();
            edges.push(x[n - 1] + half);
            let mut fig = Figure { grid: true, ..Default::default() };
            fig.layers.push(Layer::Hist(Hist { edges, counts, label: None }));
            it.push_figure(fig);
            Ok(vec![])
        },
    );
    for (name, help) in [
        ("viridis", "viridis(n) — the viridis colormap as an n×3 matrix (default 256 rows), e.g. colormap(viridis(16))"),
        ("plasma", "plasma(n) — the plasma colormap as an n×3 matrix (default 256 rows)"),
        ("inferno", "inferno(n) — the inferno colormap as an n×3 matrix (default 256 rows)"),
        ("magma", "magma(n) — the magma colormap as an n×3 matrix (default 256 rows)"),
        ("cividis", "cividis(n) — the cividis colormap as an n×3 matrix (default 256 rows)"),
        ("gray", "gray(n) — a grey ramp from black to white as an n×3 matrix (default 256 rows)"),
        ("hot", "hot(n) — the hot colormap (black, red, yellow, white) as an n×3 matrix (default 256 rows)"),
        ("cool", "cool(n) — the cool colormap (cyan to magenta) as an n×3 matrix (default 256 rows)"),
        ("jet", "jet(n) — the jet colormap as an n×3 matrix (default 256 rows), e.g. colormap(jet(8))"),
    ] {
        it.register(name, help, move |_, a, _| {
            let n = match a.first() {
                Some(v) => {
                    let n = v.as_scalar()?;
                    if n < 1.0 || n.fract() != 0.0 || n > 65536.0 {
                        return Err(Error::msg("the number of colours must be a whole number ≥ 1"));
                    }
                    n as usize
                }
                None => 256,
            };
            let map = Colormap::parse(name).expect("listed colormap");
            Ok(vec![Value::Num(colormap_matrix(&map, n))])
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conv2_shapes() {
        let a = Matrix::new(1, 3, vec![1.0, 2.0, 3.0]);
        let b = Matrix::new(1, 2, vec![1.0, 1.0]);
        assert_eq!(conv2(&a, &b, Shape::Full).data, vec![1.0, 3.0, 5.0, 3.0]);
        assert_eq!(conv2(&a, &b, Shape::Same).data, vec![3.0, 5.0, 3.0]);
        assert_eq!(conv2(&a, &b, Shape::Valid).data, vec![3.0, 5.0]);
    }

    #[test]
    fn filter_matches_conv2_same() {
        let a = from_fn(4, 5, |i, j| (i * 5 + j) as f64);
        let h = Matrix::new(2, 2, vec![1.0, 2.0, 3.0, 4.0]);
        assert_eq!(filter(&a, &h, true, Boundary::Value(0.0), false).data, conv2(&a, &h, Shape::Same).data);
    }

    #[test]
    fn resize_keeps_constants_and_rotation_by_90_is_exact() {
        let m = Matrix::new(3, 4, vec![7.0; 12]);
        for meth in [Method::Nearest, Method::Bilinear, Method::Bicubic] {
            let r = resize(&m, 5, 2, meth);
            assert!(r.data.iter().all(|v| (v - 7.0).abs() < 1e-12), "{meth:?}");
        }
        let a = Matrix::new(2, 3, vec![1.0, 4.0, 2.0, 5.0, 3.0, 6.0]); // [1 2 3; 4 5 6]
        assert_eq!(rotate(&a, 90.0, Method::Nearest, false).data, vec![3.0, 2.0, 1.0, 6.0, 5.0, 4.0]); // [3 6; 2 5; 1 4]
        let r45 = rotate(&Matrix::new(10, 10, vec![1.0; 100]), 45.0, Method::Bilinear, false);
        assert_eq!((r45.rows, r45.cols), (15, 15));
        assert_eq!(r45.data[0], 0.0);
        assert!((r45.data[7 * 15 + 7] - 1.0).abs() < 1e-12);
    }
}
