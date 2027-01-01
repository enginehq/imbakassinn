//! The native half: AVKit's player view and AirPlay button, hosted in Rune's layout.
//!
//! AirPlay goes through `AVPlayer` itself (external playback) and not screen mirroring, so the TV
//! gets the full stream with sound while the Mac stays free for other things.

use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSColor, NSCursor, NSFloatingWindowLevel, NSNormalWindowLevel, NSScreen, NSView, NSWindow, NSWindowButton,
    NSWindowCollectionBehavior, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_av_foundation::{
    AVMediaCharacteristicLegible, AVMediaSelectionGroup, AVPlayer, AVPlayerItem,
    AVPlayerItemStatus, AVPlayerItemVideoOutput, AVPlayerTimeControlStatus, NSValueAVFoundationExtensions as _,
};
use objc2_av_kit::{
    AVPlayerView, AVPlayerViewControlsStyle, AVRoutePickerView, AVRoutePickerViewButtonState,
};
use objc2_core_media::CMTime;
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelBufferHeightKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_32BGRA, kCVReturnSuccess,
};
use objc2_foundation::{NSActivityOptions, NSDictionary, NSNumber, NSProcessInfo, NSString, NSURL};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rune::NativeView;

use crate::matching::{HIGH, Pictures, WIDE};
use crate::tv_volume::{Output, TvVolume};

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

/// How far apart two streams may be when one takes over from the other, in seconds.
const IN_STEP: f64 = 0.08;
/// Two streams of one broadcast have newest moments about as new. Clocks that put them further apart
/// than this, in seconds, can't both be right: RÚV's open stream has run 8 minutes slow.
const CLOCKS_AGREE: f64 = 20.0;
/// As near as the newest moment tells, as it moves a whole piece of video at a time.
const NEAR: f64 = 8.0;
/// How far from the newest moment RÚV's live streams start: three pieces of video.
const USUAL: f64 = 18.0;
/// Video that has to be at hand for a stream to play on at once.
const AT_HAND: f64 = 2.0;
/// A player needs a moment after a seek before its clock can be trusted.
const STEADY: Duration = Duration::from_millis(300);
const TRIES: u32 = 6;
/// How long to compare what the two show before settling for what their clocks say.
const COMPARE: Duration = Duration::from_secs(20);
const COMPARE_EVERY: Duration = Duration::from_millis(500);
const GIVE_UP: Duration = Duration::from_secs(30);

/// Keeps tiny copies of the pictures a stream shows.
struct Watch {
    item: Retained<AVPlayerItem>,
    output: Retained<AVPlayerItemVideoOutput>,
    seen: Pictures,
}

impl Watch {
    fn new(item: Retained<AVPlayerItem>) -> Self {
        let number = |n: u32| Retained::<AnyObject>::from(NSNumber::new_u32(n));
        // SAFETY: the keys are Core Video's own, whose values are numbers.
        unsafe {
            let keys = [kCVPixelBufferWidthKey, kCVPixelBufferHeightKey, kCVPixelBufferPixelFormatTypeKey];
            let keys = keys.map(|k| NSString::from_str(&k.to_string()));
            let values: [Retained<AnyObject>; 3] =
                [number(WIDE as u32), number(HIGH as u32), number(kCVPixelFormatType_32BGRA)];
            let shape = NSDictionary::from_retained_objects(&[&*keys[0], &*keys[1], &*keys[2]], &values);
            let output = AVPlayerItemVideoOutput::initWithPixelBufferAttributes(
                AVPlayerItemVideoOutput::alloc(),
                Some(&shape),
            );
            item.addOutput(&output);
            Self { item, output, seen: Pictures::default() }
        }
    }

    fn look(&mut self, player: &AVPlayer) {
        // SAFETY: on the main thread, and the buffer is locked while it is read, within its bounds.
        unsafe {
            let now = player.currentTime();
            if !self.output.hasNewPixelBufferForItemTime(now) {
                return;
            }
            let mut at = now;
            let Some(buffer) = self.output.copyPixelBufferForItemTime_itemTimeForDisplay(now, &mut at) else {
                return;
            };
            let at = at.seconds();
            if !at.is_finite()
                || (CVPixelBufferGetWidth(&buffer), CVPixelBufferGetHeight(&buffer)) != (WIDE, HIGH)
                || CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly) != kCVReturnSuccess
            {
                return;
            }
            let (start, row) = (CVPixelBufferGetBaseAddress(&buffer).cast::<u8>(), CVPixelBufferGetBytesPerRow(&buffer));
            if !start.is_null() {
                // Green is close enough to how light it is.
                let picture = std::array::from_fn(|i| *start.add(i / WIDE * row + i % WIDE * 4 + 1));
                self.seen.add(at, picture);
            }
            CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly);
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the output was added to this item, on the main thread, which `TvPlayer` can't leave.
        unsafe { self.item.removeOutput(&self.output) }
    }
}

