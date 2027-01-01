//! Imbakassinn: RÚV live, with a button that sends it to a TV over AirPlay.

mod account;
mod guide;
mod icons;
mod player;
mod tv_volume;

use std::time::Duration;

use chrono::{DateTime, Datelike, Local, Months, NaiveDate, Utc};
use account::{Account, Answer};
use guide::{Channel, Episode, Programme, Stream};
use player::{Playback, Timeline, TvPlayer};
use tv_volume::Output;
use rune::tok::{self, type_};
use rune::{
    App, AppSpec, Color, Cursor, Cx, Drag, El, Icon, Latest, NativeView, Phase, PointerEvent, PopupItem, PopupMenu,
    ScrollSpec, Tx, Waker, col, el, icon, row, text,
};

const TICK: Duration = Duration::from_secs(1);
/// Quicker while the sign-in window is open, so it shows its page as soon as that is ready.
const SIGN_IN_TICK: Duration = Duration::from_millis(50);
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

/// As thin as fits the window's own buttons, which sit centred in it.
const HEADER_H: f32 = 32.0;
const GUIDE_W: f32 = 270.0;
const KNOB: f32 = 12.0;
const SCRUB_H: f32 = 20.0;
const TRACK_H: f32 = 4.0;
const VOLUME_W: f32 = 130.0;

/// A programme picked from the guide, played on demand instead of the live channel.
struct Show {
    programme: Programme,
    step: Step,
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
    streams: Latest<Result<Stream, String>>,
    schedules: Latest<Result<Vec<Programme>, String>>,
    /// Outside Iceland, so programmes marked `domestic` need a sign-in. Assumed until RÚV answers.
    geoblock: bool,
    show: Option<Show>,
    episodes: Latest<Result<Episode, String>>,
    /// Only made outside Iceland, where signing in matters.
    account: Option<Account>,
    signed_in: bool,
    /// The live stream's plain address, while its signed-in one is on the way.
    unlocking_live: Option<String>,
    waker: Option<Waker>,
    programmes: Vec<Programme>,
    schedule_error: bool,
    /// Another day picked in the guide, with its programmes; `None` is today.
    day: Option<NaiveDate>,
    days: Latest<Result<Vec<Programme>, String>>,
    /// `None` while loading.
    day_programmes: Option<Result<Vec<Programme>, String>>,
    /// The first day of the month the calendar shows, while it is open.
    calendar: Option<NaiveDate>,
    /// The programme showing its description, and the one today's list last scrolled to.
    open: Option<DateTime<Utc>>,
    scrolled_to: Option<DateTime<Utc>>,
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
    /// The app's own sound, for when this Mac plays it.
    volume: f32,
    muted: bool,
    /// The TV that plays the sound instead, with its own volume.
    output: Option<Output>,
    subtitles: Option<bool>,
    /// The viewer's own choice, kept when the stream reloads.
    want_subtitles: Option<bool>,
    refresh_at: f64,
    retry_at: Option<f64>,
}

impl State {
    fn new() -> Self {
        Self {
            channel: Channel::Ruv,
            video: NativeView::new(),
            picker: NativeView::new(),
            player: None,
            streams: Latest::default(),
            schedules: Latest::default(),
            geoblock: true,
            show: None,
            episodes: Latest::default(),
            account: None,
            signed_in: false,
            unlocking_live: None,
            waker: None,
            programmes: Vec::new(),
            schedule_error: false,
            day: None,
            days: Latest::default(),
            day_programmes: None,
            calendar: None,
            open: None,
            scrolled_to: None,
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
        }
    }

    fn request_stream(&mut self) {
        self.show = None;
        self.unlocking_live = None;
        self.retry_at = None;
        self.playback = Playback::Loading;
        self.timeline = None;
        self.following = true;
        self.seek_until = 0.0;
        self.streams.request(self.channel, guide::fetch_stream);
    }

