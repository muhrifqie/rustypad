//! Jumping between files, the folder panel, what was copied, quick texts, the preview, and the window's own modes.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::*;
use inal_panes::{ItemId, PaneId, SplitDirection};
use inal_ui::Settings;

use super::{After, PopupKind, Workspace, file_name};
use crate::document::{self, Stamp, same_path};
use crate::extras::{self, Extract};
use crate::palette::Entry;
use crate::preview::{Preview, PreviewItem};
use crate::rename::Rename;
use crate::sidebar::{self, Job, Sidebar, SidebarEvent};
use crate::sound::Tone;
use crate::tab::{EditorTab, Veil, veiled};
use crate::{clips, history, keys, notice};

const RECENT_KEPT: usize = 20;
/// How often the open files are looked at on disk; typing rests at least this long before a file saves itself.
const LOOK_EVERY: Duration = Duration::from_secs(2);

type Run = Rc<dyn Fn(&mut Window, &mut App)>;

fn entry(label: impl Into<SharedString>, detail: impl Into<SharedString>, keys: Option<&'static str>, run: Run) -> Entry {
    Entry { label: label.into(), detail: detail.into(), keys: keys.map(Into::into), run }
}

impl Workspace {
    pub(super) fn extra_actions(&self, d: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        d.on_action(cx.listener(|this, _: &keys::QuickJump, window, cx| this.quick_jump(window, cx)))
            .on_action(cx.listener(|this, _: &keys::ClipHistory, window, cx| this.show_clips(window, cx)))
            .on_action(cx.listener(|this, _: &keys::QuickTexts, window, cx| this.show_quick(window, cx)))
            .on_action(cx.listener(|this, _: &keys::KeepQuick, window, cx| this.keep_quick(window, cx)))
            .on_action(cx.listener(|this, _: &keys::ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)))
            .on_action(cx.listener(|this, _: &keys::ToggleFocus, window, cx| this.toggle_focus(window, cx)))
            .on_action(cx.listener(|this, _: &keys::ToggleOnTop, window, cx| this.toggle_on_top(window, cx)))
            .on_action(cx.listener(|this, _: &keys::TogglePreview, window, cx| this.toggle_preview(window, cx)))
            .on_action(cx.listener(|_, _: &keys::ToggleVeil, _, cx| {
                let on = !veiled(cx);
                cx.set_global(Veil(on));
                cx.refresh_windows();
                notice::say(if on { "Mode sensor aktif: password ditutup" } else { "Mode sensor mati" }, Tone::Copy, cx);
            }))
            .on_action(cx.listener(|this, _: &keys::ToggleLock, _, cx| {
                if let Some(tab) = this.active_tab(cx) {
                    this.toggle_lock(tab, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &keys::InsertDate, window, cx| {
                if let Some(tab) = this.active_tab(cx) {
                    let now = extras::moment(history::now(), history::offset());
                    tab.update(cx, |t, cx| t.insert(&format!("{} {}", now.date, now.time), window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &keys::TextStats, _, cx| this.show_stats(cx)))
            .on_action(cx.listener(|this, _: &keys::DuplicateTab, window, cx| {
                if let Some(tab) = this.active_tab(cx) {
                    this.duplicate(tab, window, cx);
                }
            }))
            .on_action(|_: &keys::ToggleMinimap, _, cx| Settings::update(cx, |s| s.minimap = !s.minimap))
    }

    // ---- files -----------------------------------------------------------------------------------------------------

    pub(super) fn note_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        let recent = &mut self.session.state.recent;
        recent.retain(|p| !same_path(p, path));
        recent.insert(0, path.to_path_buf());
        recent.truncate(RECENT_KEPT);
        let (recent, pinned) = (recent.clone(), self.session.state.pinned.clone());
        if let Some(side) = &self.sidebar {
            side.update(cx, |s, cx| s.set_lists(recent, pinned, cx));
        }
        self.remember_soon(cx);
    }

    fn opener(&self, path: PathBuf, cx: &mut Context<Self>) -> Run {
        let weak = cx.weak_entity();
        Rc::new(move |window, cx| {
            weak.update(cx, |this, cx| this.open_paths(vec![path.clone()], window, cx)).ok();
        })
    }

    fn file_entry(&self, path: &Path, root: Option<&Path>, cx: &mut Context<Self>) -> Entry {
        let dir = path.parent().unwrap_or(Path::new(""));
        let dir = root.and_then(|r| dir.strip_prefix(r).ok()).unwrap_or(dir);
        entry(file_name(path), dir.display().to_string(), None, self.opener(path.to_path_buf(), cx))
    }

    /// The open tabs, then the files opened last, then those of the folder in the panel.
    fn quick_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut all = self.tab_entries(cx);
        let open: Vec<PathBuf> = self.tabs.iter().filter_map(|t| t.read(cx).path().map(Path::to_path_buf)).collect();
        let recent: Vec<PathBuf> = self.session.state.recent.iter().filter(|p| !open.iter().any(|o| same_path(o, p))).cloned().collect();
        all.extend(recent.iter().map(|p| self.file_entry(p, None, cx)).collect::<Vec<_>>());
        self.show_palette(all, "", "Ketik nama tab atau berkas", window, cx);
        let (Some(root), Some((palette, _))) = (self.session.state.folder.clone(), &self.palette) else { return };
        let palette = palette.downgrade();
        cx.spawn(async move |this, cx| {
            let of = root.clone();
            let found = cx.background_executor().spawn(async move { sidebar::index(&of) }).await;
            let _ = this.update(cx, |this, cx| {
                let new: Vec<Entry> =
                    found.iter().filter(|f| !open.iter().chain(&recent).any(|o| same_path(o, f))).map(|f| this.file_entry(f, Some(&root), cx)).collect();
                palette.update(cx, |p, cx| p.extend(new, cx)).ok();
            });
        })
        .detach();
    }

    pub(super) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.sidebar.take().is_none();
        if open {
            self.open_sidebar(window, cx);
        }
        self.session.state.folder_open = open;
        self.remember_soon(cx);
        cx.notify();
    }

    pub(super) fn open_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &self.session.state;
        let (root, recent, pinned, by_time) = (state.folder.clone(), state.recent.clone(), state.pinned.clone(), state.folder_by_time);
        let side = cx.new(|cx| Sidebar::new(root, recent, pinned, by_time, window, cx));
        cx.subscribe_in(&side, window, |this, side, e: &SidebarEvent, window, cx| match e {
            SidebarEvent::Open(path) => this.open_paths(vec![path.clone()], window, cx),
            SidebarEvent::Close => this.toggle_sidebar(window, cx),
            SidebarEvent::Menu(at) => this.open_popup(PopupKind::Side(*at), window, cx),
            SidebarEvent::Done => this.focus_editor(window, cx),
            SidebarEvent::ByTime(on) => {
                this.session.state.folder_by_time = *on;
                this.remember_soon(cx);
            }
            SidebarEvent::Named(job, name) => {
                let done = match job {
                    Job::Rename { path, .. } => this.rename_file(path, name, cx),
                    Job::New(dir) => this.create_file(dir, name, window, cx),
                };
                side.update(cx, |s, cx| s.named(done, window, cx));
            }
            SidebarEvent::LeaveFolder => {
                this.session.state.folder = None;
                side.update(cx, |s, cx| s.set_root(None, cx));
                this.remember_soon(cx);
            }
            SidebarEvent::PickFolder => {
                let asked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Pilih".into()) });
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(Ok(Some(paths))) = asked.await else { return };
                    let Some(dir) = paths.into_iter().next() else { return };
                    let _ = this.update_in(cx, |this, window, cx| this.show_folder(dir, window, cx));
                })
                .detach();
            }
        })
        .detach();
        self.sidebar = Some(side);
    }

