//! Window functions and spectral estimates: `periodogram`, `pwelch`, `spectrogram`.

use super::{arg, col, count, fft::transform, is_default, real_vec, split_opts, CMat, ZERO};
use crate::control::poly::C;
use crate::error::{Error, Result};
use crate::interp::Interpreter;
use crate::matrix::Matrix;
use crate::plot::{Field, FieldKind, Figure, Layer, PlotKind, Series};
use crate::value::Value;
use std::f64::consts::PI;

/// A generalized cosine window Σ (−1)^i a_i cos(2π i k/(N−1)), symmetric or periodic.
fn cosine_window(l: usize, a: &[f64], periodic: bool) -> Vec<f64> {
    if l == 0 {
        return Vec::new();
    }
    if l == 1 {
        return vec![1.0];
    }
    let n = if periodic { l + 1 } else { l };
    let d = (n - 1) as f64;
    (0..l)
        .map(|k| a.iter().enumerate().map(|(i, &c)| if i % 2 == 0 { c } else { -c } * (2.0 * PI * i as f64 * k as f64 / d).cos()).sum())
        .collect()
}

pub(crate) fn hamming(l: usize, periodic: bool) -> Vec<f64> {
    cosine_window(l, &[0.54, 0.46], periodic)
}
fn hann(l: usize, periodic: bool) -> Vec<f64> {
    cosine_window(l, &[0.5, 0.5], periodic)
}
fn blackman(l: usize, periodic: bool) -> Vec<f64> {
    let mut w = cosine_window(l, &[0.42, 0.5, 0.08], periodic);
    // the ends are exactly zero (not −1.4e-17)
    for v in w.iter_mut() {
        if v.abs() < 1e-15 {
            *v = 0.0;
        }
    }
    w
}

/// Modified Bessel function of the first kind, order 0 (power series).
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    let q = x * x / 4.0;
    for k in 1..500 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < 1e-17 * sum {
            break;
        }
    }
    sum
}

fn kaiser(l: usize, beta: f64) -> Vec<f64> {
    if l == 1 {
        return vec![1.0];
    }
    let d = (l - 1) as f64;
    (0..l)
        .map(|k| {
            let r = 2.0 * k as f64 / d - 1.0;
            bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / bessel_i0(beta)
        })
        .collect()
}

fn window_call(name: &str, a: &[Value], f: fn(usize, bool) -> Vec<f64>) -> Result<Vec<Value>> {
    let l = count(arg(a, 0)?, "the window length")?;
    let periodic = match a.get(1).map(|v| v.as_str().map(str::to_lowercase)).transpose()?.as_deref() {
        None | Some("symmetric") => false,
        Some("periodic") => true,
        Some(o) => return Err(Error::msg(format!("{name}: unknown option \"{o}\"")).hint("use \"symmetric\" (default) or \"periodic\"")),
    };
    Ok(vec![col(f(l, periodic))])
}

/// How a spectrum is laid out.
#[derive(Clone, Copy, PartialEq)]
enum Range {
    OneSided,
    TwoSided,
    Centered,
}

/// Spectrum options shared by the estimators.
struct Spec {
    nfft: usize,
    fs: Option<f64>,
    range: Range,
}

impl Spec {
    /// Frequency bins kept, as signed indices into the two-sided spectrum.
    fn bins(&self) -> Vec<i64> {
        let n = self.nfft as i64;
        match self.range {
            Range::OneSided => (0..=n / 2).collect(),
            Range::TwoSided => (0..n).collect(),
            Range::Centered => {
                let lo = if n % 2 == 0 { -(n / 2 - 1) } else { -(n - 1) / 2 };
                (lo..lo + n).collect()
            }
        }
    }
    fn freqs(&self) -> Vec<f64> {
        let step = match self.fs {
            Some(fs) => fs / self.nfft as f64,
            None => 2.0 * PI / self.nfft as f64,
        };
        self.bins().into_iter().map(|k| k as f64 * step).collect()
    }
    /// A two-sided power spectrum (|X|²/U) to a density, on the kept bins.
    fn density(&self, two: &[f64]) -> Vec<f64> {
        let n = self.nfft as i64;
        let norm = self.fs.unwrap_or(2.0 * PI);
        self.bins()
            .into_iter()
            .map(|k| {
                let v = two[k.rem_euclid(n) as usize] / norm;
                // one-sided: fold the negative frequencies in (not DC or Nyquist)
                if self.range == Range::OneSided && k != 0 && !(n % 2 == 0 && k == n / 2) { 2.0 * v } else { v }
            })
            .collect()
    }
    fn freq_label(&self) -> &'static str {
        if self.fs.is_some() { "Frequency (Hz)" } else { "Normalized frequency (×π rad/sample)" }
    }
    fn plot_freqs(&self) -> Vec<f64> {
        let f = self.freqs();
        if self.fs.is_some() { f } else { f.into_iter().map(|w| w / PI).collect() }
    }
    fn density_label(&self) -> &'static str {
        if self.fs.is_some() { "Power/frequency (dB/Hz)" } else { "Power/frequency (dB/(rad/sample))" }
    }
}

