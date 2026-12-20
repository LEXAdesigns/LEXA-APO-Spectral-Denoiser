use std::f32::consts::PI;
use crate::fft::{Complex, FftPlan};

pub const NUM_PARAMS: usize = 7;
pub const PARAM_LATENCY: usize = 0;
pub const PARAM_REDUCTION: usize = 1;
pub const PARAM_FLOOR: usize = 2;
pub const PARAM_THRESHOLD: usize = 3;
pub const PARAM_SMOOTHING: usize = 4;
pub const PARAM_HPF: usize = 5;
pub const PARAM_BYPASS: usize = 6;

pub const PROFILE_FFT_SIZE: usize = 4096;
pub const PROFILE_BINS: usize = PROFILE_FFT_SIZE / 2 + 1; // 2049
pub const PROFILE_HOP: usize = PROFILE_FFT_SIZE / 4; // 1024
pub const SPECTRUM_BARS: usize = 128;

pub const MAX_WIN: usize = 2048;
pub const MAX_FFT: usize = 4096;
pub const MAX_BINS: usize = MAX_FFT / 2 + 1;
pub const OUT_CAP: usize = 8192; // >= MAX_WIN * 2, power of 2

pub const CHUNK_MAGIC: &[u8; 4] = b"ASDN";
pub const CHUNK_VERSION: u32 = 1;
pub const CHUNK_SIZE: usize = 4 + 4 + 8 + 4 + NUM_PARAMS * 4 + 4 + 4 + PROFILE_BINS * 4; // 8252 bytes

pub const MIN_PROFILE_DB: f32 = -150.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LatencyMode {
    Low = 0,      // W=512,  H=128, N=1024 -> 10.67 ms @ 48 kHz
    Balanced = 1, // W=1024, H=256, N=2048 -> 21.33 ms @ 48 kHz
    High = 2,     // W=2048, H=512, N=4096 -> 42.67 ms @ 48 kHz
}

impl LatencyMode {
    #[inline]
    pub fn from_param(v: f32) -> Self {
        if v < 0.25 {
            Self::Low
        } else if v < 0.75 {
            Self::Balanced
        } else {
            Self::High
        }
    }

    #[inline]
    pub fn to_param(self) -> f32 {
        match self {
            Self::Low => 0.0,
            Self::Balanced => 0.5,
            Self::High => 1.0,
        }
    }

    #[inline]
    pub fn win_size(self) -> usize {
        match self {
            Self::Low => 512,
            Self::Balanced => 1024,
            Self::High => 2048,
        }
    }

    #[inline]
    pub fn hop_size(self) -> usize {
        self.win_size() / 4
    }

    #[inline]
    pub fn fft_size(self) -> usize {
        self.win_size() * 2
    }

    #[inline]
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low (10.7 ms)",
            Self::Balanced => "Balanced (21.3 ms)",
            Self::High => "High (42.7 ms)",
        }
    }
}

pub fn default_params() -> [f32; NUM_PARAMS] {
    [
        0.5,          // Latency: Balanced (21.3 ms)
        0.85,         // Reduction: 85%
        0.40,         // Floor: -36 dB (-60 + 0.40*60)
        15.0 / 36.0,  // Threshold: +3 dB (-12 + v*36)
        0.65,         // Smoothing: 65%
        1.0,          // HPF 80Hz: On
        0.0,          // Bypass: Off
    ]
}

#[inline]
pub fn param_floor_db(v: f32) -> f32 {
    -60.0 + v.clamp(0.0, 1.0) * 60.0
}

#[inline]
pub fn param_threshold_db(v: f32) -> f32 {
    -12.0 + v.clamp(0.0, 1.0) * 36.0
}

#[inline]
pub fn param_name(idx: usize) -> &'static str {
    match idx {
        PARAM_LATENCY => "Latency",
        PARAM_REDUCTION => "Reduct.",
        PARAM_FLOOR => "Floor",
        PARAM_THRESHOLD => "Thresh.",
        PARAM_SMOOTHING => "Smooth.",
        PARAM_HPF => "HPF 80",
        PARAM_BYPASS => "Bypass",
        _ => "Unknown",
    }
}

#[inline]
pub fn param_display(idx: usize, v: f32) -> String {
    match idx {
        PARAM_LATENCY => LatencyMode::from_param(v).label().to_string(),
        PARAM_REDUCTION => format!("{:.0}%", v.clamp(0.0, 1.0) * 100.0),
        PARAM_FLOOR => format!("{:.1} dB", param_floor_db(v)),
        PARAM_THRESHOLD => format!("{:+.1} dB", param_threshold_db(v)),
        PARAM_SMOOTHING => format!("{:.0}%", v.clamp(0.0, 1.0) * 100.0),
        PARAM_HPF => if v >= 0.5 { "On".to_string() } else { "Off".to_string() },
        PARAM_BYPASS => if v >= 0.5 { "On".to_string() } else { "Off".to_string() },
        _ => String::new(),
    }
}

#[inline]
pub fn db_to_lin_pow(db: f32) -> f32 {
    10.0f32.powf(db * 0.1)
}

#[inline]
pub fn db_to_lin_amp(db: f32) -> f32 {
    10.0f32.powf(db * 0.05)
}

#[inline]
pub fn lin_pow_to_db(p: f32) -> f32 {
    if p <= 1e-15 {
        MIN_PROFILE_DB
    } else {
        (10.0 * p.log10()).max(MIN_PROFILE_DB)
    }
}

#[inline]
pub fn bar_freq_hz(bar: usize, num_bars: usize) -> f32 {
    let min_f = 50.0f32;
    let max_f = 20000.0f32;
    let t = (bar as f32) / ((num_bars.saturating_sub(1)).max(1) as f32);
    min_f * (max_f / min_f).powf(t)
}

/// Serializable VST2 state chunk ("ASDN" v1).
#[derive(Clone)]
pub struct StateChunk {
    pub capture_timestamp_ms: u64,
    pub sample_rate: f32,
    pub params: [f32; NUM_PARAMS],
    pub profile_valid: bool,
    pub profile_db: Box<[f32; PROFILE_BINS]>,
}

impl Default for StateChunk {
    fn default() -> Self {
        Self {
            capture_timestamp_ms: 0,
            sample_rate: 48000.0,
            params: default_params(),
            profile_valid: false,
            profile_db: Box::new([MIN_PROFILE_DB; PROFILE_BINS]),
        }
    }
}

