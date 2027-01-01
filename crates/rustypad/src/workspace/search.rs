//! The find and font windows as the main window holds them, and searching a folder.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::StreamExt as _;
use futures::channel::mpsc::unbounded;
use gpui_kit::*;

use super::{Question, Workspace};
use crate::document;
use crate::find::{Query, Replacement, Step};
use crate::find_panel::{FindEvent, FindPanel, Page, Search};
use crate::folder::{self, Event, Job};
use crate::font_panel::{FontClosed, FontPanel};
use crate::rename::{Rename, RenameClosed};
use crate::results::{Results, ResultsEvent, Target};
use crate::tab::EditorTab;

/// Replacing in many files, once the user agrees.
pub(crate) struct FolderReplace {
    pub(crate) files: Vec<PathBuf>,
    pub(crate) count: usize,
    query: Query,
    with: Replacement,
}

impl Workspace {
    pub(crate) fn open_find(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.active_tab(cx);
        // the selection is taken from the text, not when the keyboard is in the window already
        let selected = tab.as_ref().filter(|t| t.read(cx).focus_handle(cx).is_focused(window)).map(|t| t.read(cx).state.read(cx).selected_value());
        self.find_open = true;
        let here = tab.as_ref().and_then(|t| t.read(cx).path()?.parent().map(PathBuf::from));
        self.find.update(cx, |f, cx| {
            f.set_tab(tab, cx);
            f.open(page, selected, window, cx);
            if let (Page::Folder, None, Some(dir)) = (page, &f.options.folder, here) {
                f.set_folder(dir, window, cx);
            }
        });
        cx.notify();
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = false;
        self.find.update(cx, |f, cx| f.leave(cx));
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// F3, with the find window open or not.
    pub(super) fn find_step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab(cx) else { return };
        if tab.read(cx).matches(cx).is_none() {
            return self.open_find(Page::Find, window, cx);
        }
        tab.update(cx, |t, cx| t.find_step(step, cx));
    }

