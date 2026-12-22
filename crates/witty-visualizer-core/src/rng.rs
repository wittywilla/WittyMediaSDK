// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A small random source: enough for shuffling effects and picking colours.

/// Something that gives numbers from 0 (included) to 1 (not included).
pub trait Rng {
    /// The next number, `0.0 <= n < 1.0`.
    fn next_f64(&mut self) -> f64;
}

impl<F: FnMut() -> f64> Rng for F {
    fn next_f64(&mut self) -> f64 {
        self()
    }
}

/// A seedable xorshift generator. Not for secrets.
#[derive(Debug, Clone)]
pub struct XorShift64(u64);

impl XorShift64 {
    /// Starts from a seed; any seed works, including 0.
    pub fn new(seed: u64) -> Self {
        // A splitmix step, so that nearby seeds give unrelated runs and the state is never 0.
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        Self(if z == 0 { 0x2545_F491_4F6C_DD1D } else { z })
    }

    /// Starts from the clock: different on every run.
    pub fn from_time() -> Self {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Self::new(nanos)
    }
}

impl Rng for XorShift64 {
    fn next_f64(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        // The top 53 bits, so the result is below 1.
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_repeats_for_a_seed_and_stays_in_range() {
        let (mut a, mut b) = (XorShift64::new(7), XorShift64::new(7));
        for _ in 0..1000 {
            let v = a.next_f64();
            assert_eq!(v, b.next_f64());
            assert!((0.0..1.0).contains(&v));
        }
        assert_ne!(XorShift64::new(0).next_f64(), XorShift64::new(1).next_f64());
    }

    #[test]
    fn a_closure_is_a_source() {
        let mut n = 0.0;
        let mut f = move || {
            n += 0.25;
            n
        };
        assert_eq!(Rng::next_f64(&mut f), 0.25);
    }
}
