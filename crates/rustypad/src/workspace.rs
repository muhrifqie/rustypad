//! The window: title bar, tabs, status bar, and everything that touches files. Nothing here waits for the disk on the UI
//! thread.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::component::TitleBar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_panes::{ItemId, PaneGroup, PaneGroupEvent, PaneId};
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::icon_button;
use inal_ui::{Settings, SettingsError, Theme};

use crate::document::{self, Stamp};
use crate::glass::{Glass, Poll};
use crate::keys;
use crate::state::{Rect, SavedWindow, State};
use crate::tab::{EditorTab, SaveNote, TabItem};

pub const LOGO: &str = "rustypad/icon.svg";

const STATUS_HEIGHT: f32 = 24.;
const TITLE_LEFT_PAD: f32 = 12.;
const CAPTION_BUTTONS_W: f32 = 3. * 34.;
const DEFAULT_FONT_SIZE: f32 = 13.;

/// What happens once a file is saved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum After {
    Stay,
    CloseTab(PaneId, ItemId),
    Quit,
}

/// A question over the window; the keyboard is its until it is answered.
pub(crate) enum Question {
    CloseTab { pane: PaneId, item: ItemId, tab: Entity<EditorTab> },
    Quit,
    /// The file changed on disk since it was read.
    Overwrite { tab: Entity<EditorTab>, after: After },
}

pub(crate) struct Toast {
    id: u64,
    title: SharedString,
    body: SharedString,
    pub(crate) error: bool,
}

pub struct Workspace {
    panes: Entity<PaneGroup>,
    pub(crate) tabs: Vec<Entity<EditorTab>>,
    tab_subs: Vec<(EntityId, Subscription)>,
    focus_handle: FocusHandle,
    pub(crate) question: Option<Question>,
    pub(crate) toasts: Vec<Toast>,
    next_toast: u64,
    next_untitled: usize,
    /// How many files are being read.
    opening: usize,
    state: State,
    /// The open files are remembered. Not in a window started for given files: it must not replace the last session.
    session: bool,
    save_task: Option<Task<()>>,
    glass: Glass,
    glass_look: Option<([u8; 5], bool)>,
    applied: Option<(bool, WindowBackgroundAppearance)>,
    _subs: Vec<Subscription>,
}

