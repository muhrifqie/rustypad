//! The command palette: one field that finds a command or an open tab, or goes to a line (`:12`, `:12:5`).

use std::cmp::Reverse;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::input::{
    Enter as EnterKey, Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MovePageDown, MovePageUp, MoveUp, OutdentInline,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::{TEXT, Theme, size::scale, ui};
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::kbd_hint;

use crate::motion::{Enter, enter};

const WIDTH: f32 = 520.;
const HEAD: f32 = 40.;
const ROW: f32 = 30.;
const PAD: f32 = 6.;

#[derive(Clone)]
pub struct Entry {
    pub label: SharedString,
    /// Its group, or where the tab's file is.
    pub detail: SharedString,
    /// As gpui writes keystrokes ("ctrl-shift-t").
    pub keys: Option<SharedString>,
    pub run: Rc<dyn Fn(&mut Window, &mut App)>,
}

pub enum PaletteEvent {
    Closed,
    Run(Entry),
    /// Both from 1.
    GoTo { line: usize, column: usize },
}

pub struct Palette {
    entries: Vec<Entry>,
    /// The entries that match, best first, each with the bytes of its label that did.
    found: Vec<(usize, Vec<Range<usize>>)>,
    selected: usize,
    /// How many rows fit.
    page: usize,
    /// Rows that scroll under a resting pointer must not take the selection.
    pointer: Option<Point<Pixels>>,
    input: Entity<InputState>,
    scroll: UniformListScrollHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Palette {
    /// `start` is already typed in.
    pub fn new(entries: Vec<Entry>, start: &str, hint: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(start.to_string()));
        input.update(cx, |i, cx| {
            i.focus(window, cx);
            i.set_selected_range(start.len()..start.len(), cx);
        });
        let subs = vec![
            cx.subscribe(&input, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.search(cx);
                }
            }),
            cx.observe_global::<Theme>(|_, cx| cx.notify()),
        ];
        let found = (0..entries.len()).map(|i| (i, Vec::new())).collect();
        Self { entries, found, selected: 0, page: 1, pointer: None, input, scroll: UniformListScrollHandle::new(), _subs: subs }
    }

    /// More to choose from, after what is there; the row that is chosen stays.
    pub fn extend(&mut self, new: Vec<Entry>, cx: &mut Context<Self>) {
        let chosen = self.found.get(self.selected).map(|(i, _)| *i);
        self.entries.extend(new);
        self.search(cx);
        if let Some(row) = chosen.and_then(|c| self.found.iter().position(|(i, _)| *i == c)) {
            self.select(row, cx);
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value();
        let mut found: Vec<_> = self.entries.iter().enumerate().filter_map(|(i, e)| score(&query, &e.label).map(|(s, r)| (s, i, r))).collect();
        found.sort_by_key(|(s, ..)| Reverse(*s));
        self.found = found.into_iter().map(|(_, i, r)| (i, r)).collect();
        self.select(0, cx);
    }

    fn select(&mut self, row: usize, cx: &mut Context<Self>) {
        self.selected = row;
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if !self.found.is_empty() {
            self.select((self.selected as isize + by).rem_euclid(self.found.len() as isize) as usize, cx);
        }
    }

    fn hover(&mut self, row: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        let moved = self.pointer.replace(at).is_some_and(|was| was != at);
        if moved && self.selected != row {
            self.selected = row;
            cx.notify();
        }
    }

    /// What follows the `:`, when a line is asked for.
    fn line_text(&self, cx: &App) -> Option<String> {
        self.input.read(cx).value().trim_start().strip_prefix(':').map(str::to_string)
    }

    fn accept(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.line_text(cx) {
            if let Some((line, column)) = parse_line(&text) {
                cx.emit(PaletteEvent::GoTo { line, column });
            }
        } else if let Some((i, _)) = self.found.get(self.selected) {
            cx.emit(PaletteEvent::Run(self.entries[*i].clone()));
        }
    }

    fn row(&self, row: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = *Theme::get(cx).palette();
        let (i, matched) = &self.found[row];
        let e = &self.entries[*i];
        let marks: Vec<(Range<usize>, HighlightStyle)> = matched.iter().map(|r| (r.clone(), p.accent.into())).collect();
        frame()
            .id(row)
            .cursor_pointer()
            .when(row == self.selected, |d| d.bg(Hsla { a: 0.14, ..p.accent }))
            .child(div().flex_1().min_w_0().truncate().child(StyledText::new(e.label.clone()).with_highlights(marks)))
            .child(div().flex_none().max_w(ui(220.)).truncate().text_color(p.text_secondary).child(e.detail.clone()))
            .when_some(e.keys.clone(), |d, keys| d.child(kbd_hint(&keys).flex_none()))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| this.hover(row, e.position, cx)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = row;
                this.accept(cx);
            }))
    }
}

