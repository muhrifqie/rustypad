//! One open file: the editor, what the file looked like on disk, and what is searched for in it.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::component::input::{
    self, Copy, Cut, Editor, EditorState, GutterStyle, InputEvent, OverviewRulerDecoration, OverviewRulerDecorationCollection, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, Rope, RopeExt as _,
    Backspace, Delete, InputEditsEvent, LineDecoration, LineDecorationProvider, MoveEnd, MoveHome, MoveLeft, MoveRight, MoveToNextWord, MoveToPreviousWord, Paste, Redo, TabSize, Undo, TextDecoration, TextDecorationCollection,
};
use gpui_kit::*;
use inal_panes::{PaneItem, TabBadge};
use inal_ui::icons::IconName;
use inal_ui::{Settings, Theme};

use crate::notice;
use crate::sound::Tone;
use crate::block::{self, Erase};
use crate::caret::Caret;
use crate::document::{self, Encoding, Format, Loaded, Stamp};
use crate::history;
use crate::find::{self, Query, Replacement, Step};
use crate::keys;
use crate::language;
use crate::lines::LineFilter;
use crate::notes::{self, Counts, Kind, Note, Status};
use crate::minimap::minimap;
use crate::pairs;
use crate::state::SavedTab;
use crate::table::{Table, TableEvent};
use crate::text_tools::{self, Edit, Tool};

/// What a tab can be coloured in: the names, and the colours on dark and on light.
pub const COLORS: [(&str, u32, u32); 8] = [
    ("Merah", 0xf2777a, 0xd1242f),
    ("Oranye", 0xf5a35c, 0xbc4c00),
    ("Kuning", 0xe8c547, 0x9a6700),
    ("Hijau", 0x7ec98f, 0x1a7f37),
    ("Toska", 0x5cc8c0, 0x0f7b74),
    ("Biru", 0x6cb0f5, 0x0969da),
    ("Ungu", 0xb794f6, 0x8250df),
    ("Merah muda", 0xf291c0, 0xbf3989),
];

pub fn tab_color(i: usize, dark: bool) -> Option<Hsla> {
    COLORS.get(i).map(|(_, on_dark, on_light)| rgb(if dark { *on_dark } else { *on_light }).into())
}

/// Secrets are covered in every text, for when others look at the screen.
#[derive(Default)]
pub struct Veil(pub bool);

impl Global for Veil {}

pub fn veiled(cx: &App) -> bool {
    cx.try_global::<Veil>().is_some_and(|v| v.0)
}

/// More matches than this are counted but not coloured.
const MARKS_MAX: usize = 20_000;
const CARETS_MAX: usize = 5_000;
/// A text above this size is searched again only once typing pauses.
const BIG: usize = 1_000_000;

pub struct EditorTab {
    pub state: Entity<EditorState>,
    pub caret: Entity<Caret>,
    /// The same file on the other side of the window, and whether this one is the copy. The first keeps the history and
    /// is the one that is remembered.
    twin: Option<(WeakEntity<EditorTab>, bool)>,
    /// The copy waits for what an undo in the other changes, to go there.
    follow: bool,
    /// The carets, while the other side types.
    held: Option<Vec<(Range<usize>, bool)>>,
    /// In front on its side.
    pub shown: bool,
    /// Added to the text's size.
    zoom: f32,
    path: Option<PathBuf>,
    /// The number in "Tanpa judul 2", for a tab that has no file yet.
    number: usize,
    /// The language picked by hand; else the file's name says it.
    picked: Option<&'static str>,
    format: Format,
    /// The format the file on disk has.
    saved_format: Format,
    stamp: Option<Stamp>,
    /// The text as it is on disk. A rope shares its pieces, so this is not a second copy.
    saved: Rope,
    dirty: bool,
    /// Counts the changes of the text.
    edits: u64,
    /// Writes to disk that have not come back.
    saving: usize,
    /// The unsaved text's name in the data folder, and the change it was last written at.
    backup: Option<String>,
    backed_up: Option<u64>,
    search: TabSearch,
    /// The comments in text that has no highlighter.
    notes: TextDecorationCollection,
    veil: TextDecorationCollection,
    notes_task: Option<Task<()>>,
    counts: Counts,
    /// The selected words elsewhere, and the caret's brackets. `pointed`: what they were found for.
    same: RangeDecorationCollection,
    brackets: RangeDecorationCollection,
    pointed: Option<(u64, Range<usize>, bool)>,
    bookmarks: Bookmarks,
    /// Kept at the left end of the tab bar.
    pub pinned: bool,
    /// Its place in `COLORS`.
    pub color: Option<usize>,
    /// Nothing may change the text.
    locked: bool,
    /// Its name at the sync service, once it was there.
    pub note_id: Option<String>,
    /// The button is down on the small picture of the text.
    map_held: Rc<std::cell::Cell<bool>>,
    /// Shown in place of the file's name.
    name: Option<SharedString>,
    table: Option<(Entity<Table>, Subscription)>,
    _subs: Vec<Subscription>,
}

/// What is searched for in this tab and where it is.
struct TabSearch {
    query: Option<Query>,
    hits: Vec<Range<usize>>,
    /// The change `hits` were found at.
    at: Option<u64>,
    marks: RangeDecorationCollection,
    /// The match that is selected, and its stronger colour: the editor paints no selection while the find window has the keyboard.
    here: Option<Range<usize>>,
    here_mark: RangeDecorationCollection,
    /// The same on the scrollbar.
    ruler: OverviewRulerDecorationCollection,
    /// The matches are coloured: the find window is open.
    shown: bool,
    /// Where to go once the search in hand is done.
    then: Option<Step>,
    task: Option<Task<()>>,
}

/// A finished save that the user should hear about.
#[derive(Debug, PartialEq, Eq)]
pub enum SaveNote {
    Plain,
    /// The text had characters the old encoding lacks; the file is UTF-8 now.
    BecameUtf8 { was: Encoding },
}

impl EditorTab {
    pub fn untitled(number: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(None, number, String::new(), Format::default(), None, Bookmarks::default(), window, cx)
    }

    pub fn from_loaded(loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Loaded { path, decoded, stamp } = loaded;
        Self::build(Some(path), 0, decoded.text, decoded.format, stamp, Bookmarks::default(), window, cx)
    }

    /// A tab of the last run whose text was not saved. `on_disk` is its file as it is now.
    pub fn from_unsaved(saved: &SavedTab, text: String, on_disk: Option<Loaded>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let now = on_disk.map(|l| (l.decoded, l.stamp));
        let format = saved.format.or(now.as_ref().map(|(d, _)| d.format)).unwrap_or_default();
        let mut this = Self::build(saved.path.clone(), saved.number, text, format, saved.stamp, Bookmarks::default(), window, cx);
        this.saved = Rope::from("");
        if let Some((decoded, stamp)) = now {
            this.saved_format = decoded.format;
            this.saved = Rope::from(decoded.text.as_str());
            this.refresh_dirty(cx);
            if !this.dirty {
                this.stamp = stamp;
            }
        } else {
            this.refresh_dirty(cx);
        }
        this.backup = saved.unsaved.clone();
        this.backed_up = Some(0);
        this.restore(saved, cx);
        this
    }

    /// The tab and, when it was not saved, its text: enough to open it again after it is closed.
    pub fn keepsake(&mut self, cx: &App) -> (SavedTab, Option<String>) {
        let text = self.dirty.then(|| self.state.read(cx).text().to_string());
        // (the written copy of the text goes with the tab)
        // (opened again it is a new note: the closed one is deleted on the other computers)
        (SavedTab { unsaved: None, note: None, ..self.remember(&mut Vec::new(), cx) }, text)
    }

    /// What the last run left of the tab, apart from its text.
    pub fn restore(&mut self, saved: &SavedTab, cx: &mut Context<Self>) {
        self.place_caret(saved.caret, cx);
        self.pinned = saved.pinned;
        self.name = saved.name.clone().map(Into::into);
        self.color = saved.color;
        self.note_id = saved.note.clone();
        self.set_locked(saved.locked, cx);
        if let Some((language, _)) = language::ALL.iter().find(|(l, _)| saved.language.as_deref() == Some(*l)) {
            self.set_language(language, cx);
        }
        let lines = self.state.read(cx).text().lines_len();
        *self.bookmarks.0.borrow_mut() = saved.bookmarks.iter().copied().filter(|row| *row < lines).collect();
    }