/// A stream getting ready out of sight and without sound, to take over from the one playing.
struct Next {
    url: String,
    player: Retained<AVPlayer>,
    view: Retained<AVPlayerView>,
    since: Instant,
    /// When it last had to move to catch up, how often it has, and how long that takes it.
    moved: Instant,
    tries: u32,
    lead: f64,
    here: Watch,
    there: Watch,
    compared_since: Option<Instant>,
    compared: Instant,
    /// The last answer, which counts once the next one agrees.
    likely: Option<f64>,
    /// What to add to the time of the stream playing to get this one's, by what they show.
    shift: Option<f64>,
}

impl Next {
    fn compare(&mut self, guess: f64) {
        if self.compared.elapsed() < COMPARE_EVERY {
            return;
        }
        let found = self.here.seen.shift_to(&self.there.seen, guess);
        if let (Some(a), Some(b)) = (self.likely, found) && (a - b).abs() <= IN_STEP {
            self.shift = found;
            (self.tries, self.lead) = (0, 0.0);
        }
        self.likely = found;
        self.compared = Instant::now();
    }
}

/// Where a player is in the broadcast.
#[derive(Clone, Copy)]
struct Place {
    /// By the stream's own clock, in seconds since 1970.
    date: Option<f64>,
    /// Seconds behind the newest moment.
    behind: f64,
    /// By the player's own count.
    at: f64,
    /// As far ahead as it can go without stopping to load.
    reach: f64,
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

pub struct TvPlayer {
    mtm: MainThreadMarker,
    player: Retained<AVPlayer>,
    view: Retained<AVPlayerView>,
    next: Option<Next>,
    /// How much further behind than usual this stream was started. It counts that as live.
    back: f64,
    picker: Retained<AVRoutePickerView>,
    tv_volume: TvVolume,
    /// Held while playing, so the Mac doesn't fall asleep and cut the TV off.
    awake: Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

fn attach(slot: &NativeView, child: &NSView) {
    let Ok(handle) = slot.window_handle() else { return };
    if let RawWindowHandle::AppKit(h) = handle.as_raw() {
        // SAFETY: Rune hands out its live container `NSView`, and we are on the main thread.
        let host: &NSView = unsafe { h.ns_view.cast().as_ref() };
        child.setFrame(host.bounds());
        host.addSubview(child);
    }
}

fn picture(player: &AVPlayer, mtm: MainThreadMarker) -> Retained<AVPlayerView> {
    // SAFETY: plain AVKit setup on the main thread.
    unsafe {
        let view = AVPlayerView::new(mtm);
        view.setPlayer(Some(player));
        // AVKit's own controls give the player a new routing context once the stream loads. The
        // AirPlay button would then connect the TV without the player ever moving to it.
        view.setControlsStyle(AVPlayerViewControlsStyle::None);
        view
    }
}

/// The moment of the broadcast on screen, in seconds since 1970.
fn broadcast_time(player: &AVPlayer, _: MainThreadMarker) -> Option<f64> {
    // SAFETY: on the main thread.
    unsafe { Some(player.currentItem()?.currentDate()?.timeIntervalSince1970()) }
}

fn timeline_of(player: &AVPlayer, _: MainThreadMarker) -> Option<Timeline> {
    // SAFETY: on the main thread.
    unsafe {
        let item = player.currentItem()?;
        let range = item.seekableTimeRanges().lastObject()?.CMTimeRangeValue();
        let (start, length) = (range.start.seconds(), range.duration.seconds());
        let at = player.currentTime().seconds();
        (start.is_finite() && length > 0.0 && at.is_finite())
            .then_some(Timeline { start, end: start + length, at })
    }
}

fn place_of(player: &AVPlayer, mtm: MainThreadMarker) -> Option<Place> {
    let t = timeline_of(player, mtm)?;
    // SAFETY: on the main thread.
    let loaded = unsafe {
        let ranges = player.currentItem()?.loadedTimeRanges();
        let range = ranges.iter().map(|r| r.CMTimeRangeValue());
        range.map(|r| (r.start.seconds(), r.start.seconds() + r.duration.seconds())).find(|(a, b)| (*a..*b).contains(&t.at))
    };
    let reach = loaded.map_or(t.end, |(_, end)| t.end.max(end - AT_HAND));
    Some(Place { date: broadcast_time(player, mtm), behind: t.end - t.at, at: t.at, reach })
}

fn playback_of(player: &AVPlayer, _: MainThreadMarker) -> Playback {
    // SAFETY: on the main thread.
    unsafe {
        let Some(item) = player.currentItem() else { return Playback::Loading };
        if item.status() == AVPlayerItemStatus::Failed {
            let why = item.error().map(|e| e.localizedDescription().to_string());
            return Playback::Failed(why.unwrap_or_default());
        }
        match player.timeControlStatus() {
            AVPlayerTimeControlStatus::Playing => Playback::Playing,
            AVPlayerTimeControlStatus::Paused => Playback::Paused,
            _ => Playback::Loading,
        }
    }
}

impl TvPlayer {
    /// `None` off the main thread, where AppKit can't be used.
    pub fn new(video: &NativeView, picker_slot: &NativeView) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        // SAFETY: plain AVFoundation/AVKit setup on the main thread.
        unsafe {
            let player = AVPlayer::new(mtm);
            player.setAllowsExternalPlayback(true);

            let view = picture(&player, mtm);
            attach(video, &view);

            let picker = AVRoutePickerView::new(mtm);
            picker.setPlayer(Some(&player));
            picker.setRoutePickerButtonBordered(false);
            picker.setRoutePickerButtonColor_forState(
                Some(&NSColor::whiteColor()),
                AVRoutePickerViewButtonState::Normal,
            );
            attach(picker_slot, &picker);

            Some(Self { mtm, player, view, next: None, back: 0.0, picker, tv_volume: TvVolume::default(), awake: None })
        }
    }