impl Workspace {
    pub fn new(files: Vec<PathBuf>, state: State, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let first = cx.new(|cx| EditorTab::untitled(1, window, cx));
        let panes = cx.new(|cx| PaneGroup::new(Box::new(TabItem(first.clone())), window, cx));
        let subs = vec![
            cx.subscribe_in(&panes, window, Self::on_panes),
            cx.observe_global_in::<Theme>(window, |this, window, cx| {
                this.sync_backdrop(window, cx);
                cx.notify();
            }),
            cx.observe_global::<SettingsError>(|this, cx| {
                if let Some(e) = cx.global::<SettingsError>().0.clone() {
                    this.toast("settings.toml tidak terbaca", e, true, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                Theme::set_system_dark(inal_ui::look::is_dark(window.appearance()), cx);
            }),
        ];
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| weak.upgrade().is_none_or(|ws| ws.update(cx, |ws, cx| ws.may_close(window, cx))));

        let session = files.is_empty();
        let mut this = Self {
            panes,
            tabs: Vec::new(),
            tab_subs: Vec::new(),
            focus_handle: cx.focus_handle(),
            question: None,
            toasts: Vec::new(),
            next_toast: 1,
            next_untitled: 2,
            opening: 0,
            state,
            session,
            save_task: None,
            glass: Glass::default(),
            glass_look: None,
            applied: None,
            _subs: subs,
        };
        this.track(first, cx);
        this.sync_backdrop(window, cx);
        if session {
            let (files, active) = (this.state.files.clone(), this.state.active.clone());
            this.open_paths(files, active, window, cx);
        } else {
            this.open_paths(files, None, window, cx);
        }
        this
    }

    fn track(&mut self, tab: Entity<EditorTab>, cx: &mut Context<Self>) {
        let sub = cx.observe(&tab, |this, _, cx| {
            // the tab bar shows the name and the unsaved dot
            this.panes.update(cx, |_, cx| cx.notify());
            cx.notify();
        });
        self.tab_subs.push((tab.entity_id(), sub));
        self.tabs.push(tab);
    }

    pub(crate) fn active_tab(&self, cx: &App) -> Option<Entity<EditorTab>> {
        let id = self.panes.read(cx).active_item()?.view().entity_id();
        self.tabs.iter().find(|t| t.entity_id() == id).cloned()
    }

    fn place_of(&self, tab: EntityId, cx: &App) -> Option<(PaneId, ItemId)> {
        let panes = self.panes.read(cx);
        panes
            .panes()
            .into_iter()
            .find_map(|pane| panes.pane_items(pane).into_iter().find(|(_, i)| i.view().entity_id() == tab).map(|(item, _)| (pane, item)))
    }

    fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.active_tab(cx) {
            t.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    fn on_panes(&mut self, _: &Entity<PaneGroup>, e: &PaneGroupEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            // the last tab was closed: an empty one takes its place, the window stays
            PaneGroupEvent::Empty => self.new_tab(window, cx),
            PaneGroupEvent::NewTabRequested { .. } | PaneGroupEvent::NewTabMenu { .. } => self.new_tab(window, cx),
            PaneGroupEvent::CloseRequested { pane, item } => {
                let id = self.panes.read(cx).pane_items(*pane).into_iter().find(|(i, _)| i == item).map(|(_, i)| i.view().entity_id());
                if let Some(tab) = self.tabs.iter().find(|t| Some(t.entity_id()) == id).cloned() {
                    self.ask(Question::CloseTab { pane: *pane, item: *item, tab }, window, cx);
                }
            }
            PaneGroupEvent::ActiveItemChanged | PaneGroupEvent::LayoutChanged => {
                let open: Vec<EntityId> = self.panes.read(cx).items().map(|i| i.view().entity_id()).collect();
                self.tabs.retain(|t| open.contains(&t.entity_id()));
                self.tab_subs.retain(|(id, _)| open.contains(id));
                self.remember_soon(cx);
            }
            _ => {}
        }
        cx.notify();
    }

    // ---- opening ---------------------------------------------------------------------------------------------------

    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.next_untitled;
        self.next_untitled += 1;
        let tab = cx.new(|cx| EditorTab::untitled(n, window, cx));
        self.add(tab, window, cx);
    }

    fn add(&mut self, tab: Entity<EditorTab>, window: &mut Window, cx: &mut Context<Self>) {
        self.track(tab.clone(), cx);
        self.panes.update(cx, |p, cx| p.add_tab(Box::new(TabItem(tab)), window, cx));
        self.keep_question_focus(window, cx);
    }

