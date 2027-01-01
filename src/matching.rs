//! Finds how far apart two streams of the same broadcast are by what they show. Their clocks can't be
//! trusted for it: RÚV's open stream has run 8 minutes slow.

use std::collections::VecDeque;

pub const WIDE: usize = 32;
pub const HIGH: usize = 18;
/// A picture made tiny, in shades of grey.
pub type Tiny = [u8; WIDE * HIGH];

/// How many pictures are kept, at some 20 a second.
const KEPT: usize = 500;
/// How far from the guess to look, and in what steps, in seconds.
const REACH: f64 = 20.0;
const STEP: f64 = 0.02;
/// Two pictures this far apart in time can be the same one.
const SAME: f64 = 0.03;
/// Pictures both streams must have shown.
const ENOUGH: usize = 40;
/// Shifts this near the best one fit nearly as well, so they say nothing about how sure it is.
const AROUND: f64 = 0.4;
/// The most the same picture differs between two encodings, in shades of 256.
const ALIKE: f64 = 8.0;
const STILL_S: f64 = 2.0;
const STILL: f64 = 0.05;

/// What a stream has shown lately, by its own time in seconds.
#[derive(Default)]
pub struct Pictures(VecDeque<(f64, Tiny)>);

fn differ(a: &Tiny, b: &Tiny) -> f64 {
    let sum: u32 = a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
    f64::from(sum) / a.len() as f64
}

impl Pictures {
    pub fn add(&mut self, at: f64, picture: Tiny) {
        match self.0.back() {
            Some((last, _)) if *last == at => return,
            // The viewer went back, or the stream was moved to catch up.
            Some((last, _)) if *last > at => self.0.clear(),
            _ => {}
        }
        self.0.push_back((at, picture));
        if self.0.len() > KEPT {
            self.0.pop_front();
        }
    }

    /// Nothing has moved for a while, as on a sign saying the programme can't be shown.
    pub fn are_still(&self) -> bool {
        let Some((last, now)) = self.0.back() else { return false };
        let recent = || self.0.iter().rev().take_while(|(at, _)| last - at < STILL_S);
        self.0.front().is_some_and(|(first, _)| last - first >= STILL_S)
            && recent().count() >= ENOUGH / 2
            && recent().all(|(_, p)| differ(p, now) < STILL)
    }

    /// How much these differ from `other` shown `shift` seconds later.
    fn misfit(&self, other: &Self, shift: f64) -> Option<f64> {
        let mut theirs = other.0.iter().peekable();
        let (mut sum, mut count) = (0.0, 0);
        for (at, picture) in &self.0 {
            let at = at + shift;
            while theirs.next_if(|(t, _)| *t < at - SAME).is_some() {}
            if let Some((t, same)) = theirs.peek() && *t <= at + SAME {
                sum += differ(picture, same);
                count += 1;
            }
        }
        (count >= ENOUGH).then(|| sum / count as f64)
    }

    /// What to add to this stream's time to get the other's for the same picture. `None` until the
    /// pictures leave no doubt.
    pub fn shift_to(&self, other: &Self, guess: f64) -> Option<f64> {
        let steps = (REACH / STEP) as i32;
        let fits: Vec<(f64, f64)> = (-steps..=steps)
            .map(|i| guess + f64::from(i) * STEP)
            .filter_map(|shift| Some((shift, self.misfit(other, shift)?)))
            .collect();
        let (_, least) = *fits.iter().min_by(|a, b| a.1.total_cmp(&b.1))?;
        // Pictures last a while, so several steps fit alike. The middle one is the truest.
        let best: Vec<f64> = fits.iter().filter(|f| f.1 <= least * 1.02 + 0.01).map(|f| f.0).collect();
        let (from, to) = (*best.first()?, *best.last()?);
        let shift = f64::midpoint(from, to);
        // Both sides have to have been tried, or the best may lie beyond what has been seen.
        let tried = |side: f64| fits.iter().any(|f| (f.0 - shift) * side > AROUND);
        let rest = fits.iter().filter(|f| (f.0 - shift).abs() > AROUND).map(|f| f.1).min_by(f64::total_cmp)?;
        (to - from < AROUND && tried(1.0) && tried(-1.0) && least < ALIKE && rest > least * 1.5 + 0.3)
            .then_some(shift)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A light going round the picture, with a cut to another scene now and then.
    fn scene(moment: f64) -> Tiny {
        let (x, y) = (16.0 + 12.0 * (moment * 1.3).sin(), 9.0 + 6.0 * (moment * 0.7).cos());
        let base = 40.0 + 30.0 * ((moment / 3.0).floor() * 2.1).sin();
        std::array::from_fn(|i| {
            let (dx, dy) = ((i % WIDE) as f64 - x, (i / WIDE) as f64 - y);
            (base + 150.0 * (-(dx * dx + dy * dy) / 12.0).exp()) as u8
        })
    }

    /// Shown from `from` for `length` seconds, by a clock that is `clock` ahead, a little brighter.
    fn shown(from: f64, length: f64, clock: f64, brighter: u8, scene: impl Fn(f64) -> Tiny) -> Pictures {
        let mut all = Pictures::default();
        for i in 0..(length / 0.05) as i32 {
            // New pictures come 25 times a second.
            let moment = ((from + f64::from(i) * 0.05) * 25.0).floor() / 25.0;
            all.add(moment + clock, scene(moment).map(|v| v.saturating_add(brighter)));
        }
        all
    }

    #[test]
    fn finds_a_stream_that_runs_late_or_early() {
        for late in [5.0, 0.52, -4.0] {
            let here = shown(100.0, 9.0, 0.0, 0, scene);
            let there = shown(100.0 - late, 9.0, 700.0, 2, scene);
            let shift = here.shift_to(&there, 704.0).expect("a match");
            assert!((shift - 700.0).abs() <= 0.04, "{late}: {shift}");
        }
    }

    #[test]
    fn waits_until_both_have_shown_the_same() {
        let here = shown(100.0, 3.0, 0.0, 0, scene);
        assert_eq!(here.shift_to(&shown(95.0, 3.0, 0.0, 0, scene), 0.0), None);
    }

    #[test]
    fn does_not_guess_from_a_still_picture() {
        let still = |_| scene(1.0);
        let here = shown(100.0, 9.0, 0.0, 0, still);
        assert!(here.are_still());
        assert_eq!(here.shift_to(&shown(98.0, 9.0, 0.0, 1, still), 0.0), None);
        assert!(!shown(100.0, 9.0, 0.0, 0, scene).are_still());
        assert!(!shown(100.0, 1.0, 0.0, 0, still).are_still());
    }
}
