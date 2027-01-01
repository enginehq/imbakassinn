//! Finding something to watch: RÚV's front page, its search, and the page of a series.

use std::borrow::Cow;

use rune::tok::{self, type_};
use rune::{
    Color, Cursor, Cx, El, GrowthSpec, Latest, ScrollSpec, SurfaceFit, TextEdit, TextStyle, Tx, Waker, col, el, row,
    text, text_input,
};

use crate::catalog::{self, Card, Panel, Part, Serie};
use crate::settings::Watched;
use crate::{State, blue, blue_button, keep_picture, minutes};

const CARD_W: f32 = 176.0;
const GAP: f32 = 12.0;
const MARGIN: f32 = 20.0;
/// How long the typing has to rest before the search runs.
const REST_S: f64 = 0.3;

type Fetched<T> = Option<Result<T, String>>;

#[derive(Default)]
pub struct Browse {
    pub open: bool,
    pub words: TextEdit,
    asked: String,
    ask_at: Option<f64>,
    /// `None` while loading.
    front: Fetched<Vec<Panel>>,
    found: Fetched<Vec<Card>>,
    /// The series whose page is open.
    serie: Option<i64>,
    page: Fetched<Serie>,
    fronts: Latest<Result<Vec<Panel>, String>>,
    searches: Latest<Result<Vec<Card>, String>>,
    series: Latest<Result<Serie, String>>,
}

impl Browse {
    pub fn set_waker(&mut self, waker: &Waker) {
        self.fronts.set_waker(waker.clone());
        self.searches.set_waker(waker.clone());
        self.series.set_waker(waker.clone());
    }

    pub fn show(&mut self) {
        self.open = true;
        if !matches!(self.front, Some(Ok(_))) {
            self.front = None;
            self.fronts.request((), catalog::fetch_front);
        }
    }

    pub fn show_serie(&mut self, id: i64) {
        self.serie = Some(id);
        self.page = None;
        self.series.request(id, catalog::fetch_serie);
    }

    /// One step out: from a series, then the search, then back to the picture.
    pub fn back(&mut self) {
        if self.serie.take().is_some() {
            return;
        }
        if self.words.text.is_empty() {
            self.open = false;
        } else {
            self.words = TextEdit::default();
        }
    }

    pub fn poll(&mut self, clock: f64, tx: &mut Tx) {
        if let Some(front) = self.fronts.take() {
            self.front = Some(front);
        }
        if let Some(found) = self.searches.take() {
            self.found = Some(found);
        }
        if let Some(page) = self.series.take() {
            self.page = Some(page);
        }
        let words = self.words.text.trim();
        if words != self.asked {
            self.asked = words.to_owned();
            self.serie = None;
            self.found = None;
            self.ask_at = (!words.is_empty()).then_some(clock + REST_S);
        }
        if let Some(at) = self.ask_at {
            if clock >= at {
                self.ask_at = None;
                self.searches.request(self.asked.clone(), catalog::search);
            } else {
                tx.wake_after(std::time::Duration::from_secs_f64(at - clock));
            }
        }
    }

    #[cfg(debug_assertions)]
    pub fn sample(front: Vec<Panel>, page: Option<Serie>) -> Self {
        Self { open: true, front: Some(Ok(front)), serie: page.as_ref().map(|s| s.id), page: page.map(Ok), ..Self::default() }
    }
}

pub fn search_field(s: &State) -> El {
    let t = tok::theme(true);
    row().w(260.0).h(22.0).px(9.0).items_center().radius(6.0).fill(t.control_off).child(
        text_input(&s.browse.words, TextStyle::new(12.0, 400.0)).key("search").label("Leita").single_line().grow(1.0)
            .color(t.text).placeholder("Leita að þætti eða kvikmynd", t.text_secondary)
            .on_edit(|s: &mut State| &mut s.browse.words)
            .on_input_key(|s: &mut State, key, tx: &mut Tx| {
                let out = key.key == rune::Key::Escape;
                if out {
                    keep_picture(tx);
                    s.browse.back();
                    tx.blur();
                }
                out
            }),
    )
}