impl StateChunk {
    pub fn serialize(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(CHUNK_SIZE);
        out.extend_from_slice(CHUNK_MAGIC);
        out.extend_from_slice(&CHUNK_VERSION.to_le_bytes());
        out.extend_from_slice(&self.capture_timestamp_ms.to_le_bytes());
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        for &p in &self.params {
            out.extend_from_slice(&p.to_le_bytes());
        }
        out.extend_from_slice(&(if self.profile_valid { 1u32 } else { 0u32 }).to_le_bytes());
        out.extend_from_slice(&(PROFILE_BINS as u32).to_le_bytes());
        for &v in self.profile_db.iter() {
            out.extend_from_slice(&v.to_le_bytes());
        }
        debug_assert_eq!(out.len(), CHUNK_SIZE);
        out
    }

    pub fn deserialize(data: &[u8]) -> Option<Self> {
        if data.len() < CHUNK_SIZE {
            return None;
        }
        if &data[0..4] != CHUNK_MAGIC {
            return None;
        }
        let mut off = 4;
        let read_u32 = |o: &mut usize| -> u32 {
            let v = u32::from_le_bytes(data[*o..*o + 4].try_into().unwrap());
            *o += 4;
            v
        };
        let read_u64 = |o: &mut usize| -> u64 {
            let v = u64::from_le_bytes(data[*o..*o + 8].try_into().unwrap());
            *o += 8;
            v
        };
        let read_f32 = |o: &mut usize| -> f32 {
            let v = f32::from_le_bytes(data[*o..*o + 4].try_into().unwrap());
            *o += 4;
            v
        };

        let version = read_u32(&mut off);
        if version != CHUNK_VERSION {
            return None;
        }
        let capture_timestamp_ms = read_u64(&mut off);
        let sample_rate = read_f32(&mut off);
        if !sample_rate.is_finite() || sample_rate < 8000.0 || sample_rate > 384000.0 {
            return None;
        }
        let mut params = [0.0f32; NUM_PARAMS];
        for p in &mut params {
            let v = read_f32(&mut off);
            *p = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        }
        let profile_valid = read_u32(&mut off) != 0;
        let num_bins = read_u32(&mut off) as usize;
        if num_bins != PROFILE_BINS {
            return None;
        }
        let mut profile_db = Box::new([MIN_PROFILE_DB; PROFILE_BINS]);
        for slot in profile_db.iter_mut() {
            let v = read_f32(&mut off);
            *slot = if v.is_finite() {
                v.clamp(MIN_PROFILE_DB, 24.0)
            } else {
                MIN_PROFILE_DB
            };
        }
        Some(Self {
            capture_timestamp_ms,
            sample_rate,
            params,
            profile_valid,
            profile_db,
        })
    }
}

/// Build a canonical 2049-bin noise power profile (in dB) from interleaved or mono PCM.
/// Skips the initial 200 ms, rejects outlier transient frames (> 2.2x median energy),
/// and takes the 85th percentile normalized power per bin.
/// Returns `(profile_db, kept_frames, total_frames)`.
pub fn build_profile_with_stats(
    pcm_l: &[f32],
    pcm_r: Option<&[f32]>,
    sample_rate: f32,
) -> Option<(Box<[f32; PROFILE_BINS]>, usize, usize)> {
    let skip = ((sample_rate * 0.20) as usize).min(pcm_l.len() / 4);
    let len = match pcm_r {
        Some(r) => pcm_l.len().min(r.len()),
        None => pcm_l.len(),
    };
    if len <= skip + PROFILE_FFT_SIZE {
        return None;
    }

    let plan = FftPlan::new(PROFILE_FFT_SIZE);
    let mut win = vec![0.0f32; PROFILE_FFT_SIZE];
    let mut sum_w2 = 0.0f32;
    for (n, w) in win.iter_mut().enumerate() {
        let val = 0.5 * (1.0 - (2.0 * PI * (n as f32) / (PROFILE_FFT_SIZE as f32)).cos());
        *w = val;
        sum_w2 += val * val;
    }
    let inv_sum_w2 = 1.0 / sum_w2.max(1e-12);

    let mut frame_powers: Vec<Vec<f32>> = Vec::new();
    let mut frame_energies: Vec<f32> = Vec::new();
    let mut buf_l = vec![Complex::default(); PROFILE_FFT_SIZE];
    let mut buf_r = vec![Complex::default(); PROFILE_FFT_SIZE];

    let mut pos = skip;
    while pos + PROFILE_FFT_SIZE <= len {
        for i in 0..PROFILE_FFT_SIZE {
            buf_l[i] = Complex::new(pcm_l[pos + i] * win[i], 0.0);
        }
        plan.fft(&mut buf_l);

        let mut p_vec = vec![0.0f32; PROFILE_BINS];
        let mut energy = 0.0f32;

        if let Some(r) = pcm_r {
            for i in 0..PROFILE_FFT_SIZE {
                buf_r[i] = Complex::new(r[pos + i] * win[i], 0.0);
            }
            plan.fft(&mut buf_r);
            for k in 0..PROFILE_BINS {
                let p = 0.5 * (buf_l[k].norm_sq() + buf_r[k].norm_sq()) * inv_sum_w2;
                p_vec[k] = p;
                energy += p;
            }
        } else {
            for k in 0..PROFILE_BINS {
                let p = buf_l[k].norm_sq() * inv_sum_w2;
                p_vec[k] = p;
                energy += p;
            }
        }

        frame_energies.push(energy);
        frame_powers.push(p_vec);
        pos += PROFILE_HOP;
    }

    if frame_powers.is_empty() {
        return None;
    }

    let total_frames = frame_powers.len();

    // Outlier rejection: drop frames > 2.2 * median energy (e.g., accidental mic bump, cough, footsteps, distant voice)
    let mut sorted_e = frame_energies.clone();
    sorted_e.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median_e = sorted_e[sorted_e.len() / 2];
    let max_allowed_e = if median_e > 0.0 {
        median_e * 2.2
    } else {
        f32::MAX
    };

    let kept: Vec<&Vec<f32>> = frame_powers
        .iter()
        .zip(frame_energies.iter())
        .filter(|(_, &e)| e <= max_allowed_e)
        .map(|(v, _)| v)
        .collect();
    let active: Vec<&Vec<f32>> = if kept.len() >= 4 {
        kept
    } else {
        frame_powers.iter().collect()
    };
    let kept_frames = active.len();

    let mut profile = Box::new([MIN_PROFILE_DB; PROFILE_BINS]);
    let mut col = Vec::with_capacity(active.len());
    let pct_idx = ((active.len() as f32) * 0.85).floor() as usize;
    let pct_idx = pct_idx.min(active.len() - 1);

    for k in 0..PROFILE_BINS {
        col.clear();
        for f in &active {
            col.push(f[k]);
        }
        col.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let p85 = col[pct_idx];
        profile[k] = lin_pow_to_db(p85);
    }

    Some((profile, kept_frames, total_frames))
}

