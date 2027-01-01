//! Imbakassinn: RÚV live, with a button that sends it to a TV over AirPlay on a Mac.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg_attr(target_os = "macos", path = "mac/account.rs")]
#[cfg_attr(windows, path = "windows/account.rs")]
mod account;
mod browse;
mod catalog;
#[cfg(windows)]
#[path = "windows/curtain.rs"]
mod curtain;
mod guide;
mod handover;
mod icons;
mod matching;
#[cfg_attr(target_os = "macos", path = "mac/player.rs")]
#[cfg_attr(windows, path = "windows/player.rs")]
mod player;
mod preferences;
#[cfg_attr(target_os = "macos", path = "mac/reminders.rs")]
#[cfg_attr(windows, path = "windows/reminders.rs")]
mod reminders;
mod ruv;
mod settings;
#[cfg(target_os = "macos")]
#[path = "mac/tv_volume.rs"]
mod tv_volume;

use std::path::PathBuf;
use std::time::Duration;

use chrono::{DateTime, Datelike, Local, Months, NaiveDate, Utc};
use account::Account;
use browse::Browse;
use catalog::{Part, Pictures, Serie};
use guide::{Channel, Episode, Programme, Stream};
use handover::{Output, Playback, Timeline};
use player::TvPlayer;
use ruv::Answer;
use settings::{Reminder, Settings, Watched};
use rune::tok::{self, type_};
use rune::{
    App, AppSpec, Color, Cursor, Cx, Drag, El, Icon, Key, KeyEvent, Latest, NativeView, Phase, PointerEvent,
    PopupItem, PopupMenu, ScrollSource, ScrollSpec, SurfaceFit, Tx, Waker, col, el, icon, row, text,
};

const TICK: Duration = Duration::from_secs(1);
/// Quicker while the sign-in window is open, so it shows its page as soon as that is ready.
const SIGN_IN_TICK: Duration = Duration::from_millis(50);
/// While another stream gets ready to take over.
const CHANGE_TICK: Duration = Duration::from_millis(50);
/// While the picture grows to the full screen or shrinks back.
const TURN_TICK: Duration = Duration::from_millis(15);
/// Quicker while a TV plays, so the slider keeps up with the one in the AirPlay menu.
const TV_TICK: Duration = Duration::from_millis(250);
/// The schedule's own `maxage`.
const REFRESH_S: f64 = 600.0;
const RETRY_S: f64 = 5.0;
/// Moving to within this of the newest moment means going live.
const SNAP_S: f64 = 30.0;
/// A TV buffers, so it plays live some 30 s behind the newest moment. Only a stall gets this far.
const STALLED_S: f64 = 90.0;
const SKIP_S: f64 = 15.0;
/// How long a seek may take before the player's own clock is trusted again.
const SEEK_S: f64 = 3.0;

/// How long the next episode waits, so there is time to say no.
const NEXT_S: f64 = 10.0;
/// How long the controls over the picture stay after the pointer stops.
const CONTROLS_S: f64 = 2.5;
/// A hand that just pressed still moves the pointer a little.
const SHAKE: f32 = 12.0;
const SAVE_S: f64 = 5.0;
const VOLUME_STEP: f32 = 0.05;

const SMALLEST: (f32, f32) = (720.0, 420.0);
const MINI: (f32, f32) = (400.0, 225.0);
const MINI_SMALLEST: (f32, f32) = (256.0, 144.0);
/// How long live waits for the viewer's own address before it settles for the plain one.
const HOLD_S: f64 = 5.0;
/// How much further behind the plain stream plays while the viewer's own gets ready.
const ROOM_S: f64 = 12.0;
const CONTROLS_H: f32 = 80.0;
/// Where the controls have room for the volume slider too.
const ROOMY_W: f32 = 600.0;

/// As thin as fits the window's own buttons, which sit centred in it.
const HEADER_H: f32 = 32.0;
const GUIDE_W: f32 = 270.0;
const FIND_KEY: &str = if cfg!(windows) { "Ctrl+F" } else { "⌘F" };
const SETTINGS_KEY: &str = if cfg!(windows) { "Ctrl+," } else { "⌘," };
#[cfg(windows)]
const ICON: &[u8] = include_bytes!("../assets/imbakassinn.png");
const KNOB: f32 = 12.0;
const SCRUB_H: f32 = 20.0;
const TRACK_H: f32 = 4.0;
const VOLUME_W: f32 = 96.0;

/// A programme picked from the guide, played on demand instead of the live channel.
struct Show {
    programme: Programme,
    step: Step,
    /// The series it is part of, once RÚV has answered.
    serie: Option<Serie>,
    /// Where to start, until the video is ready to go there.
    resume: Option<f64>,
    ending: Option<Ending>,
}

/// The programme is over and another one follows it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ending {
    /// When it starts by itself, if it does.
    next_at: Option<f64>,
}

impl Show {
    fn new(programme: Programme) -> Self {
        Self { programme, step: Step::Finding, serie: None, resume: None, ending: None }
    }

    fn part(&self) -> Option<&Part> {
        self.serie.as_ref()?.part(&self.programme.episode.as_ref()?.id)
    }

    fn next(&self) -> Option<(&Serie, &Part)> {
        let serie = self.serie.as_ref()?;
        Some((serie, serie.after(&self.programme.episode.as_ref()?.id)?))
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Finding,
    /// Waiting for the viewer's own address for this video.
    Unlocking(String),
    /// RÚV wants a sign-in before it plays this video.
    Locked(String),
    Playing,
    Failed(String),
}

struct State {
    channel: Channel,
    video: NativeView,
    picker: NativeView,
    player: Option<TvPlayer>,
    #[cfg(windows)]
    picture_place: [f32; 4],
    streams: Latest<Result<Stream, String>>,
    schedules: Latest<Result<Vec<Programme>, String>>,
    /// Outside Iceland, so programmes marked `domestic` need a sign-in. Assumed until RÚV answers.
    geoblock: bool,
    show: Option<Show>,
    episodes: Latest<Result<Episode, String>>,
    /// Only made outside Iceland, where signing in matters.
    account: Option<Account>,
    signed_in: bool,
    /// The live stream's plain address while it waits for the viewer's own, and when to settle for it.
    held_live: Option<(String, f64)>,
    /// The plain address playing live, which the viewer's own can take over from.
    plain_live: Option<String>,
    waker: Option<Waker>,
    programmes: Vec<Programme>,
    schedule_error: bool,
    /// Another day picked in the guide, with its programmes; `None` is today.
    day: Option<NaiveDate>,
    days: Latest<Result<Vec<Programme>, String>>,
    /// `None` while loading.
    day_programmes: Option<Result<Vec<Programme>, String>>,
    /// When to ask for that day again after failing to get it.
    day_retry_at: Option<f64>,
    /// The first day of the month the calendar shows, while it is open.
    calendar: Option<NaiveDate>,
    /// The programme showing its description, and the one today's list last scrolled to.
    open: Option<DateTime<Utc>>,
    scrolled_to: Option<DateTime<Utc>>,
    /// Top and bottom of today's list and of that programme in it, and whether the viewer has it in
    /// view, which is looked at again after scrolling.
    list_span: (f32, f32),
    on_span: (f32, f32),
    on_in_view: bool,
    scrolled: bool,
    now: DateTime<Utc>,
    playback: Playback,
    on_tv: bool,
    timeline: Option<Timeline>,
    /// Watching live: true until the viewer rewinds or pauses.
    following: bool,
    seek_until: f64,
    /// Where on the timeline (0 to 1) the knob is being dragged, and where the pointer rests.
    dragging: Option<f64>,
    hovering: f64,
    /// The app's own sound, for when this computer plays it.
    volume: f32,
    muted: bool,
    /// The TV that plays the sound instead, with its own volume.
    output: Option<Output>,
    subtitles: Option<bool>,
    /// The viewer's own choice, kept when the stream reloads.
    want_subtitles: Option<bool>,
    refresh_at: f64,
    retry_at: Option<f64>,
    settings: Settings,
    /// Where the settings are kept, and what was last written there. Tests have no file.
    file: Option<PathBuf>,
    saved: Settings,
    save_at: f64,
    settings_open: bool,
    browse: Browse,
    pictures: Option<Pictures>,
    show_series: Latest<Result<Serie, String>>,
    /// The window's frame from before it became a mini player.
    mini: Option<[f32; 4]>,
    /// The width the window is growing back to from a mini player, and when to stop waiting for it.
    growing: Option<(f32, f64)>,
    /// When the window should fill the screen, once the picture has grown over it.
    full_at: Option<f64>,
    /// The picture takes the whole window, as it does in full screen.
    filled: bool,
    clock: f64,
    /// The controls over the picture, in full screen and the mini player.
    controls_until: f64,
    controls_shown: bool,
    /// Put away by a press on the picture, and where, until the pointer leaves that spot.
    controls_away: Option<(f32, f32)>,
    pointer: (f32, f32),
}

impl State {
    fn new() -> Self {
        Self {
            channel: Channel::Ruv,
            video: NativeView::new(),
            picker: NativeView::new(),
            player: None,
            #[cfg(windows)]
            picture_place: [0.0; 4],
            streams: Latest::default(),
            schedules: Latest::default(),
            geoblock: true,
            show: None,
            episodes: Latest::default(),
            account: None,
            signed_in: false,
            held_live: None,
            plain_live: None,
            waker: None,
            programmes: Vec::new(),
            schedule_error: false,
            day: None,
            days: Latest::default(),
            day_programmes: None,
            day_retry_at: None,
            calendar: None,
            open: None,
            scrolled_to: None,
            list_span: (0.0, 0.0),
            on_span: (0.0, 0.0),
            on_in_view: true,
            scrolled: false,
            now: Utc::now(),
            playback: Playback::Loading,
            on_tv: false,
            timeline: None,
            following: true,
            seek_until: 0.0,
            dragging: None,
            hovering: 0.0,
            volume: 1.0,
            muted: false,
            output: None,
            subtitles: None,
            want_subtitles: None,
            refresh_at: REFRESH_S,
            retry_at: None,
            settings: Settings::default(),
            file: None,
            saved: Settings::default(),
            save_at: 0.0,
            settings_open: false,
            browse: Browse::default(),
            pictures: None,
            show_series: Latest::default(),
            mini: None,
            growing: None,
            full_at: None,
            filled: false,
            clock: 0.0,
            controls_until: 0.0,
            controls_shown: false,
            controls_away: None,
            pointer: (0.0, 0.0),
        }
    }

    fn request_stream(&mut self) {
        self.show = None;
        self.forget_live();
        self.retry_at = None;
        self.playback = Playback::Loading;
        self.timeline = None;
        self.following = true;
        self.seek_until = 0.0;
        self.streams.request(self.channel, guide::fetch_stream);
    }

    fn play(&mut self, programme: Programme) {
        let Some(episode) = programme.episode.clone() else { return };
        let mut show = Show::new(programme);
        show.resume = self.settings.place(&episode).map(|w| w.at);
        self.show = Some(show);
        self.show_series.request(episode.serie, catalog::fetch_serie);
        self.forget_live();
        self.retry_at = None;
        self.playback = Playback::Loading;
        self.timeline = None;
        self.following = false;
        self.seek_until = 0.0;
        if let Some(p) = &mut self.player {
            p.unload();
        }
        self.episodes.request(episode, guide::fetch_episode);
    }

    fn play_part(&mut self, serie: Serie, part: &Part) {
        self.play(Programme {
            start: DateTime::UNIX_EPOCH,
            end: DateTime::UNIX_EPOCH + chrono::Duration::seconds(part.duration as i64),
            title: serie.title.clone(),
            description: if part.description.trim().is_empty() { &serie.description } else { &part.description }.clone(),
            domestic_only: part.scope.eq_ignore_ascii_case("domestic"),
            episode: Some(serie.episode(part)),
        });
        if let Some(show) = &mut self.show {
            show.serie = Some(serie);
        }
    }

    fn play_watched(&mut self, watched: &Watched) {
        self.browse.open = false;
        self.play(Programme {
            start: DateTime::UNIX_EPOCH,
            end: DateTime::UNIX_EPOCH,
            title: watched.title.clone(),
            description: String::new(),
            domestic_only: false,
            episode: Some(watched.episode.clone()),
        });
    }

    fn play_next(&mut self) {
        if let Some((serie, part)) = self.show.as_ref().and_then(Show::next) {
            let (serie, part) = (serie.clone(), part.clone());
            self.play_part(serie, &part);
        }
    }

    /// Goes to where the viewer stopped last time, keeps the place, and notices the end.
    fn follow_show(&mut self, clock: f64) {
        let (Some(show), Some(t)) = (&mut self.show, self.timeline) else { return };
        if show.step != Step::Playing || self.playback == Playback::Loading {
            return;
        }
        if let Some(to) = show.resume.take() {
            return self.seek(to, clock);
        }
        if let Some(episode) = show.programme.episode.clone() {
            let part = show.part();
            let picture = part.and_then(|p| p.image.clone()).or_else(|| show.serie.as_ref()?.picture.clone());
            self.settings.watch(Watched {
                episode,
                title: show.programme.title.clone(),
                part: part.map(|p| p.title.clone()).unwrap_or_default(),
                picture,
                at: t.at,
                length: t.end,
            });
        }
        let over = self.playback == Playback::Paused && t.at >= t.end - 1.0;
        if !over || show.next().is_none() {
            show.ending = None;
            return;
        }
        let next_at = self.settings.play_next.then_some(clock + NEXT_S);
        let ending = show.ending.get_or_insert(Ending { next_at });
        if ending.next_at.is_some_and(|at| clock >= at) {
            self.play_next();
        }
    }

