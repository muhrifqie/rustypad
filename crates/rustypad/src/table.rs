//! A tab's text as a table: one column each for the parts of `email|sandi|catatan`, to read and to copy from. The text
//! itself stays as it is.

use std::ops::Range;

use gpui_kit::component::input::Rope;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::tooltip;
use inal_ui::{TEXT, Theme, ui};

use crate::block::width;
use crate::columns::{self, Row, SEPARATORS};
use crate::float::{button, choice};
use crate::notes::{Kind, Status};
use crate::tab::status_color;

/// In letters.
const NARROWEST: usize = 12;
/// The copy icon beside a column's title.
const TITLE_ICON: usize = 4;
const WIDEST: usize = 48;
const LINE_NUMBER: f32 = 56.;

pub enum TableEvent {
    /// This line was clicked: the caret belongs there.
    At(usize),
    /// Back to the text, to this line.
    GoTo(usize),
    Closed,
}

pub struct Table {
    focus: FocusHandle,
    text: Rope,
    sign: Option<&'static str>,
    rows: Vec<Row>,
    /// What is shown of `rows`.
    shown: Vec<usize>,
    /// In letters, the comment's last.
    widths: Vec<usize>,
    separator: Option<char>,
    /// Picked by hand, so a change of the text does not take it back.
    picked: bool,
    titles: Option<bool>,
    only: Option<Kind>,
    at: usize,
    told: SharedString,
    zoom: f32,
    scroll: UniformListScrollHandle,
    task: Option<Task<()>>,
    _sub: Subscription,
}

impl EventEmitter<TableEvent> for Table {}