    pub fn language(&self) -> &'static str {
        self.picked.unwrap_or_else(|| language::of(self.path.as_deref()))
    }

    pub fn set_language(&mut self, language: &'static str, cx: &mut Context<Self>) {
        self.picked = (language != language::of(self.path.as_deref())).then_some(language);
        self.state.update(cx, |s, cx| s.set_highlighter(language, cx));
        self.mark_notes(cx);
        self.share(cx);
        cx.notify();
    }

    fn build(
        path: Option<PathBuf>,
        number: usize,
        text: String,
        format: Format,
        stamp: Option<Stamp>,
        bookmarks: Bookmarks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wrap, numbers, spaces, close) = {
            let s = Settings::get(cx);
            (s.word_wrap, s.line_numbers, s.show_spaces, s.auto_close)
        };
        let lang = language::of(path.as_deref());
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                // the built-in panel is English only and knows no regular expressions: see `FindPanel`
                .searchable(false)
                .language(lang)
                .folding(true)
                .auto_close(close)
                .tab_size(TabSize { tab_size: 4, hard_tabs: false })
                .soft_wrap(wrap)
                .line_number(numbers)
                .show_whitespaces(spaces)
                .default_value(text)
        });
        let caret = cx.new(|cx| Caret::new(state.clone(), window, cx));
        let marks = state.update(cx, |s, cx| s.create_range_decorations_collection(Vec::new(), cx));
        let notes = state.update(cx, |s, cx| s.create_decorations_collection(Vec::new(), cx));
        let veil = state.update(cx, |s, cx| s.create_decorations_collection(Vec::new(), cx));
        let same = state.update(cx, |s, cx| s.create_range_decorations_collection(Vec::new(), cx));
        let brackets = state.update(cx, |s, cx| s.create_range_decorations_collection(Vec::new(), cx));
        state.update(cx, |s, cx| s.create_line_decorations_collection(Rc::new(bookmarks.clone()), cx));
        let here_mark = state.update(cx, |s, cx| s.create_range_decorations_collection(Vec::new(), cx));
        let ruler = state.update(cx, |s, cx| s.create_overview_ruler_decorations_collection(Vec::new(), cx));
        let subs = vec![
            cx.subscribe_in(&state, window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::Change) {
                    this.changed(window, cx);
                }
            }),
            // the caret moved: the status bar shows where it is
            cx.observe(&state, |this, _, cx| {
                this.mark_here(cx);
                this.point(cx);
                cx.notify();
            }),
            cx.subscribe(&state, |this, _, e: &InputEditsEvent, cx| this.move_bookmarks(e, cx)),
            cx.observe_global_in::<Settings>(window, |this, window, cx| {
                let (wrap, numbers, spaces) = {
                    let s = Settings::get(cx);
                    (s.word_wrap, s.line_numbers, s.show_spaces)
                };
                this.state.update(cx, |s, cx| {
                    s.set_soft_wrap(wrap, window, cx);
                    s.set_line_number(numbers, window, cx);
                    s.set_show_whitespaces(spaces, window, cx);
                });
                this.point(cx);
            }),
            cx.observe_global::<Theme>(|this, cx| {
                this.mark_notes(cx);
                cx.notify();
            }),
            cx.observe_global::<Veil>(|this, cx| {
                // (a table shows every cell)
                if veiled(cx) {
                    this.table = None;
                }
                this.draw_veil(cx);
                this.mark_notes(cx);
                cx.notify();
            }),
        ];
        let saved = state.read(cx).text().clone();
        let mut this = Self {
            state,
            caret,
            twin: None,
            follow: false,
            held: None,
            shown: true,
            zoom: 0.,
            path,
            number,
            picked: None,
            format,
            saved_format: format,
            stamp,
            saved,
            dirty: false,
            edits: 0,
            saving: 0,
            backup: None,
            backed_up: None,
            search: TabSearch { query: None, hits: Vec::new(), at: None, marks, here: None, here_mark, ruler, shown: false, then: None, task: None },
            notes,
            veil,
            notes_task: None,
            counts: Counts::default(),
            same,
            brackets,
            pointed: None,
            bookmarks,
            pinned: false,
            color: None,
            locked: false,
            note_id: None,
            map_held: Rc::default(),
            name: None,
            table: None,
            _subs: subs,
        };
        this.mark_notes(cx);
        this
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn title(&self) -> SharedString {
        self.name.clone().unwrap_or_else(|| self.own_title())
    }

    /// Gives the tab a name of its own; its file's name, or an empty one, takes that back.
    pub fn rename(&mut self, name: String, cx: &mut Context<Self>) {
        self.name = Some(name.into()).filter(|n: &SharedString| !n.is_empty() && *n != self.own_title());
        cx.notify();
    }

    /// The same file under another name: nothing of the text changes.
    pub fn moved(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let old = self.language();
        self.path = Some(path);
        let new = self.language();
        if new != old {
            self.state.update(cx, |s, cx| s.set_highlighter(new, cx));
            self.mark_notes(cx);
        }
        self.name = self.name.take().filter(|n| *n != self.own_title());
        cx.notify();
    }

    pub fn is_saving(&self) -> bool {
        self.saving > 0
    }

    pub fn own_title(&self) -> SharedString {
        match &self.path {
            Some(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string()).into(),
            None => format!("Tanpa judul {}", self.number).into(),
        }
    }

    pub fn format(&self) -> Format {
        self.format
    }

    /// How the file is written from the next save on. A file on disk counts as changed by it.
    pub fn set_format(&mut self, format: Format, cx: &mut Context<Self>) {
        self.format = format;
        self.refresh_dirty(cx);
        self.share(cx);
        cx.notify();
    }

    pub fn stamp(&self) -> Option<Stamp> {
        self.stamp
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// A new tab nobody has used: opening a file takes its place.
    pub fn is_untouched(&self, cx: &App) -> bool {
        self.path.is_none() && self.state.read(cx).text().len() == 0 && self.twin(cx).is_none() && !self.pinned && self.name.is_none() && self.color.is_none()
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.look_again(cx);
        if let Some(twin) = self.twin(cx) {
            let text = self.state.read(cx).text().clone();
            if *twin.read(cx).state.read(cx).text() == text {
                return;
            }
            self.held = None;
            twin.update(cx, |t, cx| t.take_text(&text, window, cx));
        }
    }

    fn look_again(&mut self, cx: &mut Context<Self>) {
        self.edits += 1;
        self.mark_notes(cx);
        self.point(cx);
        self.load_table(cx);
        self.refresh_dirty(cx);
        if self.search.shown && self.search.query.is_some() {
            self.run_search(None, cx);
        }
        // (the text must be backed up again, also when it was unsaved before)
        cx.notify();
    }

    fn refresh_dirty(&mut self, cx: &mut Context<Self>) {
        let text = self.state.read(cx).text();
        let dirty = (self.path.is_some() && self.format != self.saved_format) || text.len() != self.saved.len() || *text != self.saved;
        if dirty != self.dirty {
            self.dirty = dirty;
            cx.notify();
        }
    }

    // ---- the same file on the other side ---------------------------------------------------------------------------

    /// A second view of `first`: what is changed in one is changed in the other.
    pub fn copy_of(first: &Entity<Self>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let t = first.read(cx);
        let (path, number, format, stamp, bookmarks) = (t.path.clone(), t.number, t.format, t.stamp, t.bookmarks.clone());
        let (text, selection, scroll) = {
            let s = t.state.read(cx);
            (s.text().to_string(), s.selected_range(), s.scroll_y_f64())
        };
        let mut this = Self::build(path, number, text, format, stamp, bookmarks, window, cx);
        this.twin = Some((first.downgrade(), true));
        let me = cx.weak_entity();
        first.update(cx, |t, cx| {
            t.twin = Some((me, false));
            cx.notify();
        });
        let (saved, saved_format, picked) = {
            let t = first.read(cx);
            (t.saved.clone(), t.saved_format, t.picked)
        };
        (this.saved, this.saved_format) = (saved, saved_format);
        if let Some(language) = picked {
            this.set_language(language, cx);
        }
        this.refresh_dirty(cx);
        this.state.update(cx, |s, cx| {
            s.set_selected_range(selection, cx);
            s.set_scroll_y_f64(scroll, cx);
        });
        this
    }

    pub fn twin(&self, _: &App) -> Option<Entity<Self>> {
        self.twin.as_ref()?.0.upgrade()
    }

    /// The other view was closed (it may still fade out).
    pub fn leave_twin(&mut self, cx: &mut Context<Self>) {
        self.twin = None;
        cx.notify();
    }

    pub fn is_copy(&self) -> bool {
        self.twin.as_ref().is_some_and(|(t, copy)| *copy && t.upgrade().is_some())
    }

    /// The copy is about to close and this one takes its place: it stands where the copy stood.
    pub fn stand_in(&mut self, copy: &Entity<Self>, cx: &mut Context<Self>) {
        self.twin = None;
        let (selection, scroll) = {
            let s = copy.read(cx).state.read(cx);
            (s.selected_range(), s.scroll_y_f64())
        };
        self.state.update(cx, |s, cx| {
            s.set_selected_range(selection, cx);
            s.set_scroll_y_f64(scroll, cx);
        });
    }

    /// Makes the text the same as the other side's, as one small change: the carets and the scrolling stay.
    fn take_text(&mut self, new: &Rope, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.read(cx).text() == new {
            return;
        }
        let (old, new) = (self.state.read(cx).text().to_string(), new.to_string());
        let (range, with) = difference(&old, &new);
        let end = range.start + with.len();
        let moved = |at: usize| if at <= range.start { at } else if at >= range.end { at - range.end + end } else { end.min(at) };
        let follow = std::mem::take(&mut self.follow);
        let mut held = self.held.take();
        // letter by letter typing stays one step to undo; brackets would be closed by the editor once more
        let typed = range.is_empty() && with.chars().count() == 1 && with.chars().all(|c| c.is_alphanumeric() || c == ' ');
        self.state.update(cx, |s, cx| {
            let scroll = s.scroll_y_f64();
            let selections: Vec<_> = held.take().unwrap_or_else(|| s.selections()).into_iter().map(|(r, reversed)| (moved(r.start)..moved(r.end), reversed)).collect();
            if typed {
                // setting the selection would end the step: where the caret was is kept aside
                let at = old[..range.start].encode_utf16().count();
                EntityInputHandler::replace_text_in_range(s, Some(at..at), with, window, cx);
                s.set_scroll_y_f64(scroll, cx);
                held = Some(selections);
                return;
            }
            s.set_selected_range(range.clone(), cx);
            s.replace(with.to_string(), window, cx);
            if follow {
                let at = s.text().offset_to_position(end);
                s.set_cursor_position(at, window, cx);
            } else {
                s.set_selections(selections, cx);
                s.set_scroll_y_f64(scroll, cx);
            }
        });
        self.held = held;
        self.look_again(cx);
    }

    /// The keyboard comes here by a key, not by a click that says where: the caret is where it was left.
    pub fn back_to_caret(&mut self, cx: &mut Context<Self>) {
        if let Some(held) = self.held.take() {
            self.state.update(cx, |s, cx| s.set_selections(held, cx));
        }
    }

    /// What is not text is the same on both sides too.
    fn share(&mut self, cx: &mut Context<Self>) {
        let Some(twin) = self.twin(cx) else { return };
        let (path, picked, format, saved_format, stamp, saved) = (self.path.clone(), self.picked, self.format, self.saved_format, self.stamp, self.saved.clone());
        let locked = self.locked;
        twin.update(cx, |t, cx| {
            let was = t.language();
            (t.path, t.picked, t.format, t.saved_format, t.stamp, t.saved) = (path, picked, format, saved_format, stamp, saved);
            let now = t.language();
            if now != was {
                t.state.update(cx, |s, cx| s.set_highlighter(now, cx));
                t.mark_notes(cx);
            }
            if t.locked != locked {
                t.locked = locked;
                t.state.update(cx, |s, cx| s.set_readonly(locked, cx));
            }
            t.refresh_dirty(cx);
            cx.notify();
        });
    }

    // ---- locked, and followed on disk ------------------------------------------------------------------------------

    pub fn is_locked(&self) -> bool {
        self.locked
    }

    pub fn set_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        if self.locked != locked {
            self.locked = locked;
            self.state.update(cx, |s, cx| s.set_readonly(locked, cx));
            self.share(cx);
            cx.notify();
        }
    }

    /// Says so when the text is locked.
    fn refuses(&self, cx: &mut App) -> bool {
        if self.locked {
            notice::say("Tab ini dikunci. Ctrl+Alt+L membukanya", Tone::Error, cx);
        }
        self.locked
    }

    /// The file as another program left it, in the place of the text. A caret at the end stays at the end, as in a log.
    pub fn reload(&mut self, loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        if self.dirty {
            return;
        }
        let new = Rope::from(loaded.decoded.text.as_str());
        (self.saved, self.stamp) = (new.clone(), loaded.stamp);
        (self.format, self.saved_format) = (loaded.decoded.format, loaded.decoded.format);
        let at_end = { let s = self.state.read(cx); s.cursor() == s.text().len() && s.text().len() > 0 };
        self.take_text(&new, window, cx);
        if at_end {
            let end = self.state.read(cx).text().offset_to_position(new.len());
            self.state.update(cx, |s, cx| s.set_cursor_position(end, window, cx));
        }
        self.share(cx);
        if let Some(twin) = self.twin(cx) {
            twin.update(cx, |t, cx| t.take_text(&new, window, cx));
        }
        cx.notify();
    }

    /// Puts `text` at the caret, over what is selected.
    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.state.read(cx).selected_range();
        let end = range.start + text.len();
        self.apply(Edit { range, text: text.to_string(), select: end..end }, window, cx);
    }

    /// The selected text, or all of it.
    pub fn chosen(&self, cx: &App) -> String {
        let s = self.state.read(cx);
        match s.selected_range() {
            r if r.is_empty() => s.text().to_string(),
            r => s.text().slice(r).to_string(),
        }
    }

    fn draw_veil(&mut self, cx: &mut Context<Self>) {
        let marks = if veiled(cx) {
            let p = *Theme::get(cx).palette();
            // (one solid colour: seen through, the letters would still be there)
            let ink = Hsla { a: 1., ..if p.dark { hsla(0., 0., 0.36, 1.) } else { hsla(0., 0., 0.72, 1.) } };
            let text = self.state.read(cx).text().to_string();
            let cover = HighlightStyle { color: Some(ink), background_color: Some(ink), ..Default::default() };
            crate::extras::secrets(&text, usize::MAX).into_iter().map(|r| TextDecoration::new(r, cover)).collect()
        } else {
            Vec::new()
        };
        self.veil.set(marks, cx);
    }

    /// The first of the two knows every step, in the order it was made: it does the undoing for both.
    fn undo_in_twin(&mut self, action: Box<dyn Action>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(twin) = self.twin(cx).filter(|t| self.is_copy() && t.read(cx).shown && !t.read(cx).is_table()) else { return };
        cx.stop_propagation();
        self.follow = true;
        let focus = twin.read(cx).state.read(cx).focus_handle(cx);
        window.defer(cx, move |window, cx| focus.dispatch_action(action.as_ref(), window, cx));
    }

    // ---- size ------------------------------------------------------------------------------------------------------

    #[cfg(test)]
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn font_size(&self, cx: &App) -> f32 {
        Theme::get(cx).fonts.mono_size + self.zoom
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        if self.zoom == zoom {
            return;
        }
        self.zoom = zoom;
        self.caret.update(cx, |c, _| c.zoom = zoom);
        if let Some((table, _)) = &self.table {
            table.update(cx, |t, cx| t.set_zoom(zoom, cx));
        }
        cx.notify();
    }

    /// Writes the text to `path` on a background thread. What is typed meanwhile stays unsaved.
    pub fn save_to(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Task<Result<SaveNote, String>> {
        let text = self.state.read(cx).text().clone();
        let format = self.format;
        let history = Settings::get(cx).keep_history;
        self.saving += 1;
        let job = cx.background_executor().spawn(async move {
            let whole = text.to_string();
            let before = history.then(|| Some((document::load(&path).ok()?.decoded.text, history::written_at(&path)?))).flatten();
            let done = document::save(&path, &whole, format);
            if history && done.is_ok()
                && let Err(e) = history::keep(&history::dir(), &path, before, &whole, history::now())
            {
                log::warn!("keeping a version of {}: {e}", path.display());
            }
            (path, text, done)
        });
        cx.spawn(async move |this, cx| {
            let (path, text, done) = job.await;
            let _ = this.update(cx, |this, _| this.saving -= 1);
            let (format, stamp) = done.map_err(|e| document::io_message(&e))?;
            let note = this.update(cx, |this, cx| {
                let was = this.format.encoding;
                let old = this.language();
                // (saved as another file: that one's name says more)
                if this.path.as_ref() != Some(&path) {
                    this.name = None;
                }
                this.path = Some(path);
                let new = this.language();
                if new != old {
                    this.state.update(cx, |s, cx| s.set_highlighter(new, cx));
                }
                this.format = format;
                this.saved_format = format;
                this.stamp = stamp;
                this.saved = text;
                this.refresh_dirty(cx);
                this.share(cx);
                cx.notify();
                if was == format.encoding { SaveNote::Plain } else { SaveNote::BecameUtf8 { was } }
            });
            Ok(note.unwrap_or(SaveNote::Plain))
        })
    }

    // ---- surviving a restart ---------------------------------------------------------------------------------------

    /// How the tab is remembered. Unsaved text that has changed since it was last written is added to `texts`.
    pub fn remember(&mut self, texts: &mut Vec<(String, Rope)>, cx: &App) -> SavedTab {
        let s = self.state.read(cx);
        if self.dirty {
            let id = self.backup.get_or_insert_with(crate::session::new_id).clone();
            if self.backed_up != Some(self.edits) {
                texts.push((id, s.text().clone()));
                self.backed_up = Some(self.edits);
            }
        } else {
            self.backup = None;
            self.backed_up = None;
        }
        SavedTab {
            path: self.path.clone(),
            number: self.number,
            unsaved: self.backup.clone(),
            caret: s.cursor(),
            format: Some(self.format),
            stamp: self.stamp,
            language: self.picked.map(Into::into),
            bookmarks: self.bookmarks.0.borrow().iter().copied().collect(),
            zoom: self.zoom,
            pinned: self.pinned,
            name: self.name.as_ref().map(ToString::to_string),
            color: self.color,
            locked: self.locked,
            note: self.note_id.clone(),
        }
    }

    // ---- the same note on other computers --------------------------------------------------------------------------

    /// All of it but the text, which the caller turns into letters away from the window.
    pub fn note(&self, cx: &App) -> (crate::sync::Note, Rope) {
        let note = crate::sync::Note {
            text: String::new(),
            number: self.number,
            name: self.name.as_ref().map(ToString::to_string),
            language: self.picked.map(Into::into),
            format: Some(self.format),
            pinned: self.pinned,
            color: self.color,
            locked: self.locked,
        };
        (note, self.state.read(cx).text().clone())
    }

    /// The note as another computer left it. An undo brings the old text back.
    pub fn adopt(&mut self, note: crate::sync::Note, window: &mut Window, cx: &mut Context<Self>) {
        self.set_locked(false, cx);
        let new = Rope::from(note.text.as_str());
        self.take_text(&new, window, cx);
        if let Some(twin) = self.twin(cx) {
            twin.update(cx, |t, cx| t.take_text(&new, window, cx));
        }
        (self.number, self.pinned, self.color) = (note.number, note.pinned, note.color);
        self.name = note.name.map(Into::into);
        self.format = note.format.unwrap_or(self.format);
        let language = language::ALL.iter().find(|(l, _)| note.language.as_deref() == Some(*l)).map_or("text", |(l, _)| *l);
        if language != self.language() {
            self.set_language(language, cx);
        }
        self.set_locked(note.locked, cx);
        self.refresh_dirty(cx);
        self.share(cx);
        cx.notify();
    }

    pub fn needs_backup(&self) -> bool {
        self.dirty && !self.is_copy() && self.backed_up != Some(self.edits)
    }

    /// Its file was deleted by someone else: this is the only copy, so it counts as unsaved.
    pub fn check_file(&mut self, cx: &mut Context<Self>) {
        if !self.dirty && self.path.as_ref().is_some_and(|p| !p.exists()) {
            self.saved = Rope::from("");
            self.stamp = None;
            self.refresh_dirty(cx);
            self.share(cx);
        }
    }

    /// The last write failed: everything is written again next time.
    pub fn forget_backup(&mut self) {
        self.backed_up = None;
    }

    pub fn place_caret(&self, at: usize, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.set_selected_range(at..at, cx));
    }

    /// Selects the text at `range` in line `line`, as far as it is still there.
    pub fn show_range(&self, line: usize, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            // (this scrolls to the line, setting the selection alone does not always)
            s.set_cursor_position(gpui_kit::component::input::Position::new(line as u32, 0), window, cx);
            let len = s.text().len();
            s.set_selected_range(range.start.min(len)..range.end.min(len), cx);
        });
    }

    pub fn go_to(&self, line: usize, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            let line = line.clamp(1, s.text().lines_len()) - 1;
            s.set_cursor_position(gpui_kit::component::input::Position::new(line as u32, column.saturating_sub(1) as u32), window, cx);
        });
    }

    // ---- text commands ---------------------------------------------------------------------------------------------

    fn apply(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuses(cx) {
            return;
        }
        self.state.update(cx, |s, cx| {
            s.set_selected_range(edit.range, cx);
            s.replace(edit.text, window, cx);
            s.set_selected_range(edit.select, cx);
        });
        self.changed(window, cx);
    }

    /// `text` in the place of `range`, as one step to undo.
    pub fn swap(&mut self, range: Range<usize>, text: String, select: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.apply(Edit { range, text, select }, window, cx);
    }

    /// An edit the user did not make: the caret stays at its text.
    #[cfg(windows)]
    pub fn edit_from_outside(&mut self, range: Range<usize>, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let moved = |at: usize| match at {
            at if at <= range.start => at,
            at if at >= range.end => at - range.len() + text.len(),
            _ => range.start + text.len(),
        };
        let old = self.state.read(cx).selected_range();
        let select = moved(old.start)..moved(old.end);
        self.apply(Edit { range, text, select }, window, cx);
    }

    /// The first text of a new tab.
    pub fn fill(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.apply(Edit { range: 0..0, text, select: 0..0 }, window, cx);
    }

    /// Another text in the place of this one; an undo brings it back.
    pub fn replace_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let all = 0..self.state.read(cx).text().len();
        self.apply(Edit { range: all, text, select: 0..0 }, window, cx);
    }

    pub fn run_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let (text, selection) = self.text_and_selection(cx);
        if let Some(edit) = text_tools::run(tool, &text, selection)? {
            self.apply(edit, window, cx);
        }
        Ok(())
    }

    /// False when the file's language has no line comments.
    pub fn toggle_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(sign) = language::comment(self.language(), self.path.as_deref()) else { return false };
        let (text, selection) = self.text_and_selection(cx);
        if let Some(edit) = text_tools::toggle_comment(&text, selection, sign) {
            self.apply(edit, window, cx);
        }
        true
    }

    pub fn toggle_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (text, selection) = self.text_and_selection(cx);
        if let Some(edit) = text_tools::toggle_check(&text, selection) {
            self.apply(edit, window, cx);
        }
    }

    /// Enter in a list: the next line starts like this one.
    fn continue_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !matches!(self.language(), "text" | "markdown") {
            return false;
        }
        let s = self.state.read(cx);
        if !s.selected_range().is_empty() || s.selections().len() > 1 {
            return false;
        }
        let (text, caret) = (s.text(), s.cursor());
        let row = text.offset_to_point(caret).row;
        let start = text.line_start_offset(row);
        let line = text.slice_line(row).to_string();
        let Some(edit) = crate::checks::next_line(line.trim_end_matches(['\r', '\n']), caret - start) else { return false };
        let moved = |r: Range<usize>| start + r.start..start + r.end;
        self.apply(Edit { range: moved(edit.range), text: edit.text, select: moved(edit.select) }, window, cx);
        true
    }

    fn text_and_selection(&self, cx: &App) -> (String, Range<usize>) {
        let s = self.state.read(cx);
        (s.text().to_string(), s.selected_range())
    }

    /// Selects the word at the caret, then with every call one more place with the same text, each with a caret.
    pub fn select_next(&mut self, cx: &mut Context<Self>) {
        let (text, selection) = self.text_and_selection(cx);
        self.state.update(cx, |s, cx| {
            if selection.is_empty() {
                let word = word_at(&text, selection.start);
                return if word.is_empty() { } else { s.set_selected_range(word, cx) };
            }
            let taken: Vec<Range<usize>> = s.selections().into_iter().map(|(r, _)| r).collect();
            let from = taken.iter().map(|r| r.end).max().unwrap_or(0);
            let needle = &text[selection];
            let next = text[from..].find(needle).map(|i| from + i).or_else(|| text.find(needle));
            if let Some(r) = next.map(|i| i..i + needle.len()).filter(|r| !taken.contains(r)) {
                s.add_selection(r, cx);
            }
        });
    }

    pub fn select_same(&mut self, cx: &mut Context<Self>) {
        let (text, mut selection) = self.text_and_selection(cx);
        if selection.is_empty() {
            selection = word_at(&text, selection.start);
        }
        if selection.is_empty() {
            return;
        }
        let needle = &text[selection];
        let all = text.match_indices(needle).take(CARETS_MAX).map(|(i, _)| (i..i + needle.len(), false)).collect();
        self.state.update(cx, |s, cx| s.set_selections(all, cx));
    }

    // ---- comments in plain text ------------------------------------------------------------------------------------

    /// The sign that starts a comment here, where no highlighter knows it.
    pub fn note_sign(&self) -> Option<&'static str> {
        let language = self.language();
        language::comment(language, self.path.as_deref()).filter(|_| matches!(language, "text" | "markdown")).map(str::trim_end)
    }

    fn mark_notes(&mut self, cx: &mut Context<Self>) {
        self.notes_task = None;
        if veiled(cx) {
            self.draw_veil(cx);
        }
        let Some(sign) = self.note_sign() else {
            self.counts = Counts::default();
            return self.notes.set(Vec::new(), cx);
        };
        let text = self.state.read(cx).text().clone();
        if text.len() <= BIG {
            return self.show_notes(notes::scan(&text.to_string(), sign, MARKS_MAX), cx);
        }
        self.notes_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let found = cx.background_executor().spawn(async move { notes::scan(&text.to_string(), sign, MARKS_MAX) }).await;
            let _ = this.update(cx, |this, cx| this.show_notes(found, cx));
        }));
    }

    /// A comment is green and slanted, as in Notepad++; one that names a status colours its line.
    fn show_notes(&mut self, (found, counts): (Vec<Note>, Counts), cx: &mut Context<Self>) {
        let dark = Theme::get(cx).palette().dark;
        let slanted = |color: Hsla| HighlightStyle { color: Some(color), font_style: Some(FontStyle::Italic), ..Default::default() };
        let plain = slanted(if dark { rgb(0x7ec98f) } else { rgb(0x1a7f37) }.into());
        // where two styles meet the colour of a status wins, which would show the letters under the veil
        let hidden = if veiled(cx) { crate::extras::secrets(&self.state.read(cx).text().to_string(), usize::MAX) } else { Vec::new() };
        let mut marks = Vec::with_capacity(found.len() * 2);
        let mut mark = |range, style| marks.extend(crate::extras::outside(range, &hidden).into_iter().map(|r| TextDecoration::new(r, style)));
        for Note { entry, comment, status } in found {
            let Some(status) = status else {
                mark(comment, plain);
                continue;
            };
            let color = status_color(status, dark);
            let tint = Hsla { a: if dark { 0.20 } else { 0.13 }, ..color };
            mark(comment, HighlightStyle { background_color: Some(tint), ..slanted(color) });
            let line = match status {
                Status::Used => HighlightStyle {
                    color: Some(color),
                    strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: Some(color) }),
                    ..Default::default()
                },
                Status::Dead => HighlightStyle { color: Some(color), ..Default::default() },
                Status::Active => continue,
            };
            mark(entry, line);
        }
        self.notes.set(marks, cx);
        if self.counts != counts {
            self.counts = counts;
            cx.notify();
        }
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// Goes to the next line of this kind.
    pub fn next_line(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sign) = self.note_sign() else { return };
        let (text, selection) = self.text_and_selection(cx);
        let from = text[..selection.start].rfind('\n').map_or(0, |i| i + 1);
        if let Some(at) = notes::next(&text, sign, from, kind) {
            self.place_caret(at, cx);
        }
        self.focus_handle(cx).focus(window, cx);
    }

    /// When the file was last written, as far as this tab knows.
    pub fn changed_at(&self) -> Option<u64> {
        self.path.as_ref().and(self.stamp.as_ref())?.at()
    }

    /// Copies the next account nobody has yet, as a message to send, and marks it used. Gives how many are left.
    pub fn take_account(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<usize, &'static str> {
        let sign = self.note_sign().ok_or("Ambil akun hanya untuk teks biasa")?;
        let whole = self.state.read(cx).text().to_string();
        let found = crate::smart::look(&whole, Some(sign));
        let (row, line) = crate::smart::free(&whole, sign).next().ok_or("Tidak ada akun yang belum ditandai")?;
        cx.write_to_clipboard(ClipboardItem::new_string(crate::smart::message(line, &found, sign)));
        let marked = notes::with_status(line, sign, Some(Status::Used));
        let range = {
            let text = self.state.read(cx).text();
            text.line_start_offset(row)..text.line_end_offset(row)
        };
        let start = range.start;
        self.apply(Edit { range, text: marked, select: start..start }, window, cx);
        Ok(found.free.saturating_sub(1))
    }

    /// Gives every selected line this status, or takes it out when they all have it. False when the file's language has
    /// no such comments.
    pub fn mark_lines(&mut self, status: Status, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(sign) = self.note_sign() else { return false };
        let (text, selections) = {
            let s = self.state.read(cx);
            (s.text().clone(), s.selections())
        };
        let row_of = |at: usize| text.offset_to_point(at).row;
        let mut rows = BTreeSet::new();
        for (r, _) in &selections {
            // a selection that ends at a line's start does not take that line
            let (first, last) = (row_of(r.start), row_of(r.end));
            let last = if last > first && r.end == text.line_start_offset(last) { last - 1 } else { last };
            rows.extend(first..=last);
        }
        rows.retain(|row| matches!(notes::kind(&text.slice_line(*row).to_string(), sign), Kind::Open | Kind::Marked(_)));
        let (Some(&first), Some(&last)) = (rows.first(), rows.last()) else { return true };
        let has = |row: &usize| notes::kind(&text.slice_line(*row).to_string(), sign) == Kind::Marked(status);
        let to = (!rows.iter().all(has)).then_some(status);
        let lines: Vec<String> = (first..=last)
            .map(|row| {
                let line = text.slice_line(row).to_string();
                if rows.contains(&row) { notes::with_status(&line, sign, to) } else { line }
            })
            .collect();
        let range = text.line_start_offset(first)..text.line_end_offset(last);
        self.apply(Edit { range: range.clone(), text: lines.join("\n"), select: range.start..range.start }, window, cx);
        // the carets stay where they were in their lines
        self.state.update(cx, |s, cx| {
            let place = |at: usize| {
                let row = row_of(at);
                let start = s.text().line_start_offset(row);
                (start + at - text.line_start_offset(row)).min(s.text().line_end_offset(row))
            };
            let back = selections.iter().map(|(r, reversed)| (place(r.start)..place(r.end), *reversed)).collect();
            s.set_selections(back, cx);
        });
        true
    }

    // ---- what the caret points at ----------------------------------------------------------------------------------

    /// Marks the other places of the selected words, or the caret's pair of brackets.
    fn point(&mut self, cx: &mut Context<Self>) {
        let (selection, one, text) = {
            let s = self.state.read(cx);
            (s.selected_range(), s.selections().len() == 1, s.text().clone())
        };
        // the find window colours its own matches
        let quiet = !Settings::get(cx).highlight_same || !one || text.len() > BIG || self.search.shown && self.search.query.is_some();
        let now = Some((self.edits, selection.clone(), quiet));
        if self.pointed == now {
            return;
        }
        self.pointed = now;
        let accent = Theme::get(cx).palette().accent;
        let (mut same, mut pair) = (Vec::new(), Vec::new());
        // (between an edit and its event the selection may be past the text's end)
        if !quiet && selection.end <= text.len() {
            let text = text.to_string();
            if selection.is_empty() {
                pair = pairs::brackets(&text, selection.start).map(Vec::from).unwrap_or_default();
            } else {
                same = pairs::same(&text, &selection, MARKS_MAX);
            }
        }
        let mark = |r: Range<usize>, style, a| RangeDecoration::new(r).with_style(style).with_color(Hsla { a, ..accent });
        self.same.set(same.into_iter().map(|r| mark(r, RangeDecorationStyle::Fill, 0.20)).collect(), cx);
        self.brackets.set(pair.into_iter().map(|r| mark(r, RangeDecorationStyle::Frame, 0.9)).collect(), cx);
    }

    // ---- bookmarks -------------------------------------------------------------------------------------------------

    fn move_bookmarks(&mut self, e: &InputEditsEvent, cx: &mut Context<Self>) {
        if self.is_copy() {
            return;
        }
        let mut rows = self.bookmarks.0.borrow_mut();
        if rows.is_empty() {
            return;
        }
        for (edit, _) in e.edits() {
            let (start, old, new) = (edit.start_position, edit.old_end_position.row, edit.new_end_position.row);
            if old != new {
                let whole = start.column == 0 && edit.start_byte == edit.old_end_byte;
                *rows = pairs::shift(rows.iter().copied(), start.row, old, new, whole).into_iter().collect();
            }
        }
        cx.notify();
    }

    pub fn toggle_bookmark(&mut self, cx: &mut Context<Self>) {
        let row = self.caret_row(cx);
        {
            let mut rows = self.bookmarks.0.borrow_mut();
            if !rows.remove(&row) {
                rows.insert(row);
            }
        }
        for state in std::iter::once(self.state.clone()).chain(self.twin(cx).map(|t| t.read(cx).state.clone())) {
            state.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// False when there is none.
    pub fn go_to_bookmark(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        let here = self.caret_row(cx);
        let to = {
            let rows = self.bookmarks.0.borrow();
            let next = if back { rows.range(..here).next_back() } else { rows.range(here + 1..).next() };
            next.or(if back { rows.last() } else { rows.first() }).copied()
        };
        let Some(row) = to else { return false };
        self.place_caret(self.state.read(cx).text().line_start_offset(row), cx);
        true
    }

    fn caret_row(&self, cx: &App) -> usize {
        let s = self.state.read(cx);
        s.text().offset_to_point(s.cursor()).row
    }

    // ---- picking lines ---------------------------------------------------------------------------------------------

    pub fn edits(&self) -> u64 {
        self.edits
    }

    /// The text and the sign of its comments, to pick lines by.
    pub fn lines_source(&self, cx: &App) -> (Rope, Option<&'static str>) {
        (self.state.read(cx).text().clone(), self.note_sign())
    }

    /// Takes the lines out; one undo brings them back.
    pub fn remove_lines(&mut self, filter: &LineFilter, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let text = self.state.read(cx).text().to_string();
        let (left, n) = filter.without(&text, self.note_sign());
        if n > 0 {
            self.apply(Edit { range: 0..text.len(), text: left, select: 0..0 }, window, cx);
        }
        n
    }

    // ---- as a table ------------------------------------------------------------------------------------------------

    pub fn is_table(&self) -> bool {
        self.table.is_some()
    }

    pub fn toggle_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.table.is_none() && veiled(cx) {
            return notice::say("Matikan mode sensor dulu: tabel menampilkan semua sel", Tone::Error, cx);
        }
        if self.table.take().is_none() {
            let (text, sign) = self.lines_source(cx);
            let row = self.caret_row(cx);
            let table = cx.new(|cx| Table::new(text, sign, row, cx));
            table.update(cx, |t, cx| t.set_zoom(self.zoom, cx));
            let sub = cx.subscribe_in(&table, window, |this, _, e: &TableEvent, window, cx| {
                if let TableEvent::At(row) | TableEvent::GoTo(row) = e {
                    let text = this.state.read(cx).text();
                    let at = text.line_start_offset((*row).min(text.lines_len().saturating_sub(1)));
                    this.place_caret(at, cx);
                }
                if !matches!(e, TableEvent::At(_)) {
                    this.toggle_table(window, cx);
                }
            });
            self.table = Some((table, sub));
        }
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    #[cfg(test)]
    pub fn table_column(&self, column: usize, cx: &App) -> Option<String> {
        self.table.as_ref().map(|(t, _)| t.read(cx).column(column))
    }

    fn load_table(&mut self, cx: &mut Context<Self>) {
        if let Some((table, _)) = &self.table {
            let (text, sign) = self.lines_source(cx);
            table.update(cx, |t, cx| t.load(text, sign, cx));
        }
    }

    // ---- block of columns ------------------------------------------------------------------------------------------

    /// Moves the block's corner with the caret; with no block yet it starts at the selection.
    fn extend_block(&mut self, rows: isize, cols: isize, cx: &mut Context<Self>) {
        self.move_block(cx, |_, head| block::Cell { row: head.row.saturating_add_signed(rows), col: head.col.saturating_add_signed(cols) });
    }

    fn move_block(&mut self, cx: &mut Context<Self>, to: impl Fn(&Rope, block::Cell) -> block::Cell) {
        let (anchor, head) = match self.caret.read(cx).block(cx) {
            Some(b) => (b.anchor, b.head),
            None => block::ends(self.state.read(cx)),
        };
        let text = self.state.read(cx).text().clone();
        let mut head = to(&text, head);
        head.row = head.row.min(text.lines_len().saturating_sub(1));
        self.caret.update(cx, |c, cx| c.set_block(anchor, head, cx));
    }

    fn block_to_end(&mut self, cx: &mut Context<Self>) {
        let rows = self.caret.read(cx).block(cx).map_or_else(
            || {
                let (a, h) = block::ends(self.state.read(cx));
                a.row.min(h.row)..a.row.max(h.row) + 1
            },
            |b| b.rows(),
        );
        self.move_block(cx, |text, head| {
            let longest = rows.clone().map(|row| block::width(&text.slice_line(row).to_string())).max().unwrap_or(0);
            block::Cell { col: longest, ..head }
        });
    }

    /// The carets of a block, or several carets, each on its own line. `false`: one caret, the editor moves it.
    fn step_carets(&mut self, step: block::Step, cx: &mut Context<Self>) -> bool {
        use block::Step::{Home, Left, Right};
        let text = self.state.read(cx).text().clone();
        let block = self.caret.read(cx).block(cx).cloned();
        if let Some(block) = block.filter(|b| b.rows().len() > 1 && matches!(step, Left | Right | Home)) {
            let cols = block.cols();
            let longest = || block.rows().map(|row| block::width(&text.slice_line(row).to_string())).max().unwrap_or(0);
            let col = match step {
                Left if cols.is_empty() => cols.start.saturating_sub(1),
                Left => cols.start,
                Right if cols.is_empty() => (cols.end + 1).min(longest().max(cols.end)),
                Right => cols.end,
                _ => 0,
            };
            let (anchor, head) = (block::Cell { col, ..block.anchor }, block::Cell { col, ..block.head });
            self.caret.update(cx, |c, cx| c.set_block(anchor, head, cx));
            return true;
        }
        let all = self.state.read(cx).selections();
        if all.len() < 2 {
            return false;
        }
        let moved = all.into_iter().map(|(r, reversed)| {
            let at = match step {
                Left if !r.is_empty() => r.start,
                Right if !r.is_empty() => r.end,
                _ => {
                    let head = if reversed { r.start } else { r.end };
                    let row = text.offset_to_point(head).row;
                    let start = text.line_start_offset(row);
                    start + block::step(&text.slice_line(row).to_string(), head - start, step)
                }
            };
            (at..at, false)
        });
        let moved = moved.collect();
        self.state.update(cx, |s, cx| s.set_selections(moved, cx));
        self.caret.update(cx, |c, cx| c.end_block(cx));
        true
    }

    /// Writes into the block when the editor itself cannot: some line is too short. `false`: the editor should do it.
    fn write_block(&mut self, new: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = self.state.read(cx).text().clone();
        let Some(block) = self.caret.read(cx).block(cx).filter(|b| b.has_short_lines(&text) || new.contains('\n')).cloned() else { return false };
        let lines: Vec<&str> = new.lines().collect();
        // a copied block goes back in line by line
        let edit = match lines.len() {
            0 => return false,
            1 => block.write(&text, |_| lines[0].to_string()),
            n if n == block.rows().len() => block.write(&text, |i| lines[i].to_string()),
            _ => return false,
        };
        let carets = edit.carets.iter().map(|at| (*at..*at, false)).collect();
        self.apply(Edit { range: edit.range, text: edit.text, select: 0..0 }, window, cx);
        self.state.update(cx, |s, cx| s.set_selections(carets, cx));
        self.caret.update(cx, |c, cx| c.end_block(cx));
        true
    }

    fn erase_block(&mut self, what: Erase, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(block) = self.caret.read(cx).block(cx).cloned() else { return false };
        let (edit, col) = block.erase(&self.state.read(cx).text().clone(), what);
        let at = edit.carets[0];
        self.apply(Edit { range: edit.range, text: edit.text, select: at..at }, window, cx);
        let (anchor, head) = (block::Cell { col, ..block.anchor }, block::Cell { col, ..block.head });
        self.caret.update(cx, |c, cx| c.set_block(anchor, head, cx));
        true
    }

    fn copy_block(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let text = self.state.read(cx).text().clone();
        let Some(copied) = self.caret.read(cx).block(cx).filter(|b| !b.cols().is_empty()).map(|b| b.copy(&text)) else { return false };
        cx.write_to_clipboard(ClipboardItem::new_string(copied));
        !cut || self.erase_block(Erase::Selected, window, cx)
    }

    fn block_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &e.keystroke;
        if key.key == "escape" {
            return self.caret.update(cx, |c, cx| c.end_block(cx));
        }
        // (AltGr is Ctrl and Alt together)
        let types = !key.modifiers.platform && key.modifiers.control == key.modifiers.alt;
        let letter = key.key_char.as_ref().filter(|c| types && !c.chars().any(char::is_control)).cloned();
        if letter.is_some_and(|c| self.write_block(&c, window, cx)) {
            cx.stop_propagation();
        }
    }

    /// Copying or cutting with nothing selected takes the whole line, as in Notepad++. False when there is nothing to take.
    fn take_line(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (text, selection) = self.text_and_selection(cx);
        if !selection.is_empty() || self.state.read(cx).selections().len() > 1 {
            return true;
        }
        let start = text[..selection.start].rfind('\n').map_or(0, |i| i + 1);
        let end = text[start..].find('\n').map_or(text.len(), |i| start + i + 1);
        cx.stop_propagation();
        if start == end {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text[start..end].to_string()));
        if cut {
            self.apply(Edit { range: start..end, text: String::new(), select: start..start }, window, cx);
        }
        true
    }

    // ---- find and replace ------------------------------------------------------------------------------------------

    /// Searches for `query` from now on. `go`: also move to the first match from the selection on.
    pub fn set_query(&mut self, query: Option<Query>, shown: bool, go: bool, cx: &mut Context<Self>) {
        self.search.query = query;
        self.search.shown = shown;
        self.search.at = None;
        self.run_search(go.then_some(Step::Here), cx);
    }

    /// The find window closed: no colours, but F3 still knows what was searched for.
    pub fn hide_matches(&mut self, cx: &mut Context<Self>) {
        self.search.shown = false;
        self.mark(cx);
        cx.notify();
    }

    fn run_search(&mut self, then: Option<Step>, cx: &mut Context<Self>) {
        self.search.then = then.or(self.search.then);
        let Some(query) = self.search.query.clone() else {
            self.search.hits.clear();
            self.search.task = None;
            self.search.then = None;
            self.mark(cx);
            return cx.notify();
        };
        let (text, edits) = (self.state.read(cx).text().clone(), self.edits);
        let wait = (text.len() > BIG && then.is_none()).then_some(Duration::from_millis(250));
        self.search.task = Some(cx.spawn(async move |this, cx| {
            if let Some(wait) = wait {
                cx.background_executor().timer(wait).await;
            }
            let hits = cx.background_executor().spawn(async move { query.ranges(&text.to_string()) }).await;
            let _ = this.update(cx, |this, cx| {
                this.search.hits = hits;
                this.search.at = Some(edits);
                this.search.task = None;
                this.mark(cx);
                if let Some(step) = this.search.then.take() {
                    this.go(step, cx);
                }
                cx.notify();
            });
        }));
    }

    /// Amber: the selection is the accent colour.
    fn match_color(cx: &App) -> Hsla {
        Hsla { a: if Theme::get(cx).palette().dark { 0.30 } else { 0.42 }, ..hsla(43. / 360., 0.95, 0.55, 1.) }
    }

    fn mark(&mut self, cx: &mut Context<Self>) {
        let color = Self::match_color(cx);
        let marks = if self.search.shown { &self.search.hits[..] } else { &[] };
        self.search.ruler.set(marks.iter().take(MARKS_MAX).map(|r| OverviewRulerDecoration::new(r.clone()).with_color(Hsla { a: 0.9, ..color })).collect(), cx);
        let marks = marks.iter().filter(|r| !r.is_empty()).take(MARKS_MAX);
        let marks = marks.map(|r| RangeDecoration::new(r.clone()).with_style(RangeDecorationStyle::Fill).with_color(color)).collect();
        self.search.marks.set(marks, cx);
        self.mark_here(cx);
    }

    fn mark_here(&mut self, cx: &mut Context<Self>) {
        let selection = self.state.read(cx).selected_range();
        let hits = &self.search.hits;
        let is_hit = self.search.shown && !selection.is_empty() && hits.binary_search_by_key(&selection.start, |h| h.start).is_ok_and(|i| hits[i] == selection);
        let here = is_hit.then_some(selection);
        if here != self.search.here {
            let color = Hsla { h: 28. / 360., a: 0.6, ..Self::match_color(cx) };
            let mark = here.iter().map(|r| RangeDecoration::new(r.clone()).with_style(RangeDecorationStyle::Fill).with_color(color)).collect();
            self.search.here = here;
            self.search.here_mark.set(mark, cx);
        }
    }

    pub fn find_step(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.search.at == Some(self.edits) { self.go(step, cx) } else { self.run_search(Some(step), cx) }
    }

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        let selection = self.state.read(cx).selected_range();
        if let Some(range) = find::pick(&self.search.hits, &selection, step).map(|i| self.search.hits[i].clone()) {
            self.state.update(cx, |s, cx| s.set_selected_range(range, cx));
            cx.notify();
        }
    }

    /// How many matches there are, and which one (from 1) is selected. `None` while nothing is searched for.
    pub fn matches(&self, cx: &App) -> Option<(usize, Option<usize>)> {
        self.search.query.as_ref()?;
        let selection = self.state.read(cx).selected_range();
        let hits = &self.search.hits;
        let here = hits.binary_search_by_key(&selection.start, |h| h.start).ok().filter(|i| hits[*i] == selection);
        Some((hits.len(), here.map(|i| i + 1)))
    }

    pub fn is_searching(&self) -> bool {
        self.search.task.is_some()
    }

    /// Replaces the selected match and goes on to the next; with no match selected it only goes to one.
    pub fn replace_one(&mut self, with: &Replacement, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuses(cx) {
            return;
        }
        let Some(query) = self.search.query.clone() else { return };
        let (text, selection) = {
            let s = self.state.read(cx);
            (s.text().to_string(), s.selected_range())
        };
        let Some(new) = query.replace_at(&text, &selection, with) else { return self.find_step(Step::Next, cx) };
        self.state.update(cx, |s, cx| s.replace(new, window, cx));
        self.changed(window, cx);
        self.find_step(Step::Here, cx);
    }

    /// One undo takes it all back. Gives the number of replacements.
    pub fn replace_all(&mut self, query: &Query, with: &Replacement, window: &mut Window, cx: &mut Context<Self>) -> usize {
        if self.refuses(cx) {
            return 0;
        }
        let (text, caret) = {
            let s = self.state.read(cx);
            (s.text().to_string(), s.cursor())
        };
        let (new, n) = query.replace_all(&text, with);
        if n > 0 {
            self.state.update(cx, |s, cx| {
                s.set_selected_range(0..text.len(), cx);
                s.replace(new, window, cx);
                s.set_selected_range(caret..caret, cx);
            });
            self.changed(window, cx);
        }
        n
    }
}

