//! The settings panel, shown in place of the schedule.

use rune::tok::{self, type_};
use rune::{Color, Cursor, El, ScrollSpec, TextStyle, Tx, col, el, row, text};

use crate::settings::Settings;
use crate::{FIND_KEY, GUIDE_W, SETTINGS_KEY, State, blue, icon_button, icons, keep_picture};

const KEYS: [(&str, &str); 11] = [
    ("Bil", "Spila eða gera hlé"),
    ("← →", "15 sekúndur til baka eða áfram"),
    ("↑ ↓", "Hækka eða lækka"),
    ("M", "Slökkva eða kveikja á hljóði"),
    ("L", "Fara í beina útsendingu"),
    ("N", "Næsti þáttur"),
    ("F", "Allur skjárinn"),
    ("W", "Myndin fyllir gluggann"),
    ("P", "Lítill gluggi"),
    (FIND_KEY, "Leita"),
    (SETTINGS_KEY, "Stillingar"),
];

fn switch(key: &'static str, title: &str, about: &str, on: bool, set: fn(&mut Settings) -> &mut bool) -> El {
    let t = tok::theme(true);
    let knob = el().absolute(if on { 16.0 } else { 2.0 }, 2.0).size(16.0, 16.0).radius(8.0).fill(Color::srgb(0xffffff));
    row().key(key).role("switch").label(title.to_owned()).a11y_selected(on).focusable(true).w_full().px(8.0).py(8.0).gap(12.0)
        .radius(8.0).hover(t.control_off).cursor(Cursor::Pointer).items_center()
        .child(
            col().grow(1.0).shrink().gap(3.0)
                .child(text(title.to_owned()).font(type_::BODY).color(t.text).wrap())
                .child(text(about.to_owned()).font(TextStyle::new(11.0, 400.0)).color(t.text_secondary).wrap()),
        )
        .child(el().size(34.0, 20.0).radius(10.0).fill(if on { blue() } else { t.indicator }).child(knob))
        .on_press(move |s: &mut State| {
            let on = set(&mut s.settings);
            *on = !*on;
        })
}

pub fn view(s: &State) -> El {
    let t = tok::theme(true);
    let set = &s.settings;
    let mut list = col().key("settings").w(GUIDE_W).grow(1.0).shrink().px(8.0).pb(12.0).gap(2.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            row().w_full().pl(8.0).items_center()
                .child(text("Stillingar").font(type_::TITLE).color(t.text).grow(1.0))
                .child(icon_button("close-settings", &icons::CLOSE, "Loka stillingum", t.text_secondary)
                    .on_press(|s: &mut State, tx: &mut Tx| {
                keep_picture(tx);
                s.settings_open = false;
            })),
        )
        .child(switch("remember", "Muna síðustu stillingu", "Byrja á sömu stöð, með sama hljóðstyrk og texta.", set.remember, |s| &mut s.remember))
        .child(switch("resume", "Halda áfram með þætti", "Byrja þar sem þú hættir síðast.", set.resume, |s| &mut s.resume))
        .child(switch("play-next", "Spila næsta þátt", "Næsti þáttur byrjar sjálfur þegar þætti lýkur.", set.play_next, |s| &mut s.play_next))
        .child(switch("follow-reminders", "Skipta við áminningu", "Fara sjálfkrafa á stöðina þegar áminning kemur og Imbakassinn er opinn.", set.follow_reminders, |s| &mut s.follow_reminders));
    if !set.watched.is_empty() {
        list = list.child(
            row().key("forget").role("button").label("Gleyma hvar ég hætti").focusable(true).px(8.0).py(8.0).radius(8.0)
                .hover(t.control_off).cursor(Cursor::Pointer)
                .child(text("Gleyma hvar ég hætti").font(type_::BODY).color(blue()))
                .on_press(|s: &mut State, _: &mut Tx| s.settings.watched.clear()),
        );
    }
    list = list.child(row().px(8.0).pt(14.0).pb(6.0).child(text("Flýtilyklar").font(type_::TITLE).color(t.text)));
    for (key, what) in KEYS {
        list = list.child(
            row().w_full().px(8.0).py(3.0).gap(10.0).items_center()
                .child(text(key).font(type_::LABEL).color(t.text).w(if cfg!(windows) { 42.0 } else { 34.0 }))
                .child(text(what).font(TextStyle::new(11.0, 400.0)).color(t.text_secondary).grow(1.0).shrink().wrap()),
        );
    }
    list
}