    pub(super) fn open_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| FontPanel::new(window, cx));
        let sub = cx.subscribe_in(&panel, window, |this, _, _: &FontClosed, window, cx| this.close_fonts(window, cx));
        self.fonts = Some((panel, sub));
        cx.notify();
    }

    pub(crate) fn open_rename(&mut self, tab: Entity<EditorTab>, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.new(|cx| Rename::new(tab, window, cx));
        self.show_rename(panel, window, cx);
    }

    pub(super) fn show_rename(&mut self, panel: Entity<Rename>, window: &mut Window, cx: &mut Context<Self>) {
        let sub = cx.subscribe_in(&panel, window, |this, _, _: &RenameClosed, window, cx| {
            this.rename = None;
            this.focus_editor(window, cx);
            // the bar draws the new name, and the session keeps it
            this.panes.update(cx, |_, cx| cx.notify());
            this.remember_soon(cx);
            cx.notify();
        });
        self.rename = Some((panel, sub));
        cx.notify();
    }

    fn close_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fonts = None;
        self.focus_editor(window, cx);
        cx.notify();
    }

    /// Escape closes one thing at a time.
    pub(super) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
        } else if self.fonts.is_some() {
            self.close_fonts(window, cx);
        } else if self.find_open {
            self.close_find(window, cx);
        } else if self.results.is_some() {
            self.results = None;
            cx.notify();
        } else if self.focus_mode {
            self.toggle_focus(window, cx);
        }
    }

    pub(super) fn on_find(&mut self, panel: &Entity<FindPanel>, e: &FindEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            FindEvent::Closed => self.close_find(window, cx),
            FindEvent::Options => {
                self.session.state.find = panel.read(cx).options.clone();
                self.remember_soon(cx);
            }
            FindEvent::PickFolder => {
                let asked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Pilih".into()) });
                let panel = panel.clone();
                cx.spawn_in(window, async move |_, cx| {
                    let Ok(Ok(Some(paths))) = asked.await else { return };
                    let Some(dir) = paths.into_iter().next() else { return };
                    let _ = panel.update_in(cx, |p, window, cx| p.set_folder(dir, window, cx));
                })
                .detach();
            }
            FindEvent::Open(text) => {
                self.new_tab(window, cx);
                if let Some(tab) = self.active_tab(cx) {
                    tab.update(cx, |t, cx| t.fill(text.clone(), window, cx));
                }
            }
            FindEvent::Tell(title, text) => self.toast(*title, text.clone(), false, cx),
            FindEvent::Stop => self.stop_scan.store(true, Ordering::Relaxed),
            FindEvent::Scan(s) => self.scan(s, None, window, cx),
            FindEvent::Replace(s, with) => self.scan(s, Some(with.clone()), window, cx),
        }
    }

    /// Searches the folder. With `with` it only counts, and then asks whether to replace.
    fn scan(&mut self, s: &Search, with: Option<Replacement>, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_scan.store(true, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        self.stop_scan = stop.clone();
        let open = self.tabs.iter().filter_map(|t| {
            let t = t.read(cx);
            Some((t.path()?.to_path_buf(), t.state.read(cx).text().clone()))
        });
        let job = Job {
            dir: s.dir.clone(),
            filter: s.filter.clone(),
            subfolders: s.subfolders,
            hidden: s.hidden,
            query: s.query.clone(),
            open: open.collect(),
        };
        let query = s.query.clone();
        let results = with.is_none().then(|| {
            let results = self.new_results(window, cx);
            results.update(cx, |r, cx| r.start(&s.text, &s.dir, cx));
            results
        });
        let lines = results.is_some();
        let (tx, rx) = unbounded();
        let halt = stop.clone();
        cx.background_executor()
            .spawn(async move {
                folder::scan(&job, lines, &halt, |e| {
                    let _ = tx.unbounded_send(e);
                })
            })
            .detach();
        self.note("Mencari…".into(), true, cx);
        cx.spawn_in(window, async move |this, cx| {
            let (mut files, mut count) = (Vec::new(), 0);
            // what has come in since the last look is shown at once
            let mut rx = rx.ready_chunks(256);
            while let Some(batch) = rx.next().await {
                for e in batch {
                    match e {
                        Event::Hits(h) => {
                            count += h.count;
                            files.push(h.path.clone());
                            if let Some(r) = &results {
                                r.update(cx, |r, cx| r.add(h, cx));
                            }
                        }
                        Event::Failed(e) => {
                            let _ = this.update(cx, |this, cx| this.note(e, false, cx));
                            return;
                        }
                        Event::Done { files: looked, capped } => {
                            let stopped = stop.load(Ordering::Relaxed);
                            let _ = this.update_in(cx, |this, window, cx| {
                                // (another search has taken over)
                                if !Arc::ptr_eq(&this.stop_scan, &stop) {
                                    return;
                                }
                                let mut note = format!("{count} kecocokan di {} dari {looked} berkas", files.len());
                                if stopped {
                                    note += ", dihentikan";
                                } else if capped {
                                    note += ", hanya sebagian yang ditampilkan";
                                }
                                this.note(note, false, cx);
                                if let Some(with) = with.filter(|_| count > 0 && !stopped) {
                                    this.ask(Question::ReplaceInFiles(FolderReplace { files: std::mem::take(&mut files), count, query, with }), window, cx);
                                }
                            });
                            return;
                        }
                    }
                }
                let _ = this.update(cx, |this, cx| {
                    if Arc::ptr_eq(&this.stop_scan, &stop) {
                        this.note(format!("Mencari… {count} kecocokan"), true, cx);
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn note(&mut self, text: String, scanning: bool, cx: &mut Context<Self>) {
        self.find.update(cx, |f, cx| f.set_folder_note(text, scanning, cx));
    }

    pub(super) fn new_results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Results> {
        let results = cx.new(|_| Results::default());
        let sub = cx.subscribe_in(&results, window, Self::on_results);
        self.results = Some((results.clone(), sub));
        cx.notify();
        results
    }

    fn on_results(&mut self, _: &Entity<Results>, e: &ResultsEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            ResultsEvent::Closed => {
                self.results = None;
                self.focus_editor(window, cx);
                cx.notify();
            }
            ResultsEvent::Open { target: Target::Tab(id), line, range } => {
                if self.select(*id, window, cx) {
                    self.show_range(*line, range.clone(), window, cx);
                }
            }
            ResultsEvent::Open { target: Target::File(path), line, range } => {
                let (path, line, range) = (path.clone(), *line, range.clone());
                if self.show_open(&path, window, cx) {
                    return self.show_range(line, range, window, cx);
                }
                let read = {
                    let path = path.clone();
                    cx.background_executor().spawn(async move { document::load(&path) })
                };
                cx.spawn_in(window, async move |this, cx| {
                    let loaded = read.await;
                    let _ = this.update_in(cx, |this, window, cx| match loaded {
                        Ok(l) => {
                            if !this.show_open(&path, window, cx) {
                                this.add_loaded(l, window, cx);
                            }
                            this.show_range(line, range, window, cx);
                        }
                        Err(e) => this.toast(format!("Gagal membuka {}", super::file_name(&path)), e.to_string(), true, cx),
                    });
                })
                .detach();
            }
        }
    }

    fn show_range(&mut self, line: usize, range: std::ops::Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.active_tab(cx) {
            t.update(cx, |t, cx| t.show_range(line, range, window, cx));
            self.focus_editor(window, cx);
        }
    }

    /// Open files are changed in their tab, where it can be undone, and left unsaved; the others on disk.
    pub(super) fn replace_in_files(&mut self, job: FolderReplace, window: &mut Window, cx: &mut Context<Self>) {
        let FolderReplace { files, query, with, .. } = job;
        let (mut in_tabs, mut on_disk) = (0, Vec::new());
        for path in files {
            let tab = self.tabs.iter().find(|t| t.read(cx).path().is_some_and(|p| document::same_path(p, &path))).cloned();
            match tab {
                Some(t) => in_tabs += (t.update(cx, |t, cx| t.replace_all(&query, &with, window, cx)) > 0) as usize,
                None => on_disk.push(path),
            }
        }
        self.note("Mengganti…".into(), true, cx);
        let work = cx.background_executor().spawn(async move {
            let (mut done, mut kept, mut failed) = (0, 0, Vec::new());
            for path in on_disk {
                match folder::replace_in(&path, &query, &with) {
                    Ok(Some(n)) => done += (n > 0) as usize,
                    Ok(None) => kept += 1,
                    Err(e) => failed.push(format!("{}: {e}", super::file_name(&path))),
                }
            }
            (done, kept, failed)
        });
        cx.spawn(async move |this, cx| {
            let (done, kept, failed) = work.await;
            let _ = this.update(cx, |this, cx| {
                let mut body = format!("{done} berkas diubah di disk.");
                if in_tabs > 0 {
                    body += &format!(" {in_tabs} berkas yang terbuka diubah di tabnya dan belum disimpan.");
                }
                if kept > 0 {
                    body += &format!(" {kept} berkas dilewati karena akhir baris atau enkodenya akan ikut berubah.");
                }
                this.note(body.clone(), false, cx);
                this.toast("Penggantian selesai", body, false, cx);
                if let Some(first) = failed.first() {
                    this.toast(format!("{} berkas gagal ditulis", failed.len()), first.clone(), true, cx);
                }
            });
        })
        .detach();
    }
}
