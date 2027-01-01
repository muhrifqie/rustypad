//! Older versions of a file, two texts side by side, and accounts listed twice.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::*;

use super::{EditorTab, Workspace, document, file_name};
use crate::accounts;
use crate::compare::{Compare, CompareEvent, CompareItem, Source};
use crate::folder::LineHit;
use crate::history;
use crate::palette::Entry;
use crate::results::Target;

impl Workspace {
    /// The versions of the file in front, to pick one from.
    pub(super) fn show_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab(cx) else { return };
        let Some(path) = tab.read(cx).path().map(Path::to_path_buf) else {
            return self.toast("Riwayat versi", "Tab ini belum punya berkas. Simpan dulu, lalu tiap simpan jadi satu versi.", false, cx);
        };
        let now = tab.read(cx).state.read(cx).text().clone();
        let read = cx.background_executor().spawn(async move {
            let now = now.to_string();
            let (clock, offset) = (history::now(), history::offset());
            let all = history::list(&history::dir(), &path).into_iter().filter_map(|v| {
                let text = std::fs::read_to_string(&v.file).ok()?;
                Some((history::when(v.at, clock, offset), text.lines().count(), history::difference(&text, &now), text))
            });
            all.collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let all = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if all.is_empty() {
                    return this.toast("Belum ada riwayat", "Versi disimpan setiap kali berkas ini disimpan dengan Ctrl+S.", false, cx);
                }
                let weak = cx.weak_entity();
                let entries = all.into_iter().map(|(when, lines, difference, text)| {
                    let (weak, tab, text, name) = (weak.clone(), tab.clone(), Rc::new(text), when.clone());
                    let detail = if difference == "sama" { format!("{lines} baris · sama dengan sekarang") } else { format!("{lines} baris · sekarang {difference}") };
                    Entry {
                        label: when.into(),
                        detail: detail.into(),
                        keys: None,
                        run: Rc::new(move |window, cx| {
                            let old = Source::Text { name: name.clone().into(), text: text.to_string() };
                            weak.update(cx, |this, cx| this.open_compare(old, Source::Tab(tab.clone()), window, cx)).ok();
                        }),
                    }
                });
                this.show_palette(entries.collect(), "", "Pilih versi untuk dibandingkan dengan yang sekarang", window, cx);
            });
        })
        .detach();
    }

    /// The text in front beside another one: the one on the other side of a split window, else one that is picked.
    pub(super) fn compare_with(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab(cx) else { return };
        let fronts: Vec<EntityId> = self.panes.read(cx).front_items().into_iter().map(|i| i.view().entity_id()).collect();
        let fronts: Vec<Entity<EditorTab>> = fronts.into_iter().filter_map(|id| self.tabs.iter().find(|t| t.entity_id() == id).cloned()).collect();
        if let [a, b] = &fronts[..]
            && a.read(cx).twin(cx).as_ref() != Some(b)
        {
            return self.open_compare(Source::Tab(a.clone()), Source::Tab(b.clone()), window, cx);
        }
        let weak = cx.weak_entity();
        let twin = tab.read(cx).twin(cx);
        let others = self.tabs.iter().filter(|t| **t != tab && twin.as_ref() != Some(*t) && !t.read(cx).is_copy());
        let mut entries: Vec<Entry> = others
            .map(|other| {
                let (weak, tab, other) = (weak.clone(), tab.clone(), other.clone());
                let t = other.read(cx);
                Entry {
                    label: t.title(),
                    detail: t.path().and_then(Path::parent).map_or("Tab".into(), |p| p.display().to_string().into()),
                    keys: None,
                    run: Rc::new(move |window, cx| {
                        weak.update(cx, |this, cx| this.open_compare(Source::Tab(tab.clone()), Source::Tab(other.clone()), window, cx)).ok();
                    }),
                }
            })
            .collect();
        entries.push(Entry {
            label: "Berkas lain…".into(),
            detail: "Pilih dari disk".into(),
            keys: None,
            run: Rc::new(move |window, cx| {
                weak.update(cx, |this, cx| this.compare_with_file(tab.clone(), window, cx)).ok();
            }),
        });
        self.show_palette(entries, "", "Bandingkan dengan…", window, cx);
    }

    fn compare_with_file(&mut self, tab: Entity<EditorTab>, window: &mut Window, cx: &mut Context<Self>) {
        let asked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Bandingkan".into()) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = asked.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let name = file_name(&path);
            let loaded = cx.background_executor().spawn(async move { document::load(&path) }).await;
            let _ = this.update_in(cx, |this, window, cx| match loaded {
                Ok(l) => this.open_compare(Source::Tab(tab), Source::Text { name: name.into(), text: l.decoded.text }, window, cx),
                Err(e) => this.toast(format!("Gagal membuka {name}"), e.to_string(), true, cx),
            });
        })
        .detach();
    }

    pub(crate) fn open_compare(&mut self, left: Source, right: Source, window: &mut Window, cx: &mut Context<Self>) {
        let compare = cx.new(|cx| Compare::new(left, right, window, cx));
        let sub = cx.subscribe_in(&compare, window, |this, _, e: &CompareEvent, window, cx| match e {
            CompareEvent::GoTo { tab, line } => {
                if this.select(tab.entity_id(), window, cx) {
                    tab.update(cx, |t, cx| t.go_to(line + 1, 1, window, cx));
                    this.focus_editor(window, cx);
                }
            }
            CompareEvent::Restore { tab, text } => {
                if this.select(tab.entity_id(), window, cx) {
                    tab.update(cx, |t, cx| t.replace_text(text.clone(), window, cx));
                    this.toast("Versi lama dipulihkan", "Belum disimpan. Ctrl+Z membatalkan, Ctrl+S menyimpan.", false, cx);
                }
            }
            CompareEvent::OpenText(text) => {
                this.new_tab(window, cx);
                if let Some(tab) = this.active_tab(cx) {
                    tab.update(cx, |t, cx| t.fill(text.clone(), window, cx));
                }
            }
        });
        self.compares.push((compare.clone(), sub));
        self.panes.update(cx, |p, cx| p.add_tab(Box::new(CompareItem(compare)), window, cx));
        cx.notify();
    }

    /// Brings the tab to the front. False when it is closed.
    pub(super) fn select(&mut self, tab: EntityId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((pane, item)) = self.place_of(tab, cx) else { return false };
        self.panes.update(cx, |p, cx| p.select_tab(pane, item, window, cx));
        true
    }

    /// Lists the accounts that are in the open texts more than once.
    pub(super) fn find_doubles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tabs: Vec<_> = self.tabs.iter().filter(|t| !t.read(cx).is_copy()).map(|t| (t.entity_id(), t.read(cx).title(), t.read(cx).state.read(cx).text().clone())).collect();
        let found = cx.background_executor().spawn(async move {
            let (names, texts): (Vec<_>, Vec<String>) = tabs.into_iter().map(|(id, title, text)| ((id, title), text.to_string())).unzip();
            (accounts::doubles(&texts), names)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (found, names) = found.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if found.is_empty() {
                    return this.toast("Tidak ada akun dobel", format!("Sudah dicek di {} tab yang terbuka.", names.len()), false, cx);
                }
                let results = this.new_results(window, cx);
                let extra: usize = found.iter().map(|d| d.places.len() - 1).sum();
                let sum = format!("{} akun muncul lebih dari sekali, {extra} baris lebih, di {} tab terbuka", found.len(), names.len());
                let groups = found.into_iter().map(|d| {
                    let places = d.places.into_iter().map(|p| {
                        let (id, title) = &names[p.text];
                        (Arc::new(Target::Tab(*id)), title.clone(), LineHit { line: p.line, range: p.range, text: p.shown, marks: vec![p.mark] })
                    });
                    (d.name.into(), places.collect())
                });
                results.update(cx, |r, cx| r.show_groups("Akun dobel", sum, groups.collect(), cx));
            });
        })
        .detach();
    }
}