/// The FFT of a windowed segment, wrapped (summed) into nfft points when it is longer.
fn segment_fft(seg: &[C], win: &[f64], nfft: usize) -> Vec<C> {
    let mut buf = vec![ZERO; nfft];
    for (i, (&x, &w)) in seg.iter().zip(win).enumerate() {
        buf[i % nfft] = buf[i % nfft] + super::scale(x, w);
    }
    transform(&buf, false)
}

fn power(x: &[C], u: f64) -> Vec<f64> {
    x.iter().map(|z| (z.re * z.re + z.im * z.im) / u).collect()
}

fn range_opt(opts: &[String], real: bool) -> Result<Range> {
    let mut r = if real { Range::OneSided } else { Range::TwoSided };
    for o in opts {
        r = match o.as_str() {
            "onesided" => {
                if !real {
                    return Err(Error::msg("a one-sided spectrum needs a real signal").hint("use \"twosided\" or \"centered\""));
                }
                Range::OneSided
            }
            "twosided" => Range::TwoSided,
            "centered" => Range::Centered,
            "psd" => r,
            other => return Err(Error::msg(format!("unknown option \"{other}\"")).hint("use \"onesided\", \"twosided\" or \"centered\"")),
        };
    }
    Ok(r)
}

fn signal(v: &Value) -> Result<CMat> {
    let x = CMat::from_value(v)?;
    // a row vector is one signal, as a column
    Ok(if x.rows == 1 { CMat::from_c(x.cols, 1, x.data) } else { x })
}

fn default_nfft(l: usize) -> usize {
    256usize.max(l.next_power_of_two())
}

fn nfft_arg(v: Option<&Value>, l: usize) -> Result<usize> {
    match v {
        Some(v) if !is_default(Some(v)) => {
            let n = count(v, "nfft")?;
            if n == 0 {
                return Err(Error::msg("nfft must be at least 1"));
            }
            Ok(n)
        }
        _ => Ok(default_nfft(l)),
    }
}

fn fs_arg(v: Option<&Value>) -> Result<Option<f64>> {
    match v {
        Some(v) if !is_default(Some(v)) => {
            let fs = v.as_scalar()?;
            if fs <= 0.0 {
                return Err(Error::msg("the sample rate fs must be positive"));
            }
            Ok(Some(fs))
        }
        _ => Ok(None),
    }
}

fn psd_outputs(it: &mut Interpreter, title: &str, spec: &Spec, cols: Vec<Vec<f64>>, nargout: usize) -> Result<Vec<Value>> {
    let nf = spec.bins().len();
    if nargout == 0 {
        let x = spec.plot_freqs();
        let series = cols
            .iter()
            .map(|p| Series { x: x.clone(), y: p.iter().map(|v| 10.0 * v.max(f64::MIN_POSITIVE).log10()).collect(), label: None, kind: PlotKind::Line })
            .collect();
        it.push_figure(Figure {
            title: Some(title.into()),
            xlabel: Some(spec.freq_label().into()),
            ylabel: Some(spec.density_label().into()),
            grid: true,
            series,
            ..Default::default()
        });
        return Ok(vec![]);
    }
    let ncols = cols.len();
    let data: Vec<f64> = cols.into_iter().flatten().collect();
    Ok(vec![Value::Num(Matrix::new(nf, ncols, data)), col(spec.freqs())])
}

