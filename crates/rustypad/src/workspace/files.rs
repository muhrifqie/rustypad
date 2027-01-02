//! What the folder panel asks for: another name for a file, a new one, a copy, the Recycle Bin. Everything that knows a
//! file by its path follows it to its new name.

use std::path::{Path, PathBuf};

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use inal_ui::{TEXT, Theme, ui};

use super::{Question, Workspace, file_name};
use crate::document::{self, same_path};
use crate::sidebar::Target;
use crate::sound::Tone;
use crate::{files, history, notice};

/// A menu row with a key that is not bound to an action of the text.
fn keyed(label: &'static str, key: &'static str) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_between()
            .gap(ui(20.))
            .text_size(ui(TEXT))
            .whitespace_nowrap()
            .child(label)
            .child(div().text_color(Theme::get(cx).palette().text_secondary).child(key))
    })
    .accessibility_label(label)
}

impl Workspace {
    pub(super) fn pins(&self, path: &Path) -> bool {
        self.session.state.pinned.iter().any(|p| same_path(p, path))
    }

    /// The panel shows the lists as they are now, and reads its folders again when `disk` changed.
    fn tell_sidebar(&mut self, disk: bool, cx: &mut Context<Self>) {
        let (recent, pinned) = (self.session.state.recent.clone(), self.session.state.pinned.clone());
        if let Some(side) = &self.sidebar {
            side.update(cx, |s, cx| {
                s.set_lists(recent, pinned, cx);
                if disk {
                    s.refresh(cx);
                }
            });
        }
        self.remember_soon(cx);
    }