/// What each status looks like in the text and in the status bar.
pub fn status_color(status: Status, dark: bool) -> Hsla {
    let color = match (status, dark) {
        (Status::Used, true) => 0x8b929c,
        (Status::Used, false) => 0x7a828c,
        (Status::Dead, true) => 0xff7b72,
        (Status::Dead, false) => 0xc62828,
        (Status::Active, true) => 0x56d364,
        (Status::Active, false) => 0x1a7f37,
    };
    rgb(color).into()
}

/// The one stretch of `old` that is not the same in `new`, and what stands there instead.
fn difference<'a>(old: &str, new: &'a str) -> (Range<usize>, &'a str) {
    let same = |a: &mut dyn Iterator<Item = (u8, u8)>| a.take_while(|(a, b)| a == b).count();
    let mut start = same(&mut old.bytes().zip(new.bytes()));
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = same(&mut old.as_bytes()[start..].iter().rev().copied().zip(new.as_bytes()[start..].iter().rev().copied()));
    while !old.is_char_boundary(old.len() - end) || !new.is_char_boundary(new.len() - end) {
        end -= 1;
    }
    (start..old.len() - end, &new[start..new.len() - end])
}

fn word_at(text: &str, at: usize) -> Range<usize> {
    let word = |c: &char| c.is_alphanumeric() || *c == '_';
    let start = at - text[..at].chars().rev().take_while(word).map(char::len_utf8).sum::<usize>();
    start..at + text[at..].chars().take_while(word).map(char::len_utf8).sum::<usize>()
}

