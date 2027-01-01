//! Two texts side by side in a tab, line by line, with what differs in colour. A side that is an open tab is followed
//! while it is edited.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_panes::PaneItem;
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::icon_button;
use inal_ui::{TEXT, Theme, ui};
use similar::DiffOp;

use crate::float;
use crate::history;
use crate::notes::Status;
use crate::tab::{EditorTab, status_color, veiled};

/// Equal lines left around a change when only changes are shown.
const AROUND: usize = 3;
/// A change further right than this is brought into view.
const LEAD: usize = 40;
/// How much of a long line is drawn.
const SHOWN: usize = 400;

pub enum Source {
    Tab(Entity<EditorTab>),
    Text { name: SharedString, text: String },
}

/// Lines by their number in the left and in the right text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Same(usize, usize),
    Changed(usize, usize),
    Gone(usize),
    New(usize),
    /// So many equal lines are not shown.
    Folded(usize),
}

pub enum CompareEvent {
    /// A line of a tab was clicked.
    GoTo { tab: Entity<EditorTab>, line: usize },
    /// The text is to go into the tab on the other side.
    Restore { tab: Entity<EditorTab>, text: String },
    OpenText(String),
}

struct Side {
    name: SharedString,
    tab: Option<WeakEntity<EditorTab>>,
    lines: Arc<Vec<SharedString>>,
}

pub struct Compare {
    sides: [Side; 2],
    /// The left one is a version from the history.
    version: Option<String>,
    all: Vec<Row>,
    rows: Vec<Row>,
    /// Where each run of differences begins, in `rows`.
    stops: Vec<usize>,
    at: Option<usize>,
    only_changes: bool,
    edits: [u64; 2],
    ready: bool,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    job: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<CompareEvent> for Compare {}

impl Focusable for Compare {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub fn rows(ops: &[DiffOp]) -> Vec<Row> {
    let mut rows = Vec::new();
    for op in ops {
        let (old, new) = (op.old_range(), op.new_range());
        let pair: fn(usize, usize) -> Row = if matches!(op, DiffOp::Equal { .. }) { Row::Same } else { Row::Changed };
        let both = old.len().min(new.len());
        rows.extend(old.clone().zip(new.clone()).map(|(a, b)| pair(a, b)));
        rows.extend(old.skip(both).map(Row::Gone));
        rows.extend(new.skip(both).map(Row::New));
    }
    rows
}

pub fn same(row: &Row) -> bool {
    matches!(row, Row::Same(..))
}

/// Without the equal lines that are far from a change.
pub fn folded(rows: &[Row]) -> Vec<Row> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let run = rows[i..].iter().take_while(|r| same(r)).count();
        let head = if i == 0 { 0 } else { AROUND };
        let tail = if i + run == rows.len() { 0 } else { AROUND };
        if run > head + tail + 1 {
            out.extend(&rows[i..i + head]);
            out.push(Row::Folded(run - head - tail));
            out.extend(&rows[i + run - tail..i + run]);
        } else {
            out.extend(&rows[i..i + run]);
        }
        i += run;
        while i < rows.len() && !same(&rows[i]) {
            out.push(rows[i]);
            i += 1;
        }
    }
    out
}

/// What is different between two lines: everything but their common beginning and end.
fn inner(a: &str, b: &str) -> (Range<usize>, Range<usize>) {
    let start: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(c, _)| c.len_utf8()).sum();
    let end: usize = a[start..].chars().rev().zip(b[start..].chars().rev()).take_while(|(x, y)| x == y).map(|(c, _)| c.len_utf8()).sum();
    (start..a.len() - end, start..b.len() - end)
}

/// The part of the line that is drawn and where `mark` is in it. A change far to the right moves to the left.
fn part(line: &str, mark: Range<usize>) -> (String, Range<usize>) {
    let before = line[..mark.start].chars().count();
    let skip = if before > LEAD * 2 { before - LEAD } else { 0 };
    let from = line.char_indices().nth(skip).map_or(line.len(), |(i, _)| i);
    let to = line[from..].char_indices().nth(SHOWN).map_or(line.len(), |(i, _)| from + i);
    let lead = if skip > 0 { "…" } else { "" };
    let place = |at: usize| at.clamp(from, to) - from + lead.len();
    (format!("{lead}{}", &line[from..to]), place(mark.start)..place(mark.end))
}

