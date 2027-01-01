//! How one stream takes over from another of the same broadcast without a break: what both systems'
//! players share.

use std::time::{Duration, Instant};

use crate::matching::Pictures;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Playback {
    #[default]
    Loading,
    Playing,
    Paused,
    Failed(String),
}

/// The stretch of the stream that can be played, in seconds on the stream's own clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    pub start: f64,
    /// The newest moment.
    pub end: f64,
    pub at: f64,
}

/// What the volume slider shows while something other than this computer plays the sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub name: String,
    /// From 0 to 1.
    pub level: f32,
}

/// How far apart two streams may be when one takes over from the other, in seconds.
const IN_STEP: f64 = 0.08;
/// Two streams of one broadcast have newest moments about as new. Clocks that put them further apart
/// than this, in seconds, can't both be right: RÚV's open stream has run 8 minutes slow.
const CLOCKS_AGREE: f64 = 20.0;
/// As near as the newest moment tells, as it moves a whole piece of video at a time.
const NEAR: f64 = 8.0;
/// How far from the newest moment RÚV's live streams start: three pieces of video.
pub const USUAL: f64 = 18.0;
/// Video that has to be at hand for a stream to play on at once.
pub const AT_HAND: f64 = 2.0;
/// A player needs a moment after a seek before its clock can be trusted.
const STEADY: Duration = Duration::from_millis(300);
const TRIES: u32 = 6;
/// How long to compare what the two show before settling for what their clocks say.
const COMPARE: Duration = Duration::from_secs(20);
const COMPARE_EVERY: Duration = Duration::from_millis(500);
const GIVE_UP: Duration = Duration::from_secs(30);

/// Where a player is in the broadcast.
#[derive(Clone, Copy)]
pub struct Place {
    /// By the stream's own clock, in seconds since 1970.
    pub date: Option<f64>,
    /// Seconds behind the newest moment.
    pub behind: f64,
    /// By the player's own count.
    pub at: f64,
    /// As far ahead as it can go without stopping to load.
    pub reach: f64,
}

/// How far `there` has to move to show what `here` does, in seconds, and how near is near enough.
fn apart(here: Place, there: Place) -> (f64, f64) {
    if let (Some(a), Some(b)) = (here.date, there.date)
        && ((a + here.behind) - (b + there.behind)).abs() <= CLOCKS_AGREE
    {
        return (a - b, IN_STEP);
    }
    (there.behind - here.behind, NEAR)
}

/// What the two players are doing. `here` plays, and `there` is getting ready out of sight.
pub struct Now<'a> {
    pub here: &'a Playback,
    pub there: &'a Playback,
    /// Whether `there` has a picture to show.
    pub shows: bool,
    /// The viewer is moving about in the stream.
    pub busy: bool,
}

#[derive(Debug, PartialEq)]
pub enum Step {
    Wait,
    /// The one getting ready has to go to this moment, by its own count.
    Move(f64),
    TakeOver,
    GiveUp,
}

pub struct Handover {
    since: Instant,
    /// When it last had to move to catch up, how often it has, and how long that takes it.
    moved: Instant,
    tries: u32,
    lead: f64,
    /// Tiny copies of what each has shown.
    pub here: Pictures,
    pub there: Pictures,
    compared_since: Option<Instant>,
    compared: Instant,
    /// The last answer, which counts once the next one agrees.
    likely: Option<f64>,
    /// What to add to the time of the stream playing to get the other's, by what they show.
    shift: Option<f64>,
}