    fn stay(&mut self) {
        if let Some(show) = &mut self.show {
            show.ending = Some(Ending { next_at: None });
        }
    }

    fn toggle_reminder(&mut self, start: DateTime<Utc>, title: &str) {
        let reminder = Reminder { channel: self.channel, start, title: title.to_owned() };
        if self.settings.reminder(self.channel, start).is_some() {
            reminders::remove(&reminder);
            self.settings.reminders.retain(|r| r.id() != reminder.id());
        } else {
            reminders::add(&reminder);
            self.settings.reminders.push(reminder);
        }
    }

    fn watch_live(&mut self, channel: Channel, clock: f64) {
        self.browse.open = false;
        if self.channel == channel {
            self.go_live(clock);
        } else {
            self.select(channel);
        }
    }

    fn follow_reminders(&mut self, clock: f64) {
        let pressed = reminders::take_pressed()
            .and_then(|id| Channel::ALL.into_iter().find(|c| id.rsplit_once('-').is_some_and(|(slug, _)| slug == c.slug())));
        let now = self.now;
        let due = self.settings.reminders.iter().find(|r| r.start <= now).cloned();
        if due.is_some() {
            self.settings.reminders.retain(|r| r.start > now);
        }
        // One from long ago, when the app was closed, is no reason to change the channel.
        let due = due.filter(|r| self.settings.follow_reminders && now - r.start < chrono::Duration::minutes(5));
        if let Some(channel) = pressed.or(due.map(|r| r.channel)) {
            self.watch_live(channel, clock);
        }
    }

    fn save(&mut self) {
        let Some(file) = &self.file else { return };
        if self.settings.remember {
            self.settings.channel = self.channel;
            (self.settings.volume, self.settings.muted) = (self.volume, self.muted);
            self.settings.subtitles = self.want_subtitles;
        }
        if self.settings != self.saved {
            if let Err(why) = self.settings.write(file) {
                eprintln!("could not save the settings: {why}");
            }
            self.saved = self.settings.clone();
        }
    }

    fn toggle_browse(&mut self, tx: &mut Tx) {
        keep_picture(tx);
        if self.browse.open {
            self.browse.open = false;
        } else {
            self.browse.show();
        }
    }

    fn toggle_full_screen(&mut self, tx: &mut Tx) {
        let shown = self.shows_picture();
        if let Some(p) = &mut self.player {
            if p.is_turning() {
                return;
            }
            if p.is_full_screen() {
                if shown {
                    p.shrink();
                }
            } else if shown && let Some(wait) = p.grow() {
                self.full_at = Some(tx.clock() + wait);
                tx.wake_after(TURN_TICK);
                return;
            }
        }
        self.change_full_screen(tx);
    }

    /// Whether the picture itself can be seen, and nothing in its place or over it.
    fn shows_picture(&self) -> bool {
        let covered = self.show.as_ref().is_some_and(|s| s.ending.is_some() || matches!(s.step, Step::Locked(_)));
        let full = self.player.as_ref().is_some_and(TvPlayer::is_full_screen);
        !covered && !(full && (self.browse.open || self.settings_open))
    }

    fn leave_full_screen(&mut self, tx: &mut Tx) {
        let shown = self.shows_picture();
        if let Some(p) = self.player.as_mut().filter(|p| shown && p.is_full_screen()) {
            p.shrink();
            tx.wake_after(TURN_TICK);
        }
        tx.set_full_screen(false);
    }

    fn change_full_screen(&mut self, tx: &mut Tx) {
        keep_picture(tx);
        if self.mini.is_some() {
            self.change_mini(tx);
            // Asked for both at once, Windows ends up with the size and not the full screen.
            if cfg!(windows) {
                self.full_at = Some(tx.clock() + 0.1);
                tx.wake_after(TURN_TICK);
                return;
            }
        }
        self.browse.open = false;
        self.settings_open = false;
        self.show_controls(tx.clock());
        tx.toggle_full_screen();
    }

    fn toggle_filled(&mut self, tx: &mut Tx) {
        if self.player.as_ref().is_some_and(TvPlayer::is_turning) {
            return;
        }
        keep_picture(tx);
        if self.mini.is_some() {
            self.toggle_mini(tx);
        }
        // From full screen it goes to the window, filled.
        let full = self.player.as_ref().is_some_and(TvPlayer::is_full_screen);
        self.filled = full || !self.fills();
        self.leave_full_screen(tx);
        self.browse.open = false;
        self.settings_open = false;
        self.show_controls(tx.clock());
    }

    /// Whether the picture fills the window now, and not a page opened over it.
    fn fills(&self) -> bool {
        self.filled && !self.browse.open && !self.settings_open
    }

    /// A small window above everything else, in the screen's bottom right corner.
    fn toggle_mini(&mut self, tx: &mut Tx) {
        let shown = self.shows_picture();
        if let Some(p) = &mut self.player {
            if p.is_turning() {
                return;
            }
            if shown {
                p.glide(self.mini.is_some());
                tx.wake_after(TURN_TICK);
            }
        }
        self.change_mini(tx);
    }

    fn change_mini(&mut self, tx: &mut Tx) {
        let Some(p) = &self.player else { return };
        keep_picture(tx);
        if let Some(frame) = self.mini.take() {
            p.set_floating(false);
            tx.set_window_size_limits(Some(SMALLEST), None);
            tx.set_window_frame(frame);
            self.growing = Some((frame[2], tx.clock() + 1.0));
            return;
        }
        let Some((window, screen)) = p.window_and_screen().filter(|_| !p.is_full_screen()) else { return };
        let (w, h) = MINI;
        p.set_floating(true);
        self.mini = Some(window.map(|v| v as f32));
        self.show_controls(tx.clock());
        let [x, y, screen_w, screen_h] = screen.map(|v| v as f32);
        tx.set_window_size_limits(Some(MINI_SMALLEST), None);
        tx.set_window_frame([x + screen_w - w - 20.0, y + screen_h - h - 20.0, w, h]);
    }

    /// The controls come back when the pointer moves over the picture.
    fn pointer_moved(&mut self, (x, y): (f32, f32), clock: f64) {
        self.pointer = (x, y);
        if self.controls_away.is_none_or(|from| (x - from.0).hypot(y - from.1) > SHAKE) {
            self.show_controls(clock);
        }
    }

    fn show_controls(&mut self, clock: f64) {
        self.controls_away = None;
        self.controls_until = clock + CONTROLS_S;
        self.controls_shown = true;
    }

    /// A press on the picture puts the controls away, even when paused, or brings them back.
    fn press_picture(&mut self, clock: f64) {
        if !self.controls_shown {
            return self.show_controls(clock);
        }
        self.controls_away = Some(self.pointer);
        self.controls_shown = false;
        if let Some(p) = &self.player {
            p.hide_pointer();
        }
    }

    /// From the start of what is on now, as far back as the live timeline reaches.
    fn play_from_start(&mut self, start: DateTime<Utc>, clock: f64) {
        if let Some(t) = self.timeline {
            self.seek(t.end - (self.now - start).num_seconds() as f64, clock);
        }
    }

    fn found(&mut self, episode: Result<Episode, String>) {
        let Some(show) = &mut self.show else { return };
        match episode {
            Err(why) => show.step = Step::Failed(why),
            Ok(episode) => {
                let domestic = episode.domestic_only() || show.programme.domestic_only;
                match episode.file.filter(|f| f.starts_with("https://")) {
                    None => show.step = Step::Failed("Upptakan er ekki komin á vefinn".into()),
                    Some(file) if domestic && self.geoblock => {
                        show.step = Step::Locked(file);
                        if self.signed_in {
                            self.unlock();
                        }
                    }
                    Some(file) => self.start_show(&file),
                }
            }
        }
    }

    fn start_show(&mut self, address: &str) {
        if let Some(show) = &mut self.show {
            show.step = Step::Playing;
        }
        if let Some(p) = &mut self.player {
            p.load(address);
        }
    }

    fn unlock(&mut self) {
        if let (Some(Show { step, .. }), Some(account)) = (&mut self.show, &mut self.account)
            && let Step::Locked(file) = step
        {
            account.address_for(file);
            *step = Step::Unlocking(std::mem::take(file));
        }
    }

    fn sign_in(&mut self) {
        if let Some(account) = &mut self.account {
            account.sign_in();
        }
    }

    fn sign_out(&mut self) {
        if let Some(account) = &mut self.account {
            account.sign_out();
        }
    }

    fn load_live(&mut self, stream: Stream) {
        self.geoblock = stream.geoblock;
        if self.geoblock && self.account.is_none() {
            self.account = self.waker.clone().and_then(Account::new);
        }
        if self.show.is_some() {
            return;
        }
        match &mut self.account {
            Some(account) if self.geoblock && self.signed_in => {
                account.address_for(&stream.url);
                self.held_live = Some((stream.url, self.clock + HOLD_S));
            }
            _ => self.load_plain(stream.url),
        }
    }

    fn load(&mut self, address: &str) {
        if let Some(p) = &mut self.player {
            p.load(address);
        }
    }

    fn load_plain(&mut self, address: String) {
        // The viewer's own stream is a little later than the plain one. It can only take over without
        // showing anything twice if the plain one stays back enough for it to have caught up.
        let own_follows = self.geoblock && !self.signed_in && !self.settings.signed_out;
        if let Some(p) = &mut self.player {
            p.load_live(&address, if own_follows { ROOM_S } else { 0.0 });
        }
        self.plain_live = Some(address);
    }

    /// Nothing asked for live matters any more.
    fn forget_live(&mut self) {
        (self.held_live, self.plain_live) = (None, None);
        if let Some(p) = &mut self.player {
            p.drop_next();
        }
    }

    fn answered(&mut self, answer: Answer) {
        let (url, own) = match answer {
            Answer::SignedIn(yes) => {
                let new = yes && !self.signed_in;
                self.signed_in = yes;
                self.settings.signed_out = !yes;
                if yes {
                    self.unlock();
                }
                // Live has a stream of its own for signed-in viewers abroad. The plain one plays
                // until it is ready.
                if new && let (Some(url), Some(account)) = (&self.plain_live, &mut self.account) {
                    account.address_for(url);
                }
                return;
            }
            Answer::Address { url, own } => (url, Ok(own)),
            Answer::Unreachable { url } => (url, Err(())),
        };
        if self.held_live.as_ref().is_some_and(|(held, _)| *held == url) {
            self.held_live = None;
            match own {
                Ok(Some(own)) => self.load(&own),
                _ => self.load_plain(url),
            }
            return;
        }
        if self.plain_live.as_ref() == Some(&url) {
            if let Ok(Some(own)) = own {
                self.plain_live = None;
                if let Some(p) = &mut self.player {
                    p.change_to(&own);
                }
            }
            return;
        }
        let Some(show) = self.show.as_mut().filter(|s| s.step == Step::Unlocking(url.clone())) else {
            return;
        };
        match own {
            Ok(Some(own)) => self.start_show(&own),
            Ok(None) => {
                show.step = Step::Locked(url);
                self.signed_in = false;
            }
            Err(()) => show.step = Step::Failed("Næ ekki sambandi við RÚV".into()),
        }
    }

    fn request_schedule(&mut self) {
        self.schedules.request((self.channel, guide::tv_day(Utc::now())), guide::fetch_schedule);
    }

    fn show_day(&mut self, day: NaiveDate) {
        self.day = (day != guide::tv_day(self.now)).then_some(day);
        self.day_programmes = None;
        self.open = None;
        self.scrolled_to = None;
        self.request_day();
    }

    fn request_day(&mut self) {
        self.day_retry_at = None;
        if let Some(day) = self.day {
            self.days.request((self.channel, day), guide::fetch_schedule);
        }
    }

    /// Today's schedule, asked for again soon if it couldn't be had.
    fn schedule_came(&mut self, programmes: Result<Vec<Programme>, String>) {
        self.schedule_error = programmes.is_err();
        match programmes {
            Ok(programmes) => self.programmes = programmes,
            Err(_) => self.refresh_at = self.clock + RETRY_S,
        }
    }

    /// When the schedule that couldn't be had is asked for again, in words. `None` if nothing failed.
    fn schedule_retry(&self) -> Option<String> {
        let at = match (self.day, &self.day_programmes) {
            (None, _) if self.programmes.is_empty() && self.schedule_error => {
                // Further off is the usual refresh, set when the new try began.
                Some(self.refresh_at).filter(|at| at - self.clock <= RETRY_S)
            }
            (Some(_), Some(Err(_))) => self.day_retry_at,
            _ => return None,
        };
        Some(match at {
            None => "Reyni aftur…".into(),
            Some(at) => format!("Reyni aftur eftir {}", seconds((at - self.clock).ceil().max(1.0) as u32)),
        })
    }

    fn day_came(&mut self, programmes: Result<Vec<Programme>, String>) {
        self.day_retry_at = programmes.is_err().then_some(self.clock + RETRY_S);
        self.day_programmes = Some(programmes);
    }

    fn toggle_calendar(&mut self) {
        let day = self.day.unwrap_or_else(|| guide::tv_day(self.now));
        self.calendar = if self.calendar.is_some() { None } else { day.with_day(1) };
    }

    fn step_month(&mut self, by: i32) {
        self.calendar = self.calendar.and_then(|month| {
            let months = Months::new(by.unsigned_abs());
            if by < 0 { month.checked_sub_months(months) } else { month.checked_add_months(months) }
        });
    }

    fn step_day(&mut self, by: i64) {
        let from = self.day.unwrap_or_else(|| guide::tv_day(self.now));
        self.show_day(from + chrono::Duration::days(by));
    }

