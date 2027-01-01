//! One open file: the editor, what the file looked like on disk, and what is searched for in it.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::component::input::{
    Copy, Cut, Editor, EditorState, GutterStyle, InputEvent, OverviewRulerDecoration, OverviewRulerDecorationCollection, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, Rope, RopeExt as _,
    Backspace, Delete, Paste, TabSize, TextDecoration, TextDecorationCollection,
};
use gpui_kit::*;
use inal_panes::{PaneItem, TabBadge};
use inal_ui::icons::IconName;
use inal_ui::{Settings, Theme};

use crate::block::{self, Erase};
use crate::caret::Caret;
use crate::document::{self, Encoding, Format, Loaded, Stamp};
use crate::find::{self, Query, Replacement, Step};
use crate::keys;
use crate::language;
use crate::notes::{self, Counts, Kind, Note, Status};
use crate::state::SavedTab;
use crate::text_tools::{self, Edit, Tool};

/// More matches than this are counted but not coloured.
const MARKS_MAX: usize = 20_000;
const CARETS_MAX: usize = 5_000;
/// A text above this size is searched again only once typing pauses.
const BIG: usize = 1_000_000;

pub struct EditorTab {
    pub state: Entity<EditorState>,
    caret: Entity<Caret>,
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
    /// The unsaved text's name in the data folder, and the change it was last written at.
    backup: Option<String>,
    backed_up: Option<u64>,
    search: TabSearch,
    /// The comments in text that has no highlighter.
    notes: TextDecorationCollection,
    notes_task: Option<Task<()>>,
    counts: Counts,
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
        Self::build(None, number, String::new(), Format::default(), None, window, cx)
    }

    pub fn from_loaded(loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Loaded { path, decoded, stamp } = loaded;
        Self::build(Some(path), 0, decoded.text, decoded.format, stamp, window, cx)
    }

    /// A tab of the last run whose text was not saved. `on_disk` is its file as it is now.
    pub fn from_unsaved(saved: &SavedTab, text: String, on_disk: Option<Loaded>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let now = on_disk.map(|l| (l.decoded, l.stamp));
        let format = saved.format.or(now.as_ref().map(|(d, _)| d.format)).unwrap_or_default();
        let mut this = Self::build(saved.path.clone(), saved.number, text, format, saved.stamp, window, cx);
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

    /// What the last run left of the tab, apart from its text.
    pub fn restore(&mut self, saved: &SavedTab, cx: &mut Context<Self>) {
        self.place_caret(saved.caret, cx);
        if let Some((language, _)) = language::ALL.iter().find(|(l, _)| saved.language.as_deref() == Some(*l)) {
            self.set_language(language, cx);
        }
    }

    pub fn language(&self) -> &'static str {
        self.picked.unwrap_or_else(|| language::of(self.path.as_deref()))
    }

    pub fn set_language(&mut self, language: &'static str, cx: &mut Context<Self>) {
        self.picked = (language != language::of(self.path.as_deref())).then_some(language);
        self.state.update(cx, |s, cx| s.set_highlighter(language, cx));
        self.mark_notes(cx);
        cx.notify();
    }

    fn build(
        path: Option<PathBuf>,
        number: usize,
        text: String,
        format: Format,
        stamp: Option<Stamp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wrap, numbers, spaces) = {
            let s = Settings::get(cx);
            (s.word_wrap, s.line_numbers, s.show_spaces)
        };
        let lang = language::of(path.as_deref());
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                // the built-in panel is English only and knows no regular expressions: see `FindPanel`
                .searchable(false)
                .language(lang)
                .folding(true)
                .auto_close(true)
                .tab_size(TabSize { tab_size: 4, hard_tabs: false })
                .soft_wrap(wrap)
                .line_number(numbers)
                .show_whitespaces(spaces)
                .default_value(text)
        });
        let caret = cx.new(|cx| Caret::new(state.clone(), window, cx));
        let marks = state.update(cx, |s, cx| s.create_range_decorations_collection(Vec::new(), cx));
        let notes = state.update(cx, |s, cx| s.create_decorations_collection(Vec::new(), cx));
        let here_mark = state.update(cx, |s, cx| s.create_range_decorations_collection(Vec::new(), cx));
        let ruler = state.update(cx, |s, cx| s.create_overview_ruler_decorations_collection(Vec::new(), cx));
        let subs = vec![
            cx.subscribe(&state, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.changed(cx);
                }
            }),
            // the caret moved: the status bar shows where it is
            cx.observe(&state, |this, _, cx| {
                this.mark_here(cx);
                cx.notify();
            }),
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
            }),
            cx.observe_global::<Theme>(|this, cx| {
                this.mark_notes(cx);
                cx.notify();
            }),
        ];
        let saved = state.read(cx).text().clone();
        let mut this = Self {
            state,
            caret,
            path,
            number,
            picked: None,
            format,
            saved_format: format,
            stamp,
            saved,
            dirty: false,
            edits: 0,
            backup: None,
            backed_up: None,
            search: TabSearch { query: None, hits: Vec::new(), at: None, marks, here: None, here_mark, ruler, shown: false, then: None, task: None },
            notes,
            notes_task: None,
            counts: Counts::default(),
            _subs: subs,
        };
        this.mark_notes(cx);
        this
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn title(&self) -> SharedString {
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
        self.path.is_none() && self.state.read(cx).text().len() == 0
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.edits += 1;
        self.mark_notes(cx);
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

    /// Writes the text to `path` on a background thread. What is typed meanwhile stays unsaved.
    pub fn save_to(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Task<Result<SaveNote, String>> {
        let text = self.state.read(cx).text().clone();
        let format = self.format;
        let job = cx.background_executor().spawn(async move {
            let done = document::save(&path, &text.to_string(), format);
            (path, text, done)
        });
        cx.spawn(async move |this, cx| {
            let (path, text, done) = job.await;
            let (format, stamp) = done.map_err(|e| document::io_message(&e))?;
            let note = this.update(cx, |this, cx| {
                let was = this.format.encoding;
                let old = this.language();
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
        }
    }

    pub fn needs_backup(&self) -> bool {
        self.dirty && self.backed_up != Some(self.edits)
    }

    /// Its file was deleted by someone else: this is the only copy, so it counts as unsaved.
    pub fn check_file(&mut self, cx: &mut Context<Self>) {
        if !self.dirty && self.path.as_ref().is_some_and(|p| !p.exists()) {
            self.saved = Rope::from("");
            self.stamp = None;
            self.refresh_dirty(cx);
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
        self.state.update(cx, |s, cx| {
            s.set_selected_range(edit.range, cx);
            s.replace(edit.text, window, cx);
            s.set_selected_range(edit.select, cx);
        });
        self.changed(cx);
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
    fn note_sign(&self) -> Option<&'static str> {
        let language = self.language();
        language::comment(language, self.path.as_deref()).filter(|_| matches!(language, "text" | "markdown")).map(str::trim_end)
    }

    fn mark_notes(&mut self, cx: &mut Context<Self>) {
        self.notes_task = None;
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
        let mut marks = Vec::with_capacity(found.len() * 2);
        for Note { entry, comment, status } in found {
            let Some(status) = status else {
                marks.push(TextDecoration::new(comment, plain));
                continue;
            };
            let color = status_color(status, dark);
            let tint = Hsla { a: if dark { 0.20 } else { 0.13 }, ..color };
            marks.push(TextDecoration::new(comment, HighlightStyle { background_color: Some(tint), ..slanted(color) }));
            let line = match status {
                Status::Used => HighlightStyle {
                    color: Some(color),
                    strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: Some(color) }),
                    ..Default::default()
                },
                Status::Dead => HighlightStyle { color: Some(color), ..Default::default() },
                Status::Active => continue,
            };
            marks.push(TextDecoration::new(entry, line));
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
        self.state.read(cx).focus_handle(cx).focus(window, cx);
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

    /// Copying or cutting with nothing selected takes the whole line, as in Notepad++.
    fn take_line(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (text, selection) = self.text_and_selection(cx);
        if !selection.is_empty() || self.state.read(cx).selections().len() > 1 {
            return;
        }
        let start = text[..selection.start].rfind('\n').map_or(0, |i| i + 1);
        let end = text[start..].find('\n').map_or(text.len(), |i| start + i + 1);
        cx.stop_propagation();
        if start == end {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text[start..end].to_string()));
        if cut {
            self.apply(Edit { range: start..end, text: String::new(), select: start..start }, window, cx);
        }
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
        let Some(query) = self.search.query.clone() else { return };
        let (text, selection) = {
            let s = self.state.read(cx);
            (s.text().to_string(), s.selected_range())
        };
        let Some(new) = query.replace_at(&text, &selection, with) else { return self.find_step(Step::Next, cx) };
        self.state.update(cx, |s, cx| s.replace(new, window, cx));
        self.changed(cx);
        self.find_step(Step::Here, cx);
    }

    /// One undo takes it all back. Gives the number of replacements.
    pub fn replace_all(&mut self, query: &Query, with: &Replacement, window: &mut Window, cx: &mut Context<Self>) -> usize {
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
            self.changed(cx);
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

fn word_at(text: &str, at: usize) -> Range<usize> {
    let word = |c: &char| c.is_alphanumeric() || *c == '_';
    let start = at - text[..at].chars().rev().take_while(word).map(char::len_utf8).sum::<usize>();
    start..at + text[at..].chars().take_while(word).map(char::len_utf8).sum::<usize>()
}

impl Focusable for EditorTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus_handle(cx)
    }
}

impl Render for EditorTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        let fonts = &theme.fonts;
        let p = theme.palette();
        let gutter = GutterStyle::default().with_gap(px(14.)).with_line_number_color(p.text_tertiary).with_active_line_number_color(p.accent);
        div()
            .capture_action(cx.listener(|this, _: &Cut, window, cx| {
                if this.copy_block(true, window, cx) { cx.stop_propagation() } else { this.take_line(true, window, cx) }
            }))
            .capture_action(cx.listener(|this, _: &Copy, window, cx| {
                if this.copy_block(false, window, cx) { cx.stop_propagation() } else { this.take_line(false, window, cx) }
            }))
            .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                let new = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
                if this.write_block(&new.replace("\r\n", "\n"), window, cx) {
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
            .capture_key_down(cx.listener(Self::block_key))
            .on_action(cx.listener(|this, _: &keys::BlockUp, _, cx| this.extend_block(-1, 0, cx)))
            .on_action(cx.listener(|this, _: &keys::BlockDown, _, cx| this.extend_block(1, 0, cx)))
            .on_action(cx.listener(|this, _: &keys::BlockLeft, _, cx| this.extend_block(0, -1, cx)))
            .on_action(cx.listener(|this, _: &keys::BlockRight, _, cx| this.extend_block(0, 1, cx)))
            .on_action(cx.listener(|this, _: &keys::BlockHome, _, cx| this.move_block(cx, |_, head| block::Cell { col: 0, ..head })))
            .on_action(cx.listener(|this, _: &keys::BlockEnd, _, cx| this.block_to_end(cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.terminal_background())
            .child(
                div().relative().flex_1().min_h_0().child(
                    Editor::new(&self.state)
                        .appearance(false)
                        .bordered(false)
                        .h(relative(1.))
                        .gutter_style(gutter)
                        .font(fonts.mono(FontWeight::NORMAL, FontStyle::Normal))
                        .text_size(px(fonts.mono_size))
                        .line_height(relative(fonts.line_height))
                        // Windows would draw its own menu, at its own size: this one stays empty and the window drops ours
                        .context_menu(|menu, window, cx| {
                            window.dispatch_action(Box::new(keys::TextMenu), cx);
                            menu
                        }),
                )
                .child(self.caret.clone()),
            )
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

    fn icon(&self, _: &App) -> Option<SharedString> {
        Some(IconName::FileText.path())
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.0.read(cx).focus_handle(cx)
    }

    fn can_close(&self, cx: &App) -> bool {
        !self.0.read(cx).is_dirty()
    }

    /// An accent dot in place of the icon: not saved yet.
    fn badge(&self, cx: &App) -> Option<TabBadge> {
        self.0.read(cx).is_dirty().then_some(TabBadge::Waiting)
    }
}