fn frame() -> Div {
    div().h(ui(ROW)).mx(ui(PAD)).px(ui(10.)).flex().items_center().gap(ui(10.)).rounded(ui(6.))
}

impl Focusable for Palette {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let view = window.viewport_size();
        let width = ui(WIDTH).min(view.width - ui(32.));
        let room = (f32::from(view.height) * 0.7 / scale() - HEAD - 2. * PAD - 3.).max(ROW);
        self.page = ((room / ROW) as usize).max(1);

        let note = |text: String, color: Hsla| div().py(ui(PAD)).child(frame().text_color(color).child(text)).into_any_element();
        let body = if let Some(text) = self.line_text(cx) {
            match parse_line(&text) {
                Some((line, column)) => {
                    let to = if column > 1 { format!("Ke baris {line}, kolom {column}") } else { format!("Ke baris {line}") };
                    let row = frame()
                        .id("palette-line")
                        .cursor_pointer()
                        .bg(Hsla { a: 0.14, ..p.accent })
                        .child(div().flex_1().child(to))
                        .child(kbd_hint("enter"))
                        .on_click(cx.listener(|this, _, _, cx| this.accept(cx)));
                    div().py(ui(PAD)).child(row).into_any_element()
                }
                None => note("Ketik nomor baris, contoh :120 atau :12:5".into(), p.text_secondary),
            }
        } else if self.found.is_empty() {
            note("Tidak ada yang cocok".into(), p.text_secondary)
        } else {
            let n = self.found.len();
            let rows = cx.processor(|this, range: Range<usize>, _, cx| range.map(|row| div().w_full().child(this.row(row, cx))).collect::<Vec<_>>());
            let list = uniform_list("palette-rows", n, rows).track_scroll(&self.scroll).h(ui((n as f32 * ROW).min(room)));
            div().py(ui(PAD)).child(list).into_any_element()
        };

        let head = div()
            .h(ui(HEAD))
            .pl(ui(16.))
            .pr(ui(6.))
            .flex()
            .items_center()
            .gap(ui(4.))
            .border_b_1()
            .border_color(p.divider)
            .child(icon(IconName::Search, ui(16.), p.text_secondary))
            .child(div().flex_1().min_w_0().child(Input::new(&self.input).appearance(false).bordered(false).focus_bordered(false).w_full().text_size(ui(TEXT))));
        let card = div()
            .w(width)
            .rounded(ui(10.))
            .overflow_hidden()
            .bg(Hsla { a: 1., ..p.card_bg })
            .border_1()
            .border_color(if p.dark { p.border } else { Hsla { a: 0.16, ..p.border } })
            .text_size(ui(TEXT))
            .text_color(p.text)
            .child(head)
            .child(body);

