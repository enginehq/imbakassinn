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
