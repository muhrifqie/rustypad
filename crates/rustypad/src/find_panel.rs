//! The find window: find, replace, and both in the files of a folder.

use std::path::PathBuf;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{IndentInline, Input, InputEvent, InputState, OutdentInline};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::Theme;
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::{icon_button, tooltip};

use crate::find::{Mode, Options, Query, Replacement, Step};
use crate::float::{self, Float, Floating, button, choice};
use crate::folder::Filter;
use crate::tab::EditorTab;

const WIDTH: f32 = 460.;
const ROW: f32 = 30.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Find,
    Replace,
    Folder,
}

const PAGES: [(Page, &str); 3] = [(Page::Find, "Cari"), (Page::Replace, "Ganti"), (Page::Folder, "Cari di folder")];

/// What the window asks of the workspace; the open text it searches itself.
pub enum FindEvent {
    Closed,
    /// The choices changed: remember them.
    Options,
    PickFolder,
    Scan(Search),
    Replace(Search, Replacement),
    Stop,
}

pub struct Search {
    pub text: String,
    pub query: Query,
    pub dir: PathBuf,
    pub filter: Filter,
    pub subfolders: bool,
    pub hidden: bool,
}

pub struct FindPanel {
    pub page: Page,
    pub options: Options,
    find: Entity<InputState>,
    with: Entity<InputState>,
    filter: Entity<InputState>,
    folder: Entity<InputState>,
    /// The tab in front.
    tab: Option<WeakEntity<EditorTab>>,
    /// Why the search text can't be used.
    wrong: Option<String>,
    /// How the folder search is doing.
    folder_note: String,
    pub scanning: bool,
    float: Float,
    _tab_sub: Option<Subscription>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<FindEvent> for FindPanel {}

impl FindPanel {
    pub fn new(options: Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut input = |hint: &'static str, value: String, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(value))
        };
        let find = input("Cari", String::new(), cx);
        let with = input("Ganti dengan", String::new(), cx);
        let filter = input("Semua berkas, mis. *.txt !node_modules", options.filter.clone(), cx);
        let folder = input("Folder", options.folder.as_ref().map(|f| f.display().to_string()).unwrap_or_default(), cx);
        let subs = vec![
            cx.subscribe_in(&find, window, |this, _, e: &InputEvent, _, cx| match e {
                InputEvent::Change => this.search(true, cx),
                InputEvent::PressEnter { shift, .. } => this.enter(*shift, cx),
                _ => cx.notify(),
            }),
            cx.subscribe_in(&with, window, |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } if this.page == Page::Replace => this.replace_one(window, cx),
                _ => cx.notify(),
            }),
            cx.subscribe(&filter, Self::folder_field),
            cx.subscribe(&folder, Self::folder_field),
            cx.observe_global::<Theme>(|_, cx| cx.notify()),
        ];
        Self {
            page: Page::Find,
            options,
            find,
            with,
            filter,
            folder,
            tab: None,
            wrong: None,
            folder_note: String::new(),
            scanning: false,
            float: Float::default(),
            _tab_sub: None,
            _subs: subs,
        }
    }

    fn folder_field(&mut self, _: Entity<InputState>, e: &InputEvent, cx: &mut Context<Self>) {
        match e {
            InputEvent::Change => {
                self.options.filter = self.filter.read(cx).value().to_string();
                let folder = self.folder.read(cx).value().trim().trim_matches('"').to_string();
                self.options.folder = (!folder.is_empty()).then(|| folder.into());
                cx.emit(FindEvent::Options);
            }
            InputEvent::PressEnter { .. } => self.enter(false, cx),
            _ => {}
        }
        cx.notify();
    }

    /// Opens (or comes back) on `page`, with the selected text to search for.
    pub fn open(&mut self, page: Page, selected: Option<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        if let Some(text) = selected.filter(|t| !t.is_empty() && !t.contains('\n')) {
            self.find.update(cx, |i, cx| i.set_value(text, window, cx));
        }
        self.find.update(cx, |i, cx| {
            i.focus(window, cx);
            i.select_all(window, cx);
        });
        self.search(false, cx);
    }

    /// The tab in front changed.
    pub fn set_tab(&mut self, tab: Option<Entity<EditorTab>>, cx: &mut Context<Self>) {
        let old = self.tab.as_ref().and_then(WeakEntity::upgrade);
        if old == tab && tab.is_some() {
            return;
        }
        if let Some(old) = old {
            old.update(cx, |t, cx| t.hide_matches(cx));
        }
        self._tab_sub = tab.as_ref().map(|t| cx.observe(t, |_, _, cx| cx.notify()));
        self.tab = tab.as_ref().map(Entity::downgrade);
        self.search(false, cx);
    }

    pub fn replace_in_folder(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.folder_search(cx) {
            let with = self.replacement(cx);
            cx.emit(FindEvent::Replace(s, with));
        }
    }

    /// Lets go of the tab: the window closes.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = self.tab(cx) {
            t.update(cx, |t, cx| t.hide_matches(cx));
        }
        self.tab = None;
        self._tab_sub = None;
    }

    pub fn set_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let text = folder.display().to_string();
        self.options.folder = Some(folder);
        self.folder.update(cx, |i, cx| i.set_value(text, window, cx));
        cx.emit(FindEvent::Options);
        cx.notify();
    }

    pub fn set_folder_note(&mut self, note: String, scanning: bool, cx: &mut Context<Self>) {
        self.folder_note = note;
        self.scanning = scanning;
        cx.notify();
    }

    fn tab(&self, _: &App) -> Option<Entity<EditorTab>> {
        self.tab.as_ref()?.upgrade()
    }

    fn query(&self, cx: &App) -> Result<Option<Query>, String> {
        Query::new(&self.find.read(cx).value(), &self.options)
    }

    fn replacement(&self, cx: &App) -> Replacement {
        Replacement::new(&self.with.read(cx).value(), self.options.mode)
    }

    fn search(&mut self, go: bool, cx: &mut Context<Self>) {
        let query = self.query(cx);
        self.wrong = query.as_ref().err().cloned();
        let query = query.ok().flatten();
        // (searching a folder leaves the caret in the text where it is)
        let go = go && self.page != Page::Folder;
        if let Some(t) = self.tab(cx) {
            t.update(cx, |t, cx| t.set_query(query, true, go, cx));
        }
        cx.notify();
    }

    fn enter(&mut self, back: bool, cx: &mut Context<Self>) {
        if self.page == Page::Folder { self.scan(cx) } else { self.step(if back { Step::Prev } else { Step::Next }, cx) }
    }

    fn step(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some(t) = self.tab(cx) {
            t.update(cx, |t, cx| t.find_step(step, cx));
        }
    }

    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let with = self.replacement(cx);
        if let Some(t) = self.tab(cx) {
            t.update(cx, |t, cx| t.replace_one(&with, window, cx));
        }
    }

    pub fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let with = self.replacement(cx);
        if let (Some(t), Ok(Some(query))) = (self.tab(cx), self.query(cx)) {
            t.update(cx, |t, cx| t.replace_all(&query, &with, window, cx));
        }
    }

    fn folder_search(&self, cx: &App) -> Option<Search> {
        Some(Search {
            text: self.find.read(cx).value().to_string(),
            query: self.query(cx).ok()??,
            dir: self.options.folder.clone()?,
            filter: Filter::parse(&self.options.filter),
            subfolders: self.options.subfolders,
            hidden: self.options.hidden,
        })
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.folder_search(cx) {
            cx.emit(FindEvent::Scan(s));
        }
    }

    fn change(&mut self, f: impl FnOnce(&mut Options), cx: &mut Context<Self>) {
        f(&mut self.options);
        cx.emit(FindEvent::Options);
        self.search(true, cx);
    }

    fn swap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (a, b) = (self.find.read(cx).value(), self.with.read(cx).value());
        self.find.update(cx, |i, cx| i.set_value(b, window, cx));
        self.with.update(cx, |i, cx| i.set_value(a, window, cx));
        self.search(true, cx);
    }

    fn fields(&self) -> Vec<&Entity<InputState>> {
        match self.page {
            Page::Find => vec![&self.find],
            Page::Replace => vec![&self.find, &self.with],
            Page::Folder => vec![&self.find, &self.with, &self.filter, &self.folder],
        }
    }

    fn next_field(&self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let fields = self.fields();
        let here = fields.iter().position(|f| f.read(cx).focus_handle(cx).is_focused(window)).unwrap_or(0);
        let next = (here as isize + by).rem_euclid(fields.len() as isize) as usize;
        fields[next].read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn status(&self, cx: &App) -> (String, bool) {
        if let Some(wrong) = &self.wrong {
            return (wrong.clone(), true);
        }
        if self.page == Page::Folder {
            return (self.folder_note.clone(), false);
        }
        let Some(tab) = self.tab(cx) else { return Default::default() };
        let tab = tab.read(cx);
        match tab.matches(cx) {
            None => Default::default(),
            Some((0, _)) if tab.is_searching() => ("Mencari…".into(), false),
            Some((0, _)) => ("Tidak ada".into(), true),
            Some((n, Some(i))) => (format!("{i} dari {n}"), false),
            Some((n, None)) => (format!("{n} kecocokan"), false),
        }
    }

    fn field(&self, input: &Entity<InputState>, wrong: bool, window: &Window, cx: &App) -> Div {
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        float::field(focused, wrong, cx)
            .h(px(ROW))
            .pr(px(3.))
            .child(div().flex_1().min_w_0().child(Input::new(input).small().appearance(false).bordered(false).focus_bordered(false).w_full().text_size(px(13.))))
    }

    /// A small switch inside the search field.
    fn switch(&self, id: &'static str, face: impl IntoElement, on: bool, tip: &'static str, turn: fn(&mut Options), cx: &mut Context<Self>) -> Stateful<Div> {
        let p = *Theme::get(cx).palette();
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .min_w(px(24.))
            .h(px(22.))
            .px(px(4.))
            .rounded(px(4.))
            .cursor_pointer()
            .text_size(px(12.))
            .map(|d| {
                if on {
                    d.bg(Hsla { a: 0.16, ..p.accent }).text_color(p.accent)
                } else {
                    d.text_color(p.text_secondary).hover(move |s| s.bg(p.hover).text_color(p.text))
                }
            })
            .child(face)
            .tooltip(move |window, cx| tooltip(tip.into(), None, window, cx))
            // the keyboard stays in the field
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |this, _, _, cx| this.change(turn, cx)))
    }
}