impl Compare {
    pub fn new(left: Source, right: Source, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let version = match (&left, &right) {
            (Source::Text { text, .. }, Source::Tab(_)) => Some(text.clone()),
            _ => None,
        };
        let mut subs = vec![cx.observe_global::<Theme>(|_, cx| cx.notify())];
        let sides = [left, right].map(|s| match s {
            Source::Tab(tab) => {
                subs.push(cx.observe_in(&tab, window, |this, _, _, cx| this.follow(cx)));
                Side { name: tab.read(cx).title(), tab: Some(tab.downgrade()), lines: Arc::new(lines(&tab.read(cx).state.read(cx).text().to_string())) }
            }
            Source::Text { name, text } => Side { name, tab: None, lines: Arc::new(lines(&text)) },
        });
        let mut this = Self {
            sides,
            version,
            all: Vec::new(),
            rows: Vec::new(),
            stops: Vec::new(),
            at: None,
            only_changes: false,
            edits: [0; 2],
            ready: false,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            job: None,
            _subs: subs,
        };
        this.edits = this.now(cx);
        this.run(Duration::ZERO, cx);
        this
    }

    fn now(&self, cx: &App) -> [u64; 2] {
        std::array::from_fn(|i| self.tab(i).map_or(self.edits[i], |t| t.read(cx).edits()))
    }

    fn tab(&self, side: usize) -> Option<Entity<EditorTab>> {
        self.sides[side].tab.as_ref()?.upgrade()
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        for side in 0..2 {
            if let Some(tab) = self.tab(side) {
                self.sides[side].name = tab.read(cx).title();
            }
        }
        let now = self.now(cx);
        if now != self.edits {
            self.edits = now;
            self.run(Duration::from_millis(250), cx);
        }
        cx.notify();
    }