    fn open_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Buka".into()) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = asked.await else { return };
            let _ = this.update_in(cx, |this, window, cx| this.open_paths(paths, None, window, cx));
        })
        .detach();
    }

    /// Opens the files one after the other, then shows `front` (or the last one).
    pub fn open_paths(&mut self, paths: Vec<PathBuf>, front: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        self.opening += paths.len();
        cx.spawn_in(window, async move |this, cx| {
            for path in paths {
                let shown = this.update_in(cx, |this, window, cx| this.show_open(&path, window, cx)).unwrap_or(true);
                let loaded = if shown {
                    None
                } else {
                    let path = path.clone();
                    Some(cx.background_executor().spawn(async move { document::load(&path) }).await)
                };
                let _ = this.update_in(cx, |this, window, cx| {
                    this.opening -= 1;
                    match loaded {
                        // (it may have been opened meanwhile)
                        Some(Ok(l)) if !this.show_open(&l.path, window, cx) => this.add_loaded(l, window, cx),
                        Some(Err(e)) => this.toast(format!("Gagal membuka {}", file_name(&path)), e.to_string(), true, cx),
                        _ => {}
                    }
                    cx.notify();
                });
            }
            if let Some(front) = front {
                let _ = this.update_in(cx, |this, window, cx| this.show_open(&front, window, cx));
            }
        })
        .detach();
    }

    fn add_loaded(&mut self, loaded: document::Loaded, window: &mut Window, cx: &mut Context<Self>) {
        let unused = self.active_tab(cx).filter(|t| t.read(cx).is_untouched(cx)).and_then(|t| self.place_of(t.entity_id(), cx));
        if loaded.decoded.mixed_eol {
            let body = format!("Saat disimpan, semua baris memakai {}.", loaded.decoded.format.eol.label());
            self.toast(format!("{}: akhir baris campuran", file_name(&loaded.path)), body, false, cx);
        }
        let tab = cx.new(|cx| EditorTab::from_loaded(loaded, window, cx));
        self.add(tab, window, cx);
        if let Some((pane, item)) = unused {
            self.panes.update(cx, |p, cx| p.close_item(pane, item, true, window, cx));
        }
        self.keep_question_focus(window, cx);
        self.remember_soon(cx);
    }

    /// Brings the file's tab to the front. False when it is not open.
    fn show_open(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(tab) = self.tabs.iter().find(|t| t.read(cx).path().is_some_and(|p| same_path(p, path))) else { return false };
        let Some((pane, item)) = self.place_of(tab.entity_id(), cx) else { return false };
        self.panes.update(cx, |p, cx| p.select_tab(pane, item, window, cx));
        self.keep_question_focus(window, cx);
        true
    }

    // ---- saving ----------------------------------------------------------------------------------------------------

    fn save(&mut self, tab: Entity<EditorTab>, after: After, window: &mut Window, cx: &mut Context<Self>) {
        let (path, stamp) = {
            let t = tab.read(cx);
            (t.path().map(Path::to_path_buf), t.stamp())
        };
        let Some(path) = path else { return self.save_as(tab, after, window, cx) };
        let on_disk = {
            let path = path.clone();
            cx.background_executor().spawn(async move { Stamp::of(&path) })
        };
        cx.spawn_in(window, async move |this, cx| {
            let on_disk = on_disk.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if on_disk.is_some() && on_disk != stamp && tab.read(cx).stamp() == stamp {
                    this.ask(Question::Overwrite { tab, after }, window, cx);
                } else {
                    this.write(tab, path, after, window, cx);
                }
            });
        })
        .detach();
    }

    fn save_as(&mut self, tab: Entity<EditorTab>, after: After, window: &mut Window, cx: &mut Context<Self>) {
        let (dir, name) = {
            let t = tab.read(cx);
            match t.path() {
                Some(p) => (p.parent().map(Path::to_path_buf).unwrap_or_default(), file_name(p)),
                None => (documents_dir(), format!("{}.txt", t.title())),
            }
        };
        let asked = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = asked.await else { return };
            let _ = this.update_in(cx, |this, window, cx| this.write(tab, path, after, window, cx));
        })
        .detach();
    }

    fn write(&mut self, tab: Entity<EditorTab>, path: PathBuf, after: After, window: &mut Window, cx: &mut Context<Self>) {
        let name = file_name(&path);
        let saving = tab.update(cx, |t, cx| t.save_to(path, cx));
        cx.spawn_in(window, async move |this, cx| {
            let done = saving.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match done {
                    Err(e) => return this.toast(format!("Gagal menyimpan {name}"), e, true, cx),
                    Ok(SaveNote::BecameUtf8 { was }) => {
                        let body = format!("Ada karakter yang tidak ada di {}.", was.label());
                        this.toast(format!("{name} disimpan sebagai UTF-8"), body, false, cx);
                    }
                    Ok(SaveNote::Plain) => {}
                }
                this.remember_soon(cx);
                match after {
                    After::Stay => {}
                    // not forced: what was typed while it was being written gets its own question
                    After::CloseTab(pane, item) => this.panes.update(cx, |p, cx| p.close_item(pane, item, false, window, cx)),
                    After::Quit => this.save_all_then_quit(window, cx),
                }
            });
        })
        .detach();
    }

    // ---- closing ---------------------------------------------------------------------------------------------------

    fn unsaved<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = &'a Entity<EditorTab>> {
        self.tabs.iter().filter(|t| t.read(cx).is_dirty())
    }

    /// Windows asks to close the window. With unsaved text the user is asked first.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.unsaved(cx).next().is_some() {
            self.ask(Question::Quit, window, cx);
            return false;
        }
        self.leave(window, cx);
        true
    }

    fn save_all_then_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.unsaved(cx).next().cloned();
        match next {
            Some(tab) => self.save(tab, After::Quit, window, cx),
            None => self.quit(window, cx),
        }
    }

    fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(window, cx);
        window.remove_window();
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_task = None;
        let (bounds, maximized) = match window.window_bounds() {
            WindowBounds::Maximized(b) => (b, true),
            WindowBounds::Windowed(b) | WindowBounds::Fullscreen(b) => (b, false),
        };
        let rect = Rect { x: bounds.origin.x.into(), y: bounds.origin.y.into(), w: bounds.size.width.into(), h: bounds.size.height.into() };
        self.state.window = Some(SavedWindow { rect, maximized });
        self.collect_files(cx);
        self.state.save();
        // while the window still has its handle
        self.glass.stop();
    }

    fn collect_files(&mut self, cx: &App) {
        if self.session {
            self.state.files = self.panes.read(cx).items().filter_map(|i| self.path_of(i.view().entity_id(), cx)).collect();
            self.state.active = self.active_tab(cx).and_then(|t| t.read(cx).path().map(Path::to_path_buf));
        }
    }

    fn path_of(&self, tab: EntityId, cx: &App) -> Option<PathBuf> {
        self.tabs.iter().find(|t| t.entity_id() == tab)?.read(cx).path().map(Path::to_path_buf)
    }

    /// Saves the list of open files a moment after the last change.
    fn remember_soon(&mut self, cx: &mut Context<Self>) {
        // (while files are still opening the list is incomplete)
        if !self.session || self.opening > 0 {
            return;
        }
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            let Ok(state) = this.update(cx, |this, cx| {
                this.collect_files(cx);
                this.state.clone()
            }) else {
                return;
            };
            cx.background_executor().spawn(async move { state.save() }).await;
        }));
    }

    // ---- questions and toasts --------------------------------------------------------------------------------------

    fn ask(&mut self, q: Question, window: &mut Window, cx: &mut Context<Self>) {
        self.question = Some(q);
        self.keep_question_focus(window, cx);
        cx.notify();
    }

    /// The keyboard goes to the question, also after a tab change has settled its own focus.
    fn keep_question_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.question.is_none() {
            return;
        }
        self.focus_handle.focus(window, cx);
        cx.defer_in(window, |this, window, cx| {
            if this.question.is_some() {
                this.focus_handle.focus(window, cx);
            }
        });
    }

    fn answer_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.question = None;
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn answer_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.question.take() else { return };
        self.focus_editor(window, cx);
        match q {
            Question::CloseTab { pane, item, tab } => self.save(tab, After::CloseTab(pane, item), window, cx),
            Question::Quit => self.save_all_then_quit(window, cx),
            Question::Overwrite { tab, after } => {
                let path = tab.read(cx).path().map(Path::to_path_buf);
                if let Some(path) = path {
                    self.write(tab, path, after, window, cx);
                }
            }
        }
        cx.notify();
    }

    fn answer_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.question.take() else { return };
        match q {
            Question::CloseTab { pane, item, .. } => {
                self.panes.update(cx, |p, cx| p.close_item(pane, item, true, window, cx));
                self.focus_editor(window, cx);
            }
            Question::Quit => self.quit(window, cx),
            Question::Overwrite { tab, after } => {
                self.focus_editor(window, cx);
                self.save_as(tab, after, window, cx);
            }
        }
        cx.notify();
    }

    fn toast(&mut self, title: impl Into<SharedString>, body: impl Into<SharedString>, error: bool, cx: &mut Context<Self>) {
        let id = self.next_toast;
        self.next_toast += 1;
        self.toasts.push(Toast { id, title: title.into(), body: body.into(), error });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(if error { 10 } else { 6 })).await;
            let _ = this.update(cx, |this, cx| this.dismiss(id, cx));
        })
        .detach();
        cx.notify();
    }

    fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.retain(|t| t.id != id);
        cx.notify();
    }

    fn zoom(by: Option<f32>, cx: &mut App) {
        Settings::update(cx, |s| s.font_size = by.map_or(DEFAULT_FONT_SIZE, |b| s.font_size + b));
    }

    // ---- backdrop --------------------------------------------------------------------------------------------------

    /// Puts the theme's backdrop on the window: HyperGlass (Mica until it runs, and for good if it fails), a system
    /// material or opaque.
    fn sync_backdrop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let theme = Theme::get(cx);
        let (look, dark) = (theme.look, theme.look.palette.dark);
        let want_glass = look.glass && Glass::AVAILABLE;
        let (hg, freeze) = (theme.sources.rf.hg, theme.sources.rf.hg_freeze_behind);
        if want_glass && self.glass_look != Some((hg, freeze)) {
            self.glass_look = Some((hg, freeze));
            Glass::set_look(hg, freeze);
        }
        let key = (want_glass, look.material);
        if self.applied != Some(key) {
            if self.applied.is_some_and(|(g, _)| g != want_glass) {
                self.glass.clear_failure();
            }
            self.applied = Some(key);
            if self.glass.is_on() {
                self.glass.stop();
                Theme::set_glass_shown(false, cx);
                // "Transparent" turns on an accent policy the Mica calls don't turn off: clear it first
                window.set_background_appearance(WindowBackgroundAppearance::Opaque);
            }
            window.set_background_appearance(look.material);
            if want_glass && self.glass.failure().is_none() {
                self.start_glass(dark, window, cx);
            }
        }
        self.glass.set_dark(dark);
    }

    fn start_glass(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.glass.start(hwnd_of(window), dark) {
            log::warn!("HyperGlass did not start: {}", self.glass.failure().unwrap_or_default());
            return;
        }
        // the engine reports from its own thread: ask often until it has drawn, then now and then, so a glass lost
        // later (a removed graphics device) is noticed
        let generation = self.glass.generation();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(shown) = this.update(cx, |ws, _| ws.glass.shown()) else { break };
                cx.background_executor().timer(Duration::from_millis(if shown { 500 } else { 50 })).await;
                let go_on = this.update_in(cx, |ws, window, cx| match ws.glass.poll(generation) {
                    Poll::Stop => false,
                    Poll::Starting => true,
                    Poll::Running { first } => {
                        if first {
                            window.set_background_appearance(WindowBackgroundAppearance::Transparent);
                            Theme::set_glass_shown(true, cx);
                        }
                        true
                    }
                    Poll::Failed => {
                        Theme::set_glass_shown(false, cx);
                        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
                        window.set_background_appearance(Theme::get(cx).look.material);
                        false
                    }
                });
                if !go_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    // ---- drawing ---------------------------------------------------------------------------------------------------

    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let wrap = Settings::get(cx).word_wrap;
        let tab = self.active_tab(cx);
        let title = tab.as_ref().map(|t| t.read(cx).title()).unwrap_or_default();
        // gpui-kit's title bar never shrinks what it is given: the bar gets exactly the room left of the caption buttons
        let bar_w = (f32::from(window.viewport_size().width) - TITLE_LEFT_PAD - CAPTION_BUTTONS_W).max(0.);
        TitleBar::new().bg(p.titlebar_bg).border_color(Hsla { a: 0.0, ..p.divider }).child(
            div()
                .flex()
                .flex_none()
                .w(px(bar_w))
                .min_w_0()
                .overflow_hidden()
                .h_full()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .pr(px(8.))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(7.))
                        .child(svg().path(LOGO).size(px(16.)).flex_none().text_color(p.accent))
                        .when(bar_w >= 460., |d| d.child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child("RustyPad"))),
                )
                .child(div().flex_1().min_w_0().text_center().truncate().text_xs().text_color(p.text_secondary).child(title))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(2.))
                        .child(
                            icon_button("new", IconName::Plus)
                                .tooltip("Tab baru")
                                .keys("ctrl-n")
                                .on_click(cx.listener(|this, _, window, cx| this.new_tab(window, cx))),
                        )
                        .child(
                            icon_button("open", IconName::FolderOpen)
                                .tooltip("Buka berkas")
                                .keys("ctrl-o")
                                .on_click(cx.listener(|this, _, window, cx| this.open_dialog(window, cx))),
                        )
                        .child(icon_button("save", IconName::Save).tooltip("Simpan").keys("ctrl-s").on_click(cx.listener(|this, _, window, cx| {
                            if let Some(t) = this.active_tab(cx) {
                                this.save(t, After::Stay, window, cx);
                            }
                        })))
                        .child(icon_button("find", IconName::Search).tooltip("Cari").keys("ctrl-f").on_click(cx.listener(|this, _, window, cx| {
                            if let Some(t) = this.active_tab(cx) {
                                t.update(cx, |t, cx| t.open_find(false, window, cx));
                            }
                        })))
                        .child(
                            icon_button("wrap", IconName::TextWrap)
                                .tooltip("Bungkus baris panjang")
                                .keys("alt-z")
                                .active(wrap)
                                .on_click(|_, _, cx| Settings::update(cx, |s| s.word_wrap = !s.word_wrap)),
                        ),
                ),
        )
        .into_any_element()
    }

    fn render_status_bar(&self, cx: &App) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let dot = || div().size(px(3.)).flex_none().rounded_full().bg(p.text_tertiary).opacity(0.6);
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(STATUS_HEIGHT))
            .px(px(12.))
            .gap(px(12.))
            .text_size(px(11.))
            .text_color(p.text_tertiary);
        let Some(tab) = self.active_tab(cx) else { return bar.into_any_element() };
        let tab = tab.read(cx);
        let editor = tab.state.read(cx);
        let at = editor.cursor_position();
        let selection = editor.selected_range();
        let selected = editor.text().slice(selection).chars().count();
        let left: SharedString = match tab.path() {
            _ if self.opening > 0 => "Membuka…".into(),
            Some(path) => path.display().to_string().into(),
            None => "Belum disimpan ke berkas".into(),
        };
        bar.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .child(icon(IconName::FileText, px(11.), if tab.is_dirty() { p.accent } else { p.text_tertiary }))
                .child(div().truncate().child(left)),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .child(format!("Baris {}, Kolom {}", at.line + 1, at.character + 1))
                .when(selected > 0, |d| d.child(dot()).child(format!("{selected} terpilih")))
                .child(dot())
                .child(tab.format().encoding.label())
                .child(dot())
                .child(tab.format().eol.label()),
        )
        .into_any_element()
    }

    fn render_toasts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.toasts.is_empty() {
            return None;
        }
        let p = *Theme::get(cx).palette();
        let mut stack = div().absolute().right(px(14.)).bottom(px(STATUS_HEIGHT + 12.)).flex().flex_col().gap(px(8.)).w(px(340.));
        for t in &self.toasts {
            let id = t.id;
            stack = stack.child(
                div()
                    .id(("toast", id as usize))
                    .occlude()
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(10.))
                    .bg(Hsla { a: 1.0, ..p.card_bg })
                    .border_1()
                    .border_color(p.border)
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .text_xs()
                    .child(div().mt(px(5.)).size(px(7.)).flex_none().rounded_full().bg(if t.error { p.danger } else { p.accent }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(t.title.clone()))
                            .child(div().text_color(p.text_secondary).child(t.body.clone())),
                    )
                    .child(icon_button(("toast-close", id as usize), IconName::X).size(px(20.)).on_click(cx.listener(move |this, _, _, cx| this.dismiss(id, cx)))),
            );
        }
        Some(stack.into_any_element())
    }

    fn render_question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = *Theme::get(cx).palette();
        // the title, the text, then the labels of the middle and the main button
        let (title, text, discard, save) = match self.question.as_ref()? {
            Question::CloseTab { tab, .. } => {
                ("Simpan perubahan?", format!("\"{}\" belum disimpan.", tab.read(cx).title()), "Jangan simpan", "Simpan")
            }
            Question::Quit => {
                let n = self.unsaved(cx).count();
                ("Simpan sebelum keluar?", format!("{n} berkas belum disimpan."), "Jangan simpan", "Simpan semua")
            }
            Question::Overwrite { tab, .. } => (
                "Berkas berubah di disk",
                format!("\"{}\" diubah program lain sejak dibuka. Menimpa akan menghapus perubahan itu.", tab.read(cx).title()),
                "Simpan sebagai…",
                "Timpa",
            ),
        };
        let button = |id: &'static str, label: &'static str| {
            div().id(id).px(px(12.)).py(px(6.)).rounded(px(7.)).border_1().text_xs().cursor_pointer().child(label)
        };
        let plain = |id, label| button(id, label).bg(p.tile_bg).border_color(p.border).text_color(p.text).hover(move |s| s.bg(p.hover));
        Some(
            div()
                .id("question-scrim")
                .absolute()
                .inset_0()
                .occlude()
                .bg(Hsla { a: 0.28, ..gpui_kit::black() })
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(380.))
                        .p(px(18.))
                        .rounded(px(12.))
                        .bg(Hsla { a: 1.0, ..p.card_bg })
                        .border_1()
                        .border_color(p.border)
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(title))
                        .child(div().text_xs().text_color(p.text_secondary).child(text))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .child(plain("question-cancel", "Batal").on_click(cx.listener(|this, _, window, cx| this.answer_cancel(window, cx))))
                                .child(plain("question-discard", discard).on_click(cx.listener(|this, _, window, cx| this.answer_discard(window, cx))))
                                .child(
                                    button("question-save", save)
                                        .bg(p.accent)
                                        .border_color(p.accent)
                                        .text_color(p.accent_text)
                                        .font_weight(FontWeight::MEDIUM)
                                        .hover(move |s| s.bg(Hsla { a: 0.88, ..p.accent }))
                                        .on_click(cx.listener(|this, _, window, cx| this.answer_save(window, cx))),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) { a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase() } else { a == b }
}

