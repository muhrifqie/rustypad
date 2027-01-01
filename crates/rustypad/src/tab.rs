//! One open file: the editor, what the file looked like on disk, and the find bar over it.

use std::path::{Path, PathBuf};

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{
    Copy, Cut, Editor, EditorState, Escape, GutterStyle, IndentInline, Input, InputEvent, InputState, OutdentInline, Paste, Redo, Replace, Rope,
    Search, SelectAll, Undo,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_panes::{PaneItem, TabBadge};
use inal_ui::icons::IconName;
use inal_ui::widgets::icon_button;
use inal_ui::{Settings, Theme};

use crate::document::{self, Encoding, Format, Loaded, Stamp};
use crate::keys::{FindNext, FindPrev};
use crate::motion::unfold;

pub struct EditorTab {
    pub state: Entity<EditorState>,
    path: Option<PathBuf>,
    /// The number in "Tanpa judul 2", for a tab that has no file yet.
    number: usize,
    format: Format,
    /// The format the file on disk has.
    saved_format: Format,
    stamp: Option<Stamp>,
    /// The text as it is on disk. A rope shares its pieces, so this is not a second copy.
    saved: Rope,
    dirty: bool,
    find_input: Entity<InputState>,
    replace_input: Entity<InputState>,
    find_open: bool,
    replace_mode: bool,
    match_case: bool,
    whole_word: bool,
    _subs: Vec<Subscription>,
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
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                // the built-in panel is English only: `render_find` drives the same search
                .searchable(false)
                .folding(false)
                .auto_close(false)
                .soft_wrap(wrap)
                .line_number(numbers)
                .show_whitespaces(spaces)
                .default_value(text)
        });
        let find_input = cx.new(|cx| InputState::new(window, cx).placeholder("Cari"));
        let replace_input = cx.new(|cx| InputState::new(window, cx).placeholder("Ganti dengan"));
        let subs = vec![
            cx.subscribe(&state, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.refresh_dirty(cx);
                }
            }),
            // the caret moved: the status bar shows where it is
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.subscribe(&find_input, |this, _, e: &InputEvent, cx| match e {
                InputEvent::Change => this.run_query(cx),
                InputEvent::PressEnter { shift: true, .. } => this.find_step(false, cx),
                InputEvent::PressEnter { .. } => this.find_step(true, cx),
                _ => {}
            }),
            cx.subscribe_in(&replace_input, window, |this, _, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.replace_one(window, cx);
                }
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
            cx.observe_global::<Theme>(|_, cx| cx.notify()),
        ];
        let saved = state.read(cx).text().clone();
        Self {
            state,
            path,
            number,
            format,
            saved_format: format,
            stamp,
            saved,
            dirty: false,
            find_input,
            replace_input,
            find_open: false,
            replace_mode: false,
            match_case: false,
            whole_word: false,
            _subs: subs,
        }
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
                this.path = Some(path);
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

    // ---- find and replace ------------------------------------------------------------------------------------------

    pub fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = true;
        self.replace_mode = replace;
        let selected = self.state.read(cx).selected_value();
        self.find_input.update(cx, |i, cx| {
            if !selected.is_empty() && !selected.contains('\n') {
                i.set_value(selected, window, cx);
            }
            i.focus(window, cx);
            i.select_all(window, cx);
        });
        self.run_query(cx);
        cx.notify();
    }

    /// Hides the bar and leaves the match selected, ready to type over.
    pub fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = false;
        self.state.update(cx, |s, cx| {
            if let Some(range) = current_match(s) {
                s.set_selected_range(range, cx);
            }
            s.close_search(cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    fn run_query(&mut self, cx: &mut Context<Self>) {
        let query = self.find_input.read(cx).value().to_string();
        let (case_insensitive, whole_word) = (!self.match_case, self.whole_word);
        self.state.update(cx, |s, cx| {
            s.set_search_whole_word(whole_word, cx);
            s.set_search_query(query, case_insensitive, cx);
            if let Some(range) = current_match(s) {
                s.set_selected_range(range, cx);
            }
        });
        cx.notify();
    }

    pub fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| {
            let range = if forward { s.next_search_match(cx) } else { s.previous_search_match(cx) };
            if let Some(range) = range {
                s.set_selected_range(range, cx);
            }
        });
        cx.notify();
    }

    fn replace_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let with = self.replace_input.read(cx).value();
        self.state.update(cx, |s, cx| {
            if s.replace_current_search_match(&with, window, cx)
                && let Some(range) = current_match(s)
            {
                s.set_selected_range(range, cx);
            }
        });
        self.refresh_dirty(cx);
        cx.notify();
    }

    pub fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let with = self.replace_input.read(cx).value();
        self.state.update(cx, |s, cx| s.replace_all_search_matches(&with, window, cx));
        self.refresh_dirty(cx);
        cx.notify();
    }

    fn render_find(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let (label, none) = {
            let m = &self.state.read(cx).search_session().matcher;
            (m.label(), m.is_empty())
        };
        let asked = !self.find_input.read(cx).value().is_empty();
        let field = |input: &Entity<InputState>| {
            let focused = input.read(cx).focus_handle(cx).is_focused(window);
            div()
                .flex_1()
                .min_w_0()
                .h(px(28.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .border_1()
                .border_color(if focused { p.accent } else { p.border })
                .bg(p.tile_bg)
                .child(Input::new(input).small().appearance(false).bordered(false).focus_bordered(false).w_full())
        };
        let text_button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex_none()
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .border_1()
                .border_color(p.border)
                .bg(p.tile_bg)
                .text_color(if none { p.text_tertiary } else { p.text })
                .when(!none, |d| d.cursor_pointer().hover(move |s| s.bg(p.hover)).active(move |s| s.bg(p.pressed)))
                .child(label)
        };
        // both rows end in a block of this width, so the two fields line up
        const SIDE: f32 = 236.;
        div()
            .id("find-bar")
            .occlude()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(6.))
            .px(px(10.))
            .py(px(6.))
            .text_xs()
            .bg(p.bar_bg)
            .border_b_1()
            .border_color(p.divider)
            // Tab goes between the two fields instead of leaving the bar
            .on_action(cx.listener(|this, _: &IndentInline, window, cx| this.swap_field(window, cx)))
            .on_action(cx.listener(|this, _: &OutdentInline, window, cx| this.swap_field(window, cx)))
            .child(
                div().flex().items_center().gap(px(8.)).child(field(&self.find_input)).child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .w(px(SIDE))
                        .gap(px(2.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(if asked && none { p.danger } else { p.text_secondary })
                                .child(if asked && none { "Tidak ada".to_string() } else { label }),
                        )
                        .child(icon_button("find-case", IconName::CaseSensitive).tooltip("Bedakan huruf besar/kecil").active(self.match_case).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.match_case = !this.match_case;
                                this.run_query(cx);
                            }),
                        ))
                        .child(icon_button("find-word", IconName::WholeWord).tooltip("Kata utuh").active(self.whole_word).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.whole_word = !this.whole_word;
                                this.run_query(cx);
                            },
                        )))
                        .child(
                            icon_button("find-prev", IconName::ChevronUp)
                                .tooltip("Sebelumnya")
                                .keys("shift-f3")
                                .disabled(none)
                                .on_click(cx.listener(|this, _, _, cx| this.find_step(false, cx))),
                        )
                        .child(
                            icon_button("find-next", IconName::ChevronDown)
                                .tooltip("Berikutnya")
                                .keys("f3")
                                .disabled(none)
                                .on_click(cx.listener(|this, _, _, cx| this.find_step(true, cx))),
                        )
                        .child(
                            icon_button("find-replace", IconName::Replace)
                                .tooltip("Ganti")
                                .keys("ctrl-h")
                                .active(self.replace_mode)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.replace_mode = !this.replace_mode;
                                    cx.notify();
                                })),
                        )
                        .child(
                            icon_button("find-close", IconName::X)
                                .tooltip("Tutup")
                                .keys("escape")
                                .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
                        ),
                ),
            )
            .when(self.replace_mode, |d| {
                d.child(
                    div().flex().items_center().gap(px(8.)).child(field(&self.replace_input)).child(
                        div()
                            .flex()
                            .flex_none()
                            .w(px(SIDE))
                            .gap(px(6.))
                            .child(text_button("replace-one", "Ganti").on_click(cx.listener(|this, _, window, cx| this.replace_one(window, cx))))
                            .child(
                                text_button("replace-all", "Ganti semua")
                                    .on_click(cx.listener(|this, _, window, cx| this.replace_all(window, cx))),
                            ),
                    ),
                )
            })
            .into_any_element()
    }

    fn swap_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.replace_mode {
            return;
        }
        let find = self.find_input.read(cx).focus_handle(cx);
        let next = if find.is_focused(window) { self.replace_input.read(cx).focus_handle(cx) } else { find };
        next.focus(window, cx);
        cx.notify();
    }
}