    /// Keeps what is on at the top of today's list, moving only when the programme changes.
    fn follow_guide(&mut self, tx: &mut Tx) {
        if self.day.is_some() {
            return;
        }
        let watching = self.watching();
        let next = self.programmes.iter().find(|p| p.end > watching).map(|p| p.start);
        if let Some(start) = next
            && self.scrolled_to != next
        {
            self.scrolled_to = next;
            self.on_in_view = true;
            tx.scroll_key_to(start.to_rfc3339(), 4.0);
        }
    }

    fn select(&mut self, channel: Channel) {
        if self.channel == channel {
            return;
        }
        self.channel = channel;
        self.programmes.clear();
        self.schedule_error = false;
        if let Some(p) = &mut self.player {
            p.unload();
        }
        self.request_stream();
        self.request_schedule();
        self.show_day(self.day.unwrap_or_else(|| guide::tv_day(self.now)));
    }

    /// Seconds behind the newest moment.
    fn behind(&self) -> f64 {
        // A show has its own timeline, which says nothing about live.
        let live = self.timeline.filter(|_| self.show.is_none());
        live.map_or(0.0, |t| (t.end - t.at).max(0.0))
    }

    fn is_live(&self) -> bool {
        // Not while paused or failed, but a moment of buffering doesn't end it.
        self.following
            && self.timeline.is_some()
            && matches!(self.playback, Playback::Playing | Playback::Loading)
            && self.behind() < STALLED_S
    }

    /// When what is on screen was broadcast.
    fn watching(&self) -> DateTime<Utc> {
        self.now - chrono::Duration::seconds(self.behind() as i64)
    }

    fn seek(&mut self, to: f64, clock: f64) {
        let Some(t) = &mut self.timeline else { return };
        t.at = to.clamp(t.start, t.end);
        self.following = t.at == t.end && self.show.is_none();
        self.seek_until = clock + SEEK_S;
        if let Some(p) = &self.player {
            p.seek(t.at);
        }
    }

    fn scrub(&mut self, to: f64, clock: f64) {
        if let Some(t) = self.timeline {
            let snaps = self.show.is_none() && to >= t.end - SNAP_S;
            self.seek(if snaps { t.end } else { to }, clock);
        }
    }

    fn skip(&mut self, by: f64, clock: f64) {
        let Some(t) = self.timeline else { return };
        // The player's clock can run a little past the newest moment it knows of.
        let to = t.at.min(t.end) + by;
        if by < 0.0 {
            self.seek(to, clock);
        } else if !self.is_live() {
            self.scrub(to, clock);
        }
    }

    fn go_live(&mut self, clock: f64) {
        if self.show.is_some() {
            if let Some(p) = &mut self.player {
                p.unload();
            }
            return self.request_stream();
        }
        if self.playback == Playback::Paused {
            self.toggle();
        }
        if let Some(t) = self.timeline.filter(|_| !self.is_live()) {
            self.seek(t.end, clock);
        }
    }

    fn toggle(&mut self) {
        if let Some(p) = &self.player {
            // A finished show starts over.
            if self.show.is_some()
                && self.playback == Playback::Paused
                && self.timeline.is_some_and(|t| t.at >= t.end - 1.0)
            {
                p.seek(0.0);
            }
            p.toggle();
            self.playback = p.playback();
            self.following &= self.playback != Playback::Paused;
        }
    }

    /// The signal level for the slider's position. Hearing is roughly logarithmic, so a plain
    /// level would sound nearly the same over most of the slider.
    fn gain(&self) -> f32 {
        self.volume.powi(3)
    }

    /// Where the slider stands.
    fn level(&self) -> f32 {
        match &self.output {
            Some(output) => output.level,
            None if self.muted => 0.0,
            None => self.volume,
        }
    }

    fn is_silent(&self) -> bool {
        self.level() == 0.0
    }

    fn set_level(&mut self, level: f32) {
        let level = level.clamp(0.0, 1.0);
        let Some(output) = &mut self.output else { return self.set_sound(level, false) };
        output.level = level;
        if let Some(p) = &mut self.player {
            p.set_output_level(level);
        }
    }

    fn set_sound(&mut self, volume: f32, muted: bool) {
        (self.volume, self.muted) = (volume.clamp(0.0, 1.0), muted);
        self.apply_sound();
    }

    /// A TV gets the full signal, so that its own volume is the only one that counts.
    fn apply_sound(&self) {
        if let Some(p) = &self.player {
            match self.output {
                Some(_) => p.set_sound(1.0, false),
                None => p.set_sound(self.gain(), self.muted),
            }
        }
    }

    fn set_output(&mut self, output: Option<Output>) {
        let moved = output.is_some() != self.output.is_some();
        self.output = output;
        if moved {
            self.apply_sound();
        }
    }

    fn step_volume(&mut self, by: f32) {
        // From silence it starts at the bottom, not where it was before muting.
        self.set_level(self.level() + by);
    }

    fn toggle_mute(&mut self) {
        let silent = self.is_silent();
        if self.output.is_some() {
            let before = self.player.as_ref().map_or(1.0, TvPlayer::level_before_silence);
            self.set_level(if silent { before } else { 0.0 });
        } else if silent {
            // Unmuting has to be heard, also after the slider was dragged to nothing.
            self.set_sound(if self.volume == 0.0 { 1.0 } else { self.volume }, false);
        } else {
            self.set_sound(self.volume, true);
        }
    }

    fn toggle_subtitles(&mut self) {
        let on = self.subtitles != Some(true);
        self.want_subtitles = Some(on);
        self.subtitles = Some(on);
        if let Some(p) = &self.player {
            p.set_subtitles(on);
        }
    }

    fn start(&mut self) {
        self.player = TvPlayer::new(&self.video, &self.picker);
        #[cfg(windows)]
        if let Some(p) = &mut self.player {
            p.lay_out(self.picture_place);
        }
        self.file = Settings::path();
        self.settings = self.file.as_deref().map(Settings::read).unwrap_or_default();
        self.saved = self.settings.clone();
        if self.settings.remember {
            self.channel = self.settings.channel;
            self.want_subtitles = self.settings.subtitles;
            self.set_sound(self.settings.volume, self.settings.muted);
        }
        self.request_stream();
        self.request_schedule();
    }
}

fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    s.clock = clock;
    s.browse.poll(clock, tx);
    if s.player.is_none() {
        return false;
    }
    let signing_in = s.account.as_ref().is_some_and(Account::is_signing_in);
    tx.wake_after(match &s.output {
        _ if s.player.as_ref().is_some_and(TvPlayer::is_changing) => CHANGE_TICK,
        _ if signing_in => SIGN_IN_TICK,
        Some(_) => TV_TICK,
        // Often enough for the countdown not to skip a second.
        None if s.schedule_retry().is_some() => TV_TICK,
        None => TICK,
    });

    if let Some(p) = &mut s.player {
        p.follow_turn();
        if p.is_turning() || s.full_at.is_some() {
            tx.wake_after(TURN_TICK);
        }
    }
    if s.full_at.take_if(|at| clock >= *at).is_some() {
        s.change_full_screen(tx);
    }

    let mut stream_error = None;
    match s.streams.take() {
        Some(Ok(stream)) => s.load_live(stream),
        Some(Err(e)) if s.show.is_none() => stream_error = Some(e),
        _ => {}
    }
    if let Some(episode) = s.episodes.take() {
        s.found(episode);
    }
    if let Some(Ok(serie)) = s.show_series.take()
        && let Some(show) = s.show.as_mut().filter(|s| s.programme.episode.as_ref().is_some_and(|e| e.serie == serie.id))
    {
        show.serie = Some(serie);
    }
    let answers = s.account.as_mut().map(Account::poll).unwrap_or_default();
    for answer in answers {
        s.answered(answer);
    }
    if let Some((url, _)) = s.held_live.take_if(|(_, until)| clock >= *until) {
        s.load_plain(url);
    }
    if let Some(programmes) = s.schedules.take() {
        s.schedule_came(programmes);
    }
    if let Some(programmes) = s.days.take() {
        s.day_came(programmes);
    }
    if s.day_retry_at.is_some_and(|at| clock >= at) {
        s.request_day();
    }
    if clock >= s.refresh_at {
        s.refresh_at = clock + REFRESH_S;
        s.request_schedule();
    }

    // A failed live stream stays failed, so ask for the address again after a pause.
    if s.retry_at.is_some_and(|at| clock >= at) {
        s.request_stream();
        if let Some(p) = &mut s.player {
            p.unload();
        }
    }
    let output = s.player.as_mut().and_then(TvPlayer::output);
    s.set_output(output);
    if let Some(p) = &mut s.player {
        p.follow_next(s.dragging.is_some() || clock < s.seek_until);
        s.on_tv = p.on_tv();
        if let Some(e) = stream_error {
            s.playback = Playback::Failed(e);
        } else if s.retry_at.is_none() {
            s.playback = p.playback();
        }
        if clock >= s.seek_until {
            s.timeline = p.timeline();
        }
        if s.playback == Playback::Paused {
            s.following = false;
        }
        s.subtitles = p.subtitles();
        if let (Some(want), Some(is)) = (s.want_subtitles, s.subtitles)
            && want != is
        {
            p.set_subtitles(want);
            s.subtitles = Some(want);
        }
        p.set_airplay_help(if s.on_tv {
            "Spilar í sjónvarpinu. Smelltu til að skipta um tæki"
        } else {
            "Senda í sjónvarp með AirPlay"
        });
        let waiting = matches!(&s.show, Some(Show { step: Step::Locked(_) | Step::Failed(_), .. }));
        p.keep_awake(!waiting && matches!(s.playback, Playback::Playing | Playback::Loading));
    }
    if let Playback::Failed(why) = &s.playback {
        match &mut s.show {
            Some(show) => show.step = Step::Failed(why.clone()),
            None if s.retry_at.is_none() => s.retry_at = Some(clock + RETRY_S),
            None => {}
        }
    }
    s.now = Utc::now();
    s.follow_show(clock);
    s.follow_reminders(clock);
    s.follow_guide(tx);
    let wanted = clock < s.controls_until || s.dragging.is_some() || s.playback == Playback::Paused;
    let shown = wanted && s.controls_away.is_none();
    if s.controls_shown && !shown && let Some(p) = s.player.as_ref().filter(|p| p.is_full_screen()) {
        p.hide_pointer();
    }
    s.controls_shown = shown;
    if let Some(p) = &s.player {
        p.hide_window_buttons(s.mini.is_some() || s.fills() && !shown && !p.is_full_screen());
    }
    if clock >= s.save_at {
        s.save_at = clock + SAVE_S;
        s.save();
    }
    true
}

/// For any press that changes the view around the picture. Rune would fade the new view in, and the
/// video can't show through one that fades: it would be gone for most of a second.
pub(crate) fn keep_picture(tx: &mut Tx) {
    tx.instant();
}

/// Keys that no button or text field wanted.
fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    keep_picture(tx);
    let clock = tx.clock();
    // On a Mac ⌃⌘F is for the whole screen. On Windows Ctrl is the command key itself.
    if key.is_command('f') && (cfg!(windows) || !key.mods.ctrl) {
        s.browse.show();
        tx.focus_when_shown("search", false);
        return true;
    }
    if key.is_command(',') {
        s.settings_open = !s.settings_open;
        return true;
    }
    if key.mods.cmd || key.mods.ctrl || key.mods.alt {
        return false;
    }
    s.show_controls(clock);
    match &key.key {
        Key::Left => s.skip(-SKIP_S, clock),
        Key::Right => s.skip(SKIP_S, clock),
        Key::Up => s.step_volume(VOLUME_STEP),
        Key::Down => s.step_volume(-VOLUME_STEP),
        Key::Escape if s.mini.is_some() => s.toggle_mini(tx),
        Key::Escape if s.settings_open => s.settings_open = false,
        Key::Escape if s.browse.open => s.browse.back(),
        Key::Escape if s.filled && !s.player.as_ref().is_some_and(TvPlayer::is_full_screen) => s.filled = false,
        Key::Escape if s.player.as_ref().is_some_and(TvPlayer::is_turning) => {}
        Key::Escape => s.leave_full_screen(tx),
        Key::Text(text) => match text.to_lowercase().as_str() {
            " " | "k" => s.toggle(),
            "m" => s.toggle_mute(),
            "l" => s.go_live(clock),
            "n" => s.play_next(),
            "f" => s.toggle_full_screen(tx),
            "p" => s.toggle_mini(tx),
            "w" => s.toggle_filled(tx),
            _ => return false,
        },
        _ => return false,
    }
    true
}

fn minutes(seconds: f64) -> String {
    format!("{} mín.", (seconds / 60.0).round().max(1.0))
}

fn local_time(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local).format("%H:%M").to_string()
}