impl Table {
    pub fn new(text: Rope, sign: Option<&'static str>, at: usize, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            focus: cx.focus_handle(),
            text: Rope::from(""),
            sign,
            rows: Vec::new(),
            shown: Vec::new(),
            widths: Vec::new(),
            separator: None,
            picked: false,
            titles: None,
            only: None,
            at,
            told: "".into(),
            zoom: 0.,
            scroll: UniformListScrollHandle::new(),
            task: None,
            _sub: cx.observe_global::<Theme>(|_, cx| cx.notify()),
        };
        this.load(text, sign, cx);
        this
    }

    pub fn load(&mut self, text: Rope, sign: Option<&'static str>, cx: &mut Context<Self>) {
        (self.text, self.sign) = (text.clone(), sign);
        let separator = self.separator.filter(|_| self.picked);
        self.task = Some(cx.spawn(async move |this, cx| {
            let read = cx.background_executor().spawn(async move {
                let text = text.to_string();
                let separator = separator.or_else(|| columns::guess(&text, sign));
                // one column when nothing separates the lines
                let rows = columns::rows(&text, separator.unwrap_or('|'), sign);
                (separator, rows)
            });
            let (separator, rows) = read.await;
            let _ = this.update(cx, |this, cx| {
                this.separator = separator;
                this.rows = rows;
                this.task = None;
                this.lay_out(cx);
            });
        }));
        cx.notify();
    }

    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom;
        cx.notify();
    }

    fn has_titles(&self) -> bool {
        self.titles.unwrap_or_else(|| columns::has_titles(&self.rows))
    }

    fn lay_out(&mut self, cx: &mut Context<Self>) {
        let count = self.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
        let mut widths = vec![NARROWEST; count + 1];
        for (n, row) in self.rows.iter().enumerate() {
            // a letter to spare: a cell as wide as its text may round to less
            let extra = if n == 0 { TITLE_ICON } else { 1 };
            for (i, cell) in row.cells.iter().enumerate() {
                widths[i] = widths[i].max(width(cell) + extra);
            }
            widths[count] = widths[count].max(width(&row.note) + 1);
        }
        self.widths = widths.into_iter().map(|w| w.min(WIDEST)).collect();
        let first = usize::from(self.has_titles());
        self.shown = (first..self.rows.len()).filter(|i| self.only.is_none_or(|kind| self.rows[*i].kind == kind)).collect();
        cx.notify();
    }

    fn cell(row: &Row, column: usize, last: usize) -> &str {
        if column == last { &row.note } else { row.cells.get(column).map_or("", String::as_str) }
    }

    pub fn column(&self, column: usize) -> String {
        let last = self.widths.len().saturating_sub(1);
        self.shown.iter().map(|i| Self::cell(&self.rows[*i], column, last)).collect::<Vec<_>>().join("\n")
    }

    fn title(&self, column: usize) -> SharedString {
        if column + 1 == self.widths.len() {
            return "Komentar".into();
        }
        match self.rows.first().filter(|_| self.has_titles()).and_then(|r| r.cells.get(column)).filter(|t| !t.is_empty()) {
            Some(title) => title.clone().into(),
            None => format!("Kolom {}", column + 1).into(),
        }
    }

    fn copy_column(&mut self, column: usize, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.column(column)));
        crate::notice::clipboard("Disalin", crate::sound::Tone::Copy, cx);
        self.told = format!("{} disalin: {} baris", self.title(column), self.shown.len()).into();
        cx.notify();
    }

    fn click(&mut self, line: usize, text: String, cx: &mut Context<Self>) {
        self.at = line;
        if !text.is_empty() {
            self.told = "Isi sel disalin".into();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            crate::notice::clipboard("Disalin", crate::sound::Tone::Copy, cx);
        }
        cx.emit(TableEvent::At(line));
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let here = self.shown.iter().position(|i| self.rows[*i].line >= self.at).unwrap_or(0);
        let to = match e.keystroke.key.as_str() {
            "escape" => return cx.emit(TableEvent::Closed),
            "enter" => return cx.emit(TableEvent::GoTo(self.at)),
            "up" => here.saturating_sub(1),
            "down" => here + 1,
            _ => return,
        };
        if let Some(i) = self.shown.get(to) {
            self.at = self.rows[*i].line;
            self.scroll.scroll_to_item(to, ScrollStrategy::Nearest);
            cx.emit(TableEvent::At(self.at));
            cx.notify();
        }
    }

    fn render_row(&self, i: usize, letter: Pixels, height: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let row = &self.rows[self.shown[i]];
        let (line, last) = (row.line, self.widths.len() - 1);
        let status = if let Kind::Marked(s) = row.kind { Some(s) } else { None };
        let cells = self.widths.iter().enumerate().map(|(column, letters)| {
            let text = Self::cell(row, column, last).to_string();
            let color = match status {
                Some(s) if s != Status::Active || column == last => status_color(s, p.dark),
                _ if column == last => p.text_secondary,
                _ => column_color(column, p.dark),
            };
            div()
                .id(("cell", column))
                .w(letter * *letters as f32 + ui(20.))
                .flex_none()
                .h_full()
                .px(ui(10.))
                .flex()
                .items_center()
                .border_r_1()
                .border_color(p.divider)
                .text_color(color)
                .when(status == Some(Status::Used) && column != last, |d| d.line_through())
                .when(column == last, |d| d.italic())
                .hover(move |s| s.bg(p.hover))
                .child(div().min_w_0().truncate().child(text.clone()))
                .on_click(cx.listener(move |this, _, _, cx| this.click(line, text.clone(), cx)))
        });
        div()
            .id(i)
            .h(height)
            .flex()
            .items_center()
            .border_b_1()
            .border_color(p.divider)
            .when(line == self.at, |d| d.bg(Hsla { a: 0.10, ..p.accent }))
            .child(
                div()
                    .id("line")
                    .w(ui(LINE_NUMBER))
                    .flex_none()
                    .pr(ui(12.))
                    .text_right()
                    .text_color(p.text_tertiary)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(p.accent))
                    .child((line + 1).to_string())
                    .tooltip(|window, cx| tooltip("Ke baris ini di teks".into(), None, window, cx))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(TableEvent::GoTo(line)))),
            )
            .children(cells)
            .into_any_element()
    }

    fn render_bar(&self, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let separators = SEPARATORS.into_iter().enumerate().map(|(i, (c, label))| {
            choice(("separator", i), label, self.separator == Some(c), cx).min_w(ui(26.)).text_center().on_click(cx.listener(move |this, _, _, cx| {
                (this.separator, this.picked) = (Some(c), true);
                this.load(this.text.clone(), this.sign, cx);
            }))
        });
        let titles = self.has_titles();
        let kinds = [(None, "Semua"), (Some(Kind::Open), "Tanpa tanda")];
        let kinds = kinds.into_iter().chain(Status::ALL.into_iter().map(|s| (Some(Kind::Marked(s)), s.label())));
        let marked = self.only.is_some() || self.rows.iter().any(|r| matches!(r.kind, Kind::Marked(_)));
        let kinds: Vec<_> = kinds
            .enumerate()
            .filter(|_| marked)
            .map(|(i, (kind, label))| {
                choice(("table-kind", i), label, self.only == kind, cx).on_click(cx.listener(move |this, _, _, cx| {
                    this.only = kind;
                    this.lay_out(cx);
                }))
            })
            .collect();
        let line = || div().w(px(1.)).h(ui(14.)).mx(ui(4.)).flex_none().bg(p.divider);
        let told = if self.told.is_empty() { format!("{} baris", self.shown.len()).into() } else { self.told.clone() };
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(ui(2.))
            .px(ui(10.))
            .py(ui(5.))
            .border_b_1()
            .border_color(p.divider)
            .text_color(p.text_secondary)
            .child(div().pr(ui(6.)).child("Pemisah"))
            .children(separators)
            .child(line())
            .child(choice(("titles", 0), "Baris pertama judul", titles, cx).on_click(cx.listener(move |this, _, _, cx| {
                this.titles = Some(!titles);
                this.lay_out(cx);
            })))
            .when(marked, |d| d.child(line()).children(kinds))
            .child(div().flex_1().min_w(ui(8.)))
            .child(div().pr(ui(8.)).child(told))
            .child(button("table-close", "Kembali ke teks", false, true, cx).h(ui(24.)).on_click(cx.listener(|_, _, _, cx| cx.emit(TableEvent::Closed))))
    }
}