        // over the whole window, so a click outside only closes; the keys are taken before the field sees them
        div()
            .id("palette")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_any_mouse_down(cx.listener(|_, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                cx.emit(PaletteEvent::Closed);
            }))
            .capture_action(cx.listener(|_, _: &Escape, _, cx| {
                cx.stop_propagation();
                cx.emit(PaletteEvent::Closed);
            }))
            .capture_action(cx.listener(|this, _: &EnterKey, _, cx| {
                cx.stop_propagation();
                this.accept(cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.step(-1, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.step(1, cx);
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, _, cx| {
                cx.stop_propagation();
                this.step(-1, cx);
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, _, cx| {
                cx.stop_propagation();
                this.step(1, cx);
            }))
            .capture_action(cx.listener(|this, _: &MovePageUp, _, cx| {
                cx.stop_propagation();
                this.select(this.selected.saturating_sub(this.page), cx);
            }))
            .capture_action(cx.listener(|this, _: &MovePageDown, _, cx| {
                cx.stop_propagation();
                this.select((this.selected + this.page).min(this.found.len().saturating_sub(1)), cx);
            }))
            .child(
                div()
                    .absolute()
                    .left((view.width - width) * 0.5)
                    .top((view.height * 0.1).min(ui(84.)))
                    .occlude()
                    .child(enter("palette-card", card, Enter::Down, cx)),
            )
    }
}

// ---- matching ------------------------------------------------------------------------------------------------------

/// `12` or `12:5`; the column may still be missing.
fn parse_line(text: &str) -> Option<(usize, usize)> {
    let (line, column) = text.split_once(':').unwrap_or((text, ""));
    let column = if column.trim().is_empty() { 1 } else { column.trim().parse().ok()? };
    Some((line.trim().parse::<usize>().ok()?.max(1), column.max(1)))
}

/// How well `query` fits `label`, and the bytes of the label it matched. Its letters must all be there in that order;
/// spaces in it do not count.
fn score(query: &str, label: &str) -> Option<(i32, Vec<Range<usize>>)> {
    const WORD: i32 = 60;
    const NEXT: i32 = 70;
    let fold = |c: char| c.to_lowercase().next().unwrap_or(c);
    let query: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).map(fold).collect();
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    let label: Vec<(usize, char)> = label.char_indices().collect();
    let starts_word = |i: usize| {
        i == 0 || {
            let (before, c) = (label[i - 1].1, label[i].1);
            !before.is_alphanumeric() || before.is_lowercase() && c.is_uppercase()
        }
    };
    // best[i]: the best score with the letter just handled on label[i]; from[q][i]: where the letter before it was
    let mut best: Vec<Option<i32>> = Vec::new();
    let mut from: Vec<Vec<usize>> = Vec::new();
    for (q, &want) in query.iter().enumerate() {
        let mut now = vec![None; label.len()];
        let mut back = vec![0; label.len()];
        // the best place for the letter before, somewhere to the left
        let mut left: Option<(i32, usize)> = None;
        for (i, &(_, c)) in label.iter().enumerate() {
            let before = i.checked_sub(1).filter(|_| q > 0).and_then(|k| best[k].map(|s| (s, k)));
            if before.is_some_and(|(s, _)| left.is_none_or(|(l, _)| s > l)) {
                left = before;
            }
            if fold(c) != want {
                continue;
            }
            let joined = before.map(|(s, k)| (s + NEXT, k));
            let base = if q == 0 { Some((-(i.min(30) as i32), 0)) } else { joined.max(left) };
            if let Some((s, k)) = base {
                now[i] = Some(s + if starts_word(i) { WORD } else { 0 });
                back[i] = k;
            }
        }
        best = now;
        from.push(back);
    }
    let (total, Reverse(mut at)) = best.iter().enumerate().filter_map(|(i, s)| Some(((*s)?, Reverse(i)))).max()?;
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for back in from.iter().rev() {
        let (start, c) = label[at];
        let end = start + c.len_utf8();
        match ranges.last_mut() {
            Some(r) if r.start == end => r.start = start,
            _ => ranges.push(start..end),
        }
        at = back[at];
    }
    ranges.reverse();
    Some((total - label.len().min(60) as i32, ranges))
}

#[cfg(test)]
mod tests {
    // (not `super::*`: gpui's own `test` macro would shadow the built-in one)
    use super::{parse_line, score};

    fn marked(query: &str, label: &str) -> Vec<String> {
        score(query, label).unwrap().1.into_iter().map(|r| label[r].to_string()).collect()
    }

    fn better(query: &str, a: &str, b: &str) {
        let of = |label| score(query, label).unwrap().0;
        assert!(of(a) > of(b), "{query}: {a} ({}) should beat {b} ({})", of(a), of(b));
    }

    #[test]
    fn matches_in_order_and_any_case() {
        assert_eq!(marked("SIMPAN", "Simpan semua"), ["Simpan"]);
        assert!(score("napmis", "Simpan").is_none());
        assert!(score("simpann", "Simpan").is_none());
        assert!(score("a", "").is_none());
        assert_eq!(score("", "Simpan"), Some((0, vec![])));
        assert_eq!(score("  ", "Simpan"), Some((0, vec![])));
    }

    #[test]
    fn prefers_word_starts_and_runs() {
        assert_eq!(marked("ss", "Simpan semua"), ["S", "s"]);
        assert_eq!(marked("sem", "Simpan semua"), ["sem"]);
        assert_eq!(marked("simpan semua", "Simpan semua"), ["Simpan", "semua"]);
        assert_eq!(marked("gt", "fooGoTo"), ["G", "T"]);
        better("tab", "Tab baru", "Tutup aplikasi buka");
        better("cari", "Ganti dan cari", "Catat harian");
    }

    #[test]
    fn prefers_earlier_and_shorter() {
        better("simpan", "Simpan", "Simpan sebagai");
        better("font", "Font editor", "Pilih font x");
    }

    #[test]
    fn multi_byte_labels() {
        assert_eq!(marked("é", "Café ñandú"), ["é"]);
        assert_eq!(marked("ÑA", "Café ñandú"), ["ña"]);
        assert_eq!(marked("本", "日本語.txt"), ["本"]);
        assert_eq!(marked("i", "İstanbul"), ["İ"]);
        assert_eq!(marked("t", "😀 teks"), ["t"]);
    }

    #[test]
    fn lines() {
        assert_eq!(parse_line("123"), Some((123, 1)));
        assert_eq!(parse_line("12:5"), Some((12, 5)));
        assert_eq!(parse_line("12:"), Some((12, 1)));
        assert_eq!(parse_line("0:0"), Some((1, 1)));
        for bad in ["", "x", ":5", "1:x", "-1", "99999999999999999999999"] {
            assert_eq!(parse_line(bad), None, "{bad}");
        }
    }
}