pub fn build_profile_from_pcm(
    pcm_l: &[f32],
    pcm_r: Option<&[f32]>,
    sample_rate: f32,
) -> Option<Box<[f32; PROFILE_BINS]>> {
    build_profile_with_stats(pcm_l, pcm_r, sample_rate).map(|(p, _, _)| p)
}

/// Helper to compute 128 log-spaced spectrum bars (in dB) from a PCM chunk (used during GUI capture).
pub fn compute_spectrum_bars_from_pcm(
    pcm_l: &[f32],
    pcm_r: Option<&[f32]>,
    sample_rate: f32,
    out_bars_db: &mut [f32; SPECTRUM_BARS],
) {
    let n = 1024usize;
    let len = match pcm_r {
        Some(r) => pcm_l.len().min(r.len()),
        None => pcm_l.len(),
    };
    if len < n {
        return;
    }
    let start = len - n;
    let plan = FftPlan::new(n);
    let mut buf = vec![Complex::default(); n];
    let mut sum_w2 = 0.0f32;
    for i in 0..n {
        let w = 0.5 * (1.0 - (2.0 * PI * (i as f32) / (n as f32)).cos());
        let s = match pcm_r {
            Some(r) => 0.5 * (pcm_l[start + i] + r[start + i]),
            None => pcm_l[start + i],
        };
        buf[i] = Complex::new(s * w, 0.0);
        sum_w2 += w * w;
    }
    plan.fft(&mut buf);
    let inv_sum_w2 = 1.0 / sum_w2.max(1e-12);
    let bins = n / 2 + 1;
    for (bar, slot) in out_bars_db.iter_mut().enumerate() {
        let f = bar_freq_hz(bar, SPECTRUM_BARS);
        let b_f = (f * (n as f32) / sample_rate).clamp(0.0, (bins - 1) as f32);
        let b0 = b_f.floor() as usize;
        let b1 = (b0 + 1).min(bins - 1);
        let frac = b_f - (b0 as f32);
        let p = (1.0 - frac) * buf[b0].norm_sq() * inv_sum_w2
            + frac * buf[b1].norm_sq() * inv_sum_w2;
        *slot = lin_pow_to_db(p).clamp(-100.0, 0.0);
    }
}

/// 2nd-order RBJ Butterworth high-pass biquad (zero latency).
#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn set_highpass(&mut self, freq: f32, sample_rate: f32) {
        let f = freq.clamp(10.0, sample_rate * 0.45);
        let w0 = 2.0 * PI * f / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let alpha = sin_w0 / (2.0 * q);
        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 + cos_w0) * 0.5) / a0;
        self.b1 = (-(1.0 + cos_w0)) / a0;
        self.b2 = ((1.0 + cos_w0) * 0.5) / a0;
        self.a1 = (-2.0 * cos_w0) / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    #[inline]
    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Fast zero-allocation approximation of the exponential integral E1(v)
/// using Abramowitz & Stegun 5.1.53 (v <= 1) and 5.1.56 (v > 1).
#[inline]
fn exp_integral_e1(v: f32) -> f32 {
    let x = (v as f64).clamp(1e-6, 30.0);
    let res = if x <= 1.0 {
        -x.ln()
            + (-0.57721566
                + x * (0.99999193
                    + x * (-0.24991055
                        + x * (0.05519968 + x * (-0.00976004 + x * 0.00107857)))))
    } else {
        let num =
            (((x + 8.5733287401) * x + 18.0590169730) * x + 8.6347608925) * x + 0.2677737343;
        let den =
            (((x + 9.5733223454) * x + 25.6329561486) * x + 21.0996530827) * x + 3.9584969228;
        ((-x).exp() / x) * (num / den)
    };
    res.max(0.0) as f32
}

/// Preallocated real-time spectral denoiser (zero allocations in `process_block`).
pub struct SpectralDenoiser {
    sample_rate: f32,
    mode: LatencyMode,
    win_size: usize,
    hop_size: usize,
    fft_size: usize,
    num_bins: usize,
    inv_sum_w2: f32,

    fft_low: FftPlan,      // 1024
    fft_balanced: FftPlan, // 2048
    fft_high: FftPlan,     // 4096

    win_low: Vec<f32>,
    win_balanced: Vec<f32>,
    win_high: Vec<f32>,

    in_ring_l: Vec<f32>,
    in_ring_r: Vec<f32>,
    out_ring_l: Vec<f32>,
    out_ring_r: Vec<f32>,
    in_pos: usize,
    out_pos: usize,
    hop_counter: usize,

    fft_buf_l: Vec<Complex>,
    fft_buf_r: Vec<Complex>,
    power_buf: Vec<f32>,
    prev_gain: Vec<f32>,
    prev_applied_gain: Vec<f32>,
    prev_gamma: Vec<f32>,
    gain_raw: Vec<f32>,
    gain_smooth: Vec<f32>,
    erb_radius: Vec<usize>,

    profile_valid: bool,
    profile_db: Box<[f32; PROFILE_BINS]>, // canonical 2049-bin dB profile
    mapped_noise_pow: Vec<f32>,           // active num_bins linear power

    hpf_l: Biquad,
    hpf_r: Biquad,

    live_spectrum_db: [f32; SPECTRUM_BARS],
}

fn make_periodic_hann(size: usize) -> (Vec<f32>, f32) {
    let mut w = vec![0.0f32; size];
    let mut sum_sq = 0.0f32;
    for (n, slot) in w.iter_mut().enumerate() {
        let v = 0.5 * (1.0 - (2.0 * PI * (n as f32) / (size as f32)).cos());
        *slot = v;
        sum_sq += v * v;
    }
    (w, 1.0 / sum_sq.max(1e-12))
}