impl Floating for FindPanel {
    fn float(&mut self) -> &mut Float {
        &mut self.float
    }

    fn close(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(FindEvent::Closed);
    }
}

impl Focusable for FindPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.find.read(cx).focus_handle(cx)
    }
}

impl Render for FindPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let (o, page) = (self.options.clone(), self.page);
        let (status, bad) = self.status(cx);
        let ready = self.wrong.is_none() && !self.find.read(cx).value().is_empty();
        let some = ready && self.tab(cx).and_then(|t| t.read(cx).matches(cx)).is_some_and(|(n, _)| n > 0);
        let folder_ready = ready && o.folder.is_some() && !self.scanning;
        let used = self.fields().iter().any(|f| f.read(cx).focus_handle(cx).is_focused(window));

        let tabs = PAGES.into_iter().enumerate().fold(div().flex().flex_none().gap(px(1.)), |d, (i, (to, label))| {
            d.child(
                choice(("find-page", i), label, page == to, cx)
                    .h(px(24.))
                    .px(px(8.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| this.open(to, None, window, cx))),
            )
        });
        // a short count sits beside the tabs; what needs room (a wrong expression, a folder's result) gets a line
        let long = self.wrong.is_some() || page == Page::Folder;
        let count = (!long).then(|| status.clone()).unwrap_or_default();
        let note = div().flex_1().min_w_0().truncate().text_color(if bad { p.danger } else { p.text_secondary });
        let header = div().flex().flex_1().min_w_0().items_center().gap(px(8.)).child(tabs).child(note.text_right().child(count)).child(
            icon_button("find-dim", if o.see_through { IconName::EyeOff } else { IconName::Eye })
                .size(px(26.))
                .active(o.see_through)
                .tooltip("Tembus pandang saat tidak dipakai")
                .on_click(cx.listener(|this, _, _, cx| this.change(|o| o.see_through ^= true, cx))),
        );

        let small = |id: &'static str, icon: IconName, tip: &'static str| icon_button(id, icon).size(px(28.)).tooltip(tip);
        let line = || div().flex().items_center().gap(px(4.));
        let case = icon(IconName::CaseSensitive, px(16.), if o.match_case { p.accent } else { p.text_secondary });
        let word = icon(IconName::WholeWord, px(16.), if o.whole_word { p.accent } else { p.text_secondary });
        let find = self
            .field(&self.find, self.wrong.is_some(), window, cx)
            .gap(px(1.))
            .child(self.switch("o-case", case, o.match_case, "Bedakan huruf besar/kecil", |o| o.match_case ^= true, cx))
            .child(self.switch("o-word", word, o.whole_word, "Kata utuh", |o| o.whole_word ^= true, cx))
            .child(self.switch("o-extended", "\\n", o.mode == Mode::Extended, "Extended: \\n, \\t, \\x41", |o| o.mode = if o.mode == Mode::Extended { Mode::Normal } else { Mode::Extended }, cx))
            .child(self.switch("o-regex", ".*", o.mode == Mode::Regex, "Regex", |o| o.mode = if o.mode == Mode::Regex { Mode::Normal } else { Mode::Regex }, cx))
            .when(o.mode == Mode::Regex, |d| {
                d.child(self.switch("o-dot", "(?s)", o.dot_newline, "Titik juga cocok dengan baris baru", |o| o.dot_newline ^= true, cx))
            });
        let with = self
            .field(&self.with, false, window, cx)
            .child(small("find-swap", IconName::ArrowUpDown, "Tukar isi Cari dan Ganti").size(px(22.)).on_click(cx.listener(|this, _, window, cx| this.swap(window, cx))));
        let fields = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(line().child(find).when(page != Page::Folder, |d| {
                d.child(small("do-prev", IconName::ArrowUp, "Sebelumnya (Shift+Enter)").disabled(!some).on_click(cx.listener(|this, _, _, cx| this.step(Step::Prev, cx))))
                    .child(small("do-next", IconName::ArrowDown, "Berikutnya (Enter)").disabled(!some).on_click(cx.listener(|this, _, _, cx| this.step(Step::Next, cx))))
            }))
            .when(page != Page::Find, |d| {
                d.child(line().child(with).when(page == Page::Replace, |d| {
                    d.child(button("do-replace", "Ganti", false, some, cx).h(px(ROW)).px(px(10.)).on_click(cx.listener(|this, _, window, cx| this.replace_one(window, cx))))
                        .child(button("do-all", "Semua", true, some, cx).h(px(ROW)).px(px(10.)).on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))))
                }))
            })
            .when(page == Page::Folder, |d| {
                let folder = self
                    .field(&self.folder, false, window, cx)
                    .child(small("find-folder", IconName::FolderOpen, "Pilih folder").size(px(22.)).on_click(cx.listener(|_, _, _, cx| cx.emit(FindEvent::PickFolder))));
                let filter = self
                    .field(&self.filter, false, window, cx)
                    .gap(px(1.))
                    .child(self.switch("o-sub", icon(IconName::Folder, px(15.), if o.subfolders { p.accent } else { p.text_secondary }), o.subfolders, "Termasuk subfolder", |o| o.subfolders ^= true, cx))
                    .child(self.switch("o-hidden", ".git", o.hidden, "Termasuk folder tersembunyi", |o| o.hidden ^= true, cx));
                d.child(folder).child(filter)
            });
        let note = div().flex_1().min_w_0().truncate().text_color(if bad { p.danger } else { p.text_secondary }).child(status);
        let foot = line().when(page == Page::Folder, |d| {
            if self.scanning {
                return d.child(button("do-stop", "Berhenti", false, true, cx).h(px(ROW)).on_click(cx.listener(|_, _, _, cx| cx.emit(FindEvent::Stop))));
            }
            d.child(button("do-folder-replace", "Ganti di berkas…", false, folder_ready, cx).h(px(ROW)).px(px(10.)).on_click(cx.listener(|this, _, _, cx| this.replace_in_folder(cx))))
                .child(button("do-scan", "Cari semua", true, folder_ready, cx).h(px(ROW)).px(px(10.)).on_click(cx.listener(|this, _, _, cx| this.scan(cx))))
        });
        let body = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(8.))
            .text_size(px(12.5))
            .child(fields)
            .when(long, |d| d.child(div().flex().items_center().gap(px(8.)).child(note).child(foot)))
            .into_any_element();
        let dim = o.see_through && !used;
        let card = float::card(self, "find-window", WIDTH, dim, header.into_any_element(), body, window, cx);
        div()
            .absolute()
            .top_0()
            .left_0()
            .on_action(cx.listener(|this, _: &IndentInline, window, cx| this.next_field(1, window, cx)))
            .on_action(cx.listener(|this, _: &OutdentInline, window, cx| this.next_field(-1, window, cx)))
            .child(card)
    }
}
