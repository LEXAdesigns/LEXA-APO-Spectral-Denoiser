use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, Default)]
pub struct Complex {
    pub re: f32,
    pub im: f32,
}

impl Complex {
    #[inline]
    pub fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }

    #[inline]
    pub fn norm_sq(self) -> f32 {
        self.re * self.re + self.im * self.im
    }
}

/// Precomputed iterative radix-2 Cooley-Tukey FFT plan with zero heap allocations
/// during `fft` / `ifft` execution.
pub struct FftPlan {
    n: usize,
    log2_n: u32,
    bitrev: Vec<usize>,
    twiddles: Vec<Complex>, // stage-packed forward twiddles e^{-2pi i k / len}
}

impl FftPlan {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 2, "FFT size must be a power of two >= 2");
        let log2_n = n.trailing_zeros();

        let mut bitrev = vec![0usize; n];
        for (i, slot) in bitrev.iter_mut().enumerate() {
            let mut x = i;
            let mut r = 0usize;
            for _ in 0..log2_n {
                r = (r << 1) | (x & 1);
                x >>= 1;
            }
            *slot = r;
        }

        // Pack twiddles for each stage len = 2, 4, 8, ..., n (total n - 1 entries)
        let mut twiddles = Vec::with_capacity(n - 1);
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let angle_step = -2.0 * PI / (len as f32);
            for k in 0..half {
                let a = angle_step * (k as f32);
                twiddles.push(Complex::new(a.cos(), a.sin()));
            }
            len <<= 1;
        }

        Self {
            n,
            log2_n,
            bitrev,
            twiddles,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.n
    }

    #[inline]
    pub fn fft(&self, buf: &mut [Complex]) {
        self.transform(buf, false);
    }

    #[inline]
    pub fn ifft(&self, buf: &mut [Complex]) {
        self.transform(buf, true);
        let inv_n = 1.0 / (self.n as f32);
        for c in buf.iter_mut() {
            c.re *= inv_n;
            c.im *= inv_n;
        }
    }

    #[inline]
    fn transform(&self, buf: &mut [Complex], inverse: bool) {
        let n = self.n;
        debug_assert_eq!(buf.len(), n);
        let _ = self.log2_n;

        // Bit-reversal permutation
        for i in 0..n {
            let j = self.bitrev[i];
            if i < j {
                buf.swap(i, j);
            }
        }

        let mut tw_offset = 0usize;
        let mut len = 2usize;
        while len <= n {
            let half = len >> 1;
            let tw_stage = &self.twiddles[tw_offset..tw_offset + half];
            tw_offset += half;

            let mut start = 0usize;
            while start < n {
                for k in 0..half {
                    let u = buf[start + k];
                    let v0 = buf[start + k + half];
                    let w = if inverse {
                        Complex::new(tw_stage[k].re, -tw_stage[k].im)
                    } else {
                        tw_stage[k]
                    };
                    let t_re = w.re * v0.re - w.im * v0.im;
                    let t_im = w.re * v0.im + w.im * v0.re;
                    buf[start + k] = Complex::new(u.re + t_re, u.im + t_im);
                    buf[start + k + half] = Complex::new(u.re - t_re, u.im - t_im);
                }
                start += len;
            }
            len <<= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive_dft(input: &[Complex]) -> Vec<Complex> {
        let n = input.len();
        let mut out = vec![Complex::default(); n];
        for (k, slot) in out.iter_mut().enumerate() {
            let mut sum_re = 0.0f64;
            let mut sum_im = 0.0f64;
            for (t, x) in input.iter().enumerate() {
                let angle = -2.0 * std::f64::consts::PI * (k as f64) * (t as f64) / (n as f64);
                let wr = angle.cos();
                let wi = angle.sin();
                sum_re += (x.re as f64) * wr - (x.im as f64) * wi;
                sum_im += (x.re as f64) * wi + (x.im as f64) * wr;
            }
            *slot = Complex::new(sum_re as f32, sum_im as f32);
        }
        out
    }

    #[test]
    fn matches_naive_dft_64() {
        let n = 64;
        let plan = FftPlan::new(n);
        let mut data: Vec<Complex> = (0..n)
            .map(|i| {
                let t = i as f32;
                Complex::new(
                    (2.0 * PI * 3.0 * t / n as f32).sin() + 0.4 * (2.0 * PI * 11.0 * t / n as f32).cos(),
                    0.2 * (2.0 * PI * 7.0 * t / n as f32).sin(),
                )
            })
            .collect();
        let expected = naive_dft(&data);
        plan.fft(&mut data);
        let max_err = data
            .iter()
            .zip(expected.iter())
            .map(|(a, b)| ((a.re - b.re).powi(2) + (a.im - b.im).powi(2)).sqrt())
            .fold(0.0f32, f32::max);
        assert!(max_err < 1e-4, "DFT max_err={max_err}");
    }

    #[test]
    fn roundtrip_and_parseval_all_sizes() {
        for &n in &[512usize, 1024, 2048, 4096] {
            let plan = FftPlan::new(n);
            let orig: Vec<Complex> = (0..n)
                .map(|i| {
                    let t = i as f32 / n as f32;
                    Complex::new(
                        (2.0 * PI * 17.0 * t).sin() + 0.5 * (2.0 * PI * 93.0 * t).cos(),
                        0.0,
                    )
                })
                .collect();
            let energy_time: f64 = orig.iter().map(|c| c.norm_sq() as f64).sum();

            let mut buf = orig.clone();
            plan.fft(&mut buf);
            let energy_freq: f64 = buf.iter().map(|c| c.norm_sq() as f64).sum::<f64>() / (n as f64);
            let parseval_rel_err = (energy_time - energy_freq).abs() / energy_time.max(1e-12);
            assert!(
                parseval_rel_err < 1e-4,
                "Parseval mismatch at n={n}: rel_err={parseval_rel_err}"
            );

            plan.ifft(&mut buf);
            let max_err = buf
                .iter()
                .zip(orig.iter())
                .map(|(a, b)| ((a.re - b.re).powi(2) + (a.im - b.im).powi(2)).sqrt())
                .fold(0.0f32, f32::max);
            assert!(max_err < 1e-5, "Round-trip mismatch at n={n}: max_err={max_err}");
        }
    }
}