/// `[pxx, w] = periodogram(x, window, nfft, fs, range)`.
fn periodogram(it: &mut Interpreter, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let (nums, opts) = split_opts(a);
    crate::arity::at_most("periodogram", 4, nums.len())?;
    let x = signal(arg(&nums, 0)?)?;
    let n = x.rows;
    if n == 0 {
        return Err(Error::msg("periodogram: the signal is empty"));
    }
    let win = match nums.get(1) {
        Some(w) if !is_default(Some(w)) => {
            let w = real_vec(w, "the window")?;
            if w.len() != n {
                return Err(Error::msg(format!("periodogram: the window must be as long as the signal ({n}), got {}", w.len())));
            }
            w
        }
        _ => vec![1.0; n],
    };
    let spec = Spec { nfft: nfft_arg(nums.get(2), n)?, fs: fs_arg(nums.get(3))?, range: range_opt(&opts, x.is_real())? };
    let u: f64 = win.iter().map(|w| w * w).sum();
    let cols = (0..x.cols).map(|c| spec.density(&power(&segment_fft(&x.lane(1, c), &win, spec.nfft), u))).collect();
    psd_outputs(it, "Periodogram power spectral density estimate", &spec, cols, nargout)
}

/// Window, overlap and segment start positions of pwelch and spectrogram.
fn segments(n: usize, window: Option<&Value>, noverlap: Option<&Value>) -> Result<(Vec<f64>, usize, Vec<usize>)> {
    let win = match window {
        Some(w) if !is_default(Some(w)) => {
            let m = w.to_matrix()?;
            if m.is_scalar() { hamming(count(w, "the window length")?, false) } else { real_vec(w, "the window")? }
        }
        _ => hamming(((n as f64) / 4.5).floor().max(1.0) as usize, false),
    };
    let l = win.len();
    if l == 0 || l > n {
        return Err(Error::msg(format!("the window ({l} points) must not be longer than the signal ({n} samples)")));
    }
    let nov = match noverlap {
        Some(v) if !is_default(Some(v)) => count(v, "noverlap")?,
        _ => l / 2,
    };
    if nov >= l {
        return Err(Error::msg(format!("noverlap ({nov}) must be smaller than the window length ({l})")));
    }
    let hop = l - nov;
    let k = (n - nov) / hop;
    Ok((win, nov, (0..k).map(|i| i * hop).collect()))
}

/// `[pxx, w] = pwelch(x, window, noverlap, nfft, fs, range)`.
fn pwelch(it: &mut Interpreter, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let (nums, opts) = split_opts(a);
    crate::arity::at_most("pwelch", 5, nums.len())?;
    let x = signal(arg(&nums, 0)?)?;
    let (win, _, starts) = segments(x.rows, nums.get(1), nums.get(2))?;
    let l = win.len();
    let spec = Spec { nfft: nfft_arg(nums.get(3), l)?, fs: fs_arg(nums.get(4))?, range: range_opt(&opts, x.is_real())? };
    let u: f64 = win.iter().map(|w| w * w).sum();
    let cols = (0..x.cols)
        .map(|c| {
            let lane = x.lane(1, c);
            let mut acc = vec![0.0; spec.nfft];
            for &s in &starts {
                for (a, p) in acc.iter_mut().zip(power(&segment_fft(&lane[s..s + l], &win, spec.nfft), u)) {
                    *a += p;
                }
            }
            acc.iter_mut().for_each(|v| *v /= starts.len() as f64);
            spec.density(&acc)
        })
        .collect();
    psd_outputs(it, "Welch power spectral density estimate", &spec, cols, nargout)
}

