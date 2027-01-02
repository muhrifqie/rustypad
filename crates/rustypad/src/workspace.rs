//! The window: title bar, tabs, status bar, and everything that touches files. Nothing here waits for the disk on the UI
//! thread.

#[cfg(windows)]
mod api;
mod chrome;
mod extras;
mod files;
mod hints;
mod search;
mod sync;
mod tools;
mod update;
mod versions;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::component::input::{Escape, Replace, Search};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_panes::{DropPlacement, ItemId, PaneGroup, PaneGroupEvent, PaneId, SerializedLayout, SerializedNode, SplitDirection};
use inal_ui::icons::IconName;
use inal_ui::widgets::icon_button;
use inal_ui::{Settings, SettingsError, TEXT, Theme, ui};

use crate::caret::Zoom;
use crate::compare::Compare;
use crate::document::{self, Stamp, same_path};
use crate::find::Step;
use crate::find_panel::{FindPanel, Page};
use crate::font_panel::FontPanel;
use crate::glass::{Glass, Poll};
use crate::keys;
use crate::motion::{Enter, enter};
use crate::guide::Guide;
use crate::palette::Palette;
use crate::prefs::Prefs;
use crate::results::Results;
use crate::session::{Restored, Session, Snapshot};
use crate::state::{Rect, SavedTab, SavedWindow, State};
use crate::tab::{EditorTab, SaveNote, TabItem};
pub(crate) use chrome::{BACKDROPS, Popup, PopupKind, THEMES, UI_SCALES};
use search::FolderReplace;
pub(crate) use tools::TOOL_KEYS;

pub const LOGO: &str = "rustypad/icon.svg";

const CLOSED_KEPT: usize = 20;
const STATUS_HEIGHT: f32 = 26.;
const DEFAULT_FONT_SIZE: f32 = 14.;
/// Changes are on disk this long after they are made; a big text, which takes longer to write, a little later.
const BACKUP_AFTER: Duration = Duration::from_secs(1);
const BIG: usize = 4_000_000;

/// What happens once a file is saved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum After {
    Stay,
    CloseTab(PaneId, ItemId),
    /// Nobody asked: no sound, only a word.
    Silent,
    Quit,
    /// Go on with the next unsaved file.
    SaveRest,
}

/// A question over the window; the keyboard is its until it is answered.
pub(crate) enum Question {
    CloseTab { pane: PaneId, item: ItemId, tab: Entity<EditorTab> },
    Quit,
    /// The file changed on disk since it was read.
    Overwrite { tab: Entity<EditorTab>, after: After },
    ReplaceInFiles(FolderReplace),
    /// A file of the folder panel goes to the Recycle Bin.
    Trash(PathBuf),
}

pub(crate) struct Toast {
    id: u64,
    title: SharedString,
    body: SharedString,
    pub(crate) error: bool,
}

pub struct Workspace {
    pub(crate) panes: Entity<PaneGroup>,
    pub(crate) tabs: Vec<Entity<EditorTab>>,
    tab_subs: Vec<(EntityId, Subscription)>,
    focus_handle: FocusHandle,
    pub(crate) question: Option<Question>,
    pub(crate) popup: Option<Popup>,
    /// What the taskbar shows.
    window_title: String,
    scroller: crate::scroll::Scroller,
    pub(crate) toasts: Vec<Toast>,
    next_toast: u64,
    next_untitled: usize,
    /// How many files are being read.
    opening: usize,
    /// What is remembered between runs, unsaved text too.
    pub(crate) session: Session,
    /// The tabs of the last run that are still to be read.
    pending: VecDeque<SavedTab>,
    /// Tabs of the last run that could not be read: remembered, so the next start tries again.
    unread: Vec<SavedTab>,
    /// The unsaved texts that are on disk, by name.
    backups: HashSet<String>,
    /// The tabs closed last, with the text of those not saved. Only while the program runs.
    closed: Vec<(SavedTab, Option<String>)>,
    /// What state.toml says.
    remembered: Option<State>,
    backup_failed: bool,
    pub(crate) find: Entity<FindPanel>,
    pub(crate) find_open: bool,
    pub(crate) fonts: Option<(Entity<FontPanel>, Subscription)>,
    pub(crate) results: Option<(Entity<Results>, Subscription)>,
    pub(crate) palette: Option<(Entity<Palette>, Subscription)>,
    pub(crate) guide: Option<(Entity<Guide>, Subscription)>,
    pub(crate) prefs: Option<(Entity<Prefs>, Subscription)>,
    share: Option<(Entity<crate::share_popup::SharePopup>, Subscription)>,
    ai: Option<(Entity<crate::ai_popup::AiPopup>, Subscription)>,
    mail: Option<(Entity<crate::mail_popup::MailPopup>, Subscription)>,
    rename: Option<(Entity<crate::rename::Rename>, Subscription)>,
    pub(crate) hub: Entity<crate::account::Hub>,
    account: Option<(Entity<crate::account_popup::AccountPopup>, Subscription)>,
    sync: sync::Sync,
    hints: hints::Hints,
    /// The local API while it is on, and the port the settings want it at.
    #[cfg(windows)]
    api: Option<(crate::api::Server, Task<()>)>,
    #[cfg(windows)]
    api_port: Option<u16>,
    /// Takes the printed page away again.
    printed: Option<Task<()>>,
    pub(crate) compares: Vec<(Entity<Compare>, Subscription)>,
    pub(crate) sidebar: Option<Entity<crate::sidebar::Sidebar>>,
    previews: Vec<Entity<crate::preview::Preview>>,
    /// Only the text and its tabs, over the whole screen.
    pub(crate) focus_mode: bool,
    on_top: bool,
    /// The change each unsaved file was last seen at, and whether saving it was tried since.
    resting: HashMap<EntityId, (u64, bool)>,
    stop_scan: Arc<AtomicBool>,
    save_task: Option<Task<()>>,
    /// How much larger the text of each side is, while the window is split.
    zooms: HashMap<PaneId, f32>,
    glass: Glass,
    glass_look: Option<([u8; 5], bool)>,
    applied: Option<(bool, WindowBackgroundAppearance)>,
    _subs: Vec<Subscription>,
}