fn length(seconds: f64) -> String {
    let s = seconds.max(0.0) as i64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// RÚV's own player colours.
fn blue() -> Color {
    Color::srgb(0x1f9fe0)
}

fn red() -> Color {
    Color::srgb(0xff3b30)
}

/// The help of a button, with the key that does the same.
fn help_with_key(button: &str, help: &str) -> String {
    let key = match button {
        "play" => "Bil",
        "rewind" => "←",
        "forward" => "→",
        "mute" => "M",
        "live" => "L",
        "next-episode" => "N",
        "mini" => "P",
        "full-screen" => "F",
        "fill" => "W",
        "browse" => FIND_KEY,
        "open-settings" | "close-settings" => SETTINGS_KEY,
        "back" => "Esc",
        _ => return help.to_owned(),
    };
    format!("{help} ({key})")
}

/// "1 sekúndu", "2 sekúndur", as after "eftir". Icelandic counts 21, 31 and 101 as one, but not 11.
fn seconds(n: u32) -> String {
    let one = n % 10 == 1 && n % 100 != 11;
    format!("{n} {}", if one { "sekúndu" } else { "sekúndur" })
}

/// A programme's name, its episode and what it is about, each on its own line.
fn programme_help(title: &str, part: &str, description: &str) -> String {
    [title, part, description].map(str::trim).into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")
}

fn icon_button(key: &'static str, glyph: &'static Icon, help: &str, color: Color) -> El {
    let t = tok::theme(true);
    el().key(key).role("button").label(help).help(help_with_key(key, help)).help_above().focusable(true)
        .size(34.0, 34.0).center().radius(8.0).hover(t.control_off).press(t.control_off)
        .cursor(Cursor::Pointer)
        .child(icon(glyph, 22.0).color(color))
}

fn skip_button(key: &'static str, glyph: &'static Icon, help: &str, by: f64) -> El {
    let t = tok::theme(true);
    icon_button(key, glyph, help, t.text)
        .child(
            el().absolute(0.0, 1.0).size(34.0, 34.0).center()
                .child(text("15").font(rune::TextStyle::new(8.0, 700.0)).color(t.text)),
        )
        .on_press(move |s: &mut State, tx: &mut Tx| s.skip(by, tx.clock()))
}

fn scrub_bar(s: &State, cx: &Cx<State>) -> El {
    let t = tok::theme(true);
    let width = cx.layout_size("scrub").map_or(600.0, |[w, _]| w).max(KNOB);
    let span = s.timeline.map_or(1.0, |t| t.end - t.start);
    let shown = s.dragging.unwrap_or_else(|| match s.timeline {
        Some(t) if !s.is_live() => ((t.at - t.start) / span).clamp(0.0, 1.0),
        _ if s.show.is_some() => 0.0,
        _ => 1.0,
    });
    let knob_x = shown as f32 * (width - KNOB);
    let fraction = move |x: f32| f64::from(((x - KNOB / 2.0) / (width - KNOB)).clamp(0.0, 1.0));
    let place = |f: f64| {
        if s.show.is_some() {
            return length(f * s.timeline.map_or(0.0, |_| span));
        }
        local_time(s.now - chrono::Duration::seconds(((1.0 - f) * span) as i64))
    };
    let track_y = (SCRUB_H - TRACK_H) / 2.0;

    el().key("scrub").role("slider").label("Tímalína").h(SCRUB_H).grow(1.0)
        .cursor(Cursor::Pointer)
        .help(place(s.dragging.unwrap_or(s.hovering))).help_above()
        .on_pointer_move_local(move |s: &mut State, p: PointerEvent, _| s.hovering = fraction(p.x))
        .on_drag(move |s: &mut State, d: &mut Drag, tx| match d.phase {
            Phase::Down | Phase::Move => {
                s.dragging = Some(fraction(d.x));
                tx.instant();
            }
            Phase::Up => {
                s.dragging = None;
                if let Some(t) = s.timeline.filter(|_| !d.cancelled()) {
                    s.scrub(t.start + fraction(d.x) * (t.end - t.start), tx.clock());
                }
            }
        })
        .child(
            el().absolute(0.0, track_y).size(width, TRACK_H).radius(TRACK_H / 2.0)
                .fill(t.indicator),
        )
        .child(
            el().absolute(0.0, track_y).size(knob_x + KNOB / 2.0, TRACK_H).radius(TRACK_H / 2.0)
                .fill(blue()),
        )
        .child(
            el().absolute(knob_x, (SCRUB_H - KNOB) / 2.0).size(KNOB, KNOB).radius(KNOB / 2.0)
                .fill(blue()),
        )
}

fn volume_bar(s: &State) -> El {
    let t = tok::theme(true);
    let shown = s.level();
    let knob_x = shown * (VOLUME_W - KNOB);
    let fraction = |x: f32| ((x - KNOB / 2.0) / (VOLUME_W - KNOB)).clamp(0.0, 1.0);
    let track_y = (SCRUB_H - TRACK_H) / 2.0;
    let whose = s.output.as_ref().map_or("Hljóðstyrkur", |o| &o.name);
    let percent = format!("{whose} {:.0}%", shown * 100.0);

    el().key("volume").role("slider").label("Hljóðstyrkur").size(VOLUME_W, SCRUB_H)
        .cursor(Cursor::Pointer).help(percent).help_above()
        .on_drag(move |s: &mut State, d: &mut Drag, tx| {
            s.set_level(fraction(d.x));
            tx.instant();
        })
        .child(
            el().absolute(0.0, track_y).size(VOLUME_W, TRACK_H).radius(TRACK_H / 2.0)
                .fill(t.indicator),
        )
        .child(
            el().absolute(0.0, track_y).size(knob_x + KNOB / 2.0, TRACK_H).radius(TRACK_H / 2.0)
                .fill(blue()),
        )
        .child(
            el().absolute(knob_x, (SCRUB_H - KNOB) / 2.0).size(KNOB, KNOB).radius(KNOB / 2.0)
                .fill(blue()),
        )
}

fn live_button(s: &State) -> El {
    let t = tok::theme(true);
    let live = s.is_live();
    let help = if live { "Þú horfir á beina útsendingu" } else { "Fara í beina útsendingu" };
    row().key("live").role("button").label(help).help(help_with_key("live", help)).help_above().focusable(true)
        .h(28.0).px(8.0).gap(6.0).items_center().radius(8.0).hover(t.control_off)
        .cursor(Cursor::Pointer)
        .child(el().size(8.0, 8.0).radius(4.0).fill(if live { red() } else { t.text_secondary }))
        .child(
            text("BEINT").font(type_::TITLE).color(if live { t.text } else { t.text_secondary }),
        )
        .on_press(|s: &mut State, tx: &mut Tx| s.go_live(tx.clock()))
}

/// Signing out takes a second press, as signing in again needs a phone. RÚV doesn't tell its player
/// who is signed in, so there is no name to show.
fn account_menu(tx: &mut Tx) {
    let menu = PopupMenu::new()
        .item(PopupItem::new("status", "Þú ert skráð(ur) inn hjá RÚV").enabled(false))
        .separator()
        .item(PopupItem::new("sign-out", "Skrá út"));
    tx.popup_menu(menu, "account", |s: &mut State, picked, _| {
        if picked == Some("sign-out") {
            s.sign_out();
        }
    });
}

fn controls(s: &State, cx: &Cx<State>, width: f32, full: bool) -> El {
    let t = tok::theme(true);
    let programme = match &s.show {
        Some(show) => Some(&show.programme),
        None => guide::current(&s.programmes, s.watching()).map(|i| &s.programmes[i]),
    };

    let place = if s.on_tv { "í sjónvarpinu" } else { "hér" };
    let play = if s.playback == Playback::Paused {
        icon_button("play", &icons::PLAY, &format!("Spila {place}"), t.text)
    } else {
        icon_button("play", &icons::PAUSE, &format!("Gera hlé {place}"), t.text)
    };

    let mut title = row().grow(1.0).shrink().px(8.0).gap(10.0).items_center();
    if let Some(p) = programme {
        let part = s.show.as_ref().and_then(Show::part).map_or("", |part| part.title.trim());
        // The names may be cut short, so the help has them whole.
        let whole = programme_help(&p.title, part, &p.description);
        let name = text(p.title.clone()).font(type_::TITLE).color(t.text).truncate().shrink();
        title = title.child(name.help(whole.clone()).help_above());
        if !part.is_empty() {
            let part = text(part.to_owned()).font(type_::LABEL).color(t.text_secondary).truncate().shrink();
            title = title.child(part.help(whole).help_above());
        }
        if let Some(t) = s.timeline.filter(|_| s.show.is_some()) {
            let place = format!("{} / {}", length(t.at), length(t.end));
            title = title.child(text(place).font(type_::MONO_CAPTION).color(tok::theme(true).text_secondary));
        }
        if s.geoblock && !s.signed_in && s.show.is_none() && p.domestic_only {
            title = title.child(
                text("Aðgengilegt eingöngu á Íslandi").font(type_::LABEL).color(t.text_secondary),
            );
        }
    }
    let notice = match (s.show.as_ref().map(|show| &show.step), &s.playback) {
        (Some(Step::Failed(why)), _) => Some(("Næ ekki að spila þáttinn", why.clone())),
        (Some(Step::Locked(_)), _) => None,
        (_, Playback::Loading) => Some(("Augnablik…", String::new())),
        (_, Playback::Failed(why)) => Some(("Næ ekki sambandi, reyni aftur", why.clone())),
        _ => None,
    };
    if let Some((what, why)) = notice {
        let what = text(what).font(type_::BODY).color(t.text_secondary);
        title = title.child(if why.is_empty() { what } else { what.help(why).help_above() });
    }

    let sound = if s.is_silent() {
        icon_button("mute", &icons::MUTED, "Kveikja á hljóði", t.text)
    } else {
        icon_button("mute", &icons::SOUND, "Slökkva á hljóði", t.text)
    };

    let mut buttons = row().w_full().gap(4.0).items_center()
        .child(play.on_press(State::toggle))
        .child(skip_button("rewind", &icons::BACK, "Til baka um 15 sekúndur", -SKIP_S))
        .child(skip_button("forward", &icons::FORWARD, "Áfram um 15 sekúndur", SKIP_S));
    if let Some((_, part)) = s.show.as_ref().and_then(Show::next) {
        buttons = buttons.child(
            icon_button("next-episode", &icons::NEXT_EPISODE, &format!("Næst: {}", part.title), t.text)
                .on_press(State::play_next),
        );
    }
    buttons = buttons.child(sound.on_press(State::toggle_mute));
    // In the narrowest window the buttons need its room.
    if width >= ROOMY_W {
        buttons = buttons.child(volume_bar(s));
    }
    buttons = buttons
        .child(title);
    if s.geoblock && s.account.is_some() {
        buttons = buttons.child(if s.signed_in {
            icon_button("account", &icons::ACCOUNT, "Þú ert skráð(ur) inn hjá RÚV", blue())
                .on_press(|_: &mut State, tx: &mut Tx| account_menu(tx))
        } else {
            icon_button("account", &icons::ACCOUNT, "Skrá inn hjá RÚV", t.text)
                .on_press(State::sign_in)
        });
    }
    if let Some(on) = s.subtitles {
        let help = if on { "Fela texta" } else { "Sýna texta" };
        let color = if on { blue() } else { t.text };
        buttons = buttons.child(
            icon_button("subtitles", &icons::SUBTITLES, help, color).on_press(State::toggle_subtitles),
        );
    }
    if full {
        buttons = buttons.child(
            icon_button("full-screen", &icons::LEAVE_FULL_SCREEN, "Hætta í öllum skjánum", t.text)
                .on_press(State::toggle_full_screen),
        );
    } else {
        let (fill, help) =
            if s.fills() { (&icons::LEAVE_FILL, "Sýna dagskrána") } else { (&icons::FILL, "Fylla gluggann") };
        buttons = buttons
            .child(icon_button("mini", &icons::MINI, "Lítill gluggi", t.text).on_press(State::toggle_mini))
            .child(icon_button("fill", fill, help, t.text).on_press(State::toggle_filled))
            .child(
                icon_button("full-screen", &icons::FULL_SCREEN, "Allur skjárinn", t.text)
                    .on_press(State::toggle_full_screen),
            );
    }
    if TvPlayer::SENDS_TO_TV {
        buttons = buttons.child(el().key("airplay").size(34.0, 34.0).native_view(&s.picker));
    }

    col().w_full().h(CONTROLS_H).px(12.0).pt(8.0).pb(8.0).gap(2.0)
        .child(row().w_full().gap(8.0).items_center().child(scrub_bar(s, cx)).child(live_button(s)))
        .child(buttons)
}

fn arrow(key: &'static str, glyph: &'static Icon, help: &str) -> El {
    let t = tok::theme(true);
    el().key(key).role("button").label(help).help(help_with_key(key, help)).focusable(true)
        .size(22.0, 22.0).center().radius(6.0).hover(t.control_off).press(t.control_off)
        .cursor(Cursor::Pointer)
        .child(icon(glyph, 16.0).color(t.text_secondary))
}

fn day_button(key: &'static str, glyph: &'static Icon, help: &str, by: i64) -> El {
    arrow(key, glyph, help).on_press(move |s: &mut State, tx: &mut Tx| {
        s.calendar = None;
        s.step_day(by);
        s.follow_guide(tx);
    })
}

/// A month to pick a day from, weeks starting on Monday.
fn calendar(month: NaiveDate, chosen: NaiveDate, today: NaiveDate) -> El {
    let t = tok::theme(true);
    let cell = || row().w(36.0).h(28.0).center().radius(6.0);
    let pick = |day: NaiveDate| {
        move |s: &mut State, tx: &mut Tx| {
            s.calendar = None;
            s.show_day(day);
            s.follow_guide(tx);
        }
    };

    let mut days = col().key("calendar").w(GUIDE_W).px(9.0).py(8.0).gap(2.0)
        .child(
            row().w_full().items_center().pl(8.0).pb(4.0).gap(4.0)
                .child(text(guide::month_name(month)).font(type_::TITLE).color(t.text).grow(1.0))
                .child(
                    row().key("today").role("button").label("Í dag").focusable(true)
                        .h(22.0).px(8.0).items_center().radius(6.0).hover(t.control_off)
                        .cursor(Cursor::Pointer)
                        .child(text("Í dag").font(type_::LABEL).color(blue()))
                        .on_press(pick(today)),
                )
                .child(
                    arrow("previous-month", &icons::PREVIOUS, "Fyrri mánuður")
                        .on_press(|s: &mut State| s.step_month(-1)),
                )
                .child(
                    arrow("next-month", &icons::NEXT, "Næsti mánuður")
                        .on_press(|s: &mut State| s.step_month(1)),
                ),
        );
    let mut names = row();
    for name in ["M", "Þ", "M", "F", "F", "L", "S"] {
        names = names.child(cell().child(text(name).font(type_::LABEL).color(t.text_secondary)));
    }
    days = days.child(names);

    let mut week = month.week(chrono::Weekday::Mon).first_day();
    while week < month || week.month() == month.month() {
        let mut line = row();
        for day in week.iter_days().take(7) {
            if day.month() != month.month() {
                line = line.child(cell());
                continue;
            }
            let (fill, color) = if day == chosen {
                (blue(), Color::srgb(0xffffff))
            } else {
                (Color::srgba(0), if day == today { blue() } else { t.text })
            };
            let mut button = cell().key(day.to_string()).role("button")
                .label(guide::day_name(day, today)).focusable(true)
                .cursor(Cursor::Pointer).fill(fill)
                .child(text(day.day().to_string()).font(type_::BODY).color(color));
            if day != chosen {
                button = button.hover(t.control_off);
            }
            line = line.child(button.on_press(pick(day)));
        }
        days = days.child(line);
        week += chrono::Duration::days(7);
    }
    days.child(el().w_full().h(1.0).fill(t.control_off))
}

fn blue_button(key: &'static str, label: &str) -> El {
    row().key(key).role("button").label(label).focusable(true).w_fit().h(26.0).px(12.0)
        .items_center().radius(6.0).fill(blue()).cursor(Cursor::Pointer)
        .child(text(label.to_owned()).font(type_::LABEL).color(Color::srgb(0xffffff)))
}

/// Takes the picture's place while RÚV wants a sign-in, as its own player does.
fn sign_in_panel() -> El {
    let t = tok::theme(true);
    col().key("sign-in-panel").w_full().fill(Color::srgb(0x000000)).center().gap(16.0).px(32.0)
        .child(
            text("Skráðu þig inn með rafrænum skilríkjum til að horfa á efni sem er réttindavarið utan Íslands.")
                .font(type_::TITLE).color(t.text).wrap().align(rune::Align::Center).max_w(420.0),
        )
        .child(blue_button("sign-in", "Innskráning").on_press(State::sign_in))
}

fn programme_row(s: &State, p: &Programme, on: bool) -> El {
    let t = tok::theme(true);
    let start = p.start;
    let reminder = s.settings.reminder(s.channel, start).is_some();
    let mut words = col().grow(1.0).shrink().gap(4.0)
        .child(text(p.title.clone()).font(type_::BODY).color(t.text).wrap());
    if s.open == Some(start) {
        if !p.description.trim().is_empty() {
            words = words.child(
                text(p.description.trim().to_owned()).font(rune::TextStyle::new(11.0, 400.0))
                    .color(t.text_secondary).wrap(),
            );
        }
        if p.domestic_only && !(s.geoblock && s.signed_in) {
            words = words.child(
                text(if s.geoblock { "Krefst innskráningar utan Íslands" } else { "Eingöngu á Íslandi" })
                    .font(rune::TextStyle::new(11.0, 400.0)).color(t.text_secondary).wrap(),
            );
        }
        if p.end <= s.now {
            words = words.child(match p.episode {
                Some(_) => {
                    let p = p.clone();
                    blue_button("play-show", "Spila").on_press(move |s: &mut State| s.play(p.clone()))
                }
                None => text("Ekki aðgengilegt á vefnum")
                    .font(rune::TextStyle::new(11.0, 400.0)).color(t.text_secondary),
            });
        } else if p.start <= s.now {
            words = words.child(if s.show.is_none() {
                blue_button("play-show", "Horfa frá byrjun")
                    .on_press(move |s: &mut State, tx: &mut Tx| s.play_from_start(start, tx.clock()))
            } else {
                blue_button("play-show", "Horfa í beinni")
                    .on_press(|s: &mut State, tx: &mut Tx| s.go_live(tx.clock()))
            });
        } else {
            let label = if reminder { "Hætta við áminningu" } else { "Minna mig á" };
            let title = p.title.clone();
            words = words.child(
                blue_button("remind", label).on_press(move |s: &mut State| s.toggle_reminder(start, &title)),
            );
            if reminder && reminders::refused() {
                words = words.child(
                    text(if cfg!(windows) {
                        "Slökkt er á tilkynningum frá Imbakassanum. Kveiktu á þeim í stillingum Windows."
                    } else {
                        "Slökkt er á tilkynningum frá Imbakassanum. Kveiktu á þeim í Kerfisstillingum."
                    })
                        .font(rune::TextStyle::new(11.0, 400.0)).color(t.text_secondary).wrap(),
                );
            }
        }
    }
    let mut line = row().key(start.to_rfc3339()).w_full().px(8.0).py(7.0).gap(10.0).radius(8.0).items_start()
        .role("button").label(p.title.clone()).cursor(Cursor::Pointer)
        .fill(if on { t.control_off } else { Color::srgba(0) })
        .opacity(if p.end <= s.watching() && !on && s.open != Some(start) { 0.5 } else { 1.0 })
        .child(text(local_time(start)).font(type_::MONO_CAPTION).color(t.text_secondary))
        .child(words)
        .on_press(move |s: &mut State| {
            s.open = if s.open == Some(start) { None } else { Some(start) };
        });
    if reminder {
        line = line.child(icon(&icons::BELL, 14.0).color(blue()));
    }
    line
}

fn video_view(s: &State) -> El {
    let view = el().key("video").native_view_under(&s.video).inert();
    // The picture is a layer there and not a view, so it has to be told where it is.
    #[cfg(windows)]
    let view = view.on_layout(|s: &mut State, place| {
        s.picture_place = place;
        if let Some(p) = &mut s.player {
            p.lay_out(place);
        }
    });
    view
}

/// Where the picture goes: the video, or what stands in for it.
fn picture(s: &State, w: f32, h: f32) -> El {
    let video = match &s.show {
        Some(Show { step: Step::Locked(_), .. }) => sign_in_panel(),
        // Under the canvas, so the controls can lie over it.
        _ => video_view(s),
    };
    let video = video.size(w, h);
    match &s.show {
        // Over the video and not in its place, as AirPlay may stop when its view goes.
        Some(show) if show.ending.is_some() => el().size(w, h).child(el().absolute(0.0, 0.0).child(video))
            .child(next_panel(s, show, w).absolute(0.0, 0.0).size(w, h)),
        _ => video,
    }
}

/// Offers the next episode when one ends.
fn next_panel(s: &State, show: &Show, w: f32) -> El {
    let t = tok::theme(true);
    let panel = col().key("next-panel").fill(Color::srgb(0x000000)).center().gap(12.0).px(16.0);
    let (Some((serie, part)), Some(ending)) = (show.next(), show.ending) else { return panel };
    let what = match ending.next_at {
        Some(at) => format!("Næsti þáttur byrjar eftir {} s", (at - s.clock).ceil().max(0.0)),
        None => "Næsti þáttur".into(),
    };
    let mut buttons = row().gap(10.0).child(blue_button("play-next", "Spila núna").on_press(State::play_next));
    if ending.next_at.is_some() {
        buttons = buttons.child(
            blue_button("stay", "Hætta við").fill(t.control_off).on_press(State::stay),
        );
    }
    let mut panel = panel;
    if let (Some(address), Some(pictures)) = (part.image.as_ref().or(serie.picture.as_ref()), &s.pictures)
        && w > 500.0
    {
        let image = pictures.get(address, 640);
        panel = panel.child(el().size(320.0, 180.0).clip_rounded(8.0).pixels_fit(image.pixels(), SurfaceFit::Fill));
    }
    panel
        .child(text(what).font(type_::LABEL).color(t.text_secondary))
        .child(text(part.title.clone()).font(type_::TITLE).color(t.text).truncate())
        .child(buttons)
}

/// Nothing but the picture, with the controls over it while the pointer moves.
fn full_view(s: &State, cx: &mut Cx<State>) -> El {
    let (w, h) = cx.window_size();
    let mut root = el().key("full").w_full().h_full().fill(Color::srgb(0x000000))
        .on_pointer_move_local(|s: &mut State, at, tx| s.pointer_moved((at.x, at.y), tx.clock()))
        .child(
            el().key("picture").absolute(0.0, 0.0).size(w, h).child(picture(s, w, h))
                .on_press(|s: &mut State, tx: &mut Tx| s.press_picture(tx.clock())),
        );
    if !cx.is_full_screen() {
        // The top edge still moves the window, and is darker behind the window's own buttons.
        let mut top = el().key("top").absolute(0.0, 0.0).size(w, HEADER_H).window_drag();
        if s.controls_shown {
            top = top.gradient(Color::srgba(0x0000_00b0), Color::srgba(0));
        }
        root = root.child(top);
    }
    if s.controls_shown {
        root = root.child(
            el().key("over").absolute(0.0, h - CONTROLS_H).size(w, CONTROLS_H).fill(Color::srgba(0x1414_14d9))
                .child(controls(s, cx, w, cx.is_full_screen()))
                // So that a near miss of a button doesn't put them away.
                .on_press(|_: &mut State| {}),
        );
    }
    root
}

/// The mini player. Dragging the picture moves the window.
fn mini_view(s: &State, cx: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let (w, h) = cx.window_size();
    let mut root = el().key("small").w_full().h_full().fill(Color::srgb(0x000000)).window_drag_only()
        .on_pointer_move_local(|s: &mut State, at, tx| s.pointer_moved((at.x, at.y), tx.clock()))
        .child(el().absolute(0.0, 0.0).size(w, h).child(picture(s, w, h)));
    if s.controls_shown {
        let play = if s.playback == Playback::Paused {
            icon_button("play", &icons::PLAY, "Spila", t.text)
        } else {
            icon_button("play", &icons::PAUSE, "Gera hlé", t.text)
        };
        let sound = if s.is_silent() {
            icon_button("mute", &icons::MUTED, "Kveikja á hljóði", t.text)
        } else {
            icon_button("mute", &icons::SOUND, "Slökkva á hljóði", t.text)
        };
        root = root.child(
            row().key("over").absolute(0.0, h - 42.0).size(w, 42.0).px(6.0).gap(4.0).items_center()
                .fill(Color::srgba(0x1414_14d9))
                .child(play.on_press(State::toggle))
                .child(sound.on_press(State::toggle_mute))
                .child(el().grow(1.0))
                .child(icon_button("mini", &icons::LEAVE_MINI, "Stór gluggi", t.text).on_press(State::toggle_mini)),
        );
    }
    root
}

/// Takes the place of the schedule's tabs while browsing, as the schedule is hidden then.
fn header_buttons(s: &State, cx: &Cx<State>) -> El {
    let t = tok::theme(true);
    let on = s.browse.open;
    let small = |key, glyph, help: &str, on: bool| {
        arrow(key, glyph, help).fill(if on { t.control_off } else { Color::srgba(0) })
    };
    let mut left = row().h_full().items_center().gap(6.0).pl(if cfg!(windows) { 8.0 } else { cx.titlebar_inset().max(78.0) });
    if on {
        left = left.child(small("back", &icons::PREVIOUS, "Til baka", false).on_press(|s: &mut State, tx: &mut Tx| {
                keep_picture(tx);
                s.browse.back();
            }));
    }
    let browse = small("browse", &icons::BROWSE, "Skoða allt hjá RÚV", on).on_press(State::toggle_browse);
    left = left.child(browse).child(
        small("open-settings", &icons::SETTINGS, "Stillingar", s.settings_open)
            .on_press(|s: &mut State, tx: &mut Tx| {
                keep_picture(tx);
                s.settings_open = !s.settings_open;
            }),
    );
    if on { left.child(browse::search_field(s)) } else { left }
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    // So that space keeps meaning pause after a button was clicked.
    cx.keyboard_focus_only();
    // Rune may leave rows out of the schedule if it is first drawn while the window is still growing.
    let growing = s.growing.is_some_and(|(width, until)| s.clock < until && cx.window_size().0 + 1.0 < width);
    #[cfg(windows)]
    cx.set_titlebar(
        rune::Titlebar::new(HEADER_H).controls(s.mini.is_none() && !growing && (s.controls_shown || !s.fills())),
    );
    if s.mini.is_some() || growing {
        return mini_view(s, cx);
    }
    if s.fills() || cx.is_full_screen() && !s.browse.open && !s.settings_open {
        return full_view(s, cx);
    }
    let t = tok::theme(true);
    let watching = s.watching();

    // Above the schedule, with the names in line with its times.
    let mut tabs = row().w(GUIDE_W).items_center().pl(13.0).pr(8.0).gap(6.0);
    for c in Channel::ALL {
        let on = c == s.channel;
        tabs = tabs.child(
            col().key(c.slug()).role("tab").label(c.name()).focusable(true).h_full().px(3.0)
                .cursor(Cursor::Pointer)
                .child(
                    row().grow(1.0).items_center().child(
                        text(c.name()).font(type_::TITLE)
                            .color(if on { t.text } else { t.text_secondary }),
                    ),
                )
                .child(el().w_full().h(2.0).fill(if on { blue() } else { Color::srgba(0) }))
                .on_press(move |s: &mut State| s.select(c)),
        );
    }
    let today = guide::tv_day(s.now);
    let day = s.day.unwrap_or(today);
    tabs = tabs.child(el().grow(1.0))
        .child(day_button("previous-day", &icons::PREVIOUS, "Fyrri dagur", -1))
        .child(
            row().key("day").role("button").label("Velja dag").help("Velja dag").focusable(true)
                .h(22.0).px(6.0).radius(6.0).hover(t.control_off).items_center().cursor(Cursor::Pointer)
                .child(text(guide::day_name(day, today)).font(rune::TextStyle::new(11.0, 400.0)).color(t.text))
                .on_press(State::toggle_calendar),
        )
        .child(day_button("next-day", &icons::NEXT, "Næsti dagur", 1));
    let header = row().w_full().h(HEADER_H).window_drag().child(header_buttons(s, cx)).child(el().grow(1.0));
    // Windows has its own buttons in that corner, so there the names come under them.
    let (header, tabs) = if s.browse.open || s.settings_open {
        (header, None)
    } else if cfg!(windows) {
        (header, Some(tabs.h(HEADER_H)))
    } else {
        (header.child(tabs.h_full()), None)
    };

    let (programmes, note) = match (s.day, &s.day_programmes) {
        (None, _) if s.programmes.is_empty() && s.schedule_error => (&[][..], Some((&icons::NO_CONNECTION, "Ekki er hægt að sækja dagskrána"))),
        (None, _) => (&s.programmes[..], None),
        (Some(_), None) => (&[][..], Some((&icons::CALENDAR, "Augnablik…"))),
        (Some(_), Some(Err(_))) => (&[][..], Some((&icons::NO_CONNECTION, "Ekki er hægt að sækja dagskrána"))),
        (Some(_), Some(Ok(p))) if p.is_empty() => (&[][..], Some((&icons::CALENDAR, "Engin dagskrá"))),
        (Some(_), Some(Ok(p))) => (&p[..], None),
    };
    let current = match &s.show {
        Some(show) => programmes.iter().position(|p| *p == show.programme),
        None => guide::current(programmes, watching),
    };
    // Keyed by day, so another day opens from its top.
    let mut list = col().key(format!("guide-{day}")).w(GUIDE_W).grow(1.0).shrink().px(8.0).py(4.0).gap(2.0)
        .scroll(ScrollSpec { stick_bottom: false })
        // It starts from its top each time it comes back, as after full screen.
        .on_mount(|s: &mut State, tx: &mut Tx| {
            s.scrolled_to = None;
            s.follow_guide(tx);
        })
        // What is on stays in view when the window changes size, unless the viewer scrolled away.
        .on_layout_tx(|s: &mut State, [_, y, _, h], tx| {
            let resized = (s.list_span.1 - s.list_span.0 - h).abs() > 0.5;
            if resized && std::mem::take(&mut s.scrolled) {
                s.on_in_view = s.on_span.1 > s.list_span.0 && s.on_span.0 < s.list_span.1;
            }
            s.list_span = (y, y + h);
            if resized && s.on_in_view {
                s.scrolled_to = None;
                s.follow_guide(tx);
            }
        })
        .on_scroll_offset_state(|s: &mut State, at, tx| {
            // The app's own jumps don't count.
            s.scrolled |= !matches!(at.source, ScrollSource::None | ScrollSource::Programmatic);
            tx.live_only();
        });
    for (i, p) in programmes.iter().enumerate() {
        let mut row = programme_row(s, p, Some(i) == current);
        if s.scrolled_to == Some(p.start) {
            row = row.on_layout_tx(|s: &mut State, [_, y, _, h], tx| {
                s.on_span = (y, y + h);
                tx.live_only();
            });
        }
        list = list.child(row);
    }
    if let Some((glyph, words)) = note {
        // In place of the list, in the middle of the room it has.
        list = col().key("guide-note").w(GUIDE_W).grow(1.0).shrink().px(24.0).pb(HEADER_H).gap(12.0)
            .items_center().justify_center()
            .child(icon(glyph, 44.0).color(t.text_secondary))
            .child(text(words).font(type_::BODY).color(t.text_secondary));
        if let Some(retry) = s.schedule_retry() {
            list = list.child(text(retry).font(type_::LABEL).color(t.text_secondary).opacity(0.7));
        }
    }

    let mut side = col().w(GUIDE_W).h_full();
    if let Some(tabs) = tabs {
        side = side.child(tabs);
    }
    if let Some(month) = s.calendar {
        side = side.child(calendar(month, day, today));
    }

    // From the window and not from the last layout, which would keep the old size open when the
    // window shrinks and push the controls out of it.
    let (window_w, window_h) = cx.window_size();
    let side_w = if s.browse.open && !s.settings_open { 0.0 } else { GUIDE_W };
    let (main_w, main_h) = ((window_w - side_w).max(0.0), (window_h - HEADER_H - CONTROLS_H).max(0.0));
    let main = if s.browse.open {
        let pages = el().key("pages").w_full().grow(1.0).shrink()
            .child(col().w_full().h_full().child(browse::view(s, cx)));
        // What is playing stays in sight, and a press goes back to it.
        let (small_w, small_h) = (208.0, 117.0);
        pages.child(
            el().key("preview").role("button").label("Aftur í myndina")
                .absolute(main_w - small_w - 16.0, main_h - small_h - 16.0)
                .size(small_w, small_h).cursor(Cursor::Pointer).shadow(6.0, 20.0, Color::srgba(0x0000_0099))
                .child(video_view(s).size(small_w, small_h))
                .on_press(|s: &mut State, tx: &mut Tx| {
                keep_picture(tx);
                s.browse.open = false;
            }),
        )
    } else {
        // The picture's own shape, so no black strips show around it, centred in a taller window.
        let video = picture(s, main_w, main_h.min(main_w * 9.0 / 16.0));
        col().key("stage").w_full().grow(1.0).justify_center().child(video)
    };
    let mut body = row().w_full().grow(1.0).shrink()
        .child(col().h_full().grow(1.0).shrink().child(main).child(controls(s, cx, main_w, false)));
    if s.settings_open {
        body = body.child(col().w(GUIDE_W).h_full().child(preferences::view(s)));
    } else if !s.browse.open {
        body = body.child(side.child(list));
    }
    col().w_full().h_full().fill(Color::srgb(0x1f1f1f)).child(header).child(body)
}

#[cfg(debug_assertions)]
fn sample(s: &mut State) {
    let programme = |title: &str, from: i64, to: i64| Programme {
        start: s.now + chrono::Duration::minutes(from),
        end: s.now + chrono::Duration::minutes(to),
        title: title.into(),
        description: "Lýsing á þættinum".into(),
        domestic_only: false,
        episode: None,
    };
    s.programmes = vec![programme("Ávarp forsætisráðherra", -40, -20), programme("Íþróttaannáll", -20, 30), programme("Fréttaannáll", 30, 95)];
    s.playback = Playback::Playing;
    s.subtitles = Some(false);
    s.timeline = Some(Timeline { start: 0.0, end: 7200.0, at: 7199.0 });
}

#[cfg(debug_assertions)]
fn sample_serie() -> Serie {
    let part = |n: i32| Part {
        id: format!("e{n}"),
        title: format!("Þáttur {n} af 8"),
        description: "Íslensk dramaþáttaröð um fólk sem leitar að betra lífi.".into(),
        duration: 2900.0,
        scope: "Global".into(),
        image: None,
    };
    Serie {
        id: 1,
        title: "Elixír".into(),
        description: "Íslensk dramaþáttaröð um fólk sem leitar að betra lífi og finnur það á óvæntum stað.".into(),
        picture: None,
        parts: (1..=8).map(part).collect(),
        newest_first: false,
    }
}

#[cfg(debug_assertions)]
fn sample_watched() -> Watched {
    Watched {
        episode: guide::EpisodeId { serie: 1, id: "e2".into() },
        title: "Elixír".into(),
        part: "Þáttur 2 af 8".into(),
        picture: None,
        at: 1200.0,
        length: 2900.0,
    }
}

#[cfg(debug_assertions)]
fn sample_panels() -> Vec<catalog::Panel> {
    let card = |n: i64| catalog::Card {
        serie: n,
        title: format!("Áramótaskaupið {n}"),
        description: "Grínannáll ársins.".into(),
        picture: None,
    };
    ["Hlaðborð", "Áramót", "Íþróttir"]
        .iter()
        .enumerate()
        .map(|(i, title)| catalog::Panel { title: (*title).into(), cards: (1..12).map(|n| card(i as i64 * 20 + n)).collect() })
        .collect()
}

/// The first episode of a series, playing.
#[cfg(debug_assertions)]
fn sample_show(s: &mut State) {
    let serie = sample_serie();
    let first = serie.parts[0].clone();
    s.play_part(serie, &first);
    s.show.as_mut().unwrap().step = Step::Playing;
    s.playback = Playback::Playing;
    s.timeline = Some(Timeline { start: 0.0, end: 2900.0, at: 600.0 });
}

/// Pictures without a window: `cargo run -- --snap out.png --scene behind`.
const SCENES: &[(&str, fn(&mut State))] = &[
    #[cfg(debug_assertions)]
    ("live", sample),
    // The picture on the website: see scripts/site-picture.sh.
    #[cfg(debug_assertions)]
    ("site", |s| {
        sample(s);
        s.now = NaiveDate::from_ymd_opt(2027, 1, 7).unwrap().and_hms_opt(20, 10, 0).unwrap().and_utc();
        s.volume = 0.7;
        let day = [
            (-250, "Jólastundin"), (-220, "Húsið við höfnina"), (-165, "Kór kvöldsins"), (-130, "Fuglar á ferð"),
            (-95, "Stundin okkar"), (-65, "Krakkafréttir"), (-50, "Matur og menning"), (-10, "Fréttir"), (20, "Íþróttir"),
            (25, "Veður"), (35, "Fimmtudagskvöld"), (85, "Ljósin í bænum"), (130, "Tíufréttir"), (145, "Kvöldmyndin"), (250, "Dagskrárlok"),
        ];
        let template = s.programmes[0].clone();
        let at = |minutes: i32| s.now + chrono::Duration::minutes(minutes.into());
        let ends = day.iter().skip(1).map(|(from, _)| *from).chain([255]);
        s.programmes = day.iter().zip(ends).map(|((from, title), to)| Programme { start: at(*from), end: at(to), title: (*title).into(), ..template.clone() }).collect();
    }),
    #[cfg(debug_assertions)]
    ("behind", |s| {
        sample(s);
        s.subtitles = Some(true);
        s.muted = true;
        s.open = Some(s.programmes[2].start);
        s.playback = Playback::Paused;
        s.following = false;
        s.timeline = Some(Timeline { start: 0.0, end: 7200.0, at: 6300.0 });
    }),
    #[cfg(debug_assertions)]
    ("calendar", |s| {
        sample(s);
        s.day = NaiveDate::from_ymd_opt(2027, 1, 6);
        s.day_programmes = Some(Ok(s.programmes.clone()));
        s.toggle_calendar();
    }),
    #[cfg(debug_assertions)]
    ("locked", |s| {
        sample(s);
        let mut programme = s.programmes[0].clone();
        programme.domestic_only = true;
        programme.episode = Some(guide::EpisodeId { serie: 1, id: "a1".into() });
        s.programmes[0] = programme.clone();
        s.open = Some(programme.start);
        s.show = Some(Show { step: Step::Locked("https://x/a.m3u8".into()), ..Show::new(programme) });
        s.following = false;
        s.timeline = None;
        s.subtitles = None;
    }),
    #[cfg(debug_assertions)]
    ("browse", |s| {
        sample(s);
        s.settings.watched = vec![sample_watched()];
        s.browse = Browse::sample(sample_panels(), None);
    }),
    #[cfg(debug_assertions)]
    ("serie", |s| {
        sample(s);
        s.settings.watched = vec![sample_watched()];
        s.browse = Browse::sample(sample_panels(), Some(sample_serie()));
    }),
    #[cfg(debug_assertions)]
    ("settings", |s| {
        sample(s);
        s.settings_open = true;
        s.settings.watched = vec![sample_watched()];
    }),
    #[cfg(debug_assertions)]
    ("next", |s| {
        sample(s);
        sample_show(s);
        s.show.as_mut().unwrap().ending = Some(Ending { next_at: Some(8.0) });
    }),
    #[cfg(debug_assertions)]
    ("mini", |s| {
        sample(s);
        s.mini = Some([0.0, 0.0, 1060.0, 557.0]);
        s.controls_shown = true;
    }),
    #[cfg(debug_assertions)]
    ("filled", |s| {
        sample(s);
        sample_show(s);
        s.filled = true;
        s.controls_shown = true;
    }),
    #[cfg(debug_assertions)]
    ("reminder", |s| {
        sample(s);
        let later = s.programmes[2].clone();
        s.open = Some(later.start);
        s.settings.reminders = vec![Reminder { channel: s.channel, start: later.start, title: later.title }];
    }),
];

fn main() {
    let spec = AppSpec {
        min_size: Some(SMALLEST),
        setup: Some(|s: &mut State, waker| {
            s.streams.set_waker(waker.clone());
            s.schedules.set_waker(waker.clone());
            s.days.set_waker(waker.clone());
            s.episodes.set_waker(waker.clone());
            s.show_series.set_waker(waker.clone());
            s.browse.set_waker(&waker);
            s.pictures = Some(Pictures::new(waker.clone()));
            s.waker = Some(waker);
        }),
        poll: Some(poll),
        on_key: Some(on_key),
        scenes: SCENES,
        ..AppSpec::new("Imbakassinn", (1060.0, 557.0), State::new, view)
    };
    reminders::listen();
    // The picture lies in a layer under Rune's own. Without a card to draw on, Rune does without layers
    // unless told.
    #[cfg(windows)]
    let card = player::has_card();
    #[cfg(windows)]
    if !card {
        // SAFETY: nothing else runs yet.
        unsafe { std::env::set_var("WGPU_DX12_PRESENTATION_SYSTEM", "visual") };
    }
    let app = App::new(spec).on_quit(|s, _| s.save());
    #[cfg(windows)]
    let app = app
        .titlebar(rune::Titlebar::new(HEADER_H))
        .color_scheme(rune::ColorScheme::Dark);
    // Not with a card, as the picture would then go while the window's edge is dragged.
    #[cfg(windows)]
    let app = if card { app } else { app.cpu_first(rune::CpuFirst::Off).resize_sync(rune::ResizeSync::On) };
    let handle = app.handle();
    app.on_ready(move |_| handle.update(|s, _| s.start())).run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn pressing_a_channel_switches_to_it_and_clears_the_old_guide() {
        let mut state = State::new();
        let now = Utc::now();
        state.programmes.push(Programme {
            start: now,
            end: now + chrono::Duration::hours(1),
            title: "Fréttir".into(),
            description: String::new(),
            domestic_only: false,
            episode: None,
        });
        let mut rt = Runtime::new(state, view, (1060.0, 580.0), Env::default());
        rt.frame(0.0);
        let (x, y) = rt.find("ruv2").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!(rt.state.channel, Channel::Ruv2);
        assert!(rt.state.programmes.is_empty());
    }

    #[test]
    fn todays_list_starts_at_what_is_on_and_other_days_replace_it() {
        let mut state = State::new();
        let now = state.now;
        let programme = |hours: i64| Programme {
            start: now + chrono::Duration::hours(hours),
            end: now + chrono::Duration::hours(hours + 1),
            title: "Fréttir".into(),
            description: String::new(),
            domestic_only: false,
            episode: None,
        };
        state.programmes = (-20..20).map(programme).collect();
        let on = now.to_rfc3339();
        let mut rt = Runtime::new(state, view, (1060.0, 557.0), Env::default());
        let press = |rt: &mut Runtime<State>, key: &str, at: f64| {
            rt.frame(at);
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(at + 0.1);
            rt.frame(at + 0.2);
        };
        press(&mut rt, "next-day", 0.0);
        assert_eq!(rt.state.day, Some(guide::tv_day(now) + chrono::Duration::days(1)));
        assert!(rt.find(&on).is_none());
        press(&mut rt, "previous-day", 1.0);
        assert_eq!(rt.state.day, None);
        let (_, y) = rt.find(&on).unwrap();
        assert!((HEADER_H..HEADER_H + 50.0).contains(&y), "{y}");
    }

    fn press(rt: &mut Runtime<State>, key: &str, at: f64) {
        rt.frame(at);
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(at + 0.1);
        rt.frame(at + 0.2);
    }

    fn type_key(s: &mut State, key: Key) -> bool {
        on_key(s, &KeyEvent::from(key), &mut Tx::default())
    }

    #[test]
    fn the_keyboard_controls_the_player() {
        let mut s = State::new();
        sample_show(&mut s);
        for (key, at) in [(Key::Right, 615.0), (Key::Left, 600.0)] {
            assert!(type_key(&mut s, key));
            assert_eq!(s.timeline.unwrap().at, at);
        }
        assert!(type_key(&mut s, Key::Down));
        assert_eq!(s.volume, 1.0 - VOLUME_STEP);
        assert!(type_key(&mut s, Key::Text("M".into())) && s.muted);
        assert!(type_key(&mut s, Key::Text("n".into())));
        assert_eq!(s.show.as_ref().unwrap().programme.episode.as_ref().unwrap().id, "e2");
        assert!(type_key(&mut s, Key::Text("l".into())) && s.show.is_none());
        assert!(!type_key(&mut s, Key::Text("x".into())));
        s.browse.open = true;
        assert!(type_key(&mut s, Key::Escape) && !s.browse.open);
    }

    #[test]
    fn hovering_a_button_shows_its_key() {
        let help = |key| help_with_key(key, "Hjálp");
        assert_eq!((help("mute"), help("account")), ("Hjálp (M)".into(), "Hjálp".into()));
        assert_eq!(programme_help("Elixír", "Þáttur 1 af 8", " "), "Elixír\nÞáttur 1 af 8");
        // Both buttons show while browsing, and mean different things.
        let mut state = State::new();
        sample(&mut state);
        state.browse = Browse::sample(sample_panels(), None);
        let mut rt = Runtime::new(state, view, (1060.0, 557.0), Env::default());
        rt.frame(0.0);
        assert!(rt.find("back").unwrap().1 < HEADER_H && rt.find("rewind").unwrap().1 > 400.0);
    }

    #[test]
    fn pressing_the_full_screen_picture_puts_the_controls_away_and_back() {
        let mut state = State::new();
        sample(&mut state);
        state.playback = Playback::Paused;
        state.controls_shown = true;
        let mut rt = Runtime::new(state, full_view, (1512.0, 982.0), Env::default());
        rt.frame(0.0);
        let click = |rt: &mut Runtime<State>, y: f32, at: f64| {
            rt.pointer_move(760.0, y);
            rt.pointer_down(760.0, y);
            rt.pointer_up(760.0, y);
            rt.frame(at);
        };
        click(&mut rt, 950.0, 1.0);
        assert!(rt.find("over").is_some(), "the bar itself keeps them");
        click(&mut rt, 400.0, 2.0);
        assert!(rt.find("over").is_none());
        rt.pointer_move(762.0, 400.0);
        rt.frame(2.1);
        assert!(rt.find("over").is_none(), "the hand shakes");
        rt.frame(3.0);
        rt.pointer_move(790.0, 420.0);
        rt.frame(3.1);
        assert!(rt.find("over").is_some());
    }

    #[test]
    fn the_schedule_comes_back_at_what_is_on() {
        let mut state = State::new();
        // The sample watches a second behind.
        let now = state.now - chrono::Duration::minutes(1);
        sample(&mut state);
        let programme = state.programmes[0].clone();
        let hour = chrono::Duration::hours(1);
        state.programmes =
            (-20..20).map(|h| Programme { start: now + hour * h, end: now + hour * (h + 1), ..programme.clone() }).collect();
        let on = now.to_rfc3339();
        let mut rt = Runtime::new(state, view, (1060.0, 557.0), Env::default());
        let hide: [fn(&mut State, bool); 3] = [
            |s, hidden| s.mini = hidden.then_some([0.0; 4]),
            |s, hidden| s.browse.open = hidden,
            |s, hidden| s.settings_open = hidden,
        ];
        for (i, set) in hide.into_iter().enumerate() {
            for (k, hidden) in [true, false].into_iter().enumerate() {
                rt.update(|s, _| set(s, hidden));
                for frame in 0..3 {
                    rt.frame((i * 2 + k) as f64 + f64::from(frame) / 60.0);
                }
                assert_eq!(rt.find(&on).is_none(), hidden);
            }
            let (_, y) = rt.find(&on).unwrap();
            assert!((HEADER_H..HEADER_H + 50.0).contains(&y), "way {i}: {y}");
        }
    }

    #[test]
    fn the_picture_can_fill_the_window_and_leave_it_again() {
        let mut state = State::new();
        sample(&mut state);
        let mut rt = Runtime::new(state, view, (1060.0, 557.0), Env::default());
        press(&mut rt, "fill", 0.0);
        assert!(rt.state.filled && rt.find("picture").is_some() && rt.find("day").is_none());
        // A page opened over it goes back to it.
        rt.update(|s, _| s.browse.show());
        rt.frame(1.0);
        assert!(rt.find("picture").is_none());
        rt.update(|s, _| s.browse.back());
        press(&mut rt, "fill", 2.0);
        assert!(!rt.state.filled && rt.find("day").is_some());
        rt.state.filled = true;
        assert!(type_key(&mut rt.state, Key::Escape) && !rt.state.filled);
    }

    #[test]
    fn everything_still_fits_after_the_window_shrinks() {
        for browsing in [false, true] {
            let mut state = State::new();
            sample(&mut state);
            state.browse = Browse::sample(sample_panels(), None);
            state.browse.open = browsing;
            let mut rt = Runtime::new(state, view, (1500.0, 950.0), Env::default());
            rt.frame(0.0);
            rt.frame(0.1);
            for (i, (w, h)) in [(1300.0, 800.0), (1127.0, 419.0), (720.0, 420.0), (1127.0, 420.0)].into_iter().enumerate() {
                rt.set_viewport((w, h), 1.0);
                for frame in 0..3 {
                    rt.frame(1.0 + i as f64 + f64::from(frame) / 60.0);
                }
                let (x, y) = rt.find("play").unwrap();
                assert!(x < w && y < h && y > h - CONTROLS_H, "{w}x{h}: play is at {x} {y}");
                let (x, y) = rt.find("video").unwrap();
                let (right, bottom) = if browsing { (w, h) } else { (w - GUIDE_W, h - CONTROLS_H) };
                assert!(x < right && y > HEADER_H && y < bottom, "{w}x{h}: video is at {x} {y}");
            }
        }
    }

    #[test]
    fn every_button_has_room_in_the_narrowest_window() {
        let mut state = State::new();
        sample(&mut state);
        sample_show(&mut state);
        let mut rt = Runtime::new(state, view, SMALLEST, Env::default());
        rt.frame(0.0);
        rt.frame(0.1);
        // The account button, which needs a real sign-in page, takes the room of one more.
        let (x, _) = rt.find("airplay").unwrap();
        let (before, _) = rt.find("full-screen").unwrap();
        assert!(rt.find("next-episode").is_some());
        assert!(x <= SMALLEST.0 - GUIDE_W - 12.0 - 17.0 + 0.5, "{x}");
        let (mute, _) = rt.find("mute").unwrap();
        let (subtitles, _) = rt.find("subtitles").unwrap();
        assert!(subtitles - mute >= 2.0 * (x - before), "{mute} {subtitles}");
    }

    #[test]
    fn what_is_on_stays_in_view_when_the_window_changes_size() {
        let mut state = State::new();
        sample(&mut state);
        // The sample watches a second behind.
        let now = state.now - chrono::Duration::minutes(1);
        let programme = state.programmes[0].clone();
        let hour = chrono::Duration::hours(1);
        // The last one is on, so a tall window shows it at the bottom.
        state.programmes =
            (-25..1).map(|h| Programme { start: now + hour * h, end: now + hour * (h + 1), ..programme.clone() }).collect();
        let on = now.to_rfc3339();
        let mut rt = Runtime::new(state, view, (1060.0, 800.0), Env::default());
        let mut clock = 0.0;
        let mut settle = |rt: &mut Runtime<State>, frames: usize| {
            for _ in 0..frames {
                clock += 1.0 / 60.0;
                rt.frame(clock);
            }
        };
        settle(&mut rt, 3);
        let seen = |rt: &mut Runtime<State>, h: f32| rt.find(&on).is_some_and(|(_, y)| (HEADER_H..h).contains(&y));
        for h in [700.0, 600.0, 500.0, 420.0, 800.0, 420.0] {
            rt.set_viewport((1060.0, h), 1.0);
            settle(&mut rt, 3);
            assert!(seen(&mut rt, h), "{h}");
        }
        // Scrolled up to this morning, it stays there.
        rt.wheel(950.0, 200.0, 600.0);
        settle(&mut rt, 120);
        assert!(!seen(&mut rt, 420.0));
        for h in [500.0, 440.0] {
            rt.set_viewport((1060.0, h), 1.0);
            settle(&mut rt, 3);
            assert!(!seen(&mut rt, h), "{h}");
        }
        // Back at what is on, it follows again.
        rt.wheel(950.0, 200.0, -2000.0);
        settle(&mut rt, 120);
        for h in [800.0, 420.0] {
            rt.set_viewport((1060.0, h), 1.0);
            settle(&mut rt, 3);
            assert!(seen(&mut rt, h), "{h}");
        }
    }

    fn playing_id(s: &State) -> &str {
        &s.show.as_ref().unwrap().programme.episode.as_ref().unwrap().id
    }

    #[test]
    fn the_next_episode_waits_and_can_be_declined() {
        let ended = |play_next: bool| {
            let mut s = State::new();
            sample_show(&mut s);
            s.settings.play_next = play_next;
            s.playback = Playback::Paused;
            s.follow_show(0.0);
            assert_eq!(s.show.as_ref().unwrap().ending, None, "only paused in the middle");
            s.timeline = Some(Timeline { start: 0.0, end: 2900.0, at: 2899.5 });
            s.follow_show(1.0);
            s
        };
        let mut s = ended(true);
        s.follow_show(1.0 + NEXT_S - 0.1);
        assert_eq!(playing_id(&s), "e1");
        s.follow_show(1.0 + NEXT_S);
        assert_eq!(playing_id(&s), "e2");
        assert!(s.show.as_ref().unwrap().next().is_some(), "the one after is known too");

        let mut s = ended(true);
        s.stay();
        s.follow_show(100.0);
        assert_eq!(playing_id(&s), "e1");

        let mut s = ended(false);
        s.follow_show(100.0);
        assert_eq!((playing_id(&s), s.show.as_ref().unwrap().ending), ("e1", Some(Ending { next_at: None })));

        // The last one has nothing after it.
        let serie = sample_serie();
        s.play_part(serie.clone(), serie.parts.last().unwrap());
        assert!(s.show.as_ref().unwrap().next().is_none());
    }

    #[test]
    fn a_programme_continues_where_it_was_stopped_unless_turned_off() {
        let serie = sample_serie();
        for (resume, at) in [(true, 1200.0), (false, 0.0)] {
            let mut s = State::new();
            s.settings.watched = vec![sample_watched()];
            s.settings.resume = resume;
            s.play_part(serie.clone(), &serie.parts[1]);
            s.show.as_mut().unwrap().step = Step::Playing;
            s.playback = Playback::Playing;
            s.timeline = Some(Timeline { start: 0.0, end: 2900.0, at: 0.0 });
            s.follow_show(0.0);
            assert_eq!(s.timeline.unwrap().at, at);
        }
    }

    #[test]
    fn a_reminder_is_set_from_the_schedule_and_changes_channel_only_when_asked_to() {
        let mut state = State::new();
        sample(&mut state);
        let later = state.programmes[2].start;
        state.open = Some(later);
        let mut rt = Runtime::new(state, view, (1060.0, 557.0), Env::default());
        press(&mut rt, "remind", 0.0);
        assert_eq!(rt.state.settings.reminders.len(), 1);
        press(&mut rt, "remind", 1.0);
        assert!(rt.state.settings.reminders.is_empty());

        for (follow, late, expected) in [(true, 1, Channel::Ruv2), (false, 1, Channel::Ruv), (true, 60, Channel::Ruv)] {
            let mut s = State::new();
            s.settings.follow_reminders = follow;
            let start = s.now - chrono::Duration::minutes(late);
            s.settings.reminders = vec![Reminder { channel: Channel::Ruv2, start, title: "Fréttir".into() }];
            s.follow_reminders(0.0);
            assert_eq!(s.channel, expected);
            assert!(s.settings.reminders.is_empty());
        }
    }

    #[test]
    fn browsing_and_the_settings_open_and_close() {
        let mut state = State::new();
        sample(&mut state);
        state.browse = Browse::sample(sample_panels(), Some(sample_serie()));
        let mut rt = Runtime::new(state, view, (1060.0, 557.0), Env::default());
        press(&mut rt, "part-e1", 0.0);
        assert_eq!(playing_id(&rt.state), "e1");
        assert!(!rt.state.browse.open);
        press(&mut rt, "browse", 1.0);
        press(&mut rt, "back", 2.0);
        assert!(rt.find("hero").is_some());
        press(&mut rt, "preview", 3.0);
        assert!(!rt.state.browse.open);
        press(&mut rt, "open-settings", 4.0);
        press(&mut rt, "play-next", 5.0);
        assert!(!rt.state.settings.play_next);
        press(&mut rt, "close-settings", 6.0);
        assert!(rt.find("play-next").is_none());
    }

    fn showing(domestic: bool) -> State {
        let mut state = State::new();
        let now = state.now;
        let id = guide::EpisodeId { serie: 1, id: "a1".into() };
        let programme = Programme {
            start: now - chrono::Duration::hours(3),
            end: now - chrono::Duration::hours(2),
            title: "Landinn".into(),
            description: String::new(),
            domestic_only: domestic,
            episode: Some(id),
        };
        state.show = Some(Show::new(programme));
        state
    }

    fn episode(scope: &str, file: Option<&str>) -> Episode {
        serde_json::from_value(serde_json::json!({ "id": "a1", "scope": scope, "file": file })).unwrap()
    }

    fn step(s: &State) -> Step {
        s.show.as_ref().unwrap().step.clone()
    }

    #[test]
    fn only_programmes_for_iceland_wait_for_a_sign_in() {
        let mut s = showing(false);
        s.found(Ok(episode("Global", Some("https://x/a.m3u8"))));
        assert_eq!(step(&s), Step::Playing);

        // Either source calling it domestic is enough.
        for (listed, scope) in [(true, "Global"), (false, "Domestic")] {
            let mut s = showing(listed);
            s.found(Ok(episode(scope, Some("https://x/a.m3u8"))));
            assert_eq!(step(&s), Step::Locked("https://x/a.m3u8".into()));
        }

        let mut s = showing(true);
        s.geoblock = false;
        s.found(Ok(episode("Domestic", Some("https://x/a.m3u8"))));
        assert_eq!(step(&s), Step::Playing);

        let mut s = showing(false);
        s.found(Ok(episode("Global", None)));
        assert!(matches!(step(&s), Step::Failed(_)));
    }

    #[test]
    fn a_locked_programme_plays_only_with_the_viewers_own_address() {
        let url = "https://x/a.m3u8".to_owned();
        let mut s = showing(true);
        s.show.as_mut().unwrap().step = Step::Unlocking(url.clone());
        s.signed_in = true;
        s.answered(Answer::Address { url: "https://x/other.m3u8".into(), own: Some("https://x/b".into()) });
        assert_eq!(step(&s), Step::Unlocking(url.clone()));
        s.answered(Answer::Address { url: url.clone(), own: None });
        assert_eq!((step(&s), s.signed_in), (Step::Locked(url.clone()), false));

        s.show.as_mut().unwrap().step = Step::Unlocking(url.clone());
        s.answered(Answer::Address { url, own: Some("https://x/own".into()) });
        assert_eq!(step(&s), Step::Playing);
    }

    #[test]
    fn seconds_are_counted_in_icelandic() {
        for n in [1, 21, 31, 101, 121] {
            assert_eq!(seconds(n), format!("{n} sekúndu"));
        }
        for n in [2, 5, 10, 11, 12, 19, 20, 22, 111, 211] {
            assert_eq!(seconds(n), format!("{n} sekúndur"));
        }
    }

    #[test]
    fn a_schedule_that_fails_is_asked_for_again_soon() {
        let mut s = State::new();
        sample(&mut s);
        let programmes = s.programmes.clone();
        s.clock = 100.0;
        s.schedule_came(Err("offline".into()));
        // What it had already stays.
        assert_eq!((s.refresh_at, s.schedule_error, &s.programmes), (100.0 + RETRY_S, true, &programmes));
        s.refresh_at = 700.0;
        s.schedule_came(Ok(programmes.clone()));
        assert_eq!((s.refresh_at, s.schedule_error), (700.0, false));

        s.day_came(Err("offline".into()));
        assert_eq!(s.day_retry_at, Some(100.0 + RETRY_S));
        s.day_came(Ok(programmes));
        assert_eq!(s.day_retry_at, None);
        // It counts down to the next try.
        s.show_day(guide::tv_day(s.now) + chrono::Duration::days(1));
        assert_eq!(s.schedule_retry(), None);
        s.day_came(Err("offline".into()));
        let said = |s: &mut State, clock: f64| {
            s.clock = clock;
            s.schedule_retry().unwrap()
        };
        assert_eq!(said(&mut s, 100.0), "Reyni aftur eftir 5 sekúndur");
        assert_eq!(said(&mut s, 103.5), "Reyni aftur eftir 2 sekúndur");
        assert_eq!(said(&mut s, 104.5), "Reyni aftur eftir 1 sekúndu");
        s.request_day();
        assert_eq!(said(&mut s, 105.0), "Reyni aftur…");
        // Going back to today leaves nothing to ask for.
        s.day_came(Err("offline".into()));
        s.show_day(guide::tv_day(s.now));
        assert_eq!(s.day_retry_at, None);
    }

    #[test]
    fn live_plays_the_plain_stream_until_the_viewers_own_is_there() {
        let url = "https://x/live.m3u8".to_owned();
        let own = |url: &str, own: Option<&str>| Answer::Address { url: url.into(), own: own.map(Into::into) };
        let mut s = State::new();
        s.load_live(Stream { url: url.clone(), geoblock: true });
        assert_eq!((&s.plain_live, &s.held_live), (&Some(url.clone()), &None));
        // Signing in doesn't ask for the stream again, which would black out the picture.
        s.playback = Playback::Playing;
        s.answered(Answer::SignedIn(true));
        assert_eq!(s.playback, Playback::Playing);
        s.answered(own("https://x/other.m3u8", Some("https://x/b")));
        assert_eq!(s.plain_live, Some(url.clone()));
        s.answered(own(&url, Some("https://x/own")));
        assert_eq!(s.plain_live, None);

        // Already signed in, it waits for its own address, and takes the plain one if there is none.
        s.held_live = Some((url.clone(), 5.0));
        s.answered(own(&url, None));
        assert_eq!((&s.plain_live, &s.held_live), (&Some(url.clone()), &None));
        // Another channel: an answer that comes late is for nothing.
        s.forget_live();
        s.answered(own(&url, Some("https://x/own")));
        assert_eq!((&s.plain_live, &s.held_live), (&None, &None));
    }

    #[test]
    fn a_show_has_its_own_timeline_and_never_counts_as_live() {
        let mut s = showing(false);
        s.show.as_mut().unwrap().step = Step::Playing;
        s.playback = Playback::Playing;
        s.timeline = Some(Timeline { start: 0.0, end: 1800.0, at: 600.0 });
        assert_eq!(s.watching(), s.now);
        s.scrub(1790.0, 0.0);
        assert_eq!(s.timeline.unwrap().at, 1790.0);
        s.scrub(1800.0, 0.0);
        assert!(!s.is_live());
    }

    #[test]
    fn the_calendar_opens_on_the_day_and_picks_another() {
        let mut state = State::new();
        state.now = "2026-12-31T20:00:00Z".parse().unwrap();
        let mut rt = Runtime::new(state, view, (1060.0, 557.0), Env::default());
        let press = |rt: &mut Runtime<State>, key: &str, at: f64| {
            rt.frame(at);
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(at + 0.1);
        };
        press(&mut rt, "day", 0.0);
        assert!(rt.find("2026-12-01").is_some() && rt.find("2026-12-31").is_some());
        assert!(rt.find("2027-01-01").is_none());
        press(&mut rt, "next-month", 1.0);
        assert!(rt.find("2027-01-31").is_some());
        press(&mut rt, "2027-01-06", 2.0);
        assert_eq!(rt.state.day, NaiveDate::from_ymd_opt(2027, 1, 6));
        assert!(rt.state.calendar.is_none() && rt.find("calendar").is_none());

        press(&mut rt, "day", 3.0);
        press(&mut rt, "today", 4.0);
        assert_eq!((rt.state.day, rt.state.calendar), (None, None));
    }

    #[test]
    fn the_picture_is_centred_between_the_bar_and_the_controls() {
        for height in [557.0, 900.0] {
            let mut rt = Runtime::new(State::new(), view, (1060.0, height), Env::default());
            rt.frame(0.0);
            rt.frame(0.1);
            let (_, video) = rt.find("video").unwrap();
            let (_, stage) = rt.find("stage").unwrap();
            assert!((video - stage).abs() < 1.0, "{height}: {video} {stage}");
        }
    }

    #[test]
    fn mute_keeps_the_volume_and_unmuting_is_always_heard() {
        let mut state = State::new();
        state.set_sound(0.4, false);
        let mut rt = Runtime::new(state, view, (1060.0, 580.0), Env::default());
        let press = |rt: &mut Runtime<State>, at: f64| {
            rt.frame(at);
            let (x, y) = rt.find("mute").unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(at + 0.1);
        };
        press(&mut rt, 0.0);
        assert!(rt.state.is_silent());
        press(&mut rt, 1.0);
        assert_eq!((rt.state.volume, rt.state.muted), (0.4, false));

        rt.state.set_sound(0.0, false);
        rt.state.toggle_mute();
        assert_eq!((rt.state.volume, rt.state.muted), (1.0, false));
    }

    #[test]
    fn the_slider_shows_the_tvs_volume_and_leaves_the_macs_alone() {
        let mut s = State::new();
        s.set_sound(0.6, true);
        s.set_output(Some(Output { name: "Samsung The Frame".into(), level: 0.1 }));
        assert_eq!((s.level(), s.is_silent()), (0.1, false));
        s.set_level(0.3);
        assert_eq!((s.level(), s.volume, s.muted), (0.3, 0.6, true));
        s.toggle_mute();
        assert!(s.is_silent());
        s.set_output(None);
        assert_eq!((s.level(), s.volume, s.muted), (0.0, 0.6, true));
    }

    #[test]
    fn half_volume_sounds_clearly_quieter() {
        let mut s = State::new();
        let decibels = |s: &State| 20.0 * s.gain().log10();
        assert_eq!(decibels(&s), 0.0);
        s.set_sound(0.5, false);
        assert!((-20.0..-15.0).contains(&decibels(&s)));
        s.set_sound(0.0, false);
        assert_eq!(s.gain(), 0.0);
    }

    fn watching_at(at: f64) -> State {
        let mut s = State::new();
        s.playback = Playback::Playing;
        s.timeline = Some(Timeline { start: 100.0, end: 7300.0, at });
        s
    }

    #[test]
    fn a_buffering_tv_stays_live_until_the_viewer_rewinds() {
        let mut s = watching_at(7300.0 - 35.0);
        assert!(s.is_live());
        s.playback = Playback::Loading;
        assert!(s.is_live());
        s.playback = Playback::Playing;

        s.skip(SKIP_S, 0.0);
        assert_eq!(s.timeline.unwrap().at, 7265.0, "nothing to skip to when live");

        s.skip(-SKIP_S, 0.0);
        assert!(!s.is_live());
        assert_eq!(s.timeline.unwrap().at, 7250.0);

        s.go_live(0.0);
        s.timeline.as_mut().unwrap().at = 7265.0;
        assert!(s.is_live(), "and stays so once the TV has buffered again");

        s.timeline.as_mut().unwrap().at = 7000.0;
        assert!(!s.is_live(), "a long stall isn't live");
    }

    #[test]
    fn rewinding_works_when_the_clock_runs_past_the_newest_moment() {
        let mut s = watching_at(7305.0);
        s.skip(-SKIP_S, 0.0);
        assert!(!s.is_live());
        assert_eq!(s.timeline.unwrap().at, 7285.0);
    }

    #[test]
    fn scrubbing_stops_at_the_oldest_moment_and_snaps_to_live() {
        let mut s = watching_at(7300.0);
        s.scrub(0.0, 0.0);
        assert!(!s.is_live());
        assert_eq!(s.timeline.unwrap().at, 100.0);
        s.scrub(7280.0, 0.0);
        assert!(s.is_live());
    }
}
