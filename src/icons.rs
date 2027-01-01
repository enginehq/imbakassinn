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
pub static NEXT_EPISODE: Icon = Icon {
    name: "next-episode",
    view: 24.0,
    body: r#"<path d="M5 5.500v13a1 1 0 0 0 1.500.86l10-6.500a1 1 0 0 0 0-1.720l-10-6.500A1 1 0 0 0 5 5.500z" fill="currentColor"/><path d="M19 5v14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
};
pub static FULL_SCREEN: Icon = Icon {
    name: "full-screen",
    view: 24.0,
    body: r#"<path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static LEAVE_FULL_SCREEN: Icon = Icon {
    name: "leave-full-screen",
    view: 24.0,
    body: r#"<path d="M9 4v5H4M20 9h-5V4M15 20v-5h5M4 15h5v5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static MINI: Icon = Icon {
    name: "mini",
    view: 24.0,
    body: r#"<path d="M10 18H5a1.500 1.500 0 0 1-1.500-1.500v-10A1.500 1.500 0 0 1 5 5h14a1.500 1.500 0 0 1 1.500 1.500V10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><rect x="12.500" y="12.500" width="9" height="7" rx="1.200" fill="currentColor"/>"#,
};
pub static LEAVE_MINI: Icon = Icon {
    name: "leave-mini",
    view: 24.0,
    body: r#"<rect x="3.500" y="5" width="17" height="14" rx="1.500" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M8 14.500l7-5.500M10.500 9H15v4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static BROWSE: Icon = Icon {
    name: "browse",
    view: 24.0,
    body: r#"<path d="M4 5h7v6H4zM14 5h6v6h-6zM4 14h7v5H4zM14 14h6v5h-6z" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/>"#,
};
pub static SETTINGS: Icon = Icon {
    name: "settings",
    view: 24.0,
    body: r#"<path d="M4 7h9M17.500 7H20M4 17h2.500M11 17h9" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><circle cx="15.200" cy="7" r="2.300" fill="none" stroke="currentColor" stroke-width="1.6"/><circle cx="8.800" cy="17" r="2.300" fill="none" stroke="currentColor" stroke-width="1.6"/>"#,
};
pub static BELL: Icon = Icon {
    name: "bell",
    view: 24.0,
    body: r#"<path d="M6 16.500V11a6 6 0 0 1 12 0v5.500l1.500 1.500h-15z" fill="currentColor" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/><path d="M10.500 20.500h3" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>"#,
};
pub static CLOSE: Icon = Icon {
    name: "close",
    view: 24.0,
    body: r#"<path d="M6.500 6.500l11 11M17.500 6.500l-11 11" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>"#,
};
/// A window the picture grows to fill, and one with its schedule back at the side.
pub static FILL: Icon = Icon {
    name: "fill",
    view: 24.0,
    body: r#"<rect x="3" y="5" width="18" height="14" rx="2" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M9.300 9.500L6.800 12l2.500 2.500M14.700 9.500l2.500 2.500-2.500 2.500M7 12h10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static LEAVE_FILL: Icon = Icon {
    name: "leave-fill",
    view: 24.0,
    body: r#"<rect x="3" y="5" width="18" height="14" rx="2" fill="none" stroke="currentColor" stroke-width="1.6"/><path d="M15 5v14M17.300 9h1.400M17.300 12h1.400" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>"#,
};
pub static NO_CONNECTION: Icon = Icon {
    name: "no-connection",
    view: 24.0,
    body: r#"<path d="M9.200 6.100A6 6 0 0 1 17.900 10.200A4 4 0 0 1 20.300 16.600M17 18H7.200A4.700 4.700 0 0 1 6.400 8.700M3.500 3.500l17 17" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static CALENDAR: Icon = Icon {
    name: "calendar",
    view: 24.0,
    body: r#"<rect x="3.500" y="5" width="17" height="15.500" rx="2.500" fill="none" stroke="currentColor" stroke-width="1.4"/><path d="M3.500 10h17M8 2.800v4M16 2.800v4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};