    /// Compares on a background thread.
    fn run(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.job = Some(cx.spawn(async move |this, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let Ok((ropes, old)) = this.update(cx, |this, cx| {
                let ropes: [_; 2] = std::array::from_fn(|i| this.tab(i).map(|t| t.read(cx).state.read(cx).text().clone()));
                (ropes, [this.sides[0].lines.clone(), this.sides[1].lines.clone()])
            }) else {
                return;
            };
            let job = cx.background_executor().spawn(async move {
                let mut old = old.into_iter();
                let sides = ropes.map(|rope| {
                    let was = old.next().unwrap_or_default();
                    rope.map_or(was, |r| Arc::new(lines(&r.to_string())))
                });
                let all = rows(&history::compare(&sides[0], &sides[1]));
                (sides, all)
            });
            let ([left, right], all) = job.await;
            let _ = this.update(cx, |this, cx| {
                (this.sides[0].lines, this.sides[1].lines) = (left, right);
                this.all = all;
                let first = !std::mem::replace(&mut this.ready, true);
                this.lay_out(cx);
                if first {
                    this.step(1, cx);
                }
            });
        }));
    }

    fn lay_out(&mut self, cx: &mut Context<Self>) {
        self.rows = if self.only_changes { folded(&self.all) } else { self.all.clone() };
        let quiet = |r: &Row| matches!(r, Row::Same(..) | Row::Folded(_));
        self.stops = (0..self.rows.len()).filter(|i| !quiet(&self.rows[*i]) && (*i == 0 || quiet(&self.rows[*i - 1]))).collect();
        self.at = self.at.filter(|i| *i < self.stops.len());
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let n = self.stops.len() as isize;
        if n > 0 {
            let at = self.at.map_or(if by > 0 { 0 } else { n - 1 }, |i| (i as isize + by).rem_euclid(n));
            self.at = Some(at as usize);
            self.scroll.scroll_to_item(self.stops[at as usize], ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// Changed, only left, only right.
    pub fn counts(&self) -> [usize; 3] {
        self.all.iter().fold([0; 3], |mut n, r| {
            match r {
                Row::Changed(..) => n[0] += 1,
                Row::Gone(_) => n[1] += 1,
                Row::New(_) => n[2] += 1,
                _ => {}
            }
            n
        })
    }

    fn title(&self) -> SharedString {
        format!("{} ↔ {}", self.sides[0].name, self.sides[1].name).into()
    }

    fn click(&mut self, side: usize, line: usize, cx: &mut Context<Self>) {
        if let Some(tab) = self.tab(side) {
            cx.emit(CompareEvent::GoTo { tab, line });
        }
    }

    fn cell(&self, row: usize, side: usize, line: Option<usize>, mark: Option<Range<usize>>, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::get(cx);
        let p = *theme.palette();
        let color = if side == 0 { p.danger } else { status_color(Status::Active, p.dark) };
        let quiet = matches!(self.rows[row], Row::Same(..));
        let Some(line) = line else {
            return div().flex_1().min_w_0().h_full().bg(p.hover).into_any_element();
        };
        let text = self.sides[side].lines.get(line).cloned().unwrap_or_default();
        let (shown, mark) = if veiled(cx) {
            let (shown, _) = part(&crate::extras::cover(&text), 0..0);
            (shown, 0..0)
        } else {
            part(&text, mark.unwrap_or(0..0))
        };
        let strong = HighlightStyle { background_color: Some(Hsla { a: 0.34, ..color }), ..Default::default() };
        let marks: Vec<_> = (!mark.is_empty()).then_some((mark, strong)).into_iter().collect();
        div()
            .id(("compare-cell", row * 2 + side))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .when(!quiet, |d| d.bg(Hsla { a: 0.11, ..color }))
            .when(self.sides[side].tab.is_some(), |d| d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.click(side, line, cx))))
            .child(div().w(ui(52.)).pr(ui(12.)).flex_none().text_right().text_color(if quiet { p.text_tertiary } else { color }).child((line + 1).to_string()))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(StyledText::new(shown).with_highlights(marks)))
            .into_any_element()
    }

    fn render_row(&self, i: usize, high: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let line = div().w_full().h(high).flex();
        let (left, right, marks) = match self.rows[i] {
            Row::Folded(n) => {
                return line.items_center().justify_center().bg(p.hover).text_color(p.text_secondary).child(format!("{n} baris sama")).into_any_element();
            }
            Row::Same(a, b) => (Some(a), Some(b), (None, None)),
            Row::Changed(a, b) => {
                let (l, r) = (&self.sides[0].lines, &self.sides[1].lines);
                let (x, y) = l.get(a).zip(r.get(b)).map(|(l, r)| inner(l, r)).unwrap_or_default();
                (Some(a), Some(b), (Some(x), Some(y)))
            }
            Row::Gone(a) => (Some(a), None, (None, None)),
            Row::New(b) => (None, Some(b), (None, None)),
        };
        let here = self.at.and_then(|at| self.stops.get(at)) == Some(&i);
        line.relative()
            .child(self.cell(i, 0, left, marks.0, cx))
            .child(div().w(px(1.)).h_full().flex_none().bg(p.divider))
            .child(self.cell(i, 1, right, marks.1, cx))
            .when(here, |d| d.child(div().absolute().left_0().top_0().bottom_0().w(ui(3.)).bg(p.accent)))
            .into_any_element()
    }

    fn summary(&self) -> String {
        let [changed, gone, new] = self.counts();
        if !self.ready {
            return "Membandingkan…".into();
        }
        if changed + gone + new == 0 {
            return "Isinya sama persis".into();
        }
        let parts = [(changed, "berubah"), (gone, "hanya di kiri"), (new, "hanya di kanan")];
        parts.iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} baris {what}")).collect::<Vec<_>>().join(" · ")
    }
}

fn lines(text: &str) -> Vec<SharedString> {
    text.split('\n').map(|l| l.trim_end_matches('\r').to_string().into()).collect()
}