impl Workspace {
    pub fn new(files: Vec<PathBuf>, session: Session, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = cx.new(|_| crate::account::Hub::new(session.dir()));
        let first = cx.new(|cx| EditorTab::untitled(1, window, cx));
        let panes = cx.new(|cx| PaneGroup::new(Box::new(TabItem(first.clone())), window, cx));
        let find = cx.new(|cx| FindPanel::new(session.state.find.clone(), window, cx));
        let mut subs = vec![
            cx.subscribe_in(&panes, window, Self::on_panes),
            cx.subscribe_in(&find, window, Self::on_find),
            cx.observe_global_in::<Theme>(window, |this, window, cx| {
                this.sync_backdrop(window, cx);
                cx.notify();
            }),
            cx.observe_global::<crate::notice::Notice>(|_, cx| cx.notify()),
            {
                let desk = crate::mail::desk(cx);
                cx.observe(&desk, |_, _, cx| cx.notify())
            },
            cx.observe_global::<SettingsError>(|this, cx| {
                if let Some(e) = cx.global::<SettingsError>().0.clone() {
                    this.toast("settings.toml tidak terbaca", e, true, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                Theme::set_system_dark(inal_ui::look::is_dark(window.appearance()), cx);
            }),
        ];
        // Windows shuts down without closing the window first
        subs.push(cx.on_app_quit(|this, cx| {
            this.save_task = None;
            this.forget_backups(cx);
            if let Err(e) = this.snapshot(cx).0.write() {
                log::warn!("remembering the tabs: {e}");
            }
            std::future::ready(())
        }));
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| weak.upgrade().is_none_or(|ws| ws.update(cx, |ws, cx| ws.may_close(window, cx))));

        let mut this = Self {
            panes,
            tabs: Vec::new(),
            tab_subs: Vec::new(),
            focus_handle: cx.focus_handle(),
            question: None,
            popup: None,
            window_title: String::new(),
            scroller: Default::default(),
            toasts: Vec::new(),
            next_toast: 1,
            next_untitled: 2,
            opening: 0,
            pending: session.state.tabs.clone().into(),
            session,
            unread: Vec::new(),
            backups: HashSet::new(),
            closed: Vec::new(),
            remembered: None,
            backup_failed: false,
            find,
            find_open: false,
            fonts: None,
            results: None,
            palette: None,
            guide: None,
            prefs: None,
            share: None,
            ai: None,
            mail: None,
            rename: None,
            hub,
            account: None,
            sync: Default::default(),
            hints: Default::default(),
            #[cfg(windows)]
            api: None,
            #[cfg(windows)]
            api_port: None,
            printed: None,
            compares: Vec::new(),
            sidebar: None,
            previews: Vec::new(),
            focus_mode: false,
            on_top: false,
            resting: HashMap::new(),
            stop_scan: Arc::default(),
            save_task: None,
            zooms: HashMap::new(),
            glass: Glass::default(),
            glass_look: None,
            applied: None,
            _subs: subs,
        };
        this.track(first, cx);
        this.sync_backdrop(window, cx);
        this.restore(files, window, cx);
        if this.session.state.folder_open {
            this.open_sidebar(window, cx);
        }
        this.watch_files(window, cx);
        this.start_updates(window, cx);
        #[cfg(windows)]
        this.start_api(window, cx);
        this.start_sync(window, cx);
        this
    }

    /// Files handed over by later starts of the program.
    pub fn listen(&mut self, mut requests: UnboundedReceiver<Vec<PathBuf>>, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(files) = requests.next().await {
                let open = this.update_in(cx, |this, window, cx| {
                    window.activate_window();
                    this.open_paths(files, window, cx);
                });
                if open.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn track(&mut self, tab: Entity<EditorTab>, cx: &mut Context<Self>) {
        let (id, caret) = (tab.entity_id(), tab.read(cx).caret.clone());
        let zoom = cx.subscribe(&caret, move |this, _, e: &Zoom, cx| {
            let pane = this.place_of(id, cx).map(|(pane, _)| pane);
            this.zoom(pane, Some(e.0), cx);
        });
        self.tab_subs.push((id, zoom));
        let sub = cx.observe(&tab, |this, _, cx| {
            // the tab bar shows the name and the unsaved dot
            this.panes.update(cx, |_, cx| cx.notify());
            this.remember_soon(cx);
            this.sync_soon();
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

    /// Pins the tab at the left end of its bar, or lets it go again.
    fn toggle_pin(&mut self, pane: PaneId, item: ItemId, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_at(pane, item, cx) else { return };
        tab.update(cx, |t, _| t.pinned = !t.pinned);
        self.panes.update(cx, |_, cx| {
            cx.emit(PaneGroupEvent::LayoutChanged);
            cx.notify();
        });
    }

    fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.panes.read(cx).active_item().map(|i| i.focus_handle(cx));
        if let Some(handle) = handle {
            handle.focus(window, cx);
        }
    }

    fn on_panes(&mut self, _: &Entity<PaneGroup>, e: &PaneGroupEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            // the last tab was closed: an empty one takes its place, the window stays
            PaneGroupEvent::Empty => self.new_tab(window, cx),
            PaneGroupEvent::NewTabRequested { .. } => self.new_tab(window, cx),
            PaneGroupEvent::NewTabMenu { position, .. } => self.open_popup(PopupKind::Tabs(*position), window, cx),
            PaneGroupEvent::TabContextMenu { pane, item, position } => {
                self.open_popup(PopupKind::Tab { pane: *pane, item: *item, at: *position }, window, cx)
            }
            PaneGroupEvent::RenameRequested => {
                if let Some(tab) = self.active_tab(cx) {
                    self.open_rename(tab, window, cx);
                }
            }
            PaneGroupEvent::UnpinRequested { pane, item } => self.toggle_pin(*pane, *item, cx),
            PaneGroupEvent::CloseRequested { pane, item } => {
                if let Some(tab) = self.tab_at(*pane, *item, cx) {
                    if let Some(copy) = tab.read(cx).twin(cx) {
                        return self.close_first(*pane, *item, tab, copy, window, cx);
                    }
                    self.ask(Question::CloseTab { pane: *pane, item: *item, tab }, window, cx);
                }
            }
            PaneGroupEvent::ActiveItemChanged | PaneGroupEvent::LayoutChanged => {
                let open: Vec<EntityId> = self.panes.read(cx).items().map(|i| i.view().entity_id()).collect();
                for closed in self.tabs.iter().filter(|t| !open.contains(&t.entity_id())) {
                    if let Some(other) = closed.read(cx).twin(cx) {
                        other.update(cx, |t, cx| t.leave_twin(cx));
                    }
                }
                self.compares.retain(|(c, _)| open.contains(&c.entity_id()));
                self.previews.retain(|p| open.contains(&p.entity_id()));
                self.resting.retain(|id, _| open.contains(id));
                self.prefs.take_if(|(p, _)| !open.contains(&p.entity_id()));
                let gone = self.tabs.iter().filter(|t| !open.contains(&t.entity_id()) && t.read(cx).path().is_none()).filter_map(|t| t.read(cx).note_id.clone());
                self.sync.closed.extend(gone.collect::<Vec<_>>());
                self.sync_soon();
                for closed in self.tabs.iter().filter(|t| !open.contains(&t.entity_id())) {
                    if !closed.read(cx).is_copy() && !closed.read(cx).is_untouched(cx) {
                        self.closed.push(closed.update(cx, |t, cx| t.keepsake(cx)));
                    }
                }
                self.closed.drain(..self.closed.len().saturating_sub(CLOSED_KEPT));
                self.tabs.retain(|t| open.contains(&t.entity_id()));
                self.tab_subs.retain(|(id, _)| open.contains(id));
                self.sync_sides(cx);
                if self.find_open {
                    let tab = self.active_tab(cx);
                    self.find.update(cx, |f, cx| f.set_tab(tab, cx));
                }
                self.remember_soon(cx);
            }
            _ => {}
        }
        cx.notify();
    }

    // ---- split window ----------------------------------------------------------------------------------------------

    pub(crate) fn is_split(&self, cx: &App) -> bool {
        self.panes.read(cx).panes().len() > 1
    }

    /// Moves the tab to a new side of the window; the only tab of a side stays and gets an empty one beside it.
    pub(crate) fn split_tab(&mut self, pane: PaneId, item: ItemId, dir: SplitDirection, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.read(cx).pane_items(pane).len() > 1 {
            self.panes.update(cx, |p, cx| {
                if let Some(tab) = p.detach_tab(pane, item, window, cx) {
                    p.split_pane(pane, dir, tab, window, cx);
                }
            });
            return;
        }
        let tab = cx.new(|cx| EditorTab::untitled(self.next_untitled, window, cx));
        self.next_untitled += 1;
        self.track(tab.clone(), cx);
        self.panes.update(cx, |p, cx| p.split_pane(pane, dir, Box::new(TabItem(tab)), window, cx));
    }

    pub(crate) fn tab_at(&self, pane: PaneId, item: ItemId, cx: &App) -> Option<Entity<EditorTab>> {
        let id = self.panes.read(cx).pane_items(pane).into_iter().find(|(i, _)| *i == item).map(|(_, i)| i.view().entity_id())?;
        self.tabs.iter().find(|t| t.entity_id() == id).cloned()
    }

    /// The tab's file also on a new side of the window. A file is in two places at most: then the tab itself moves.
    pub(crate) fn show_twice(&mut self, pane: PaneId, item: ItemId, dir: SplitDirection, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_at(pane, item, cx) else { return self.split_tab(pane, item, dir, window, cx) };
        if tab.read(cx).is_untouched(cx) || tab.read(cx).twin(cx).is_some() {
            return self.split_tab(pane, item, dir, window, cx);
        }
        let copy = cx.new(|cx| EditorTab::copy_of(&tab, window, cx));
        self.track(copy.clone(), cx);
        self.panes.update(cx, |p, cx| p.split_pane(pane, dir, Box::new(TabItem(copy)), window, cx));
    }

    /// The first of two views is closed: the copy goes, and the first, with its history, stands in its place.
    fn close_first(&mut self, pane: PaneId, item: ItemId, first: Entity<EditorTab>, copy: Entity<EditorTab>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((to, old)) = self.place_of(copy.entity_id(), cx) else { return };
        first.update(cx, |t, cx| t.stand_in(&copy, cx));
        self.panes.update(cx, |p, cx| {
            let Some(tab) = p.detach_tab(pane, item, window, cx) else { return };
            let at = p.pane_items(to).iter().position(|(i, _)| *i == old).unwrap_or(0);
            let shown = p.front_of(to).filter(|i| *i != old);
            p.insert_item(to, tab, DropPlacement::TabAt(at), window, cx);
            p.close_item(to, old, true, window, cx);
            if let Some(shown) = shown {
                p.select_tab(to, shown, window, cx);
            }
            if p.panes().contains(&pane) {
                p.activate_pane(pane, window, cx);
            }
        });
    }

    /// Which tabs are in sight and how large their text is.
    fn sync_sides(&mut self, cx: &mut Context<Self>) {
        let (sides, front) = {
            let p = self.panes.read(cx);
            let sides: Vec<(PaneId, Vec<EntityId>)> = p.panes().into_iter().map(|pane| (pane, p.pane_items(pane).into_iter().map(|(_, i)| i.view().entity_id()).collect())).collect();
            (sides, p.front_items().into_iter().map(|i| i.view().entity_id()).collect::<Vec<_>>())
        };
        if sides.len() < 2 {
            self.zooms.clear();
        }
        self.zooms.retain(|pane, _| sides.iter().any(|(id, _)| id == pane));
        for (pane, items) in sides {
            let zoom = self.zooms.get(&pane).copied().unwrap_or(0.);
            for tab in self.tabs.iter().filter(|t| items.contains(&t.entity_id())) {
                tab.update(cx, |t, cx| {
                    t.shown = front.contains(&cx.entity_id());
                    t.set_zoom(zoom, cx);
                });
            }
        }
    }

    fn split(&mut self, dir: SplitDirection, window: &mut Window, cx: &mut Context<Self>) {
        let (pane, item) = {
            let panes = self.panes.read(cx);
            (panes.active_pane(), panes.active_item_id())
        };
        if let Some(item) = item {
            self.show_twice(pane, item, dir, window, cx);
        }
    }

    /// All tabs side by side in one pane again, the same one in front.
    fn join_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut front = self.active_tab(cx);
        for copy in self.tabs.iter().filter(|t| t.read(cx).is_copy()).cloned().collect::<Vec<_>>() {
            let (Some(first), Some((pane, item))) = (copy.read(cx).twin(cx), self.place_of(copy.entity_id(), cx)) else { continue };
            if front.as_ref() == Some(&copy) {
                first.update(cx, |t, cx| t.stand_in(&copy, cx));
                front = Some(first);
            }
            self.panes.update(cx, |p, cx| p.close_item(pane, item, true, window, cx));
        }
        let front = front.map(|t| t.entity_id()).or_else(|| self.panes.read(cx).active_item().map(|i| i.view().entity_id())).map(|id| id.as_u64().to_string());
        self.panes.update(cx, |p, cx| {
            let items: Vec<String> = p.serialize(cx).root.items().into_iter().cloned().collect();
            let active = items.iter().position(|i| Some(i) == front.as_ref()).unwrap_or(0);
            p.arrange(&SerializedLayout { active: 0, root: SerializedNode::Pane { active, items } }, window, cx);
        });
    }

    fn next_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.panes.update(cx, |p, cx| {
            let all = p.panes();
            let at = all.iter().position(|id| *id == p.active_pane()).unwrap_or(0);
            p.activate_pane(all[(at + 1) % all.len()], window, cx);
        });
        if let Some(tab) = self.active_tab(cx) {
            tab.update(cx, |t, cx| t.back_to_caret(cx));
        }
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
            let _ = this.update_in(cx, |this, window, cx| this.open_paths(paths, window, cx));
        })
        .detach();
    }

