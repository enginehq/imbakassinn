//! imbakassinn: RÚV live, with a button that sends it to a TV over AirPlay.

mod guide;
mod icons;
mod player;

use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use guide::{Channel, Programme, Stream};
use player::{Playback, Timeline, TvPlayer};
use rune::tok::{self, type_};
use rune::{
    App, AppSpec, Color, Cursor, Cx, Drag, El, Icon, Latest, NativeView, Phase, PointerEvent,
    ScrollSpec, Tx, col, el, icon, row, text,
};

const TICK: Duration = Duration::from_secs(1);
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

const KNOB: f32 = 12.0;
const SCRUB_H: f32 = 20.0;
const TRACK_H: f32 = 4.0;

struct State {
    channel: Channel,
    video: NativeView,
    picker: NativeView,
    player: Option<TvPlayer>,
    streams: Latest<Result<Stream, String>>,
    schedules: Latest<Result<Vec<Programme>, String>>,
    geoblock: bool,
    programmes: Vec<Programme>,
    schedule_error: bool,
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
            geoblock: false,
            programmes: Vec::new(),
            schedule_error: false,
            now: Utc::now(),
            playback: Playback::Loading,
            on_tv: false,
            timeline: None,
            following: true,
            seek_until: 0.0,
            dragging: None,
            hovering: 0.0,
            subtitles: None,
            want_subtitles: None,
            refresh_at: REFRESH_S,
            retry_at: None,
        }
    }

    fn request_stream(&mut self) {
        self.retry_at = None;
        self.playback = Playback::Loading;
        self.timeline = None;
        self.following = true;
        self.seek_until = 0.0;
        self.streams.request(self.channel, guide::fetch_stream);
    }

    fn request_schedule(&mut self) {
        self.schedules.request(self.channel, guide::fetch_schedule);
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
    }

    /// Seconds behind the newest moment.
    fn behind(&self) -> f64 {
        self.timeline.map_or(0.0, |t| (t.end - t.at).max(0.0))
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
        self.following = t.at == t.end;
        self.seek_until = clock + SEEK_S;
        if let Some(p) = &self.player {
            p.seek(t.at);
        }
    }

    fn scrub(&mut self, to: f64, clock: f64) {
        if let Some(t) = self.timeline {
            self.seek(if to >= t.end - SNAP_S { t.end } else { to }, clock);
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
        if self.playback == Playback::Paused {
            self.toggle();
        }
        if let Some(t) = self.timeline.filter(|_| !self.is_live()) {
            self.seek(t.end, clock);
        }
    }

    fn toggle(&mut self) {
        if let Some(p) = &self.player {
            p.toggle();
            self.playback = p.playback();
            self.following &= self.playback != Playback::Paused;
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
    tx.wake_after(TICK);

    let mut stream_error = None;
    match s.streams.take() {
        Some(Ok(stream)) => {
            s.geoblock = stream.geoblock;
            if let Some(p) = &s.player {
                p.load(&stream.url);
            }
        }
        Some(Err(e)) => stream_error = Some(e),
        None => {}
    }
    match s.schedules.take() {
        Some(Ok(programmes)) => (s.programmes, s.schedule_error) = (programmes, false),
        Some(Err(_)) => s.schedule_error = true,
        None => {}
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
        p.keep_awake(matches!(s.playback, Playback::Playing | Playback::Loading));
    }
    if matches!(s.playback, Playback::Failed(_)) && s.retry_at.is_none() {
        s.retry_at = Some(clock + RETRY_S);
    }
    s.now = Utc::now();
    true
}

fn local_time(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local).format("%H:%M").to_string()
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
    let shown = s.dragging.unwrap_or_else(|| if s.is_live() { 1.0 } else { 1.0 - (s.behind() / span).clamp(0.0, 1.0) });
    let knob_x = shown as f32 * (width - KNOB);
    let fraction = move |x: f32| f64::from(((x - KNOB / 2.0) / (width - KNOB)).clamp(0.0, 1.0));
    let clock_at = |f: f64| {
        s.now - chrono::Duration::seconds(((1.0 - f) * span) as i64)
    };
    let track_y = (SCRUB_H - TRACK_H) / 2.0;

    el().key("scrub").role("slider").label("Tímalína").h(SCRUB_H).grow(1.0)
        .cursor(Cursor::Pointer)
        .help(local_time(clock_at(s.dragging.unwrap_or(s.hovering)))).help_above()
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

fn controls(s: &State, cx: &Cx<State>) -> El {
    let t = tok::theme(true);
    let programme = guide::current(&s.programmes, s.watching()).map(|i| &s.programmes[i]);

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
        if s.geoblock && p.domestic_only {
            title = title.child(
                text("Aðgengilegt eingöngu á Íslandi").font(type_::LABEL).color(t.text_secondary),
            );
        }
    }
    let notice = match &s.playback {
        Playback::Loading => Some(("Hleð…", String::new())),
        Playback::Failed(why) => Some(("Næ ekki sambandi, reyni aftur", why.clone())),
        _ => None,
    };
    if let Some((what, why)) = notice {
        let what = text(what).font(type_::BODY).color(t.text_secondary);
        title = title.child(if why.is_empty() { what } else { what.help(why).help_above() });
    }

    let mut buttons = row().w_full().gap(4.0).items_center()
        .child(play.on_press(State::toggle))
        .child(skip_button("back", &icons::BACK, "Til baka um 15 sekúndur", -SKIP_S))
        .child(skip_button("forward", &icons::FORWARD, "Áfram um 15 sekúndur", SKIP_S))
        .child(title);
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

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    let watching = s.watching();
    let current = guide::current(&s.programmes, watching);

    let mut header = row().w_full().h(44.0).window_drag()
        .pl(cx.titlebar_inset() + 14.0).pr(14.0).gap(18.0);
    for c in Channel::ALL {
        let on = c == s.channel;
        header = header.child(
            col().key(c.slug()).role("tab").label(c.name()).focusable(true).h_full().px(4.0)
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

    let mut list = col().key("guide").w(270.0).h_full().px(8.0).py(4.0).gap(2.0)
        .scroll(ScrollSpec { stick_bottom: false });
    for (i, p) in s.programmes.iter().enumerate().filter(|(_, p)| p.end > watching) {
        let on = Some(i) == current;
        list = list.child(
            row().key(p.start.to_rfc3339()).w_full().px(8.0).py(7.0).gap(10.0).radius(8.0)
                .fill(if on { t.control_off } else { Color::srgba(0) })
                .child(text(local_time(p.start)).font(type_::MONO_CAPTION).color(t.text_secondary))
                .child(text(p.title.clone()).font(type_::BODY).color(t.text).wrap().grow(1.0).shrink()),
        );
    }
    if s.schedule_error && s.programmes.is_empty() {
        list = list.child(text("Dagskrá næst ekki").font(type_::BODY).color(t.text_secondary));
    }

    let video = el().key("video").w_full().grow(1.0).native_view(&s.video);
    col().w_full().h_full().fill(Color::srgb(0x1f1f1f)).child(header).child(
        row().w_full().grow(1.0)
            .child(col().h_full().grow(1.0).shrink().child(video).child(controls(s, cx)))
            .child(list),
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
    };
    s.programmes = vec![programme("Íþróttaannáll", -20, 30), programme("Fréttaannáll", 30, 95)];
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
        s.playback = Playback::Paused;
        s.following = false;
        s.timeline = Some(Timeline { start: 0.0, end: 7200.0, at: 6300.0 });
    }),
];

fn main() {
    let spec = AppSpec {
        min_size: Some((720.0, 420.0)),
        setup: Some(|s: &mut State, waker| {
            s.streams.set_waker(waker.clone());
            s.schedules.set_waker(waker);
        }),
        poll: Some(poll),
        scenes: SCENES,
        ..AppSpec::new("RÚV", (1060.0, 580.0), State::new, view)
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