    pub(crate) fn show_folder(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.session.state.folder = Some(dir.clone());
        self.session.state.folder_open = true;
        match &self.sidebar {
            Some(side) => side.update(cx, |s, cx| s.set_root(Some(dir), cx)),
            None => self.open_sidebar(window, cx),
        }
        self.remember_soon(cx);
        cx.notify();
    }

    /// Looks at the open files again and again: what another program changed is read, what was typed is saved.
    pub(super) fn watch_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(target_family = "wasm") {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_EVERY).await;
                let Ok(open) = this.update(cx, |this, cx| this.files_to_watch(cx)) else { break };
                if open.is_empty() {
                    continue;
                }
                let paths: Vec<PathBuf> = open.iter().map(|(_, p, _)| p.clone()).collect();
                let now = cx.background_executor().spawn(async move { paths.iter().map(|p| Stamp::of(p)).collect::<Vec<_>>() }).await;
                for ((tab, path, stamp), now) in open.into_iter().zip(now) {
                    if now.is_none() {
                        continue;
                    }
                    if now == stamp {
                        let _ = this.update_in(cx, |this, window, cx| this.save_by_itself(tab, path, window, cx));
                        continue;
                    }
                    if !this.read_with(cx, |_, cx| Settings::get(cx).auto_reload && !tab.read(cx).is_dirty()).unwrap_or(false) {
                        continue;
                    }
                    let Ok(loaded) = cx.background_executor().spawn(async move { document::load(&path) }).await else { continue };
                    let _ = this.update_in(cx, |_, window, cx| {
                        // (it may have been saved or changed here meanwhile)
                        if tab.read(cx).stamp() == stamp && !tab.read(cx).is_dirty() {
                            tab.update(cx, |t, cx| t.reload(loaded, window, cx));
                            notice::tell(format!("{} dimuat ulang", tab.read(cx).title()), cx);
                        }
                    });
                }
            }
        })
        .detach();
    }

    fn files_to_watch(&self, cx: &App) -> Vec<(Entity<EditorTab>, PathBuf, Option<Stamp>)> {
        let s = Settings::get(cx);
        let wanted = |t: &EditorTab| if t.is_dirty() { s.auto_save } else { s.auto_reload };
        let open = self.tabs.iter().filter(|t| !t.read(cx).is_copy() && wanted(t.read(cx)));
        open.filter_map(|t| Some((t.clone(), t.read(cx).path()?.to_path_buf(), t.read(cx).stamp()))).collect()
    }

    /// Once per change: one that failed waits for the next.
    fn save_by_itself(&mut self, tab: Entity<EditorTab>, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let (id, edits) = (tab.entity_id(), tab.read(cx).edits());
        // (the file may have got another name since it was looked at)
        if !Settings::get(cx).auto_save || !tab.read(cx).is_dirty() || tab.read(cx).path() != Some(&path) {
            return;
        }
        match self.resting.get(&id) {
            Some((at, false)) if *at == edits => {
                self.resting.insert(id, (edits, true));
                self.write(tab, path, After::Silent, window, cx);
            }
            Some((at, true)) if *at == edits => {}
            _ => drop(self.resting.insert(id, (edits, false))),
        }
    }

    // ---- what was copied, and quick texts --------------------------------------------------------------------------

    /// Puts `text` in the tab in front.
    fn inserter(&self, text: SharedString, cx: &mut Context<Self>) -> Run {
        let weak = cx.weak_entity();
        Rc::new(move |window, cx| {
            weak.update(cx, |this, cx| {
                if let Some(tab) = this.active_tab(cx) {
                    tab.update(cx, |t, cx| t.insert(&text, window, cx));
                }
            })
            .ok();
        })
    }

    fn show_clips(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // what another program copied last belongs to it too
        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
            clips::keep(&text.replace("\r\n", "\n"), cx);
        }
        let all = clips::all(cx);
        if all.is_empty() {
            return notice::say("Belum ada yang disalin", Tone::Error, cx);
        }
        let hide = veiled(cx);
        let mut entries: Vec<Entry> = all
            .into_iter()
            .map(|text| {
                let lines = text.lines().count();
                let size = if lines > 1 { format!("{lines} baris") } else { format!("{} karakter", text.chars().count()) };
                let label = clips::short(&text);
                let label = if hide { extras::cover(&label) } else { label };
                entry(label, size, None, self.inserter(text, cx))
            })
            .collect();
        entries.push(entry("Hapus riwayat salin", "Hanya dari RustyPad", None, Rc::new(|_, cx| {
            clips::forget(cx);
            notice::say("Riwayat salin dihapus", Tone::Cut, cx);
        })));
        self.show_palette(entries, "", "Tempel salinan sebelumnya. Hilang saat RustyPad ditutup", window, cx);
    }

    fn show_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = clips::file();
        let weak = cx.weak_entity();
        let mut entries = Vec::new();
        match clips::read(&path) {
            Ok(all) => {
                for quick in all {
                    let (weak, text) = (weak.clone(), quick.text.clone());
                    let run: Run = Rc::new(move |window, cx| {
                        let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default().replace("\r\n", "\n");
                        let text = extras::fill_in(&text, &extras::moment(history::now(), history::offset()), &copied);
                        weak.update(cx, |this, cx| this.active_tab(cx).map(|t| t.update(cx, |t, cx| t.insert(&text, window, cx)))).ok();
                    });
                    entries.push(entry(quick.name, clips::short(&quick.text), None, run));
                }
            }
            Err(e) => self.toast("teks-cepat.toml tidak terbaca", e, true, cx),
        }
        let keep = weak.clone();
        entries.push(entry("Simpan pilihan jadi teks cepat…", "Tambah", None, Rc::new(move |window, cx| {
            keep.update(cx, |this, cx| this.keep_quick(window, cx)).ok();
        })));
        entries.push(entry("Ubah daftar teks cepat", "teks-cepat.toml", None, Rc::new(move |window, cx| {
            // (the first look at it has to have something to show)
            if !path.exists()
                && let Err(e) = clips::read(&path).and_then(|all| clips::write(&path, all))
            {
                return notice::say(e, Tone::Error, cx);
            }
            weak.update(cx, |this, cx| this.open_paths(vec![path.clone()], window, cx)).ok();
        })));
        self.show_palette(entries, "", "Pilih teks untuk disisipkan", window, cx);
    }

    fn keep_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.active_tab(cx).and_then(|t| {
            let s = t.read(cx).state.read(cx);
            Some(s.text().slice(s.selected_range()).to_string()).filter(|t| !t.trim().is_empty())
        });
        let Some(text) = text else { return notice::say("Pilih teksnya dulu", Tone::Error, cx) };
        let panel = cx.new(|cx| Rename::quick(text, window, cx));
        self.show_rename(panel, window, cx);
    }

    // ---- lists and counts ------------------------------------------------------------------------------------------

    pub(crate) fn extract(&mut self, what: Extract, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab(cx) else { return };
        let found = what.run(&tab.read(cx).chosen(cx));
        if found.is_empty() {
            return notice::say("Tidak ada yang ditemukan", Tone::Error, cx);
        }
        self.new_tab(window, cx);
        if let Some(tab) = self.active_tab(cx) {
            tab.update(cx, |t, cx| {
                t.rename(what.title().into(), cx);
                t.fill(found.join("\n"), window, cx);
            });
        }
        notice::say(format!("{} baris ditemukan", found.len()), Tone::Copy, cx);
    }

    pub(super) fn extract_entries(&self, cx: &mut Context<Self>) -> Vec<Entry> {
        let weak = cx.weak_entity();
        let one = |what: Extract| {
            let weak = weak.clone();
            entry(what.label(), "Ke tab baru", None, Rc::new(move |window: &mut Window, cx: &mut App| {
                weak.update(cx, |this, cx| this.extract(what, window, cx)).ok();
            }) as Run)
        };
        Extract::ALL.into_iter().map(one).collect()
    }

    fn show_stats(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab(cx) else { return };
        let part = !tab.read(cx).state.read(cx).selected_range().is_empty();
        let s = extras::stats(&tab.read(cx).chosen(cx));
        let n = super::chrome::dots;
        let body = format!("{} kata, {} karakter, {} baris ({} terisi). Kira-kira {} menit dibaca.", n(s.words), n(s.letters), n(s.lines), n(s.filled), n(s.minutes));
        self.toast(if part { "Statistik teks terpilih" } else { "Statistik teks" }, body, false, cx);
    }

    // ---- tabs ------------------------------------------------------------------------------------------------------

    pub(super) fn toggle_lock(&mut self, tab: Entity<EditorTab>, cx: &mut Context<Self>) {
        let locked = !tab.read(cx).is_locked();
        tab.update(cx, |t, cx| t.set_locked(locked, cx));
        notice::say(if locked { "Tab dikunci" } else { "Kunci tab dibuka" }, Tone::Save, cx);
    }

    pub(super) fn duplicate(&mut self, tab: Entity<EditorTab>, window: &mut Window, cx: &mut Context<Self>) {
        let (text, name, language) = {
            let t = tab.read(cx);
            (t.state.read(cx).text().to_string(), format!("Salinan {}", t.title()), t.language())
        };
        self.new_tab(window, cx);
        if let Some(tab) = self.active_tab(cx) {
            tab.update(cx, |t, cx| {
                t.rename(name, cx);
                t.set_language(language, cx);
                t.fill(text, window, cx);
            });
        }
    }

    pub(super) fn paint_tab(&mut self, pane: PaneId, item: ItemId, color: Option<usize>, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_at(pane, item, cx) else { return };
        // (the observer of the tab draws the bar again and remembers it)
        tab.update(cx, |t, cx| {
            t.color = color;
            cx.notify();
        });
    }

    /// Closes the tabs of a side that have nothing to lose.
    pub(super) fn close_saved(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let saved: Vec<ItemId> = self.panes.read(cx).pane_items(pane).into_iter().filter(|(_, i)| i.can_close(cx) && !i.pinned(cx)).map(|(id, _)| id).collect();
        for item in saved {
            self.panes.update(cx, |p, cx| p.close_item(pane, item, false, window, cx));
        }
    }

    fn toggle_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // from the preview itself the same keys close it
        let front = self.panes.read(cx).active_item().map(|i| i.view().entity_id());
        let of = self.active_tab(cx).map(|t| t.entity_id());
        let shown = self.previews.iter().find(|p| Some(p.entity_id()) == front || of.is_some() && p.read(cx).of.entity_id() == of.unwrap()).cloned();
        if let Some((pane, item)) = shown.and_then(|p| self.place_of(p.entity_id(), cx)) {
            self.panes.update(cx, |p, cx| p.close_item(pane, item, false, window, cx));
            return self.focus_editor(window, cx);
        }
        let Some(tab) = self.active_tab(cx) else { return };
        let preview = cx.new(|cx| Preview::new(&tab, cx));
        self.previews.push(preview.clone());
        self.panes.update(cx, |p, cx| p.add_tab(Box::new(PreviewItem(preview.clone())), window, cx));
        if let Some((pane, item)) = self.place_of(preview.entity_id(), cx) {
            self.split_tab(pane, item, SplitDirection::Right, window, cx);
        }
        self.select(tab.entity_id(), window, cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    // ---- the window ------------------------------------------------------------------------------------------------

    pub(super) fn toggle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_mode = !self.focus_mode;
        if self.focus_mode != window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        if self.focus_mode {
            notice::tell("Mode fokus", cx);
        }
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn toggle_on_top(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.on_top = !self.on_top;
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
            let hwnd = super::hwnd_of(window);
            if hwnd != 0 {
                let after = if self.on_top { HWND_TOPMOST } else { HWND_NOTOPMOST };
                // SAFETY: the window is ours and alive; only its place in the stack changes.
                let _ = unsafe { SetWindowPos(HWND(hwnd as _), Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
            }
        }
        #[cfg(not(windows))]
        let _ = window;
        notice::say(if self.on_top { "Jendela selalu di atas" } else { "Jendela tidak lagi selalu di atas" }, Tone::Copy, cx);
        cx.notify();
    }
}