    /// Brings back the tabs of the last run, unsaved text included, then opens `files`.
    fn restore(&mut self, files: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.session.state.active;
        self.next_untitled = self.pending.iter().map(|t| t.number).max().unwrap_or(0).max(1) + 1;
        self.opening += self.pending.len();
        cx.spawn_in(window, async move |this, cx| {
            let (mut place, mut front) = (0, None);
            let (mut made, mut zooms) = (HashMap::new(), HashMap::new());
            while let Ok(Some((saved, read))) = this.update(cx, |this, _| this.pending.front().map(|t| (t.clone(), this.session.read(t)))) {
                let got = cx.background_executor().spawn(async move { read() }).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.opening -= 1;
                    this.pending.pop_front();
                    let zoom = saved.zoom;
                    let read = got.is_ok();
                    match got {
                        Ok(Restored::File(l)) => {
                            this.add_loaded(l, window, cx);
                            if let Some(t) = this.active_tab(cx) {
                                t.update(cx, |t, cx| t.restore(&saved, cx));
                            }
                        }
                        Ok(Restored::Unsaved { text, on_disk }) => {
                            let mut saved = saved;
                            if saved.path.is_none() && saved.number == 0 {
                                saved.number = this.next_untitled;
                                this.next_untitled += 1;
                            }
                            this.backups.extend(saved.unsaved.clone());
                            let tab = cx.new(|cx| EditorTab::from_unsaved(&saved, text, on_disk, window, cx));
                            this.replace_unused(tab, window, cx);
                        }
                        Err(e) => {
                            let name = saved.path.as_deref().map_or_else(|| format!("Tanpa judul {}", saved.number), file_name);
                            this.toast(format!("Gagal membuka {name}"), e.to_string(), true, cx);
                            let deleted = matches!(&e, document::OpenError::Io(e) if e.kind() == std::io::ErrorKind::NotFound);
                            if !deleted {
                                this.unread.push(saved);
                            }
                        }
                    }
                    if let Some(tab) = this.active_tab(cx).filter(|_| read) {
                        made.insert(place.to_string(), tab.entity_id().as_u64().to_string());
                        if zoom != 0. {
                            zooms.insert(tab.entity_id(), zoom);
                        }
                    }
                    if place == active {
                        front = this.active_tab(cx);
                    }
                    place += 1;
                    cx.notify();
                });
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(layout) = this.session.state.layout.take() {
                    let zoomed: Vec<(EntityId, f32)> = this.tabs.iter().filter_map(|t| Some((t.entity_id(), *zooms.get(&t.entity_id())?))).collect();
                    let copies: Vec<String> = layout.root.items().into_iter().filter(|i| i.ends_with('+')).cloned().collect();
                    for name in copies {
                        let first = made.get(name.trim_end_matches('+')).cloned();
                        let Some(first) = this.tabs.iter().find(|t| Some(t.entity_id().as_u64().to_string()) == first).cloned() else { continue };
                        let copy = cx.new(|cx| EditorTab::copy_of(&first, window, cx));
                        made.insert(name, copy.entity_id().as_u64().to_string());
                        this.add(copy, window, cx);
                    }
                    let root = layout.root.renamed(&|place| made.get(place).cloned());
                    this.panes.update(cx, |p, cx| p.arrange(&SerializedLayout { root, ..layout }, window, cx));
                    for (tab, zoom) in zoomed {
                        if let Some((pane, _)) = this.place_of(tab, cx) {
                            this.zooms.insert(pane, zoom);
                        }
                    }
                }
                let second = this.active_tab(cx).filter(|t| front.as_ref().is_some_and(|f| t.read(cx).twin(cx).as_ref() == Some(f)));
                if let Some((pane, item)) = second.or(front).and_then(|t| this.place_of(t.entity_id(), cx)) {
                    this.panes.update(cx, |p, cx| p.select_tab(pane, item, window, cx));
                }
                this.keep_question_focus(window, cx);
                this.open_paths(files, window, cx);
            });
        })
        .detach();
    }

    /// Opens the files one after the other; the last one is shown.
    pub fn open_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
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
                    if matches!(loaded, None | Some(Ok(_))) {
                        this.note_recent(&path, cx);
                    }
                    match loaded {
                        // (it may have been opened meanwhile)
                        Some(Ok(l)) if !this.show_open(&l.path, window, cx) => this.add_loaded(l, window, cx),
                        Some(Err(e)) => this.toast(format!("Gagal membuka {}", file_name(&path)), e.to_string(), true, cx),
                        _ => {}
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Opens the tab that was closed last, with its text even when that was never saved.
    fn reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((saved, text)) = self.closed.pop() else {
            return crate::notice::say("Tidak ada tab yang baru ditutup", crate::sound::Tone::Error, cx);
        };
        let open = self.tabs.iter().find(|t| t.read(cx).path().zip(saved.path.as_deref()).is_some_and(|(a, b)| same_path(a, b)));
        if let Some((pane, item)) = open.and_then(|t| self.place_of(t.entity_id(), cx)) {
            return self.panes.update(cx, |p, cx| p.select_tab(pane, item, window, cx));
        }
        let path = saved.path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let read = cx.background_executor().spawn(async move { path.map(|p| document::load(&p)) }).await;
            let _ = this.update_in(cx, |this, window, cx| match (text, read) {
                (Some(text), read) => {
                    let tab = cx.new(|cx| {
                        let mut tab = EditorTab::from_unsaved(&saved, text, read.and_then(Result::ok), window, cx);
                        tab.forget_backup();
                        tab
                    });
                    this.replace_unused(tab, window, cx);
                }
                (None, Some(Ok(loaded))) => {
                    this.add_loaded(loaded, window, cx);
                    if let Some(t) = this.active_tab(cx) {
                        t.update(cx, |t, cx| t.restore(&saved, cx));
                    }
                }
                (None, Some(Err(e))) => this.toast(format!("Gagal membuka {}", saved.path.as_deref().map_or_else(String::new, file_name)), e.to_string(), true, cx),
                (None, None) => {}
            });
        })
        .detach();
    }

    fn add_loaded(&mut self, loaded: document::Loaded, window: &mut Window, cx: &mut Context<Self>) {
        if loaded.decoded.mixed_eol {
            let body = format!("Saat disimpan, semua baris memakai {}.", loaded.decoded.format.eol.label());
            self.toast(format!("{}: akhir baris campuran", file_name(&loaded.path)), body, false, cx);
        }
        let tab = cx.new(|cx| EditorTab::from_loaded(loaded, window, cx));
        self.replace_unused(tab, window, cx);
    }

    /// Adds the tab, in the place of an empty one nobody has used.
    fn replace_unused(&mut self, tab: Entity<EditorTab>, window: &mut Window, cx: &mut Context<Self>) {
        let unused = self.active_tab(cx).filter(|t| t.read(cx).is_untouched(cx)).and_then(|t| self.place_of(t.entity_id(), cx));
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
                // (it may have got another name meanwhile)
                let path = tab.read(cx).path().map_or(path, Path::to_path_buf);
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
                None => {
                    let named = (t.title() != t.own_title()).then(|| t.title().to_string());
                    let title = named.or_else(|| document::subject(&t.state.read(cx).text().to_string())).unwrap_or_else(|| t.title().into());
                    (documents_dir(), document::name_for(&title))
                }
            }
        };
        self.ask_place(tab, dir, name, after, window, cx);
    }

    fn ask_place(&mut self, tab: Entity<EditorTab>, dir: PathBuf, name: String, after: After, window: &mut Window, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = asked.await else { return };
            // (a file without an ending that is already there was chosen on purpose)
            let whole = if path.exists() { path.clone() } else { document::with_ending(path.clone()) };
            let taken = whole != path && whole.exists();
            let _ = this.update_in(cx, |this, window, cx| match whole.parent().map(Path::to_path_buf) {
                // Windows asked about the name as it was typed: with the whole name it asks before anything is replaced
                Some(dir) if taken => this.ask_place(tab, dir, file_name(&whole), after, window, cx),
                _ => this.write(tab, whole, after, window, cx),
            });
        })
        .detach();
    }

    fn write(&mut self, tab: Entity<EditorTab>, path: PathBuf, after: After, window: &mut Window, cx: &mut Context<Self>) {
        let name = file_name(&path);
        let saving = tab.update(cx, |t, cx| t.save_to(path.clone(), cx));
        cx.spawn_in(window, async move |this, cx| {
            let done = saving.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match done {
                    Err(e) => return this.toast(format!("Gagal menyimpan {name}"), e, true, cx),
                    Ok(SaveNote::BecameUtf8 { was }) => {
                        let body = format!("Ada karakter yang tidak ada di {}.", was.label());
                        this.toast(format!("{name} disimpan sebagai UTF-8"), body, false, cx);
                    }
                    Ok(SaveNote::Plain) if after == After::Silent => crate::notice::tell("Tersimpan otomatis", cx),
                    Ok(SaveNote::Plain) => crate::notice::say("Tersimpan", crate::sound::Tone::Save, cx),
                }
                this.note_recent(&path, cx);
                match after {
                    After::Stay | After::Silent => {}
                    // not forced: what was typed while it was being written gets its own question
                    After::CloseTab(pane, item) => this.panes.update(cx, |p, cx| p.close_item(pane, item, false, window, cx)),
                    After::Quit => this.save_all_then_quit(window, cx),
                    After::SaveRest => this.save_all(window, cx),
                }
            });
        })
        .detach();
    }

    // ---- closing ---------------------------------------------------------------------------------------------------

    fn unsaved<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = &'a Entity<EditorTab>> {
        self.tabs.iter().filter(|t| t.read(cx).is_dirty() && !t.read(cx).is_copy())
    }

    /// Windows asks to close the window. Unsaved text is kept for the next start; only when that fails the user is asked.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.keep_everything(window, cx) {
            Ok(()) => {
                // while the window still has its handle
                self.glass.stop();
                true
            }
            Err(e) => {
                self.toast("Catatan tidak bisa disimpan otomatis", document::io_message(&e), true, cx);
                if self.unsaved(cx).next().is_none() {
                    return true;
                }
                self.ask(Question::Quit, window, cx);
                false
            }
        }
    }

    fn save_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.unsaved(cx).next().cloned();
        if let Some(tab) = next {
            self.save(tab, After::SaveRest, window, cx);
        }
    }

    fn save_all_then_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.unsaved(cx).next().cloned();
        match next {
            Some(tab) => self.save(tab, After::Quit, window, cx),
            None => self.quit(window, cx),
        }
    }

    fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = self.keep_everything(window, cx) {
            log::warn!("remembering the tabs: {e}");
        }
        self.glass.stop();
        window.remove_window();
    }

    fn keep_everything(&mut self, window: &mut Window, cx: &mut Context<Self>) -> std::io::Result<()> {
        self.save_task = None;
        // a write still under way may fail unheard: everything unsaved is written once more
        self.forget_backups(cx);
        for t in &self.tabs {
            t.update(cx, |t, cx| t.check_file(cx));
        }
        let (bounds, maximized) = match window.window_bounds() {
            WindowBounds::Maximized(b) => (b, true),
            WindowBounds::Windowed(b) | WindowBounds::Fullscreen(b) => (b, false),
        };
        let rect = Rect { x: bounds.origin.x.into(), y: bounds.origin.y.into(), w: bounds.size.width.into(), h: bounds.size.height.into() };
        self.session.state.window = Some(SavedWindow { rect, maximized });
        let (snapshot, _) = self.snapshot(cx);
        let done = snapshot.write();
        if done.is_err() {
            self.forget_backups(cx);
        }
        done
    }

    /// Everything as it is now: the tabs in their order, those not read yet too, and the texts to write. Also gives the
    /// names of the texts that are no longer needed.
    fn snapshot(&mut self, cx: &mut Context<Self>) -> (Snapshot, Vec<String>) {
        let order: Vec<EntityId> = self.panes.read(cx).items().map(|i| i.view().entity_id()).collect();
        let front = self.active_tab(cx);
        let (mut places, mut copies) = (HashMap::<String, String>::new(), Vec::new());
        let (mut tabs, mut texts, mut active) = (Vec::new(), Vec::new(), 0);
        for id in order {
            let Some(tab) = self.tabs.iter().find(|t| t.entity_id() == id).cloned() else { continue };
            if tab.read(cx).is_copy() {
                copies.extend(tab.read(cx).twin(cx).map(|first| (id, first)));
                continue;
            }
            if tab.read(cx).is_untouched(cx) {
                continue;
            }
            if front.as_ref().is_some_and(|f| *f == tab || f.read(cx).is_copy() && f.read(cx).twin(cx).as_ref() == Some(&tab)) {
                active = tabs.len();
            }
            places.insert(id.as_u64().to_string(), tabs.len().to_string());
            tabs.push(tab.update(cx, |t, cx| t.remember(&mut texts, cx)));
        }
        for (copy, first) in copies {
            if let Some(place) = places.get(&first.entity_id().as_u64().to_string()) {
                places.insert(copy.as_u64().to_string(), format!("{place}+"));
            }
        }
        if !self.pending.is_empty() {
            active = self.session.state.active;
            tabs.extend(self.pending.iter().cloned());
        } else {
            let layout = self.panes.read(cx).serialize(cx);
            let split = layout.root.pane_count() > 1;
            self.session.state.layout = split.then(|| SerializedLayout { root: layout.root.renamed(&|id| places.get(id).cloned()), ..layout });
        }
        tabs.extend(self.unread.iter().cloned());
        let used: HashSet<String> = tabs.iter().filter_map(|t| t.unsaved.clone()).collect();
        let gone: Vec<String> = self.backups.iter().filter(|id| !used.contains(*id)).cloned().collect();
        self.backups.extend(texts.iter().map(|(id, _)| id.clone()));
        self.session.state.tabs = tabs;
        self.session.state.active = active;
        (self.session.snapshot(texts, gone.clone()), gone)
    }

    fn forget_backups(&mut self, cx: &mut Context<Self>) {
        self.remembered = None;
        for t in &self.tabs {
            t.update(cx, |t, _| t.forget_backup());
        }
    }

    fn path_of(&self, tab: EntityId, cx: &App) -> Option<PathBuf> {
        self.tabs.iter().find(|t| t.entity_id() == tab)?.read(cx).path().map(Path::to_path_buf)
    }

    /// Writes what changed a moment from now. More changes until then do not put it off: someone who never pauses
    /// typing is covered too.
    fn remember_soon(&mut self, cx: &mut Context<Self>) {
        if self.save_task.is_some() {
            return;
        }
        let big = self.unsaved(cx).any(|t| t.read(cx).state.read(cx).text().len() > BIG);
        let wait = if big || self.backup_failed { BACKUP_AFTER * 5 } else { BACKUP_AFTER };
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let Ok(Some((snapshot, gone))) = this.update(cx, |this, cx| {
                let (snapshot, gone) = this.snapshot(cx);
                let same = this.remembered.as_ref().is_some_and(|r| r.same_work(&this.session.state));
                if same && gone.is_empty() && !snapshot.has_texts() {
                    this.save_task = None;
                    return None;
                }
                this.remembered = Some(this.session.state.clone());
                Some((snapshot, gone))
            }) else {
                return;
            };
            let done = cx.background_executor().spawn(async move { snapshot.write() }).await;
            let _ = this.update(cx, |this, cx| {
                this.save_task = None;
                match done {
                    Ok(()) => {
                        this.backups.retain(|id| !gone.contains(id));
                        this.backup_failed = false;
                        // what was typed while it was being written
                        if this.tabs.iter().any(|t| t.read(cx).needs_backup()) {
                            this.remember_soon(cx);
                        }
                    }
                    Err(e) => {
                        this.forget_backups(cx);
                        if !std::mem::replace(&mut this.backup_failed, true) {
                            this.toast("Catatan tidak bisa disimpan otomatis", document::io_message(&e), true, cx);
                        }
                        this.remember_soon(cx);
                    }
                }
            });
        }));
    }

    // ---- questions and toasts --------------------------------------------------------------------------------------

    fn ask(&mut self, q: Question, window: &mut Window, cx: &mut Context<Self>) {
        self.question = Some(q);
        self.popup = None;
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
            Question::ReplaceInFiles(job) => self.replace_in_files(job, window, cx),
            Question::Trash(path) => self.trash_file(path, window, cx),
            Question::Overwrite { tab, after } => {
                let path = tab.read(cx).path().map(Path::to_path_buf);
                if let Some(path) = path {
                    self.write(tab, path, after, window, cx);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn answer_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.question.take() else { return };
        match q {
            Question::CloseTab { pane, item, .. } => {
                self.panes.update(cx, |p, cx| p.close_item(pane, item, true, window, cx));
                self.focus_editor(window, cx);
            }
            Question::Quit => self.quit(window, cx),
            Question::ReplaceInFiles(_) | Question::Trash(_) => self.focus_editor(window, cx),
            Question::Overwrite { tab, after } => {
                self.focus_editor(window, cx);
                self.save_as(tab, after, window, cx);
            }
        }
        cx.notify();
    }

    fn toast(&mut self, title: impl Into<SharedString>, body: impl Into<SharedString>, error: bool, cx: &mut Context<Self>) {
        if error {
            crate::sound::play(crate::sound::Tone::Error, Settings::get(cx).sound, cx);
        }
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

    /// In a split window the text of one side, else everywhere. `by`: none is back to normal.
    fn zoom(&mut self, pane: Option<PaneId>, by: Option<f32>, cx: &mut Context<Self>) {
        if let Some(pane) = pane.filter(|_| self.is_split(cx)) {
            let size = Settings::get(cx).font_size;
            let now = self.zooms.get(&pane).copied().unwrap_or(0.);
            self.zooms.insert(pane, by.map_or(DEFAULT_FONT_SIZE, |b| (size + now + b).clamp(6., 72.)) - size);
            self.sync_sides(cx);
            self.remember_soon(cx);
            return cx.notify();
        }
        Settings::update(cx, |s| s.font_size = by.map_or(DEFAULT_FONT_SIZE, |b| s.font_size + b));
    }

    // ---- backdrop --------------------------------------------------------------------------------------------------

    /// Puts the theme's backdrop on the window: HyperGlass (Mica until it runs, and for good if it fails), a system
    /// material or opaque.
    fn sync_backdrop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let theme = Theme::get(cx);
        let (look, dark) = (theme.look, theme.look.palette.dark);
        tell_dwm(hwnd_of(window), dark);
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

    fn render_toasts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.toasts.is_empty() {
            return None;
        }
        let p = *Theme::get(cx).palette();
        let mut stack = div().absolute().right(ui(14.)).bottom(ui(STATUS_HEIGHT + 12.)).flex().flex_col().gap(ui(8.)).w(ui(340.));
        for t in &self.toasts {
            let id = t.id;
            stack = stack.child(enter(
                ("toast", id as usize),
                div()
                    .occlude()
                    .px(ui(12.))
                    .py(ui(10.))
                    .rounded(ui(10.))
                    .bg(Hsla { a: 1.0, ..p.card_bg })
                    .border_1()
                    .border_color(p.border)
                    .flex()
                    .items_start()
                    .gap(ui(10.))
                    .text_size(ui(TEXT))
                    .child(div().mt(ui(5.)).size(ui(7.)).flex_none().rounded_full().bg(if t.error { p.danger } else { p.accent }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(ui(2.))
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(t.title.clone()))
                            .child(div().text_color(p.text_secondary).child(t.body.clone())),
                    )
                    .child(icon_button(("toast-close", id as usize), IconName::X).size(ui(24.)).on_click(cx.listener(move |this, _, _, cx| this.dismiss(id, cx)))),
                Enter::Left,
                cx,
            ));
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
            Question::ReplaceInFiles(job) => (
                "Ganti di banyak berkas?",
                format!("{} kecocokan di {} berkas akan diganti langsung di disk. Ini tidak bisa diurungkan.", job.count, job.files.len()),
                "",
                "Ganti semua",
            ),
            Question::Trash(path) => {
                let kept = self.tabs.iter().any(|t| t.read(cx).is_dirty() && t.read(cx).path().is_some_and(|p| same_path(p, path)));
                let more = if kept { " Tab-nya tetap terbuka karena ada isi yang belum disimpan." } else { "" };
                ("Hapus berkas?", format!("\"{}\" dipindah ke Recycle Bin dan masih bisa dikembalikan dari sana.{more}", file_name(path)), "", "Hapus")
            }
        };
        let button = |id: &'static str, label: &'static str| {
            div().id(id).px(ui(12.)).py(ui(5.)).rounded(ui(6.)).border_1().cursor_pointer().child(label)
        };
        let plain = |id, label| button(id, label).bg(p.tile_bg).border_color(p.border).text_color(p.text).hover(move |s| s.bg(p.hover));
        let card = div()
                        .w(ui(380.))
                    .text_size(ui(TEXT))
                        .p(ui(18.))
                        .rounded(ui(12.))
                        .bg(Hsla { a: 1.0, ..p.card_bg })
                        .border_1()
                        .border_color(p.border)
                        .flex()
                        .flex_col()
                        .gap(ui(14.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(title))
                        .child(div().text_color(p.text_secondary).child(text))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(ui(8.))
                                .child(plain("question-cancel", "Batal").on_click(cx.listener(|this, _, window, cx| this.answer_cancel(window, cx))))
                                .when(!discard.is_empty(), |d| d.child(plain("question-discard", discard).on_click(cx.listener(|this, _, window, cx| this.answer_discard(window, cx)))))
                                .child(
                                    button("question-save", save)
                                        .bg(p.accent)
                                        .border_color(p.accent)
                                        .text_color(p.accent_text)
                                        .font_weight(FontWeight::MEDIUM)
                                        .hover(move |s| s.bg(Hsla { a: 0.88, ..p.accent }))
                                        .on_click(cx.listener(|this, _, window, cx| this.answer_save(window, cx))),
                                ),
                        );
        let scrim = div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(Hsla { a: 0.28, ..gpui_kit::black() })
                .flex()
                .items_center()
                .justify_center()
                .child(enter("question-card", card, Enter::Up, cx));
        Some(crate::motion::fade("question-scrim", scrim, cx))
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

fn documents_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents")).filter(|d| d.is_dir()).unwrap_or_default()
}

/// Mica and Acrylic are dark or light as DWM believes the window is, which is Windows' own mode until it is told.
fn tell_dwm(hwnd: isize, dark: bool) {
    #[cfg(windows)]
    if hwnd != 0 {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
        let on = i32::from(dark);
        // SAFETY: DWM reads one BOOL for the duration of the call.
        let _ = unsafe { DwmSetWindowAttribute(HWND(hwnd as _), DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const on).cast(), 4) };
    }
    #[cfg(not(windows))]
    let _ = (hwnd, dark);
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
        let toolbar = self.render_toolbar(cx);
        let hints = self.render_hints(cx);
        let status_bar = self.render_status_bar(cx);
        let popup = self.render_pointer_popup(cx);
        let (title, dirty) = self.title(cx);
        let window_title = format!("{}{title} - RustyPad", if dirty { "*" } else { "" });
        if window_title != self.window_title {
            window.set_window_title(&window_title);
            self.window_title = window_title;
        }
        let toasts = self.render_toasts(cx);
        let question = self.render_question(cx);
        let accent = p.accent;
        let root = div().id("workspace");
        let root = self.extra_actions(root, cx).on_action(cx.listener(|this, _: &keys::ShowAccount, window, cx| this.open_account(window, cx)));
        let calm = self.focus_mode;
        if let Some(side) = self.sidebar.clone() {
            let front = self.active_tab(cx).and_then(|t| t.read(cx).path().map(Path::to_path_buf));
            let dirty = self.dirty_files(cx);
            let menu_open = self.popup.is_some();
            side.update(cx, |s, cx| {
                s.set_front(front, dirty, cx);
                s.set_menu_open(menu_open, cx);
            });
        }
        self.tool_actions(root, cx)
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
            .on_action(cx.listener(|this, _: &keys::ReopenTab, window, cx| this.reopen(window, cx)))
            .on_action(cx.listener(|this, _: &keys::PinTab, _, cx| {
                if let Some((pane, item)) = this.active_tab(cx).and_then(|t| this.place_of(t.entity_id(), cx)) {
                    this.toggle_pin(pane, item, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &keys::CloseTab, window, cx| this.panes.update(cx, |p, cx| p.close_active(window, cx))))
            .on_action(cx.listener(|this, _: &keys::NextTab, window, cx| this.panes.update(cx, |p, cx| p.activate_next_tab(window, cx))))
            .on_action(cx.listener(|this, _: &keys::PrevTab, window, cx| this.panes.update(cx, |p, cx| p.activate_prev_tab(window, cx))))
            .on_action(cx.listener(|this, _: &keys::SaveAll, window, cx| this.save_all(window, cx)))
            .on_action(cx.listener(|this, _: &keys::Quit, window, cx| {
                if this.may_close(window, cx) {
                    window.remove_window();
                }
            }))
            .on_action(cx.listener(|this, _: &Search, window, cx| this.open_find(Page::Find, window, cx)))
            .on_action(cx.listener(|this, _: &Replace, window, cx| this.open_find(Page::Replace, window, cx)))
            .on_action(cx.listener(|this, _: &keys::FindInFolder, window, cx| this.open_find(Page::Folder, window, cx)))
            .on_action(cx.listener(|this, _: &keys::SplitRight, window, cx| this.split(SplitDirection::Right, window, cx)))
            .on_action(cx.listener(|this, _: &keys::SplitDown, window, cx| this.split(SplitDirection::Down, window, cx)))
            .on_action(cx.listener(|this, _: &keys::JoinPanes, window, cx| this.join_panes(window, cx)))
            .on_action(cx.listener(|this, _: &keys::ToggleSplit, window, cx| {
                if this.is_split(cx) { this.join_panes(window, cx) } else { this.split(SplitDirection::Right, window, cx) }
            }))
            .on_action(cx.listener(|this, _: &keys::NextPane, window, cx| this.next_pane(window, cx)))
            .on_action(cx.listener(|this, _: &keys::FilterLines, window, cx| this.open_find(Page::Lines, window, cx)))
            .on_action(cx.listener(|this, _: &keys::FindNext, window, cx| this.find_step(Step::Next, window, cx)))
            .on_action(cx.listener(|this, _: &keys::FindPrev, window, cx| this.find_step(Step::Prev, window, cx)))
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.escape(window, cx)))
            .on_action(cx.listener(|this, _: &keys::ChooseFont, window, cx| this.open_fonts(window, cx)))
            .on_action(|_: &keys::ToggleTheme, _, cx| {
                let next = if Theme::get(cx).palette().dark { "light" } else { "dark" };
                Settings::update(cx, |s| s.theme = next.into());
            })
            .on_action(|_: &keys::ToggleNumbers, _, cx| Settings::update(cx, |s| s.line_numbers = !s.line_numbers))
            .on_action(|_: &keys::ToggleSpaces, _, cx| Settings::update(cx, |s| s.show_spaces = !s.show_spaces))
            .on_action(|_: &keys::ToggleWrap, _, cx| Settings::update(cx, |s| s.word_wrap = !s.word_wrap))
            .on_action(cx.listener(|this, _: &keys::ZoomIn, _, cx| this.zoom(Some(this.panes.read(cx).active_pane()), Some(1.), cx)))
            .on_action(cx.listener(|this, _: &keys::ZoomOut, _, cx| this.zoom(Some(this.panes.read(cx).active_pane()), Some(-1.), cx)))
            .on_action(cx.listener(|this, _: &keys::ZoomReset, _, cx| this.zoom(Some(this.panes.read(cx).active_pane()), None, cx)))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(Hsla { a: 0.08, ..accent }))
            .on_drop(cx.listener(|this, d: &ExternalPaths, window, cx| {
                if this.question.is_none() {
                    let (dirs, files): (Vec<_>, Vec<_>) = d.paths().iter().cloned().partition(|p| p.is_dir());
                    if let Some(dir) = dirs.into_iter().next() {
                        this.show_folder(dir, window, cx);
                    }
                    this.open_paths(files, window, cx);
                }
            }))
            .child(self.scroller.layer())
            .when(!calm, |d| d.child(title_bar).child(toolbar))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .children(self.sidebar.clone().filter(|_| !calm))
                    .child(div().flex_1().min_w_0().h_full().child(self.panes.clone())),
            )
            .children(self.results.as_ref().map(|(r, _)| r.clone()))
            .when(!calm, |d| d.children(hints).child(status_bar))
            .when(self.find_open, |d| d.child(self.find.clone()))
            .children(self.fonts.as_ref().map(|(f, _)| f.clone()))
            .children(self.rename.as_ref().map(|(r, _)| r.clone()))
            .children(self.palette.as_ref().map(|(p, _)| p.clone()))
            .children(self.guide.as_ref().map(|(g, _)| g.clone()))
            .children(self.share.as_ref().map(|(s, _)| s.clone()))
            .children(self.ai.as_ref().map(|(s, _)| s.clone()))
            .children(self.mail.as_ref().map(|(s, _)| s.clone()))
            .children(self.account.as_ref().map(|(a, _)| a.clone()))
            .children(popup)
            .when_some(toasts, |d, t| d.child(t))
            .when_some(question, |d, q| d.child(q))
    }
}