impl Render for Compare {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        let (p, fonts, paper) = (*theme.palette(), theme.fonts.clone(), theme.terminal_background());
        let high = px((fonts.mono_size * fonts.line_height).ceil());
        let some = !self.stops.is_empty();
        let place = self.at.map(|at| format!("{} dari {}", at + 1, self.stops.len()));
        let differs = self.ready && self.counts() != [0; 3];
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(ui(8.))
            .h(ui(40.))
            .px(ui(12.))
            .border_b_1()
            .border_color(p.divider)
            .child(div().flex_1().min_w_0().truncate().text_color(if differs { p.text } else { p.text_secondary }).child(self.summary()))
            .children(self.version.clone().filter(|_| differs).map(|text| {
                let copy = text.clone();
                div()
                    .flex()
                    .flex_none()
                    .gap(ui(8.))
                    .child(float::button("compare-open", "Buka di tab baru", false, true, cx).on_click(cx.listener(move |_, _, _, cx| cx.emit(CompareEvent::OpenText(copy.clone())))))
                    .child(float::button("compare-restore", "Pulihkan versi ini", true, true, cx).on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(tab) = this.tab(1) {
                            cx.emit(CompareEvent::Restore { tab, text: text.clone() });
                        }
                    })))
            }))
            .child(float::checkbox("compare-only", "Hanya yang beda", self.only_changes, cx).on_click(cx.listener(|this, _, _, cx| {
                this.only_changes ^= true;
                this.at = None;
                this.lay_out(cx);
                this.step(1, cx);
            })))
            .children(place.map(|t| div().flex_none().text_color(p.text_secondary).child(t)))
            .child(icon_button("compare-prev", IconName::ArrowUp).tooltip("Beda sebelumnya").disabled(!some).on_click(cx.listener(|this, _, _, cx| this.step(-1, cx))))
            .child(icon_button("compare-next", IconName::ArrowDown).tooltip("Beda berikutnya").disabled(!some).on_click(cx.listener(|this, _, _, cx| this.step(1, cx))));
        let names = div().flex().flex_none().h(ui(30.)).border_b_1().border_color(p.divider).children(self.sides.iter().enumerate().map(|(i, side)| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(ui(7.))
                .px(ui(12.))
                .when(i == 1, |d| d.border_l_1().border_color(p.divider))
                .child(icon(IconName::FileText, ui(12.), p.text_secondary))
                .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(side.name.clone()))
        }));
        div()
            .id("compare")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(paper)
            .text_size(ui(TEXT))
            .text_color(p.text)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| match e.keystroke.key.as_str() {
                "down" | "j" if !e.keystroke.modifiers.modified() => this.step(1, cx),
                "up" | "k" if !e.keystroke.modifiers.modified() => this.step(-1, cx),
                _ => {}
            }))
            .child(head)
            .child(names)
            .child(
                div().flex_1().min_h_0().font(fonts.mono(FontWeight::NORMAL, FontStyle::Normal)).text_size(px(fonts.mono_size)).child(
                    uniform_list("compare-rows", self.rows.len(), cx.processor(move |this, range: Range<usize>, _, cx| range.map(|i| this.render_row(i, high, cx)).collect()))
                        .size_full()
                        .track_scroll(&self.scroll),
                ),
            )
    }
}

/// The comparison as the pane group shows it.
pub struct CompareItem(pub Entity<Compare>);

impl PaneItem for CompareItem {
    fn view(&self) -> AnyView {
        self.0.clone().into()
    }

    fn title(&self, cx: &App) -> SharedString {
        self.0.read(cx).title()
    }

    fn icon(&self, _: &App) -> Option<SharedString> {
        Some(IconName::Columns2.path())
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.0.read(cx).focus_handle(cx)
    }

    fn persist_id(&self, _: &App) -> Option<String> {
        Some(self.0.entity_id().as_u64().to_string())
    }
}

#[cfg(test)]
mod compare_tests {
    use super::{Row, folded, inner, lines, part, rows};
    use crate::history;

    fn of(a: &str, b: &str) -> Vec<Row> {
        rows(&history::compare(&lines(a), &lines(b)))
    }

    #[test]
    fn pairs_the_lines() {
        use Row::*;
        assert_eq!(of("a\nb\nc", "a\nx\nc\nd"), [Same(0, 0), Changed(1, 1), Same(2, 2), New(3)]);
        assert_eq!(of("a\nb\nc", "a\nc"), [Same(0, 0), Gone(1), Same(2, 1)]);
        assert_eq!(of("a\r\nb", "a\nb"), [Same(0, 0), Same(1, 1)]);
    }

    #[test]
    fn folds_what_is_equal() {
        let long: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        let (a, mut b) = (long.join("\n"), long);
        b[10] = "x".into();
        let rows = folded(&of(&a, &b.join("\n")));
        assert_eq!((rows[0], rows.len(), rows[4], rows[8]), (Row::Folded(7), 9, Row::Changed(10, 10), Row::Folded(6)));
    }

    #[test]
    fn marks_what_changed_in_a_line() {
        assert_eq!(inner("a@x|lama!", "a@x|baru!"), (4..8, 4..8));
        assert_eq!(inner("aaa", "aa"), (2..3, 2..2));
        assert_eq!(inner("é1", "é2"), (2..3, 2..3));
        let far = format!("{}lama", "é".repeat(100));
        let (shown, mark) = part(&far, 200..204);
        assert_eq!((&shown[mark], shown.chars().count()), ("lama", 45));
        assert_eq!(part("abc", 1..2), ("abc".into(), 1..2));
    }
}