/// A 16:9 picture, grey until it arrives, with a line for how much has been watched.
fn picture(s: &State, address: Option<&String>, width: f32, watched: Option<&Watched>) -> El {
    let t = tok::theme(true);
    let height = width * 9.0 / 16.0;
    let mut frame = el().size(width, height).radius(8.0).clip_rounded(8.0).fill(t.control_off);
    if let (Some(address), Some(pictures)) = (address, &s.pictures) {
        let image = pictures.get(address, width as u32 * 2);
        frame = frame.child(el().size(width, height).pixels_fit(image.pixels(), SurfaceFit::Fill));
    }
    if let Some(w) = watched {
        let share = (w.at / w.length).clamp(0.0, 1.0) as f32;
        frame = frame
            .child(el().absolute(0.0, height - 4.0).size(width, 4.0).fill(Color::srgba(0x0000_00a0)))
            .child(el().absolute(0.0, height - 4.0).size(width * share, 4.0).fill(blue()));
    }
    frame
}

fn small() -> TextStyle {
    TextStyle::new(11.0, 400.0)
}

fn card(s: &State, key: String, title: &str, note: &str, address: Option<&String>, watched: Option<&Watched>) -> El {
    let t = tok::theme(true);
    let mut card = col().key(key).role("button").label(title.to_owned()).focusable(true).w(CARD_W).gap(5.0)
        .cursor(Cursor::Pointer)
        .child(picture(s, address, CARD_W, watched))
        .child(text(title.to_owned()).font(type_::LABEL).color(t.text).w(CARD_W).max_lines(2));
    if !note.is_empty() {
        card = card.child(text(note.to_owned()).font(small()).color(t.text_secondary).w(CARD_W).truncate());
    }
    card
}

fn programme_card(s: &State, c: &Card) -> El {
    let serie = c.serie;
    card(s, format!("card-{serie}"), &c.title, "", c.picture.as_ref(), None)
        .on_press(move |s: &mut State| s.browse.show_serie(serie))
}

fn heading(title: &str) -> El {
    row().px(MARGIN).pb(8.0).child(text(title.to_owned()).font(type_::TITLE).color(tok::theme(true).text))
}

/// Builds only the cards in view, so only their pictures are fetched.
fn strip<'a>(key: String, cards: usize, name: impl Fn(&State, usize) -> String + 'static, build: impl Fn(&State, usize) -> El + 'static) -> El {
    row().key(key.clone()).w_full().h(CARD_W * 9.0 / 16.0 + 42.0).scroll_x().child(
        row().key(format!("{key}-cards")).pl(MARGIN)
            .virtual_cols(cards, CARD_W + GAP, move |s: &State, i| Cow::Owned(name(s, i)), move |s: &State, i| {
                row().w(CARD_W + GAP).items_start().child(build(s, i))
            }),
    )
}

fn note(words: &str) -> El {
    row().px(MARGIN).py(20.0).child(text(words.to_owned()).font(type_::BODY).color(tok::theme(true).text_secondary))
}

fn hero(s: &State, c: &Card) -> El {
    let t = tok::theme(true);
    let serie = c.serie;
    row().w_full().px(MARGIN).pb(22.0).child(
        row().key("hero").role("button").label(c.title.clone()).focusable(true).w_full().radius(10.0)
            .fill(Color::srgb(0x2a2a2c)).cursor(Cursor::Pointer).items_center()
            .child(picture(s, c.picture.as_ref(), 400.0, None))
            .child(
                col().grow(1.0).shrink().px(24.0).gap(10.0)
                    .child(text(c.title.clone()).font(TextStyle::new(22.0, 700.0)).color(t.text).wrap().max_lines(2))
                    .child(text(c.description.clone()).font(type_::BODY).color(t.text_secondary).wrap().max_lines(6)),
            )
            .on_press(move |s: &mut State| s.browse.show_serie(serie)),
    )
}

