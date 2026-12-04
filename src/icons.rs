//! Small monochrome icons the theme catalog doesn't carry.

use rune::Icon;

pub static PIN: Icon = Icon {
    name: "rune-notes-pin",
    view: 16.0,
    body: r#"<path d="M6.2 2.2H9.8L9.2 7.1L12.1 9.1V10.4H8.5V14L8 15L7.5 14V10.4H3.9V9.1L6.8 7.1L6.2 2.2Z" stroke="currentColor" stroke-linejoin="round" fill="none"/>"#,
};

pub static SUN: Icon = Icon {
    name: "rune-notes-sun",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="3" stroke="currentColor" fill="none"/><path d="M8 1V2.5M8 13.5V15M1 8H2.5M13.5 8H15M3.2 3.2L4.3 4.3M11.7 11.7L12.8 12.8M12.8 3.2L11.7 4.3M4.3 11.7L3.2 12.8" stroke="currentColor" stroke-linecap="round"/>"#,
};

pub static MOON: Icon = Icon {
    name: "rune-notes-moon",
    view: 16.0,
    body: r#"<path d="M11.9 9.6A5.1 5.1 0 0 1 6.4 4.1C6.4 3 6.7 2 7.2 1.1A7 7 0 1 0 14.9 8.8C14 9.4 13 9.6 11.9 9.6Z" stroke="currentColor" stroke-linejoin="round" fill="none"/>"#,
};

pub static CANVAS: Icon = Icon {
    name: "rune-notes-canvas",
    view: 16.0,
    body: r#"<rect x="2.5" y="2.5" width="4.5" height="4.5" rx="1" stroke="currentColor" fill="none"/><rect x="9" y="2.5" width="4.5" height="4.5" rx="1" stroke="currentColor" fill="none"/><rect x="2.5" y="9" width="4.5" height="4.5" rx="1" stroke="currentColor" fill="none"/><rect x="9" y="9" width="4.5" height="4.5" rx="1" stroke="currentColor" fill="none"/>"#,
};