fn documents_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents")).filter(|d| d.is_dir()).unwrap_or_default()
}

/// The window's HWND (0 elsewhere or without one).
fn hwnd_of(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (p, ui_font) = {
            let t = Theme::get(cx);
            (*t.palette(), t.fonts.ui_family.clone())
        };
        let title_bar = self.render_title_bar(window, cx);
        let status_bar = self.render_status_bar(cx);
        let toasts = self.render_toasts(cx);
        let question = self.render_question(cx);
        let accent = p.accent;
        div()
            .id("workspace")
            // no shortcuts behind a question
            .key_context(if self.question.is_some() { "Question" } else { keys::CONTEXT })
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.window_bg)
            .font_family(ui_font)
            .text_color(p.text)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if this.question.is_some() {
                    match e.keystroke.key.as_str() {
                        "escape" => this.answer_cancel(window, cx),
                        "enter" => this.answer_save(window, cx),
                        _ => {}
                    }
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, _: &keys::NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &keys::OpenFile, window, cx| this.open_dialog(window, cx)))
            .on_action(cx.listener(|this, _: &keys::Save, window, cx| {
                if let Some(t) = this.active_tab(cx) {
                    this.save(t, After::Stay, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &keys::SaveAs, window, cx| {
                if let Some(t) = this.active_tab(cx) {
                    this.save_as(t, After::Stay, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &keys::CloseTab, window, cx| this.panes.update(cx, |p, cx| p.close_active(window, cx))))
            .on_action(cx.listener(|this, _: &keys::NextTab, window, cx| this.panes.update(cx, |p, cx| p.activate_next_tab(window, cx))))
            .on_action(cx.listener(|this, _: &keys::PrevTab, window, cx| this.panes.update(cx, |p, cx| p.activate_prev_tab(window, cx))))
            .on_action(|_: &keys::ToggleWrap, _, cx| Settings::update(cx, |s| s.word_wrap = !s.word_wrap))
            .on_action(|_: &keys::ZoomIn, _, cx| Self::zoom(Some(1.), cx))
            .on_action(|_: &keys::ZoomOut, _, cx| Self::zoom(Some(-1.), cx))
            .on_action(|_: &keys::ZoomReset, _, cx| Self::zoom(None, cx))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(Hsla { a: 0.08, ..accent }))
            .on_drop(cx.listener(|this, d: &ExternalPaths, window, cx| {
                if this.question.is_none() {
                    this.open_paths(d.paths().to_vec(), None, window, cx);
                }
            }))
            .child(title_bar)
            .child(div().flex_1().min_h_0().child(self.panes.clone()))
            .child(status_bar)
            .when_some(toasts, |d, t| d.child(t))
            .when_some(question, |d, q| d.child(q))
    }
}
