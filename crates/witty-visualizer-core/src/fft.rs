// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A radix-2 FFT in plain Rust, in place, with its tables made once.

/// The transform for one size.
#[derive(Debug, Clone)]
pub struct Fft {
    n: usize,
    cos: Vec<f64>,
    sin: Vec<f64>,
    rev: Vec<u32>,
}

impl Fft {
    /// Makes the tables for `n` points.
    ///
    /// # Panics
    /// If `n` is not a power of two of at least 2.
    pub fn new(n: usize) -> Self {
        assert!(n >= 2 && n.is_power_of_two(), "the FFT size must be a power of two");
        let cos = (0..n / 2).map(|i| (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()).collect();
        let sin = (0..n / 2).map(|i| (2.0 * std::f64::consts::PI * i as f64 / n as f64).sin()).collect();
        let bits = n.trailing_zeros();
        let rev = (0..n as u32).map(|i| i.reverse_bits() >> (32 - bits)).collect();
        Self { n, cos, sin, rev }
    }

    /// The number of points.
    pub fn len(&self) -> usize {
        self.n
    }

    /// Always false: a transform has at least two points.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Transforms `re` and `im` in place.
    ///
    /// # Panics
    /// If either slice is not [`Fft::len`] long.
    pub fn run(&self, re: &mut [f64], im: &mut [f64]) {
        let n = self.n;
        assert!(re.len() == n && im.len() == n, "re and im must be as long as the transform");
        for (i, &j) in self.rev.iter().enumerate() {
            let j = j as usize;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut size = 2;
        while size <= n {
            let half = size / 2;
            let step = n / size;
            let mut start = 0;
            while start < n {
                for k in 0..half {
                    let w = k * step;
                    let a = start + k;
                    let b = a + half;
                    let tr = re[b] * self.cos[w] + im[b] * self.sin[w];
                    let ti = im[b] * self.cos[w] - re[b] * self.sin[w];
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
                start += size;
            }
            size *= 2;
        }
    }
}