    fn window(&self) -> Option<Retained<NSWindow>> {
        // The view may be out of the window, as it is while browsing. The button never is.
        self.view.window().or_else(|| self.picker.window())
    }

    /// The window's frame and the free part of its screen, as `[x, y, w, h]` from the top left.
    pub fn window_and_screen(&self) -> Option<([f64; 4], [f64; 4])> {
        let window = self.window()?;
        // AppKit counts from the bottom of the first screen.
        let top = NSScreen::screens(self.mtm).firstObject()?.frame().size.height;
        let flip = |r: objc2_foundation::NSRect| {
            [r.origin.x, top - r.origin.y - r.size.height, r.size.width, r.size.height]
        };
        Some((flip(window.frame()), flip(window.screen()?.visibleFrame())))
    }

    /// Keeps the window above other apps, on every desktop.
    pub fn set_floating(&self, on: bool) {
        let Some(window) = self.window() else { return };
        window.setLevel(if on { NSFloatingWindowLevel } else { NSNormalWindowLevel });
        // A window can't both fill the screen itself and sit above other full-screen apps.
        let mut behavior = window.collectionBehavior();
        behavior.set(NSWindowCollectionBehavior::FullScreenPrimary, !on);
        behavior.set(NSWindowCollectionBehavior::CanJoinAllSpaces, on);
        behavior.set(NSWindowCollectionBehavior::FullScreenAuxiliary, on);
        window.setCollectionBehavior(behavior);
    }

    /// The close, minimise and zoom buttons.
    pub fn hide_window_buttons(&self, hide: bool) {
        let Some(window) = self.window() else { return };
        for button in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
            if let Some(button) = window.standardWindowButton(button).filter(|b| b.isHidden() != hide) {
                button.setHidden(hide);
            }
        }
    }

    pub fn is_full_screen(&self) -> bool {
        self.window().is_some_and(|w| w.styleMask().contains(NSWindowStyleMask::FullScreen))
    }

    pub fn hide_pointer(&self) {
        NSCursor::setHiddenUntilMouseMoves(true);
    }

    pub fn load(&mut self, url: &str) {
        self.load_live(url, 0.0);
    }

    /// Starts a live stream `back` seconds further from the newest moment than usual.
    pub fn load_live(&mut self, url: &str, back: f64) {
        self.drop_next();
        self.back = back;
        let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else { return };
        // SAFETY: a fresh item, used by this player only, on the main thread.
        unsafe {
            let item = AVPlayerItem::playerItemWithURL(&url, self.mtm);
            if back > 0.0 {
                item.setConfiguredTimeOffsetFromLive(CMTime::with_seconds(USUAL + back, 600));
            }
            self.player.replaceCurrentItemWithPlayerItem(Some(&item));
            self.player.play();
        }
    }

