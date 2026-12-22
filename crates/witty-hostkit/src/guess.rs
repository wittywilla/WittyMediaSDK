// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Slows down guessing of the password that confirms something, so a page can't be used to find it.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use witty_api::Problem;

/// Tries that cost no wait.
const FREE: u32 = 5;
const LONGEST: u64 = 15 * 60;
/// Tries are forgotten after this long without one.
const MEMORY: Duration = Duration::from_secs(60 * 60);

/// The wrong passwords of each person, by id. Past the first five, each doubles the wait, up to 15 minutes.
#[derive(Debug, Default)]
pub struct Guesses(HashMap<String, (u32, Instant)>);

impl Guesses {
    /// Counts a try. Call it before the password is looked at, so that many at once are all counted.
    ///
    /// # Errors
    /// It came too soon (429 WM2013, with `retryAfter`). Don't look at the password then: a right one is
    /// refused too, or waiting would tell the two apart.
    pub fn begin(&mut self, person: &str) -> Result<(), Problem> {
        let now = Instant::now();
        self.0.retain(|_, (_, last)| now.duration_since(*last) < MEMORY);
        let (count, last) = self.0.get(person).copied().unwrap_or((0, now));
        let wait = count.checked_sub(FREE).map_or(0, |over| 1_u64.checked_shl(over).unwrap_or(LONGEST).min(LONGEST));
        let left = Duration::from_secs(wait).saturating_sub(now.duration_since(last));
        if !left.is_zero() {
            let mut p = Problem::new(429, "WM2013", "Too many tries", "wait a little before you give the password again");
            p.retry_after = u32::try_from(left.as_secs() + 1).ok().and_then(std::num::NonZeroU32::new);
            return Err(p);
        }
        self.0.insert(person.to_owned(), (count.saturating_add(1), now));
        Ok(())
    }

    /// The person got it right, so their tries are forgotten.
    pub fn right(&mut self, person: &str) {
        self.0.remove(person);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_begin_after_five_wrong_ones_for_that_person_only() {
        let mut g = Guesses::default();
        for _ in 0..5 {
            g.begin("1").unwrap();
        }
        let p = g.begin("1").unwrap_err();
        assert_eq!((p.status, p.code.as_str()), (429, "WM2013"));
        assert!(p.retry_after.is_some());
        g.begin("2").unwrap();
    }

    #[test]
    fn a_right_one_starts_the_count_again() {
        let mut g = Guesses::default();
        for _ in 0..20 {
            g.begin("1").unwrap();
            g.right("1");
        }
    }

    #[test]
    fn each_wrong_one_doubles_the_wait_up_to_a_quarter_of_an_hour() {
        for (count, longest) in [(5, 2), (6, 3), (9, 17), (15, 901), (4_000_000_000, 901)] {
            let mut g = Guesses(HashMap::from([("1".to_owned(), (count, Instant::now()))]));
            let wait = g.begin("1").unwrap_err().retry_after.unwrap().get();
            assert!(wait <= longest && wait >= longest - 1, "{count}: {wait}");
        }
    }
}
