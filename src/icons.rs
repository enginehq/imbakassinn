use rune::Icon;

pub static PLAY: Icon = Icon {
    name: "play",
    view: 24.0,
    body: r#"<path d="M7 4.5v15a1 1 0 0 0 1.5.86l12-7.5a1 1 0 0 0 0-1.72l-12-7.5A1 1 0 0 0 7 4.5z" fill="currentColor"/>"#,
};
pub static PAUSE: Icon = Icon {
    name: "pause",
    view: 24.0,
    body: r#"<rect x="6" y="4" width="4" height="16" rx="1" fill="currentColor"/><rect x="14" y="4" width="4" height="16" rx="1" fill="currentColor"/>"#,
};
/// The "15" is drawn over the middle as text.
pub static BACK: Icon = Icon {
    name: "back",
    view: 24.0,
    body: r#"<path d="M12 4a9 9 0 1 1-8.5 6M12 1L8.5 4L12 7" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static FORWARD: Icon = Icon {
    name: "forward",
    view: 24.0,
    body: r#"<path d="M12 4a9 9 0 1 0 8.5 6M12 1L15.500 4L12 7" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static SUBTITLES: Icon = Icon {
    name: "subtitles",
    view: 24.0,
    body: r#"<rect x="2.500" y="5" width="19" height="14" rx="2" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M6 15h5M14 15h4M6 11.500h2M11 11.500h7" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>"#,
};
pub static SOUND: Icon = Icon {
    name: "sound",
    view: 24.0,
    body: r#"<path d="M4 9.500v5h3.500L12 18.500v-13L7.500 9.500z" fill="currentColor" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/><path d="M15.500 9a4.200 4.200 0 0 1 0 6M18 6.500a7.800 7.800 0 0 1 0 11" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>"#,
};
pub static MUTED: Icon = Icon {
    name: "muted",
    view: 24.0,
    body: r#"<path d="M4 9.500v5h3.500L12 18.500v-13L7.500 9.500z" fill="currentColor" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/><path d="M16 9.500l5 5M21 9.500l-5 5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>"#,
};
pub static PREVIOUS: Icon = Icon {
    name: "previous",
    view: 24.0,
    body: r#"<path d="M14.500 6l-6 6l6 6" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static NEXT: Icon = Icon {
    name: "next",
    view: 24.0,
    body: r#"<path d="M9.500 6l6 6l-6 6" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static ACCOUNT: Icon = Icon {
    name: "account",
    view: 24.0,
    body: r#"<circle cx="12" cy="8.500" r="3.800" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M4.500 20a7.500 6.500 0 0 1 15 0" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>"#,
};