    pub(crate) fn pin_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.pins(path) {
            self.session.state.pinned.retain(|p| !same_path(p, path));
        } else {
            self.session.state.pinned.push(path.to_path_buf());
        }
        self.tell_sidebar(false, cx);
    }

    /// On the UI thread on purpose: between the disk and the tabs no save may run, or the old name would come back.
    pub(crate) fn rename_file(&mut self, from: &Path, name: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let to = from.with_file_name(files::check_name(name)?);
        if to == from {
            return Ok(());
        }
        let at = |t: &Entity<crate::tab::EditorTab>, path: &Path, cx: &App| t.read(cx).path().is_some_and(|p| same_path(p, path));
        if !same_path(from, &to) && self.tabs.iter().any(|t| at(t, &to, cx)) {
            return Err(format!("{} sedang terbuka di tab lain", file_name(&to)));
        }
        let open: Vec<_> = self.tabs.iter().filter(|t| at(t, from, cx)).cloned().collect();
        if open.iter().any(|t| t.read(cx).is_saving()) {
            return Err("Berkas ini sedang disimpan. Coba lagi sebentar".into());
        }
        files::rename(from, &to).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!("{} sudah ada di folder ini", file_name(&to)),
            _ => document::io_message(&e),
        })?;
        if let Err(e) = history::follow(&history::dir(), from, &to) {
            log::warn!("the versions of {} stay behind: {e}", from.display());
        }
        for tab in open {
            tab.update(cx, |t, cx| t.moved(to.clone(), cx));
        }
        let saved = self.closed.iter_mut().map(|(t, _)| t).chain(&mut self.unread).chain(&mut self.pending).filter_map(|t| t.path.as_mut());
        let state = &mut self.session.state;
        for path in saved.chain(&mut state.recent).chain(&mut state.pinned).filter(|p| same_path(p, from)) {
            *path = to.clone();
        }
        self.panes.update(cx, |_, cx| cx.notify());
        self.tell_sidebar(true, cx);
        Ok(())
    }

    pub(crate) fn create_file(&mut self, dir: &Path, name: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let path = document::with_ending(dir.join(files::check_name(name)?));
        files::create(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!("{} sudah ada di folder ini", file_name(&path)),
            _ => document::io_message(&e),
        })?;
        self.tell_sidebar(true, cx);
        self.open_paths(vec![path], window, cx);
        Ok(())
    }

    fn duplicate_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        let from = path.to_path_buf();
        cx.spawn(async move |this, cx| {
            let of = from.clone();
            let done = cx.background_executor().spawn(async move { files::duplicate(&of) }).await;
            let _ = this.update(cx, |this, cx| match done {
                Ok(copy) => {
                    notice::say(format!("Dibuat: {}", file_name(&copy)), Tone::Save, cx);
                    this.tell_sidebar(true, cx);
                }
                Err(e) => this.toast(format!("Gagal menggandakan {}", file_name(&from)), document::io_message(&e), true, cx),
            });
        })
        .detach();
    }

    /// The tab of a file that went to the bin closes, unless it holds text that is nowhere else.
    pub(super) fn trash_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let of = path.clone();
            let done = cx.background_executor().spawn(async move { files::trash(&of) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Err(e) = done {
                    return this.toast(format!("Gagal menghapus {}", file_name(&path)), e.to_string(), true, cx);
                }
                let state = &mut this.session.state;
                state.recent.retain(|p| !same_path(p, &path));
                state.pinned.retain(|p| !same_path(p, &path));
                let open: Vec<_> = this.tabs.iter().filter(|t| t.read(cx).path().is_some_and(|p| same_path(p, &path))).cloned().collect();
                for tab in open {
                    if tab.read(cx).is_dirty() {
                        continue;
                    }
                    if let Some((pane, item)) = this.place_of(tab.entity_id(), cx) {
                        this.panes.update(cx, |p, cx| p.close_item(pane, item, true, window, cx));
                    }
                }
                notice::say(format!("{} dipindah ke Recycle Bin", file_name(&path)), Tone::Cut, cx);
                this.tell_sidebar(true, cx);
            });
        })
        .detach();
    }

    fn start_naming(&mut self, job: crate::sidebar::Job, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(side) = self.sidebar.clone() {
            side.update(cx, |s, cx| s.start(job, window, cx));
        }
    }

    /// The menu of a row in the panel, or of the folder it shows.
    pub(super) fn side_menu(&self, m: PopupMenu, target: Target, weak: &WeakEntity<Self>) -> PopupMenu {
        use crate::sidebar::Job;
        type Act = fn(&mut Workspace, &Path, &mut Window, &mut Context<Workspace>);
        let on = |item: PopupMenuItem, path: &Path, f: Act| {
            let (weak, path) = (weak.clone(), path.to_path_buf());
            item.on_click(move |_, window, cx| {
                weak.update(cx, |this, cx| f(this, &path, window, cx)).ok();
            })
        };
        let fresh = |dir: &Path| on(PopupMenuItem::new("Berkas baru di sini…"), dir, |this, dir, window, cx| this.start_naming(Job::New(dir.into()), window, cx));
        let Target { path, dir, pinned_row, root } = target;
        let m = m.max_w(ui(300.));
        let Some(path) = path else {
            return m.item(fresh(&root.unwrap_or_default()));
        };
        let m = if dir {
            m.item(fresh(&path)).separator()
        } else {
            let pin = if self.pins(&path) { "Lepas sematan" } else { "Sematkan di atas" };
            let naming: Act = if pinned_row {
                |this, p, window, cx| this.start_naming(Job::Rename { path: p.into(), pinned: true }, window, cx)
            } else {
                |this, p, window, cx| this.start_naming(Job::Rename { path: p.into(), pinned: false }, window, cx)
            };
            let m = m
                .item(on(PopupMenuItem::new("Buka"), &path, |this, p, window, cx| this.open_paths(vec![p.into()], window, cx)))
                .item(on(PopupMenuItem::new(pin), &path, |this, p, _, cx| this.pin_file(p, cx)))
                .separator()
                .item(on(keyed("Ganti nama…", "F2"), &path, naming))
                .item(on(PopupMenuItem::new("Gandakan berkas"), &path, |this, p, _, cx| this.duplicate_file(p, cx)));
            let m = match path.parent().filter(|_| root.is_some() && !pinned_row) {
                Some(dir) => m.item(fresh(dir)),
                None => m,
            };
            m.separator()
        };
        let m = m
            .item(on(PopupMenuItem::new(if dir { "Salin lokasi folder" } else { "Salin lokasi berkas" }), &path, |_, p, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(p.display().to_string()));
                notice::say("Lokasi disalin", Tone::Copy, cx);
            }))
            .item(on(PopupMenuItem::new("Buka foldernya"), &path, |_, p, _, cx| cx.reveal_path(p)));
        let m = match files::rustyfiles() {
            Some(_) => m.item(on(PopupMenuItem::new("Buka di RustyFiles"), &path, |this, p, _, cx| {
                let started = files::rustyfiles().map(|exe| std::process::Command::new(exe).arg("--select").arg(p).spawn());
                if let Some(Err(e)) = started {
                    this.toast("RustyFiles tidak bisa dibuka", document::io_message(&e), true, cx);
                }
            })),
            None => m,
        };
        if dir {
            return m;
        }
        m.separator().item(on(PopupMenuItem::new("Hapus ke Recycle Bin…"), &path, |this, p, window, cx| this.ask(Question::Trash(p.into()), window, cx)))
    }

    /// F2 over a file in the panel. False when the pointer is elsewhere.
    pub(super) fn rename_under_pointer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(side) = self.sidebar.clone() else { return false };
        let Some(job) = side.read(cx).job_under_pointer() else { return false };
        side.update(cx, |s, cx| s.start(job, window, cx));
        true
    }

    /// The open files with text that is not saved, for their dots.
    pub(super) fn dirty_files(&self, cx: &App) -> Vec<PathBuf> {
        self.tabs.iter().filter(|t| t.read(cx).is_dirty()).filter_map(|t| t.read(cx).path().map(Path::to_path_buf)).collect()
    }
}
