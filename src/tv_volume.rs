//! The volume of the device picked in the AirPlay menu, the same one that menu's slider shows.
//! There is only ever one, as AirPlay sends video to a single screen.
//!
//! macOS has no documented way to it, so this asks `AVPlayer` for its private output context and
//! checks every method first. Should one go missing, the app falls back to its own volume.

use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{msg_send, sel};
use objc2_av_foundation::AVPlayer;
use objc2_foundation::{NSArray, NSString};

/// A device reports its old volume for a moment after being given a new one.
const SETTLE: Duration = Duration::from_millis(1500);
/// What unmuting gives a device with no earlier volume to go back to. A TV at full volume is a shock.
const QUIET: f32 = 0.15;

/// What the volume slider shows while something other than this Mac plays the sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub name: String,
    /// From 0 to 1.
    pub level: f32,
}

struct Device {
    object: Retained<NSObject>,
    name: String,
    volume: f32,
}

#[derive(Default)]
pub struct TvVolume {
    /// The last volume that wasn't silence.
    heard: f32,
    /// The level last asked for, and when.
    asked: Option<(f32, Instant)>,
}

/// The picked device, if its volume can be set. `None` while this Mac plays the sound.
fn device(player: &AVPlayer) -> Option<Device> {
    if !player.respondsToSelector(sel!(outputContext)) {
        return None;
    }
    // SAFETY: each method is checked for before it is called, and has these types on macOS.
    unsafe {
        let context: Option<Retained<NSObject>> = msg_send![player, outputContext];
        let context = context.filter(|c| c.respondsToSelector(sel!(outputDevices)))?;
        let list: Option<Retained<NSArray<AnyObject>>> = msg_send![&context, outputDevices];
        let needed = [sel!(name), sel!(canSetVolume), sel!(volume), sel!(setVolume:)];
        let object = list?.firstObject()?.downcast::<NSObject>().ok()?;
        if !needed.iter().all(|s| object.respondsToSelector(*s)) || !msg_send![&object, canSetVolume] {
            return None;
        }
        let name: Option<Retained<NSString>> = msg_send![&object, name];
        let volume: f32 = msg_send![&object, volume];
        let name = name.map(|s| s.to_string()).unwrap_or_default();
        Some(Device { name, volume: volume.clamp(0.0, 1.0), object })
    }
}

impl TvVolume {
    pub fn read(&mut self, player: &AVPlayer) -> Option<Output> {
        let Some(device) = device(player) else {
            *self = Self::default();
            return None;
        };
        self.asked = self.asked.filter(|(_, at)| at.elapsed() < SETTLE);
        let level = self.asked.map_or(device.volume, |(level, _)| level);
        self.hear(level);
        Some(Output { name: device.name, level })
    }

    pub fn set(&mut self, player: &AVPlayer, level: f32) {
        self.asked = Some((level, Instant::now()));
        self.hear(level);
        if let Some(d) = device(player) {
            // SAFETY: `device` only gives one that has this method.
            unsafe { msg_send![&d.object, setVolume: level] }
        }
    }

    fn hear(&mut self, level: f32) {
        if level > 0.0 {
            self.heard = level;
        }
    }

    /// Where the sound was before it was turned off, unless that was too low to hear, as it is
    /// after dragging the slider down.
    pub fn before_silence(&self) -> f32 {
        if self.heard < 0.03 { QUIET } else { self.heard }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmuting_goes_back_to_a_volume_that_is_heard() {
        let mut o = TvVolume::default();
        assert_eq!(o.before_silence(), QUIET);
        o.hear(0.5);
        o.hear(0.0);
        assert_eq!(o.before_silence(), 0.5);
        o.hear(0.01);
        assert_eq!(o.before_silence(), QUIET);
    }

    #[test]
    fn a_player_on_this_mac_has_no_output() {
        // SAFETY: only read, never moved to another thread.
        let player = unsafe { AVPlayer::new(objc2::MainThreadMarker::new_unchecked()) };
        assert_eq!(TvVolume::default().read(&player), None);
    }
}