impl SpectralDenoiser {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let (win_low, _) = make_periodic_hann(LatencyMode::Low.win_size());
        let (win_balanced, _) = make_periodic_hann(LatencyMode::Balanced.win_size());
        let (win_high, _) = make_periodic_hann(LatencyMode::High.win_size());

        let mut hpf_l = Biquad::default();
        let mut hpf_r = Biquad::default();
        hpf_l.set_highpass(80.0, sr);
        hpf_r.set_highpass(80.0, sr);

        let mut s = Self {
            sample_rate: sr,
            mode: LatencyMode::Balanced,
            win_size: LatencyMode::Balanced.win_size(),
            hop_size: LatencyMode::Balanced.hop_size(),
            fft_size: LatencyMode::Balanced.fft_size(),
            num_bins: LatencyMode::Balanced.fft_size() / 2 + 1,
            inv_sum_w2: 1.0,
            fft_low: FftPlan::new(LatencyMode::Low.fft_size()),
            fft_balanced: FftPlan::new(LatencyMode::Balanced.fft_size()),
            fft_high: FftPlan::new(LatencyMode::High.fft_size()),
            win_low,
            win_balanced,
            win_high,
            in_ring_l: vec![0.0f32; MAX_WIN],
            in_ring_r: vec![0.0f32; MAX_WIN],
            out_ring_l: vec![0.0f32; OUT_CAP],
            out_ring_r: vec![0.0f32; OUT_CAP],
            in_pos: 0,
            out_pos: 0,
            hop_counter: 0,
            fft_buf_l: vec![Complex::default(); MAX_FFT],
            fft_buf_r: vec![Complex::default(); MAX_FFT],
            power_buf: vec![0.0f32; MAX_BINS],
            prev_gain: vec![1.0f32; MAX_BINS],
            prev_applied_gain: vec![1.0f32; MAX_BINS],
            prev_gamma: vec![1.0f32; MAX_BINS],
            gain_raw: vec![1.0f32; MAX_BINS],
            gain_smooth: vec![1.0f32; MAX_BINS],
            erb_radius: vec![1usize; MAX_BINS],
            profile_valid: false,
            profile_db: Box::new([MIN_PROFILE_DB; PROFILE_BINS]),
            mapped_noise_pow: vec![0.0f32; MAX_BINS],
            hpf_l,
            hpf_r,
            live_spectrum_db: [-100.0f32; SPECTRUM_BARS],
        };
        s.apply_mode(LatencyMode::Balanced);
        s
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8000.0);
        if (sr - self.sample_rate).abs() > 0.5 {
            self.sample_rate = sr;
            self.hpf_l.set_highpass(80.0, sr);
            self.hpf_r.set_highpass(80.0, sr);
            self.rebuild_erb_radii();
            self.reset();
        }
    }

    pub fn set_latency_mode(&mut self, mode: LatencyMode) {
        if mode != self.mode {
            self.apply_mode(mode);
        }
    }

    #[inline]
    pub fn latency_samples(&self) -> usize {
        self.win_size
    }

    fn apply_mode(&mut self, mode: LatencyMode) {
        self.mode = mode;
        self.win_size = mode.win_size();
        self.hop_size = mode.hop_size();
        self.fft_size = mode.fft_size();
        self.num_bins = self.fft_size / 2 + 1;
        let sum_w2 = 0.375 * (self.win_size as f32);
        self.inv_sum_w2 = 1.0 / sum_w2.max(1e-12);
        self.rebuild_erb_radii();
        self.remap_profile();
        self.reset();
    }

    fn rebuild_erb_radii(&mut self) {
        let bin_hz = (self.sample_rate / (self.fft_size as f32)).max(1e-3);
        let max_r = match self.mode {
            LatencyMode::Low => 12usize,
            LatencyMode::Balanced => 14usize,
            LatencyMode::High => 16usize,
        };
        for k in 0..self.num_bins {
            let f = (k as f32) * bin_hz;
            let erb_hz = 24.7 * (4.37 * (f / 1000.0) + 1.0);
            let raw_r = (0.28 * erb_hz / bin_hz).round() as usize;
            self.erb_radius[k] = if f < 500.0 {
                raw_r.clamp(1, 2)
            } else {
                raw_r.clamp(1, max_r)
            };
        }
    }

    pub fn reset(&mut self) {
        self.in_ring_l.fill(0.0);
        self.in_ring_r.fill(0.0);
        self.out_ring_l.fill(0.0);
        self.out_ring_r.fill(0.0);
        self.in_pos = 0;
        self.out_pos = 0;
        self.hop_counter = 0;
        self.prev_gain.fill(1.0);
        self.prev_applied_gain.fill(1.0);
        self.prev_gamma.fill(1.0);
        self.gain_raw.fill(1.0);
        self.gain_smooth.fill(1.0);
        self.hpf_l.reset();
        self.hpf_r.reset();
    }

    pub fn set_profile(&mut self, valid: bool, profile_db: &[f32; PROFILE_BINS]) {
        self.profile_valid = valid;
        self.profile_db.copy_from_slice(profile_db);
        self.remap_profile();
        self.prev_gain.fill(1.0);
        self.prev_applied_gain.fill(1.0);
        self.prev_gamma.fill(1.0);
    }

    fn remap_profile(&mut self) {
        // Linearly interpolate the canonical 2049-bin profile (in dB) to the active FFT bin count.
        let src_max = (PROFILE_BINS - 1) as f32;
        let dst_max = (self.num_bins - 1) as f32;
        for k in 0..self.num_bins {
            let pos = (k as f32) * src_max / dst_max;
            let i0 = pos.floor() as usize;
            let i1 = (i0 + 1).min(PROFILE_BINS - 1);
            let frac = pos - (i0 as f32);
            let db = (1.0 - frac) * self.profile_db[i0] + frac * self.profile_db[i1];
            self.mapped_noise_pow[k] = if self.profile_valid {
                db_to_lin_pow(db).max(1e-18)
            } else {
                0.0
            };
        }
    }

    #[inline]
    pub fn live_spectrum_db(&self) -> &[f32; SPECTRUM_BARS] {
        &self.live_spectrum_db
    }

    /// Process a stereo block in-place (or from in->out). Zero allocations.
    pub fn process_block(
        &mut self,
        in_l: &[f32],
        in_r: &[f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
        params: &[f32; NUM_PARAMS],
        capture_bypass: bool,
    ) {
        let frames = in_l.len().min(in_r.len()).min(out_l.len()).min(out_r.len());
        let mode = LatencyMode::from_param(params[PARAM_LATENCY]);
        if mode != self.mode {
            self.apply_mode(mode);
        }

        let bypass = params[PARAM_BYPASS] >= 0.5;
        let hpf_on = params[PARAM_HPF] >= 0.5 && !bypass && !capture_bypass;
        let apply_denoise = self.profile_valid && !bypass && !capture_bypass;

        let reduction = params[PARAM_REDUCTION].clamp(0.0, 1.0);
        let floor_lin = db_to_lin_amp(param_floor_db(params[PARAM_FLOOR]));
        let thresh_pow = db_to_lin_pow(param_threshold_db(params[PARAM_THRESHOLD]));
        let smoothing = params[PARAM_SMOOTHING].clamp(0.0, 1.0);

        let w = self.win_size;
        let h = self.hop_size;
        let out_mask = OUT_CAP - 1;

        for i in 0..frames {
            let mut xl = in_l[i];
            let mut xr = in_r[i];
            if !xl.is_finite() { xl = 0.0; }
            if !xr.is_finite() { xr = 0.0; }

            if hpf_on {
                xl = self.hpf_l.process(xl);
                xr = self.hpf_r.process(xr);
            }

            // Store into sliding input ring of length `w`
            self.in_ring_l[self.in_pos] = xl;
            self.in_ring_r[self.in_pos] = xr;
            self.in_pos += 1;
            if self.in_pos == w {
                self.in_pos = 0;
            }

            // Read delayed sample (exact delay = `w` samples) and clear accumulator
            let ol = self.out_ring_l[self.out_pos];
            let or = self.out_ring_r[self.out_pos];
            self.out_ring_l[self.out_pos] = 0.0;
            self.out_ring_r[self.out_pos] = 0.0;
            out_l[i] = ol;
            out_r[i] = or;

            self.out_pos = (self.out_pos + 1) & out_mask;
            self.hop_counter += 1;

            if self.hop_counter == h {
                self.hop_counter = 0;
                self.process_hop(
                    apply_denoise,
                    reduction,
                    floor_lin,
                    thresh_pow,
                    smoothing,
                );
            }
        }
    }

    fn process_hop(
        &mut self,
        apply_denoise: bool,
        reduction: f32,
        floor_lin: f32,
        thresh_pow: f32,
        smoothing: f32,
    ) {
        let w = self.win_size;
        let n = self.fft_size;
        let bins = self.num_bins;
        let out_mask = OUT_CAP - 1;
        let (plan, win) = match self.mode {
            LatencyMode::Low => (&self.fft_low, &self.win_low),
            LatencyMode::Balanced => (&self.fft_balanced, &self.win_balanced),
            LatencyMode::High => (&self.fft_high, &self.win_high),
        };

        // Load latest `w` samples starting from `self.in_pos` (oldest sample)
        let mut r_idx = self.in_pos;
        for j in 0..w {
            let wj = win[j];
            self.fft_buf_l[j] = Complex::new(self.in_ring_l[r_idx] * wj, 0.0);
            self.fft_buf_r[j] = Complex::new(self.in_ring_r[r_idx] * wj, 0.0);
            r_idx += 1;
            if r_idx == w {
                r_idx = 0;
            }
        }
        // Zero-pad tail [w..n]
        for j in w..n {
            self.fft_buf_l[j] = Complex::default();
            self.fft_buf_r[j] = Complex::default();
        }

        let buf_l = &mut self.fft_buf_l[..n];
        let buf_r = &mut self.fft_buf_r[..n];
        plan.fft(buf_l);
        plan.fft(buf_r);

        // Compute stereo-linked normalized bin power
        let inv_sum_w2 = self.inv_sum_w2;
        for k in 0..bins {
            let p = 0.5 * (buf_l[k].norm_sq() + buf_r[k].norm_sq()) * inv_sum_w2;
            self.power_buf[k] = p;
        }

        // Update smoothed 128-bar live spectrum snapshot for GUI
        let sr = self.sample_rate;
        let nf = n as f32;
        let max_bin = (bins - 1) as f32;
        for bar in 0..SPECTRUM_BARS {
            let f = bar_freq_hz(bar, SPECTRUM_BARS);
            let bf = (f * nf / sr).clamp(0.0, max_bin);
            let b0 = bf.floor() as usize;
            let b1 = (b0 + 1).min(bins - 1);
            let frac = bf - (b0 as f32);
            let p = (1.0 - frac) * self.power_buf[b0] + frac * self.power_buf[b1];
            let db = lin_pow_to_db(p).clamp(-100.0, 0.0);
            let prev = self.live_spectrum_db[bar];
            let c = if db > prev { 0.45 } else { 0.12 };
            self.live_spectrum_db[bar] = prev + c * (db - prev);
        }

        if apply_denoise && reduction > 1e-4 {
            // 1. Time-anchored Decision-Directed alpha
            let hop_dt = (self.hop_size as f32) / self.sample_rate;
            let tau_dd = 0.040 * 4.5f32.powf(smoothing); // 40 ms .. 180 ms (log scale)
            let alpha = (-hop_dt / tau_dd).exp().clamp(0.85, 0.992);

            // 2. Ephraim-Malah Log-MMSE gain estimate (independent of `reduction`)
            for k in 0..bins {
                let n_eff = (self.mapped_noise_pow[k] * thresh_pow).max(1e-18);
                let gamma = (self.power_buf[k] / n_eff).clamp(0.0, 1.0e6);
                let g_prev = self.prev_gain[k];
                let xi = (alpha * (g_prev * g_prev * self.prev_gamma[k])
                    + (1.0 - alpha) * (gamma - 1.0).max(0.0))
                .max(1e-3);
                let xi_ratio = xi / (1.0 + xi);
                // Clamp gamma >= 1.0 inside E1 argument so Log-MMSE stays monotonic on silence
                let v = (xi_ratio * gamma.max(1.0)).clamp(1e-6, 30.0);
                let g_mmse = (xi_ratio * (0.5 * exp_integral_e1(v)).exp()).clamp(floor_lin, 1.0);
                self.gain_raw[k] = g_mmse;
                self.prev_gamma[k] = gamma;
            }

            // 3. Psychoacoustic ERB-like triangular frequency smoothing (zero allocations)
            let freq_mix = 0.25 + 0.75 * smoothing;
            let one_minus_mix = 1.0 - freq_mix;
            for k in 0..bins {
                let r = self.erb_radius[k];
                let lo = k.saturating_sub(r);
                let hi = (k + r).min(bins - 1);
                let mut sum = 0.0f32;
                let mut wsum = 0.0f32;
                for j in lo..=hi {
                    let wt = (r + 1 - k.abs_diff(j)) as f32;
                    sum += self.gain_raw[j] * wt;
                    wsum += wt;
                }
                let g_erb = sum / wsum.max(1e-12);
                self.gain_smooth[k] = self.gain_raw[k] * one_minus_mix + g_erb * freq_mix;
            }

            // 4. Single `reduction` application + asymmetric Attack/Release smoothing
            let tau_attack = 0.006 + 0.006 * smoothing;  // 6 ms .. 12 ms
            let tau_release = 0.025 + 0.070 * smoothing; // 25 ms .. 95 ms
            let c_attack = 1.0 - (-hop_dt / tau_attack).exp();
            let c_release = 1.0 - (-hop_dt / tau_release).exp();

            for k in 0..bins {
                let g_target = self.gain_smooth[k]
                    .clamp(floor_lin, 1.0)
                    .powf(reduction)
                    .clamp(floor_lin, 1.0);
                let prev_app = self.prev_applied_gain[k];
                let coeff = if g_target > prev_app { c_attack } else { c_release };
                let g = (prev_app + coeff * (g_target - prev_app)).clamp(floor_lin, 1.0);
                self.prev_applied_gain[k] = g;
                self.prev_gain[k] = g;

                buf_l[k].re *= g;
                buf_l[k].im *= g;
                buf_r[k].re *= g;
                buf_r[k].im *= g;
                if k > 0 && k < n / 2 {
                    let mirror = n - k;
                    buf_l[mirror].re *= g;
                    buf_l[mirror].im *= g;
                    buf_r[mirror].re *= g;
                    buf_r[mirror].im *= g;
                }
            }
        }

        plan.ifft(buf_l);
        plan.ifft(buf_r);

        // Synthesis window + overlap-add with exact COLA factor (1.0 / 1.5)
        // Starting at `self.out_pos` aligns frame index 0 with input time t - W
        // so output delay is exactly `W` samples.
        let ola_scale = 1.0 / 1.5;
        let base = self.out_pos;
        for j in 0..w {
            let ws = win[j] * ola_scale;
            let idx = (base + j) & out_mask;
            self.out_ring_l[idx] += buf_l[j].re * ws;
            self.out_ring_r[idx] += buf_r[j].re * ws;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lcg(u64);
    impl Lcg {
        fn next_f32(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 40) as f32) / ((1u32 << 24) as f32) * 2.0 - 1.0
        }
    }

    fn rms_db(sig: &[f32]) -> f32 {
        let sum: f64 = sig.iter().map(|&x| (x as f64) * (x as f64)).sum();
        let rms = (sum / sig.len().max(1) as f64).sqrt() as f32;
        if rms <= 1e-12 { -240.0 } else { 20.0 * rms.log10() }
    }

    fn goertzel_amp(sig: &[f32], freq: f32, sr: f32) -> f32 {
        let n = sig.len();
        let w = 2.0 * std::f64::consts::PI * (freq as f64) / (sr as f64);
        let cos_w = w.cos();
        let sin_w = w.sin();
        let mut re = 0.0f64;
        let mut im = 0.0f64;
        for (i, &x) in sig.iter().enumerate() {
            let win = 0.5 * (1.0 - (2.0 * std::f64::consts::PI * (i as f64) / (n as f64)).cos());
            let v = (x as f64) * win;
            let theta = w * (i as f64);
            re += v * theta.cos();
            im -= v * theta.sin();
        }
        let _ = (cos_w, sin_w);
        let mag = (re * re + im * im).sqrt();
        (mag * 4.0 / (n as f64)) as f32
    }

    #[test]
    fn unity_ola_reconstruction_all_modes() {
        let sr = 48000.0;
        for &mode in &[LatencyMode::Low, LatencyMode::Balanced, LatencyMode::High] {
            for &block in &[480usize, 512usize] {
                let mut dsp = SpectralDenoiser::new(sr);
                let mut params = default_params();
                params[PARAM_LATENCY] = mode.to_param();
                params[PARAM_HPF] = 0.0;
                params[PARAM_BYPASS] = 1.0;

                let total = 16384;
                let input: Vec<f32> = (0..total)
                    .map(|i| {
                        let t = i as f32 / sr;
                        0.4 * (2.0 * PI * 440.0 * t).sin() + 0.3 * (2.0 * PI * 1730.0 * t).cos()
                    })
                    .collect();
                let mut out_l = vec![0.0f32; total];
                let mut out_r = vec![0.0f32; total];

                let mut pos = 0;
                while pos < total {
                    let end = (pos + block).min(total);
                    dsp.process_block(
                        &input[pos..end],
                        &input[pos..end],
                        &mut out_l[pos..end],
                        &mut out_r[pos..end],
                        &params,
                        false,
                    );
                    pos = end;
                }

                let delay = mode.win_size();
                assert_eq!(dsp.latency_samples(), delay);
                let mut max_err = 0.0f32;
                for i in (delay + 256)..total {
                    let err = (out_l[i] - input[i - delay]).abs();
                    if err > max_err {
                        max_err = err;
                    }
                    let err_r = (out_r[i] - input[i - delay]).abs();
                    if err_r > max_err {
                        max_err = err_r;
                    }
                }
                assert!(
                    max_err < 1e-4,
                    "OLA mismatch mode={mode:?} block={block} max_err={max_err}"
                );
            }
        }
    }

    #[test]
    fn suppresses_fan_noise_and_preserves_speech_all_modes() {
        let sr = 48000.0;
        let mut rng = Lcg(0xDEADBEEFCAFE);

        // Make fan-like colored noise (white + mild low-pass) at ~ -35 dBFS
        let gen_noise = |r: &mut Lcg, len: usize| -> Vec<f32> {
            let mut lp = 0.0f32;
            let mut out = Vec::with_capacity(len);
            for _ in 0..len {
                let w = r.next_f32() * 0.05;
                lp = 0.72 * lp + 0.28 * w;
                out.push(lp * 0.85 + w * 0.15);
            }
            out
        };

        let calib = gen_noise(&mut rng, (sr * 3.0) as usize);
        let profile = build_profile_from_pcm(&calib, Some(&calib), sr).expect("profile built");

        for &mode in &[LatencyMode::Low, LatencyMode::Balanced, LatencyMode::High] {
            let mut dsp = SpectralDenoiser::new(sr);
            dsp.set_profile(true, &profile);

            let mut params = default_params();
            params[PARAM_LATENCY] = mode.to_param();
            params[PARAM_REDUCTION] = 1.0;
            params[PARAM_FLOOR] = 0.40; // -36 dB
            params[PARAM_THRESHOLD] = 18.0 / 36.0; // +6 dB
            params[PARAM_HPF] = 0.0;

            // (a) Pure fan noise test
            let noise = gen_noise(&mut rng, 48000);
            let mut out_l = vec![0.0f32; noise.len()];
            let mut out_r = vec![0.0f32; noise.len()];
            let mut pos = 0;
            while pos < noise.len() {
                let end = (pos + 480).min(noise.len());
                dsp.process_block(
                    &noise[pos..end],
                    &noise[pos..end],
                    &mut out_l[pos..end],
                    &mut out_r[pos..end],
                    &params,
                    false,
                );
                pos = end;
            }
            let in_db = rms_db(&noise[16000..]);
            let out_db = rms_db(&out_l[16000..]);
            let reduction_db = in_db - out_db;
            assert!(
                reduction_db > 25.0,
                "mode={mode:?}: expected >25 dB reduction, got {reduction_db:.2} dB (in={in_db:.2}, out={out_db:.2})"
            );

            // (b) Fan noise + 1 kHz tone (-14 dBFS peak ~ 0.20)
            let noise2 = gen_noise(&mut rng, 48000);
            let mixed: Vec<f32> = noise2
                .iter()
                .enumerate()
                .map(|(i, &n)| n + 0.20 * (2.0 * PI * 1000.0 * (i as f32) / sr).sin())
                .collect();
            let mut mout_l = vec![0.0f32; mixed.len()];
            let mut mout_r = vec![0.0f32; mixed.len()];
            pos = 0;
            while pos < mixed.len() {
                let end = (pos + 480).min(mixed.len());
                dsp.process_block(
                    &mixed[pos..end],
                    &mixed[pos..end],
                    &mut mout_l[pos..end],
                    &mut mout_r[pos..end],
                    &params,
                    false,
                );
                pos = end;
            }
            let amp_in = goertzel_amp(&mixed[24000..], 1000.0, sr);
            let amp_out = goertzel_amp(&mout_l[24000..], 1000.0, sr);
            let loss_db = 20.0 * (amp_in / amp_out.max(1e-9)).log10();
            assert!(
                loss_db.abs() < 2.0,
                "mode={mode:?}: tone loss={loss_db:.2} dB (in={amp_in:.4}, out={amp_out:.4})"
            );
        }
    }

    #[test]
    fn chunk_roundtrip() {
        let mut c = StateChunk::default();
        c.capture_timestamp_ms = 1234567890123;
        c.sample_rate = 48000.0;
        c.params = [0.0, 0.77, 0.33, 0.55, 0.88, 1.0, 0.0];
        c.profile_valid = true;
        for (i, slot) in c.profile_db.iter_mut().enumerate() {
            *slot = -90.0 + (i as f32) * 0.02;
        }
        let bytes = c.serialize();
        assert_eq!(bytes.len(), CHUNK_SIZE);
        let parsed = StateChunk::deserialize(&bytes).expect("deserialize failed");
        assert_eq!(parsed.capture_timestamp_ms, c.capture_timestamp_ms);
        assert_eq!(parsed.sample_rate, c.sample_rate);
        assert_eq!(parsed.params, c.params);
        assert_eq!(parsed.profile_valid, true);
        assert!((parsed.profile_db[0] - c.profile_db[0]).abs() < 1e-6);
        assert!((parsed.profile_db[PROFILE_BINS - 1] - c.profile_db[PROFILE_BINS - 1]).abs() < 1e-6);
    }

    #[test]
    fn outlier_rejection_ignores_loud_burst_in_profile() {
        let sr = 48000.0;
        let mut rng = Lcg(0x123456789ABCDEF0);
        let gen_noise = |r: &mut Lcg, len: usize| -> Vec<f32> {
            let mut lp = 0.0f32;
            let mut out = Vec::with_capacity(len);
            for _ in 0..len {
                let w = r.next_f32() * 0.05;
                lp = 0.72 * lp + 0.28 * w;
                out.push(lp * 0.85 + w * 0.15);
            }
            out
        };

        let clean = gen_noise(&mut rng, (sr * 6.0) as usize);
        let (prof_clean, _, _) =
            build_profile_with_stats(&clean, Some(&clean), sr).expect("clean profile");

        // Inject a 1.5s loud burst (~-10 dBFS peak = 0.316) into a 6.0s recording
        let mut dirty = clean.clone();
        let b_start = (sr * 2.0) as usize;
        let b_end = (sr * 3.5) as usize;
        for (i, sample) in dirty[b_start..b_end].iter_mut().enumerate() {
            *sample += 0.316 * (2.0 * PI * 620.0 * (i as f32) / sr).sin();
        }
        let (prof_dirty, kept, total) =
            build_profile_with_stats(&dirty, Some(&dirty), sr).expect("dirty profile");

        assert!(kept < total, "expected outlier frames rejected (kept={kept}, total={total})");

        let avg_clean: f32 = prof_clean.iter().sum::<f32>() / PROFILE_BINS as f32;
        let avg_dirty: f32 = prof_dirty.iter().sum::<f32>() / PROFILE_BINS as f32;
        let diff_avg = (avg_dirty - avg_clean).abs();
        let max_bin_diff = prof_clean
            .iter()
            .zip(prof_dirty.iter())
            .map(|(a, b)| (b - a).abs())
            .fold(0.0f32, f32::max);
        assert!(
            diff_avg < 2.5 && max_bin_diff < 2.5,
            "outlier burst polluted profile: avg_diff={diff_avg:.2} dB, max_bin_diff={max_bin_diff:.2} dB (kept={kept}/{total})"
        );
    }

    #[test]
    fn exp_integral_e1_accuracy() {
        let refs: &[(f32, f64)] = &[
            (0.001, 6.33153936),
            (0.1, 1.82292396),
            (0.5, 0.55977359),
            (1.0, 0.21938393),
            (2.0, 0.04890051),
            (5.0, 0.00114830),
            (10.0, 4.15696893e-6),
            (20.0, 9.83552529e-11),
        ];
        for &(x, expected) in refs {
            let got = exp_integral_e1(x) as f64;
            let rel_err = (got - expected).abs() / expected;
            assert!(
                rel_err < 1e-3,
                "E1({x}) mismatch: got={got:.8e}, expected={expected:.8e}, rel_err={rel_err:.4e}"
            );
        }
        // Check continuity right across x = 1.0
        let left = exp_integral_e1(0.9999);
        let right = exp_integral_e1(1.0001);
        assert!(
            (left - right).abs() < 1e-3,
            "E1 discontinuity at 1.0: left={left}, right={right}"
        );
    }

    #[test]
    fn gain_stability_in_pure_noise_low_mode() {
        let sr = 48000.0;
        let mut rng = Lcg(0xCAFEBABE12345678);
        let gen_noise = |r: &mut Lcg, len: usize| -> Vec<f32> {
            let mut lp = 0.0f32;
            let mut out = Vec::with_capacity(len);
            for _ in 0..len {
                let w = r.next_f32() * 0.05;
                lp = 0.72 * lp + 0.28 * w;
                out.push(lp * 0.85 + w * 0.15);
            }
            out
        };

        let calib = gen_noise(&mut rng, (sr * 3.0) as usize);
        let profile = build_profile_from_pcm(&calib, Some(&calib), sr).expect("profile built");

        let mut dsp = SpectralDenoiser::new(sr);
        dsp.set_profile(true, &profile);

        let mut params = default_params();
        params[PARAM_LATENCY] = LatencyMode::Low.to_param();
        params[PARAM_HPF] = 0.0;

        // Warm up on 0.5 s of pure noise
        let warmup = gen_noise(&mut rng, (sr * 0.5) as usize);
        let mut out_l = vec![0.0f32; warmup.len()];
        let mut out_r = vec![0.0f32; warmup.len()];
        let mut pos = 0;
        while pos < warmup.len() {
            let end = (pos + 128).min(warmup.len());
            dsp.process_block(
                &warmup[pos..end],
                &warmup[pos..end],
                &mut out_l[pos..end],
                &mut out_r[pos..end],
                &params,
                false,
            );
            pos = end;
        }

        // Capture gain matrices across 40 consecutive hops (hop = 128 samples)
        let n_hops = 40usize;
        let hop = LatencyMode::Low.hop_size();
        let bins = dsp.num_bins;
        let test_noise = gen_noise(&mut rng, n_hops * hop);
        let mut hop_out_l = vec![0.0f32; hop];
        let mut hop_out_r = vec![0.0f32; hop];
        let mut gains_db: Vec<Vec<f32>> = Vec::with_capacity(n_hops);

        for h_idx in 0..n_hops {
            let start = h_idx * hop;
            let end = start + hop;
            dsp.process_block(
                &test_noise[start..end],
                &test_noise[start..end],
                &mut hop_out_l,
                &mut hop_out_r,
                &params,
                false,
            );
            let row: Vec<f32> = dsp.prev_applied_gain[..bins]
                .iter()
                .map(|&g| 20.0 * g.max(1e-6).log10())
                .collect();
            gains_db.push(row);
        }

        // Frame-to-frame mean absolute dB delta
        let mut frame_delta_sum = 0.0f64;
        let mut frame_delta_cnt = 0usize;
        for h_idx in 1..n_hops {
            for k in 0..bins {
                frame_delta_sum += (gains_db[h_idx][k] - gains_db[h_idx - 1][k]).abs() as f64;
                frame_delta_cnt += 1;
            }
        }
        let mean_frame_delta = (frame_delta_sum / frame_delta_cnt as f64) as f32;

        // Bin-to-bin mean absolute dB delta
        let mut bin_delta_sum = 0.0f64;
        let mut bin_delta_cnt = 0usize;
        for row in &gains_db {
            for k in 1..bins {
                bin_delta_sum += (row[k] - row[k - 1]).abs() as f64;
                bin_delta_cnt += 1;
            }
        }
        let mean_bin_delta = (bin_delta_sum / bin_delta_cnt as f64) as f32;

        // Mean temporal std dev across bins
        let mut std_sum = 0.0f64;
        for k in 0..bins {
            let mean: f64 = gains_db.iter().map(|r| r[k] as f64).sum::<f64>() / n_hops as f64;
            let var: f64 = gains_db
                .iter()
                .map(|r| {
                    let d = r[k] as f64 - mean;
                    d * d
                })
                .sum::<f64>()
                / n_hops as f64;
            std_sum += var.sqrt();
        }
        let mean_temporal_std = (std_sum / bins as f64) as f32;

        assert!(
            mean_frame_delta < 0.8,
            "mean frame-to-frame delta too high: {mean_frame_delta:.3} dB"
        );
        assert!(
            mean_bin_delta < 0.5,
            "mean bin-to-bin delta too high: {mean_bin_delta:.3} dB"
        );
        assert!(
            mean_temporal_std < 1.5,
            "mean temporal std too high: {mean_temporal_std:.3} dB"
        );

        // Verify fast attack on sudden -14 dBFS 2 kHz consonant-band burst (within <= 35 ms)
        let target_bin = (2000.0 * (dsp.fft_size as f32) / sr).round() as usize;
        let max_hops_35ms = ((0.035 * sr) / hop as f32).ceil() as usize;
        let burst_noise = gen_noise(&mut rng, max_hops_35ms * hop);
        let mut max_gain_2k = 0.0f32;
        let mut phase = 0usize;
        for h_idx in 0..max_hops_35ms {
            let start = h_idx * hop;
            let mut in_hop = vec![0.0f32; hop];
            for i in 0..hop {
                in_hop[i] =
                    burst_noise[start + i] + 0.20 * (2.0 * PI * 2000.0 * (phase as f32) / sr).sin();
                phase += 1;
            }
            dsp.process_block(&in_hop, &in_hop, &mut hop_out_l, &mut hop_out_r, &params, false);
            max_gain_2k = max_gain_2k.max(dsp.prev_applied_gain[target_bin]);
        }
        assert!(
            max_gain_2k > 0.70,
            "attack too slow on 2 kHz burst: max_gain_2k={max_gain_2k:.3} within 35 ms"
        );
    }
}