fn front(s: &State, panels: &[Panel]) -> El {
    let started = usize::from(!s.settings.watched.is_empty() && s.settings.resume);
    let rows = started + 1 + panels.len();
    col().key("front").w_full().grow(1.0).shrink().pt(8.0).scroll(ScrollSpec { stick_bottom: false }).child(
        col().key("front-rows").w_full().growth(GrowthSpec::default()).virtual_rows(
            rows,
            190.0,
            move |_: &State, i| Cow::Owned(format!("row-{}", (i + 1) as i64 - started as i64)),
            move |s: &State, i| {
                let Some(Ok(panels)) = &s.browse.front else { return el() };
                if i < started {
                    return col().w_full().pb(14.0).child(heading("Halda áfram")).child(strip(
                        "continue".into(),
                        s.settings.watched.len(),
                        |s, i| s.settings.watched.get(i).map_or_else(String::new, |w| w.episode.id.clone()),
                        |s, i| {
                            let Some(w) = s.settings.watched.get(i) else { return el() };
                            let again = w.clone();
                            card(s, format!("watched-{}", w.episode.id), &w.title, &w.part, w.picture.as_ref(), Some(w))
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    keep_picture(tx);
                                    s.play_watched(&again);
                                })
                        },
                    ));
                }
                let i = i - started;
                if i == 0 {
                    return panels.first().and_then(|p| p.cards.first()).map_or_else(el, |c| hero(s, c));
                }
                let Some(panel) = panels.get(i - 1) else { return el() };
                col().w_full().pb(14.0).child(heading(&panel.title)).child(strip(
                    format!("strip-{i}"),
                    panel.cards.len(),
                    move |s, k| match &s.browse.front {
                        Some(Ok(p)) => p.get(i - 1).and_then(|p| p.cards.get(k)).map_or_else(String::new, |c| c.serie.to_string()),
                        _ => String::new(),
                    },
                    move |s, k| match &s.browse.front {
                        Some(Ok(p)) => p.get(i - 1).and_then(|p| p.cards.get(k)).map_or_else(el, |c| programme_card(s, c)),
                        _ => el(),
                    },
                ))
            },
        ),
    )
}

fn results(s: &State, cards: &[Card]) -> El {
    if cards.is_empty() {
        return note("Ekkert fannst");
    }
    let mut grid = row().w_full().flex_wrap().gap(GAP).px(MARGIN).pb(20.0).items_start();
    for c in cards {
        grid = grid.child(programme_card(s, c));
    }
    col().key("results").w_full().grow(1.0).shrink().pt(12.0).scroll(ScrollSpec { stick_bottom: false }).child(grid)
}

/// Where the big button starts: the part last stopped in, or else the first, or the latest news.
fn start(s: &State, serie: &Serie) -> Option<(Part, bool)> {
    let stopped = s.settings.watched.iter().filter(|w| s.settings.resume && w.episode.serie == serie.id);
    if let Some(part) = stopped.filter_map(|w| serie.part(&w.episode.id)).next() {
        return Some((part.clone(), true));
    }
    let first = if serie.newest_first { serie.parts.last() } else { serie.parts.first() };
    first.map(|p| (p.clone(), false))
}

fn serie_head(s: &State, serie: &Serie) -> El {
    let t = tok::theme(true);
    let mut about = col().grow(1.0).shrink().gap(10.0)
        .child(text(serie.title.clone()).font(TextStyle::new(22.0, 700.0)).color(t.text).wrap())
        .child(text(serie.description.clone()).font(type_::BODY).color(t.text_secondary).wrap().max_lines(7));
    about = about.child(match start(s, serie) {
        Some((part, again)) => {
            let what = if again { "Halda áfram" } else { "Spila" };
            let label = if serie.parts.len() > 1 { format!("{what}: {}", part.title) } else { what.into() };
            blue_button("play-serie", &label).on_press(move |s: &mut State, tx: &mut Tx| {
                keep_picture(tx);
                s.play_from_page(&part);
            })
        }
        None => text("Ekkert er á vefnum núna").font(small()).color(t.text_secondary),
    });
    row().w_full().px(MARGIN).pt(12.0).pb(18.0).gap(22.0).items_start()
        .child(picture(s, serie.picture.as_ref(), 320.0, None))
        .child(about)
}