/// Neighbours differ; green, red and grey are the statuses'.
fn column_color(column: usize, dark: bool) -> Hsla {
    const DARK: [u32; 5] = [0x79c0ff, 0xffa657, 0xd2a8ff, 0x56d4dd, 0xff9bce];
    const LIGHT: [u32; 5] = [0x0550ae, 0x953800, 0x8250df, 0x1b7c83, 0xbf3989];
    rgb(if dark { DARK } else { LIGHT }[column % 5]).into()
}

impl Focusable for Table {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Table {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let (font, size) = {
            let f = &Theme::get(cx).fonts;
            (f.mono(FontWeight::NORMAL, FontStyle::Normal), px(f.mono_size + self.zoom))
        };
        let id = window.text_system().resolve_font(&font);
        let letter = window.text_system().ch_advance(id, size).unwrap_or(size * 0.6);
        let height = size * 1.75;
        let bar = self.render_bar(cx);
        let total = self.widths.iter().fold(ui(LINE_NUMBER), |sum, w| sum + letter * *w as f32 + ui(20.));
        let titles = (0..self.widths.len()).map(|column| {
            div()
                .id(("title", column))
                .w(letter * self.widths[column] as f32 + ui(20.))
                .flex_none()
                .h_full()
                .px(ui(10.))
                .flex()
                .items_center()
                .gap(ui(6.))
                .border_r_1()
                .border_color(p.divider)
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover).text_color(p.text))
                .child(div().min_w_0().truncate().child(self.title(column)))
                .child(icon(IconName::Copy, ui(12.), p.text_tertiary))
                .tooltip(|window, cx| tooltip("Salin kolom ini".into(), None, window, cx))
                .on_click(cx.listener(move |this, _, _, cx| this.copy_column(column, cx)))
        });
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .h(ui(30.))
            .border_b_1()
            .border_color(p.divider)
            .text_color(p.text_secondary)
            .font_weight(FontWeight::MEDIUM)
            .child(div().w(ui(LINE_NUMBER)).flex_none())
            .children(titles);
        let list = uniform_list("table-rows", self.shown.len(), cx.processor(move |this, range: Range<usize>, _, cx| range.map(|i| this.render_row(i, letter, height, cx)).collect()))
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .font(font)
            .text_size(size);
        let empty = self.shown.is_empty() && self.task.is_none();
        div()
            .id("table")
            .key_context("Table")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .flex()
            .flex_col()
            .text_size(ui(TEXT))
            .child(bar)
            .when(empty, |d| d.child(div().p(ui(24.)).text_color(p.text_secondary).child("Tidak ada baris untuk ditampilkan.")))
            .when(!empty, |d| {
                d.child(div().id("table-across").flex_1().min_h_0().overflow_x_scroll().child(div().h_full().w(total).min_w_full().flex().flex_col().child(head).child(list)))
            })
    }
}