/// `[s, f, t, p] = spectrogram(x, window, noverlap, nfft, fs)`.
fn spectrogram(it: &mut Interpreter, a: &[Value], nargout: usize) -> Result<Vec<Value>> {
    let (nums, opts) = split_opts(a);
    crate::arity::at_most("spectrogram", 5, nums.len())?;
    let x = signal(arg(&nums, 0)?)?;
    if x.cols != 1 {
        return Err(Error::msg("spectrogram: x must be a vector"));
    }
    let lane = x.lane(1, 0);
    let (win, _, starts) = segments(lane.len(), nums.get(1), nums.get(2))?;
    let l = win.len();
    let fs = fs_arg(nums.get(4))?;
    let spec = Spec { nfft: nfft_arg(nums.get(3), l)?, fs, range: range_opt(&opts, x.is_real())? };
    let u: f64 = win.iter().map(|w| w * w).sum();
    let bins = spec.bins();
    let n = spec.nfft as i64;
    let mut s = Vec::with_capacity(bins.len() * starts.len());
    let mut p = Vec::with_capacity(bins.len() * starts.len());
    for &st in &starts {
        let spectrum = segment_fft(&lane[st..st + l], &win, spec.nfft);
        s.extend(bins.iter().map(|&k| spectrum[k.rem_euclid(n) as usize]));
        p.extend(spec.density(&power(&spectrum, u)));
    }
    let rate = fs.unwrap_or(1.0);
    let t: Vec<f64> = starts.iter().map(|&st| (st as f64 + l as f64 / 2.0) / rate).collect();
    let (nf, nt) = (bins.len(), starts.len());
    if nargout == 0 {
        if nf < 2 || nt < 2 {
            return Err(Error::msg(format!("spectrogram: too few segments ({nt}) or frequencies ({nf}) to draw")).hint("use a shorter window or more overlap"));
        }
        // z[j * nt + i] is frequency j at time i
        let mut z = vec![0.0; nf * nt];
        for i in 0..nt {
            for j in 0..nf {
                z[j * nt + i] = 10.0 * p[i * nf + j].max(1e-300).log10();
            }
        }
        let field = Field { x: t, y: spec.plot_freqs(), z, kind: FieldKind::Image, levels: vec![], annotate: false, colorbar: true };
        it.push_figure(Figure {
            title: Some("Spectrogram (dB)".into()),
            xlabel: Some(if fs.is_some() { "Time (s)" } else { "Samples" }.into()),
            ylabel: Some(spec.freq_label().into()),
            layers: vec![Layer::Field(field)],
            ..Default::default()
        });
        return Ok(vec![]);
    }
    Ok(vec![
        CMat::from_c(nf, nt, s).into_value(),
        col(spec.freqs()),
        Value::Num(Matrix::row_vec(t)),
        Value::Num(Matrix::new(nf, nt, p)),
    ])
}

pub fn register(it: &mut Interpreter) {
    it.register("hann", "hann(L) — Hann (raised cosine) window of L points as a column, zero at both ends; hann(L, \"periodic\") for spectral analysis", |_, a, _| window_call("hann", &a, hann));
    it.register("hamming", "hamming(L) — Hamming window of L points as a column; hamming(L, \"periodic\")", |_, a, _| window_call("hamming", &a, hamming));
    it.register("blackman", "blackman(L) — Blackman window of L points as a column (low side lobes); blackman(L, \"periodic\")", |_, a, _| window_call("blackman", &a, blackman));
    it.register("rectwin", "rectwin(L) — rectangular window: a column of L ones", |_, a, _| Ok(vec![col(vec![1.0; count(arg(&a, 0)?, "the window length")?])]));
    it.register("kaiser", "kaiser(L, beta) — Kaiser window of L points as a column; larger beta (default 0.5) gives lower side lobes and a wider main lobe", |_, a, _| {
        let l = count(arg(&a, 0)?, "the window length")?;
        let beta = match a.get(1) {
            Some(b) => b.as_scalar()?,
            None => 0.5,
        };
        if l == 0 {
            return Ok(vec![Value::Num(Matrix::zeros(0, 1))]);
        }
        Ok(vec![col(kaiser(l, beta))])
    });
    it.register(
        "periodogram",
        "[pxx, w] = periodogram(x) — power spectral density estimate from the FFT of the whole signal.\n  periodogram(x, window, nfft, fs): window as long as x ([] for rectangular), nfft points (default max(256, next power of 2)),\n  f in Hz with fs. Real signals give a one-sided spectrum; options \"twosided\" and \"centered\". Without outputs it plots in dB.",
        |it, a, nargout| periodogram(it, &a, nargout),
    );
    it.register(
        "pwelch",
        "[pxx, w] = pwelch(x) — Welch's power spectral density estimate: averaged periodograms of overlapping windowed segments.\n  pwelch(x, window, noverlap, nfft, fs): window length or vector (default: Hamming, 8 segments with 50% overlap).\n  Options \"twosided\" and \"centered\"; without outputs it plots in dB.",
        |it, a, nargout| pwelch(it, &a, nargout),
    );
    it.register(
        "spectrogram",
        "[s, f, t, p] = spectrogram(x, window, noverlap, nfft, fs) — short-time Fourier transform: one column of s per segment,\n  f frequencies, t segment centres, p power spectral density. Defaults as for pwelch.\n  Without outputs it draws the spectrogram in dB (time across, frequency up).",
        |it, a, nargout| spectrogram(it, &a, nargout),
    );
}