    /// Changes to another address of the same broadcast without a break: it gets ready out of sight,
    /// and `follow_next` lets it take over.
    pub fn change_to(&mut self, url: &str) {
        // The TV can only follow one player.
        if self.on_tv() || matches!(self.playback(), Playback::Failed(_)) {
            return self.load(url);
        }
        self.drop_next();
        // SAFETY: main thread, as `self` can't leave it.
        let Some(playing) = (unsafe { self.player.currentItem() }) else { return self.load(url) };
        let Some(address) = NSURL::URLWithString(&NSString::from_str(url)) else { return };
        // SAFETY: a fresh player, item and view, on the main thread.
        unsafe {
            let player = AVPlayer::new(self.mtm);
            player.setAllowsExternalPlayback(false);
            player.setMuted(true);
            let item = AVPlayerItem::playerItemWithURL(&address, self.mtm);
            player.replaceCurrentItemWithPlayerItem(Some(&item));
            player.play();
            let view = picture(&player, self.mtm);
            if let Some(host) = self.view.superview() {
                view.setFrame(self.view.frame());
                view.setAutoresizingMask(self.view.autoresizingMask());
                host.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, Some(&self.view));
            }
            let now = Instant::now();
            self.next = Some(Next {
                url: url.to_owned(),
                player,
                view,
                since: now,
                moved: now,
                tries: 0,
                lead: 0.0,
                here: Watch::new(playing),
                there: Watch::new(item),
                compared_since: None,
                compared: now,
                likely: None,
                shift: None,
            });
        }
    }

    pub fn is_changing(&self) -> bool {
        self.next.is_some()
    }

    pub fn drop_next(&mut self) {
        if let Some(next) = self.next.take() {
            next.view.removeFromSuperview();
            // SAFETY: main thread, as `self` can't leave it.
            unsafe { next.player.replaceCurrentItemWithPlayerItem(None) }
        }
    }

    /// Lets the next stream take over once it shows the same moment as this one. Waits while the
    /// viewer is `busy` moving about in the stream, or has paused it.
    pub fn follow_next(&mut self, busy: bool) {
        let (on_tv, current) = (self.on_tv(), self.playback());
        let Some(next) = &mut self.next else { return };
        if on_tv {
            let url = next.url.clone();
            return self.load(&url);
        }
        if next.view.frame() != self.view.frame() {
            next.view.setFrame(self.view.frame());
        }
        let ready = playback_of(&next.player, self.mtm);
        // SAFETY: main thread, as `self` can't leave it.
        let shows = ready == Playback::Playing && unsafe { next.view.isReadyForDisplay() };
        if matches!(ready, Playback::Failed(_)) || (!shows && next.moved.max(next.since).elapsed() > GIVE_UP) {
            return self.drop_next();
        }
        next.here.look(&self.player);
        next.there.look(&next.player);
        if !shows || busy || current == Playback::Paused || next.moved.elapsed() < STEADY {
            return;
        }
        if current == Playback::Playing
            && let (Some(here), Some(there)) =
                (place_of(&self.player, self.mtm), place_of(&next.player, self.mtm))
        {
            let (mut gap, mut near) = apart(Place { behind: here.behind + self.back, ..here }, there);
            if let Some(shift) = next.shift {
                (gap, near) = (here.at + shift - there.at, IN_STEP);
            }
            // What it doesn't have yet can't be waited for: it stays as far behind.
            if gap.abs() > near && gap <= there.reach - there.at && next.tries < TRIES {
                if next.tries > 0 && near == IN_STEP {
                    next.lead += gap;
                }
                next.tries += 1;
                next.moved = Instant::now();
                // SAFETY: main thread, as `self` can't leave it.
                unsafe {
                    let to = there.at + gap + next.lead;
                    let exact = CMTime::with_seconds(0.0, 600);
                    next.player.seekToTime_toleranceBefore_toleranceAfter(CMTime::with_seconds(to, 600), exact, exact);
                }
                return;
            }
            if next.shift.is_none() {
                let started = *next.compared_since.get_or_insert_with(Instant::now);
                if !next.here.seen.are_still() && started.elapsed() < COMPARE {
                    next.compare(there.at + gap - here.at);
                    return;
                }
            }
        }
        self.take_over();
    }

    fn take_over(&mut self) {
        let Some(next) = self.next.take() else { return };
        self.back = 0.0;
        let subtitles = self.subtitles();
        let old = std::mem::replace(&mut self.player, next.player);
        let old_view = std::mem::replace(&mut self.view, next.view);
        if let Some(on) = subtitles {
            self.set_subtitles(on);
        }
        // SAFETY: main thread, as `self` can't leave it.
        unsafe {
            self.player.setVolume(old.volume());
            self.player.setMuted(old.isMuted());
            old.setMuted(true);
            old_view.removeFromSuperview();
            old.replaceCurrentItemWithPlayerItem(None);
            self.player.setAllowsExternalPlayback(true);
            self.picker.setPlayer(Some(&self.player));
        }
    }

    pub fn unload(&mut self) {
        self.drop_next();
        // SAFETY: main thread, as `self` can't leave it.
        unsafe { self.player.replaceCurrentItemWithPlayerItem(None) }
    }

    pub fn toggle(&self) {
        // SAFETY: main thread, as `self` can't leave it.
        unsafe {
            if self.player.timeControlStatus() == AVPlayerTimeControlStatus::Paused {
                self.player.play();
            } else {
                self.player.pause();
            }
        }
    }

    /// The app's own sound, as a signal level from 0 to 1. The Mac's volume is left alone.
    pub fn set_sound(&self, gain: f32, muted: bool) {
        // SAFETY: main thread, as `self` can't leave it.
        unsafe {
            self.player.setVolume(gain);
            self.player.setMuted(muted);
        }
    }

    /// The device picked in the AirPlay menu, or `None` when the sound comes from this Mac.
    pub fn output(&mut self) -> Option<Output> {
        self.tv_volume.read(&self.player)
    }

    pub fn set_output_level(&mut self, level: f32) {
        self.tv_volume.set(&self.player, level);
    }

    pub fn level_before_silence(&self) -> f32 {
        self.tv_volume.before_silence()
    }

    pub fn timeline(&self) -> Option<Timeline> {
        timeline_of(&self.player, self.mtm)
    }

    pub fn seek(&self, to: f64) {
        // SAFETY: main thread, as `self` can't leave it.
        unsafe { self.player.seekToTime(CMTime::with_seconds(to, 600)) }
    }

    fn subtitle_group(&self) -> Option<(Retained<AVPlayerItem>, Retained<AVMediaSelectionGroup>)> {
        // SAFETY: main thread, and a ready item has already loaded its groups, so this can't block.
        unsafe {
            let item = self.player.currentItem()?;
            if item.status() != AVPlayerItemStatus::ReadyToPlay {
                return None;
            }
            #[allow(deprecated)]
            let group =
                item.asset().mediaSelectionGroupForMediaCharacteristic(AVMediaCharacteristicLegible?)?;
            Some((item, group))
        }
    }

    /// Whether subtitles show, or `None` when the stream has none.
    pub fn subtitles(&self) -> Option<bool> {
        let (item, group) = self.subtitle_group()?;
        // SAFETY: the group belongs to this item.
        unsafe {
            let selection = item.currentMediaSelection();
            Some(selection.selectedMediaOptionInMediaSelectionGroup(&group).is_some())
        }
    }

    pub fn set_subtitles(&self, on: bool) {
        let Some((item, group)) = self.subtitle_group() else { return };
        // SAFETY: the option comes from the group, which belongs to this item.
        unsafe {
            let option = if on { group.options().firstObject() } else { None };
            item.selectMediaOption_inMediaSelectionGroup(option.as_deref(), &group);
        }
    }

    /// The button is a native view, so its hover text has to be native too.
    pub fn set_airplay_help(&self, text: &str) {
        self.picker.setToolTip(Some(&NSString::from_str(text)));
    }

    /// Playing on the TV rather than in the window.
    pub fn on_tv(&self) -> bool {
        // SAFETY: main thread, as `self` can't leave it.
        unsafe { self.player.isExternalPlaybackActive() }
    }

    pub fn playback(&self) -> Playback {
        playback_of(&self.player, self.mtm)
    }

    pub fn keep_awake(&mut self, on: bool) {
        let info = NSProcessInfo::processInfo();
        if on && self.awake.is_none() {
            self.awake = Some(info.beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiated | NSActivityOptions::IdleSystemSleepDisabled,
                &NSString::from_str("Playing live TV"),
            ));
        } else if !on && let Some(token) = self.awake.take() {
            // SAFETY: the token came from `beginActivity` and is ended once.
            unsafe { info.endActivity(&token) };
        }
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
}