fn part_row(s: &State, serie: &Serie, part: &Part) -> El {
    let t = tok::theme(true);
    let episode = serie.episode(part);
    let on = s.show.as_ref().is_some_and(|show| show.programme.episode.as_ref() == Some(&episode));
    let title = if part.title.is_empty() { &serie.title } else { &part.title };
    let mut words = col().grow(1.0).shrink().gap(3.0)
        .child(text(title.clone()).font(type_::BODY).color(t.text).truncate())
        .child(text(minutes(part.duration)).font(small()).color(t.text_secondary));
    if !part.description.trim().is_empty() {
        words = words.child(text(part.description.trim().to_owned()).font(small()).color(t.text_secondary).wrap().max_lines(2));
    }
    if part.scope.eq_ignore_ascii_case("domestic") && s.geoblock && !s.signed_in {
        words = words.child(text("Krefst innskráningar utan Íslands").font(small()).color(t.text_secondary));
    }
    let play = part.clone();
    row().w_full().px(MARGIN - 8.0).pb(4.0).child(
        row().key(format!("part-{}", part.id)).role("button").label(title.clone()).focusable(true).w_full()
            .px(8.0).py(8.0).gap(14.0).radius(8.0).items_center().cursor(Cursor::Pointer)
            .fill(if on { t.control_off } else { Color::srgba(0) }).hover(t.control_off)
            .child(picture(s, part.image.as_ref().or(serie.picture.as_ref()), 128.0, s.settings.place(&episode)))
            .child(words)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                keep_picture(tx);
                s.play_from_page(&play);
            }),
    )
}

fn serie_page(serie: &Serie) -> El {
    // A film has only itself to list.
    let parts = if serie.parts.len() > 1 { serie.parts.len() } else { 0 };
    let shown = |serie: &Serie, i: usize| if serie.newest_first { serie.parts.len() - i } else { i - 1 };
    col().key(format!("serie-{}", serie.id)).w_full().grow(1.0).shrink().scroll(ScrollSpec { stick_bottom: false }).child(
        col().key("parts").w_full().growth(GrowthSpec::default()).virtual_rows(
            parts + 1,
            92.0,
            move |s: &State, i| match &s.browse.page {
                Some(Ok(serie)) if i > 0 => serie.parts.get(shown(serie, i)).map_or("".into(), |p| p.id.as_str().into()),
                _ => "head".into(),
            },
            move |s: &State, i| match &s.browse.page {
                Some(Ok(serie)) if i == 0 => serie_head(s, serie),
                Some(Ok(serie)) => serie.parts.get(shown(serie, i)).map_or_else(el, |p| part_row(s, serie, p)),
                _ => el(),
            },
        ),
    )
}

impl State {
    fn play_from_page(&mut self, part: &Part) {
        if let Some(Ok(serie)) = self.browse.page.clone() {
            self.play_part(serie, part);
            self.browse.open = false;
        }
    }
}

pub fn view(s: &State, _: &mut Cx<State>) -> El {
    let b = &s.browse;
    let lost = "Næ ekki sambandi við RÚV";
    if b.serie.is_some() {
        return match &b.page {
            None => note("Augnablik…"),
            Some(Err(why)) => note(why),
            Some(Ok(serie)) => serie_page(serie),
        };
    }
    if !b.words.text.trim().is_empty() {
        return match &b.found {
            None => note("Leita…"),
            Some(Err(_)) => note(lost),
            Some(Ok(cards)) => results(s, cards),
        };
    }
    match &b.front {
        None => note("Augnablik…"),
        Some(Err(_)) => note(lost).child(el().w(12.0)).child(
            blue_button("again", "Reyna aftur").on_press(|s: &mut State| s.browse.show()),
        ),
        Some(Ok(panels)) => front(s, panels),
    }
}