fn current_match(s: &EditorState) -> Option<std::ops::Range<usize>> {
    let m = &s.search_session().matcher;
    m.current().and_then(|i| m.matched_ranges().get(i).cloned())
}

impl Focusable for EditorTab {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).focus_handle(cx)
    }
}

impl Render for EditorTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let find = self.find_open.then(|| {
            let bar = self.render_find(window, cx);
            unfold(("find", self.replace_mode as usize), bar, if self.replace_mode { 75. } else { 41. }, cx)
        });
        let theme = Theme::get(cx);
        let fonts = &theme.fonts;
        let p = theme.palette();
        let gutter = GutterStyle::default().with_gap(px(14.)).with_line_number_color(p.text_tertiary).with_active_line_number_color(p.accent);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.terminal_background())
            .on_action(cx.listener(|this, _: &Search, window, cx| this.open_find(false, window, cx)))
            .on_action(cx.listener(|this, _: &Replace, window, cx| this.open_find(true, window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| this.find_step(true, cx)))
            .on_action(cx.listener(|this, _: &FindPrev, _, cx| this.find_step(false, cx)))
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.find_open {
                    this.close_find(window, cx);
                }
            }))
            .when_some(find, |d, f| d.child(f))
            .child(
                div().flex_1().min_h_0().child(
                    Editor::new(&self.state)
                        .appearance(false)
                        .bordered(false)
                        .h(relative(1.))
                        .gutter_style(gutter)
                        .font(fonts.mono(FontWeight::NORMAL, FontStyle::Normal))
                        .text_size(px(fonts.mono_size))
                        .line_height(relative(fonts.line_height))
                        .context_menu(|menu, _, _| {
                            menu.menu("Urungkan", Box::new(Undo))
                                .menu("Ulangi", Box::new(Redo))
                                .separator()
                                .menu("Potong", Box::new(Cut))
                                .menu("Salin", Box::new(Copy))
                                .menu("Tempel", Box::new(Paste))
                                .separator()
                                .menu("Pilih semua", Box::new(SelectAll))
                        }),
                ),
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
