//! What RustyPad remembers between runs (`%APPDATA%\rustypad\state.toml`): the window's place, the open tabs and the find
//! window's choices. Read once at start; a missing or damaged file means the defaults and never stops the program.

use std::path::PathBuf;

use inal_panes::SerializedLayout;
use serde::{Deserialize, Serialize};

use crate::document::{Format, Stamp};
use crate::find::Options;

pub const MIN_WIDTH: f32 = 420.;
pub const MIN_HEIGHT: f32 = 280.;
pub const DEFAULT_WIDTH: f32 = 1000.;
pub const DEFAULT_HEIGHT: f32 = 700.;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    #[serde(flatten)]
    pub rect: Rect,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTab {
    pub path: Option<PathBuf>,
    /// The number in "Tanpa judul 2".
    pub number: usize,
    /// The text that was not saved, by its name in `unsaved/`.
    pub unsaved: Option<String>,
    pub caret: usize,
    pub format: Option<Format>,
    /// The file as it was when it was read: a change by another program since is noticed after a restart too.
    pub stamp: Option<Stamp>,
    /// The language that was picked by hand.
    pub language: Option<String>,
    /// The marked lines, from 0.
    pub bookmarks: Vec<usize>,
    /// Added to the text's size on its side of a split window.
    pub zoom: f32,
    pub pinned: bool,
    /// The name the user gave the tab.
    pub name: Option<String>,
    /// Its colour, as a place in `tab::COLORS`.
    pub color: Option<usize>,
    pub locked: bool,
    /// Its name at the sync service.
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The tab in front, as its place in `tabs`.
    pub active: usize,
    /// The files opened last, newest first.
    pub recent: Vec<PathBuf>,
    /// The folder in the panel at the left, and whether that is open.
    pub folder: Option<PathBuf>,
    pub folder_open: bool,
    /// The files kept at the top of that panel, and whether its files are sorted by when they changed.
    pub pinned: Vec<PathBuf>,
    pub folder_by_time: bool,
    pub window: Option<SavedWindow>,
    pub find: Options,
    pub tabs: Vec<SavedTab>,
    /// How the window is split, when it is. Its items are places in `tabs`; `2+` is the second view
    /// of tab 2.
    pub layout: Option<SerializedLayout>,
}

impl State {
    pub fn parse(text: &str) -> State {
        toml::from_str(text).unwrap_or_default()
    }

    /// The same but for where the carets are: not worth a write of its own.
    pub fn same_work(&self, other: &State) -> bool {
        let still = |s: &State| State { tabs: s.tabs.iter().map(|t| SavedTab { caret: 0, ..t.clone() }).collect(), ..s.clone() };
        still(self) == still(other)
    }
}

/// The saved rectangle, kept only when its title bar still lands on a screen (a monitor unplugged since the last run
/// must not leave the window out of reach).
pub fn fit(saved: &SavedWindow, screens: &[Rect]) -> Option<Rect> {
    const GRAB: f32 = 120.;
    let r = saved.rect;
    if ![r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) || r.w > 16_384. || r.h > 16_384. {
        return None;
    }
    let r = Rect { w: r.w.max(MIN_WIDTH), h: r.h.max(MIN_HEIGHT), ..r };
    let grabbable = screens.iter().any(|s| {
        let w = (r.x + r.w).min(s.x + s.w) - r.x.max(s.x);
        let h = (r.y + 40.).min(s.y + s.h) - r.y.max(s.y);
        w >= GRAB && h >= 20.
    });
    grabbable.then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_file_is_defaults() {
        assert_eq!(State::parse("window = 3 = 4"), State::default());
    }

    #[test]
    fn round_trip() {
        let s = State {
            recent: vec![r"D:\a\b.txt".into()],
            folder: Some(r"D:\a".into()),
            folder_open: true,
            pinned: vec![r"D:\a\c.txt".into()],
            folder_by_time: true,
            tabs: vec![
                SavedTab {
                    path: Some(r"D:\a b\catatan.txt".into()),
                    unsaved: Some("5f".into()),
                    caret: 3,
                    format: Some(Format::default()),
                    stamp: Stamp::of(&std::env::current_exe().unwrap()),
                    ..Default::default()
                },
                SavedTab { number: 2, ..Default::default() },
            ],
            active: 1,
            find: Options { filter: "*.txt".into(), ..Default::default() },
            window: Some(SavedWindow { rect: Rect { x: 10., y: 20., w: 800., h: 600. }, maximized: true }),
            layout: None,
        };
        assert_eq!(State::parse(&toml::to_string_pretty(&s).unwrap()), s);
    }

    #[test]
    fn off_screen_window_is_dropped() {
        let screen = [Rect { x: 0., y: 0., w: 1920., h: 1080. }];
        let on = SavedWindow { rect: Rect { x: 100., y: 100., w: 800., h: 600. }, maximized: false };
        let off = SavedWindow { rect: Rect { x: 5000., ..on.rect }, maximized: false };
        assert!(fit(&on, &screen).is_some());
        assert!(fit(&off, &screen).is_none());
    }
}