impl Handover {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            since: now,
            moved: now,
            tries: 0,
            lead: 0.0,
            here: Pictures::default(),
            there: Pictures::default(),
            compared_since: None,
            compared: now,
            likely: None,
            shift: None,
        }
    }

    fn compare(&mut self, guess: f64) {
        if self.compared.elapsed() < COMPARE_EVERY {
            return;
        }
        let found = self.here.shift_to(&self.there, guess);
        if let (Some(a), Some(b)) = (self.likely, found) && (a - b).abs() <= IN_STEP {
            self.shift = found;
            (self.tries, self.lead) = (0, 0.0);
        }
        self.likely = found;
        self.compared = Instant::now();
    }

    /// `back` is how much further behind than usual the stream playing was started. `places` are
    /// where the two are, and only asked for when it matters.
    pub fn step(&mut self, now: Now, back: f64, places: impl FnOnce() -> Option<(Place, Place)>) -> Step {
        if matches!(now.there, Playback::Failed(_))
            || (!now.shows && self.moved.max(self.since).elapsed() > GIVE_UP)
        {
            return Step::GiveUp;
        }
        if !now.shows || now.busy || *now.here == Playback::Paused || self.moved.elapsed() < STEADY {
            return Step::Wait;
        }
        if *now.here == Playback::Playing && let Some((here, there)) = places() {
            let (mut gap, mut near) = apart(Place { behind: here.behind + back, ..here }, there);
            if let Some(shift) = self.shift {
                (gap, near) = (here.at + shift - there.at, IN_STEP);
            }
            // What it doesn't have yet can't be waited for: it stays as far behind.
            if gap.abs() > near && gap <= there.reach - there.at && self.tries < TRIES {
                if self.tries > 0 && near == IN_STEP {
                    self.lead += gap;
                }
                self.tries += 1;
                self.moved = Instant::now();
                return Step::Move(there.at + gap + self.lead);
            }
            if self.shift.is_none() {
                let started = *self.compared_since.get_or_insert_with(Instant::now);
                if !self.here.are_still() && started.elapsed() < COMPARE {
                    self.compare(there.at + gap - here.at);
                    return Step::Wait;
                }
            }
        }
        Step::TakeOver
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_798_816_000.0;

    fn place(clock_slow_by: f64, behind: f64) -> Place {
        Place { date: Some(NOW - clock_slow_by - behind), behind, at: 0.0, reach: 0.0 }
    }

    #[test]
    fn streams_with_the_same_clock_meet_at_the_same_moment() {
        let (gap, near) = apart(place(0.0, 30.0), place(0.0, 18.0));
        assert_eq!((gap, near), (-12.0, IN_STEP));
        // The newest moment of one is a piece of video older.
        let (gap, near) = apart(place(6.0, 24.0), place(0.0, 18.0));
        assert_eq!((gap, near), (-12.0, IN_STEP));
    }

    #[test]
    fn a_slow_clock_does_not_take_live_back_in_time() {
        let (gap, near) = apart(place(469.0, 20.0), place(0.0, 18.0));
        assert!(gap.abs() <= near, "already where it should be, not {gap}");
        // Nor lose the place of a viewer who has gone back.
        assert_eq!(apart(place(469.0, 600.0), place(0.0, 18.0)), (-582.0, NEAR));
    }

    #[test]
    fn a_stream_without_a_clock_goes_by_the_newest_moment() {
        let here = Place { date: None, behind: 600.0, at: 0.0, reach: 0.0 };
        assert_eq!(apart(here, place(0.0, 18.0)), (-582.0, NEAR));
    }

    #[test]
    fn moves_into_step_before_taking_over_and_gives_up_on_a_failed_stream() {
        let now = |there, busy| Now { here: &Playback::Playing, there, shows: true, busy };
        let mut next = Handover::new();
        next.moved = Instant::now().checked_sub(STEADY).unwrap();
        let there = Place { at: 100.0, reach: 110.0, ..place(0.0, 18.0) };
        assert_eq!(next.step(now(&Playback::Playing, true), 0.0, || Some((place(0.0, 30.0), there))), Step::Wait);
        assert_eq!(next.step(now(&Playback::Playing, false), 0.0, || Some((place(0.0, 30.0), there))), Step::Move(88.0));
        // It needs a moment before its clock can be trusted.
        assert_eq!(next.step(now(&Playback::Playing, false), 0.0, || Some((place(0.0, 18.0), there))), Step::Wait);
        let failed = Playback::Failed(String::new());
        assert_eq!(next.step(now(&failed, false), 0.0, || None), Step::GiveUp);
    }
}