    fn play(&mut self, programme: Programme) {
        let Some(episode) = programme.episode.clone() else { return };
        self.show = Some(Show { programme, step: Step::Finding });
        self.unlocking_live = None;
        self.retry_at = None;
        self.playback = Playback::Loading;
        self.timeline = None;
        self.following = false;
        self.seek_until = 0.0;
        if let Some(p) = &self.player {
            p.unload();
        }
        self.episodes.request(episode, guide::fetch_episode);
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
        if let Some(p) = &self.player {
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
                self.unlocking_live = Some(stream.url);
            }
            _ => self.load(&stream.url),
        }
    }

    fn load(&self, address: &str) {
        if let Some(p) = &self.player {
            p.load(address);
        }
    }

    fn answered(&mut self, answer: Answer) {
        let (url, own) = match answer {
            Answer::SignedIn(yes) => {
                let new = yes && !self.signed_in;
                self.signed_in = yes;
                if yes {
                    self.unlock();
                }
                // Live has a stream of its own for signed-in viewers abroad.
                if new && self.show.is_none() && self.following {
                    self.request_stream();
                }
                return;
            }
            Answer::Address { url, own } => (url, Ok(own)),
            Answer::Unreachable { url } => (url, Err(())),
        };
        if self.unlocking_live.as_ref() == Some(&url) {
            self.unlocking_live = None;
            self.load(&own.ok().flatten().unwrap_or(url));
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
        if let Some(day) = self.day {
            self.days.request((self.channel, day), guide::fetch_schedule);
        }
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
        if let Some(p) = &self.player {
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
            if let Some(p) = &self.player {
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
        self.request_stream();
        self.request_schedule();
    }
}

fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if s.player.is_none() {
        return false;
    }
    let signing_in = s.account.as_ref().is_some_and(Account::is_signing_in);
    tx.wake_after(match &s.output {
        _ if signing_in => SIGN_IN_TICK,
        Some(_) => TV_TICK,
        None => TICK,
    });

    let mut stream_error = None;
    match s.streams.take() {
        Some(Ok(stream)) => s.load_live(stream),
        Some(Err(e)) if s.show.is_none() => stream_error = Some(e),
        _ => {}
    }
    if let Some(episode) = s.episodes.take() {
        s.found(episode);
    }
    let answers = s.account.as_mut().map(Account::poll).unwrap_or_default();
    for answer in answers {
        s.answered(answer);
    }
    match s.schedules.take() {
        Some(Ok(programmes)) => (s.programmes, s.schedule_error) = (programmes, false),
        Some(Err(_)) => s.schedule_error = true,
        None => {}
    }
    if let Some(programmes) = s.days.take() {
        s.day_programmes = Some(programmes);
    }
    if clock >= s.refresh_at {
        s.refresh_at = clock + REFRESH_S;
        s.request_schedule();
    }

    // A failed live stream stays failed, so ask for the address again after a pause.
    if s.retry_at.is_some_and(|at| clock >= at) {
        s.request_stream();
        if let Some(p) = &s.player {
            p.unload();
        }
    }
    let output = s.player.as_mut().and_then(TvPlayer::output);
    s.set_output(output);
    if let Some(p) = &mut s.player {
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
    s.follow_guide(tx);
    true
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

fn icon_button(key: &'static str, glyph: &'static Icon, help: &str, color: Color) -> El {
    let t = tok::theme(true);
    el().key(key).role("button").label(help).help(help).help_above().focusable(true)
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
    row().key("live").role("button").label(help).help(help).help_above().focusable(true)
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

fn controls(s: &State, cx: &Cx<State>) -> El {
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
        let mut name = text(p.title.clone()).font(type_::TITLE).color(t.text).truncate().shrink();
        if !p.description.trim().is_empty() {
            name = name.help(p.description.trim()).help_above();
        }
        title = title.child(name);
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
        (_, Playback::Loading) => Some(("Hleð…", String::new())),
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
        .child(skip_button("back", &icons::BACK, "Til baka um 15 sekúndur", -SKIP_S))
        .child(skip_button("forward", &icons::FORWARD, "Áfram um 15 sekúndur", SKIP_S))
        .child(sound.on_press(State::toggle_mute))
        .child(volume_bar(s))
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
    buttons = buttons.child(el().key("airplay").size(34.0, 34.0).native_view(&s.picker));

    col().w_full().px(12.0).pt(8.0).pb(8.0).gap(2.0)
        .child(row().w_full().gap(8.0).items_center().child(scrub_bar(s, cx)).child(live_button(s)))
        .child(buttons)
}

fn arrow(key: &'static str, glyph: &'static Icon, help: &str) -> El {
    let t = tok::theme(true);
    el().key(key).role("button").label(help).help(help).focusable(true)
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
        }
    }
    row().key(start.to_rfc3339()).w_full().px(8.0).py(7.0).gap(10.0).radius(8.0).items_start()
        .role("button").label(p.title.clone()).cursor(Cursor::Pointer)
        .fill(if on { t.control_off } else { Color::srgba(0) })
        .opacity(if p.end <= s.watching() && !on && s.open != Some(start) { 0.5 } else { 1.0 })
        .child(text(local_time(start)).font(type_::MONO_CAPTION).color(t.text_secondary))
        .child(words)
        .on_press(move |s: &mut State| {
            s.open = if s.open == Some(start) { None } else { Some(start) };
        })
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let watching = s.watching();

    // Above the schedule, with the names in line with its times.
    let mut tabs = row().w(GUIDE_W).h_full().items_center().pl(13.0).pr(8.0).gap(6.0);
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
    let header = row().w_full().h(HEADER_H).window_drag().child(el().grow(1.0)).child(tabs);

    let (programmes, note) = match (s.day, &s.day_programmes) {
        (None, _) if s.programmes.is_empty() && s.schedule_error => (&[][..], "Dagskrá næst ekki"),
        (None, _) => (&s.programmes[..], ""),
        (Some(_), None) => (&[][..], "Hleð…"),
        (Some(_), Some(Err(_))) => (&[][..], "Dagskrá næst ekki"),
        (Some(_), Some(Ok(p))) if p.is_empty() => (&[][..], "Engin dagskrá"),
        (Some(_), Some(Ok(p))) => (&p[..], ""),
    };
    let current = match &s.show {
        Some(show) => programmes.iter().position(|p| *p == show.programme),
        None => guide::current(programmes, watching),
    };
    // Keyed by day, so another day opens from its top.
    let mut list = col().key(format!("guide-{day}")).w(GUIDE_W).grow(1.0).shrink().px(8.0).py(4.0).gap(2.0)
        .scroll(ScrollSpec { stick_bottom: false });
    for (i, p) in programmes.iter().enumerate() {
        list = list.child(programme_row(s, p, Some(i) == current));
    }
    if !note.is_empty() {
        list = list.child(
            row().px(8.0).py(7.0).child(text(note).font(type_::BODY).color(t.text_secondary)),
        );
    }

    let mut side = col().w(GUIDE_W).h_full();
    if let Some(month) = s.calendar {
        side = side.child(calendar(month, day, today));
    }

    // The picture's own shape, so no black strips show around it, centred in a taller window.
    let video = if matches!(&s.show, Some(Show { step: Step::Locked(_), .. })) {
        sign_in_panel()
    } else {
        el().key("video").w_full().native_view(&s.video)
    };
    let video = match cx.layout_size("stage") {
        Some([w, h]) => video.h(h.min(w * 9.0 / 16.0)),
        None => video.grow(1.0),
    };
    let stage = col().key("stage").w_full().grow(1.0).justify_center().child(video);
    col().w_full().h_full().fill(Color::srgb(0x1f1f1f)).child(header).child(
        row().w_full().grow(1.0)
            .child(col().h_full().grow(1.0).shrink().child(stage).child(controls(s, cx)))
            .child(side.child(list)),
    )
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

/// Pictures without a window: `cargo run -- --snap out.png --scene behind`.
const SCENES: &[(&str, fn(&mut State))] = &[
    #[cfg(debug_assertions)]
    ("live", sample),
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
        s.show = Some(Show { programme, step: Step::Locked("https://x/a.m3u8".into()) });
        s.following = false;
        s.timeline = None;
        s.subtitles = None;
    }),
];

fn main() {
    let spec = AppSpec {
        min_size: Some((720.0, 420.0)),
        setup: Some(|s: &mut State, waker| {
            s.streams.set_waker(waker.clone());
            s.schedules.set_waker(waker.clone());
            s.days.set_waker(waker.clone());
            s.episodes.set_waker(waker.clone());
            s.waker = Some(waker);
        }),
        poll: Some(poll),
        scenes: SCENES,
        ..AppSpec::new("Imbakassinn", (1060.0, 557.0), State::new, view)
    };
    let app = App::new(spec);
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
        state.show = Some(Show { programme, step: Step::Finding });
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