impl Focusable for EditorTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.table {
            Some((table, _)) => table.read(cx).focus_handle(cx),
            None => self.state.read(cx).focus_handle(cx),
        }
    }
}

/// The marked lines. The editor asks for those on screen with every frame.
#[derive(Clone, Default)]
struct Bookmarks(Rc<RefCell<BTreeSet<usize>>>);

impl LineDecorationProvider for Bookmarks {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let accent = Theme::get(cx).palette().accent;
        let marked = self.0.borrow().range(rows).copied().collect::<Vec<_>>();
        let mark = |row| LineDecoration::new(row).with_background(Hsla { a: 0.10, ..accent }).with_gutter_icon(IconName::StarFill.path(), accent);
        marked.into_iter().map(mark).collect()
    }

    fn has_gutter_icons(&self) -> bool {
        !self.0.borrow().is_empty()
    }
}

impl Render for EditorTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        if let Some((table, _)) = &self.table {
            return div().size_full().bg(theme.terminal_background()).child(table.clone());
        }
        let fonts = &theme.fonts;
        let p = theme.palette();
        macro_rules! step {
            ($step:ident) => {
                cx.listener(|this, _, _, cx| {
                    if this.step_carets(block::Step::$step, cx) {
                        cx.stop_propagation();
                    }
                })
            };
        }
        // (the editor itself only holds back typed letters)
        macro_rules! guard {
            ($d:expr, $($action:ident),*) => {
                $d$(.capture_action(cx.listener(|this, _: &input::$action, _, cx| {
                    if this.refuses(cx) {
                        cx.stop_propagation();
                    }
                })))*
            };
        }
        let map = Settings::get(cx).minimap.then(|| minimap(self.state.clone(), self.bookmarks.0.borrow().clone(), self.map_held.clone()));
        let gutter = GutterStyle::default().with_gap(px(14.)).with_line_number_color(p.text_tertiary).with_active_line_number_color(p.accent);
        let root = guard!(
            div(), Backspace, Delete, DeleteToBeginningOfLine, DeleteToEndOfLine, DeleteToPreviousWordStart, DeleteToNextWordEnd, Enter, Indent, Outdent,
            IndentInline, OutdentInline, Undo, Redo
        );
        root
            .capture_action(cx.listener(|this, _: &Cut, window, cx| {
                if this.refuses(cx) {
                    return cx.stop_propagation();
                }
                let block = this.copy_block(true, window, cx);
                if block {
                    cx.stop_propagation();
                }
                if block || this.take_line(true, window, cx) {
                    notice::clipboard("Dipotong", Tone::Cut, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &Copy, window, cx| {
                let block = this.copy_block(false, window, cx);
                if block {
                    cx.stop_propagation();
                }
                if block || this.take_line(false, window, cx) {
                    notice::clipboard("Disalin", Tone::Copy, cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.refuses(cx) {
                    return cx.stop_propagation();
                }
                let new = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
                notice::clipboard("Ditempel", Tone::Paste, cx);
                if this.write_block(&new.replace("\r\n", "\n"), window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, e: &input::Enter, window, cx| {
                if !e.secondary && !e.shift && !this.refuses(cx) && this.continue_list(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Backspace, window, cx| {
                if this.erase_block(Erase::Back, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Delete, window, cx| {
                if this.erase_block(Erase::Forward, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Undo, window, cx| this.undo_in_twin(Box::new(Undo), window, cx)))
            .capture_action(cx.listener(|this, _: &Redo, window, cx| this.undo_in_twin(Box::new(Redo), window, cx)))
            .capture_action::<MoveLeft>(step!(Left))
            .capture_action::<MoveRight>(step!(Right))
            .capture_action::<MoveToPreviousWord>(step!(WordLeft))
            .capture_action::<MoveToNextWord>(step!(WordRight))
            .capture_action::<MoveHome>(step!(Home))
            .capture_action::<MoveEnd>(step!(End))
            .capture_key_down(cx.listener(Self::block_key))
            .on_action(cx.listener(|this, _: &keys::BlockUp, _, cx| this.extend_block(-1, 0, cx)))
            .on_action(cx.listener(|this, _: &keys::BlockDown, _, cx| this.extend_block(1, 0, cx)))
            .on_action(cx.listener(|this, _: &keys::BlockLeft, _, cx| this.extend_block(0, -1, cx)))
            .on_action(cx.listener(|this, _: &keys::BlockRight, _, cx| this.extend_block(0, 1, cx)))
            .on_action(cx.listener(|this, _: &keys::BlockHome, _, cx| this.move_block(cx, |_, head| block::Cell { col: 0, ..head })))
            .on_action(cx.listener(|this, _: &keys::BlockEnd, _, cx| this.block_to_end(cx)))
            .size_full()
            .flex()
            .bg(theme.terminal_background())
            .child(
                div().relative().flex_1().min_w_0().h_full().child(
                    Editor::new(&self.state)
                        .appearance(false)
                        .bordered(false)
                        // (it tells the state with every frame)
                        .readonly(self.locked)
                        .h(relative(1.))
                        .gutter_style(gutter)
                        .font(fonts.mono(FontWeight::NORMAL, FontStyle::Normal))
                        .text_size(px(self.font_size(cx)))
                        .line_height(relative(fonts.line_height))
                        // Windows would draw its own menu, at its own size: this one stays empty and the window drops ours
                        .context_menu(|menu, window, cx| {
                            window.dispatch_action(Box::new(keys::TextMenu), cx);
                            menu
                        }),
                )
                .child(self.caret.clone()),
            )
            .children(map)
    }
}

/// An `EditorTab` as the pane group shows it.
pub struct TabItem(pub Entity<EditorTab>);

impl PaneItem for TabItem {
    fn view(&self) -> AnyView {
        self.0.clone().into()
    }

    fn title(&self, cx: &App) -> SharedString {
        self.0.read(cx).title()
    }

    fn icon(&self, cx: &App) -> Option<SharedString> {
        Some(if self.0.read(cx).is_locked() { IconName::Lock } else { IconName::FileText }.path())
    }

    fn color(&self, cx: &App) -> Option<Hsla> {
        tab_color(self.0.read(cx).color?, Theme::get(cx).palette().dark)
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.0.read(cx).focus_handle(cx)
    }

    fn persist_id(&self, _: &App) -> Option<String> {
        Some(self.0.entity_id().as_u64().to_string())
    }

    fn can_close(&self, cx: &App) -> bool {
        let t = self.0.read(cx);
        // (the copy may go at any time; the first has to take its place)
        t.is_copy() || !t.is_dirty() && t.twin(cx).is_none()
    }

    /// An accent dot in place of the icon: not saved yet.
    fn badge(&self, cx: &App) -> Option<TabBadge> {
        self.0.read(cx).is_dirty().then_some(TabBadge::Waiting)
    }

    fn pinned(&self, cx: &App) -> bool {
        self.0.read(cx).pinned
    }
}
