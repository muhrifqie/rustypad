//! What a search found, in a folder or in the open tabs, under the text: a click goes to the line.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::{TEXT, Theme, ui};
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::icon_button;

use crate::folder::{FileHits, LineHit};

const HEIGHT: f32 = 240.;
const ROW: f32 = 24.;

/// Where a line is.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    File(PathBuf),
    Tab(EntityId),
}

/// A heading, and its lines with the name of the text each is in.
pub type Group = (SharedString, Vec<(Arc<Target>, SharedString, LineHit)>);

enum Row {
    File { path: Arc<Target>, name: SharedString, dir: SharedString, count: usize },
    Line { path: Arc<Target>, hit: LineHit, text: SharedString, from: Option<SharedString> },
}

pub enum ResultsEvent {
    Open { target: Target, line: usize, range: Range<usize> },
    Closed,
}

#[derive(Default)]
pub struct Results {
    rows: Vec<Row>,
    title: SharedString,
    root: PathBuf,
    pub files: usize,
    pub matches: usize,
    /// Said in place of the two numbers.
    sum: Option<SharedString>,
    /// The line last opened.
    at: Option<usize>,
}

impl EventEmitter<ResultsEvent> for Results {}

impl Results {
    pub fn start(&mut self, text: &str, root: &Path, cx: &mut Context<Self>) {
        *self = Self { title: format!("Hasil untuk \"{text}\"").into(), root: root.to_path_buf(), ..Default::default() };
        cx.notify();
    }

    pub fn add(&mut self, found: FileHits, cx: &mut Context<Self>) {
        let name = found.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = found.path.parent().and_then(|d| d.strip_prefix(&self.root).ok()).map(|d| d.display().to_string()).unwrap_or_default();
        let path = Arc::new(Target::File(found.path));
        self.files += 1;
        self.matches += found.count;
        self.rows.push(Row::File { path: path.clone(), name: name.into(), dir: dir.into(), count: found.count });
        self.rows.extend(found.lines.into_iter().map(|hit| Row::Line { path: path.clone(), text: hit.text.clone().into(), hit, from: None }));
        cx.notify();
    }

    pub fn show_groups(&mut self, title: &'static str, sum: String, groups: Vec<Group>, cx: &mut Context<Self>) {
        *self = Self { title: title.into(), sum: Some(sum.into()), ..Default::default() };
        for (name, lines) in groups {
            let Some((first, ..)) = lines.first() else { continue };
            self.matches += lines.len();
            self.rows.push(Row::File { path: first.clone(), name, dir: SharedString::default(), count: lines.len() });
            self.rows.extend(lines.into_iter().map(|(path, from, hit)| Row::Line { path, text: hit.text.clone().into(), hit, from: Some(from) }));
        }
        cx.notify();
    }

    fn open(&mut self, row: usize, cx: &mut Context<Self>) {
        self.at = Some(row);
        let (path, line, range) = match &self.rows[row] {
            Row::File { path, .. } => match self.rows.get(row + 1) {
                Some(Row::Line { hit, .. }) => (path, hit.line, hit.range.clone()),
                _ => (path, 0, 0..0),
            },
            Row::Line { path, hit, .. } => (path, hit.line, hit.range.clone()),
        };
        cx.emit(ResultsEvent::Open { target: path.as_ref().clone(), line, range });
        cx.notify();
    }

    fn render_row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let fonts = &Theme::get(cx).fonts;
        let row = div()
            .id(i)
            .h(ui(ROW))
            .w_full()
            .px(ui(12.))
            .flex()
            .items_center()
            .gap(ui(8.))
            .cursor_pointer()
            .map(|d| if self.at == Some(i) { d.bg(Hsla { a: 0.12, ..p.accent }) } else { d.hover(move |s| s.bg(p.hover)) })
            .on_click(cx.listener(move |this, _, _, cx| this.open(i, cx)));
        match &self.rows[i] {
            Row::File { name, dir, count, .. } => row
                .child(icon(IconName::FileText, ui(12.), p.accent))
                .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(name.clone()))
                .child(div().flex_1().min_w_0().truncate().text_color(p.text_tertiary).child(dir.clone()))
                .child(div().flex_none().text_color(p.text_secondary).child(count.to_string())),
            Row::Line { hit, text, from, .. } => {
                let mark = HighlightStyle { color: Some(p.accent), font_weight: Some(FontWeight::BOLD), ..Default::default() };
                row.children(from.clone().map(|f| div().w(ui(150.)).flex_none().pl(ui(20.)).truncate().text_color(p.text_secondary).child(f))).child(div().w(ui(52.)).flex_none().text_right().text_color(p.text_tertiary).child((hit.line + 1).to_string())).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .font(fonts.mono(FontWeight::NORMAL, FontStyle::Normal))
                        .child(if crate::tab::veiled(cx) {
                            StyledText::new(crate::extras::cover(text))
                        } else {
                            StyledText::new(text.clone()).with_highlights(hit.marks.iter().map(|m| (m.clone(), mark)))
                        }),
                )
            }
        }
        .into_any_element()
    }
}

impl Render for Results {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let count = self.sum.clone().unwrap_or_else(|| format!("{} kecocokan di {} berkas", self.matches, self.files).into());
        div()
            .id("results")
            .h(ui(HEIGHT))
            .flex_none()
            .flex()
            .flex_col()
            .text_size(ui(TEXT))
            .border_t_1()
            .border_color(p.divider)
            .child(
                div()
                    .h(ui(32.))
                    .flex_none()
                    .pl(ui(12.))
                    .pr(ui(6.))
                    .flex()
                    .items_center()
                    .gap(ui(10.))
                    .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(self.title.clone()))
                    .child(div().flex_1().min_w_0().truncate().text_color(p.text_secondary).child(count))
                    .child(
                        icon_button("results-close", IconName::X)
                            .size(ui(24.))
                            .tooltip("Tutup hasil")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ResultsEvent::Closed))),
                    ),
            )
            .child(
                uniform_list("result-rows", self.rows.len(), cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.render_row(i, cx)).collect()))
                    .flex_1()
                    .min_h_0(),
            )
    }
}
