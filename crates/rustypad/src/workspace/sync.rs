//! The rounds that keep the notes in step, and what they bring into the window.

use std::time::Duration;

use gpui_kit::component::input::Rope;
use gpui_kit::*;
use inal_ui::Settings;
use web_time::Instant;

use super::Workspace;
use crate::account::{HubEvent, Status};
use crate::account_popup::{AccountClosed, AccountPopup};
use crate::clips::{self, Quick};
use crate::state::SavedTab;
use crate::sync::{self, Account, Change, Fault, Item, Note, Outcome, QUICK, SETTINGS};
use crate::tab::EditorTab;
use crate::notice;

/// A change goes out this long after it was made; news are asked for more often while the window is in use.
const SEND_AFTER: Duration = Duration::from_secs(3);
const ASK_IN_USE: Duration = Duration::from_secs(15);
const ASK_ASIDE: Duration = Duration::from_secs(120);
const ASK_OFFLINE: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct Sync {
    busy: bool,
    /// Something may have changed here since.
    changed: Option<Instant>,
    asked: Option<Instant>,
    /// Notes that were closed, and notes that became files, until the next round takes them along.
    pub(super) closed: Vec<String>,
    left: Vec<String>,
    /// The tabs were held against what both sides knew, once after the start.
    checked: bool,
}

/// What a round starts from, still to be turned into letters.
enum Raw {
    Note(String, Note, Rope),
    Ready(Item),
}

fn settings_body(s: &Settings) -> String {
    // (how large things are belongs to the screen, and the API to the computer, not to the person)
    serde_json::to_string(&Settings { ui_scale: 1., api: false, api_port: Settings::default().api_port, ..s.clone() }).unwrap_or_default()
}

impl Workspace {
    pub(super) fn open_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.account.is_some() {
            return;
        }
        (self.palette, self.guide, self.popup) = (None, None, None);
        let hub = self.hub.clone();
        let popup = cx.new(|cx| AccountPopup::new(hub, window, cx));
        let sub = cx.subscribe_in(&popup, window, |this, _, _: &AccountClosed, window, cx| {
            this.account = None;
            this.focus_editor(window, cx);
            cx.notify();
        });
        self.account = Some((popup, sub));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn is_syncing(&self) -> bool {
        self.sync.busy
    }

    pub(super) fn sync_soon(&mut self) {
        self.sync.changed.get_or_insert_with(Instant::now);
    }

    pub(super) fn start_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        self._subs.push(cx.subscribe_in(&hub, window, |this, _, e: &HubEvent, window, cx| match e {
            HubEvent::Sync => this.sync_now(true, window, cx),
            HubEvent::Changed => {
                this.sync.checked = false;
                this.sync_now(true, window, cx);
            }
            HubEvent::TakeBack(note) => {
                this.bring_in(None, note.clone(), window, cx);
                notice::say(format!("{} dikembalikan", note.title()), crate::sound::Tone::Save, cx);
            }
        }));
        self._subs.push(cx.observe(&hub, |_, _, cx| cx.notify()));
        self._subs.push(cx.observe_global::<Settings>(|this, _| this.sync_soon()));
        if cfg!(target_family = "wasm") {
            return;
        }
        let file = self.hub.read(cx).file.clone();
        cx.spawn_in(window, async move |this, cx| {
            let account = cx.background_executor().spawn(async move { sync::load(&file) }).await;
            let _ = this.update(cx, |this, cx| {
                this.hub.update(cx, |h, cx| {
                    if h.account.is_none() {
                        h.account = account;
                        cx.notify();
                    }
                })
            });
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let turn = this.update_in(cx, |this, window, cx| {
                    let wait = if this.hub.read(cx).status == Status::Offline {
                        ASK_OFFLINE
                    } else if window.is_window_active() {
                        ASK_IN_USE
                    } else {
                        ASK_ASIDE
                    };
                    let ask = this.sync.asked.is_none_or(|at| at.elapsed() >= wait);
                    let send = this.sync.changed.is_some_and(|at| at.elapsed() >= SEND_AFTER) && this.hub.read(cx).status != Status::Offline;
                    if ask || send {
                        this.sync_now(ask, window, cx);
                    }
                });
                if turn.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// What is here, as the round needs it. A text that gets its first letter becomes a note.
    fn notes_here(&mut self, account: &Account, cx: &mut Context<Self>) -> Vec<Raw> {
        let mut all = Vec::new();
        if account.notes {
            for tab in self.tabs.clone() {
                if tab.read(cx).is_copy() {
                    continue;
                }
                if tab.read(cx).path().is_some() {
                    self.sync.left.extend(tab.update(cx, |t, _| t.note_id.take()));
                    continue;
                }
                let (note, text) = tab.read(cx).note(cx);
                if tab.read(cx).note_id.is_none() && text.len() == 0 {
                    continue;
                }
                let id = tab.update(cx, |t, _| t.note_id.get_or_insert_with(sync::new_id).clone());
                all.push(Raw::Note(id, note, text));
            }
        }
        if account.settings {
            all.push(Raw::Ready(Item { id: SETTINGS.into(), body: settings_body(Settings::get(cx)) }));
        }
        all
    }

    /// Notes what was closed here or became a file.
    fn tell_account(&mut self, account: &mut Account) {
        for (ids, left) in [(std::mem::take(&mut self.sync.closed), false), (std::mem::take(&mut self.sync.left), true)] {
            for id in ids {
                if let Some(known) = account.known.get_mut(&id).filter(|_| account.notes) {
                    (known.left, known.dropped) = (left, !left);
                }
            }
        }
    }

    pub(super) fn sync_now(&mut self, ask: bool, window: &mut Window, cx: &mut Context<Self>) {
        // (tabs still to be read would look closed)
        if self.sync.busy || !self.pending.is_empty() || self.opening > 0 {
            return;
        }
        let Some(mut account) = self.hub.read(cx).signed_in().cloned() else {
            self.sync.changed = None;
            return;
        };
        let here = self.notes_here(&account, cx);
        self.tell_account(&mut account);
        if !std::mem::replace(&mut self.sync.checked, true) {
            let mut ids: Vec<String> = here.iter().filter_map(|r| if let Raw::Note(id, ..) = r { Some(id.clone()) } else { None }).collect();
            ids.extend(self.unread.iter().filter_map(|t| t.note.clone()));
            account.miss(&ids);
        }
        self.sync.busy = true;
        self.sync.changed = None;
        if ask {
            self.sync.asked = Some(Instant::now());
        }
        let (turn, before) = (self.hub.read(cx).turn, account.clone());
        if ask {
            self.hub.update(cx, |h, cx| {
                // (not at every quiet look: the word in the status bar would blink)
                if h.signed_in().is_some_and(|a| a.last == 0) || h.status != Status::Resting {
                    h.status = Status::Working;
                    cx.notify();
                }
            });
        }
        let quick = account.quick.then(clips::file);
        let job = cx.background_executor().spawn(async move {
            let mut locals: Vec<Item> = here
                .into_iter()
                .map(|raw| match raw {
                    Raw::Note(id, note, text) => Item { id, body: Note { text: text.to_string(), ..note }.body() },
                    Raw::Ready(item) => item,
                })
                .collect();
            if let Some(all) = quick.filter(|f| f.exists()).and_then(|f| clips::read(&f).ok()) {
                locals.push(Item { id: QUICK.into(), body: serde_json::to_string(&all).unwrap_or_default() });
            }
            let out = sync::run(&mut account, locals, ask);
            (account, out)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (account, out) = job.await;
            let saved = this.update_in(cx, |this, window, cx| this.end_round(turn, before, account, out, window, cx));
            if let Ok(Some((snapshot, file, account))) = saved {
                // the texts first: with the account alone on disk, an old text would pass for a new change
                let done = cx.background_executor().spawn(async move { snapshot.map_or(Ok(()), |s| s.write()).and_then(|()| sync::save(&file, &account)) }).await;
                if let Err(e) = done {
                    log::warn!("keeping what was synced: {e}");
                    let _ = this.update(cx, |this, cx| this.forget_backups(cx));
                }
            }
            let _ = this.update(cx, |this, _| this.sync.busy = false);
        })
        .detach();
    }

    /// Puts what a round brought into the window; gives what is to be written.
    #[allow(clippy::type_complexity)]
    fn end_round(
        &mut self,
        turn: u64,
        before: Account,
        mut account: Account,
        out: Outcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Option<super::Snapshot>, std::path::PathBuf, Account)> {
        if self.hub.read(cx).turn != turn {
            // someone signed out or in meanwhile: this is not theirs, and is worked out anew
            for (id, known) in before.known {
                match known {
                    k if k.dropped => self.sync.closed.push(id),
                    k if k.left => self.sync.left.push(id),
                    _ => {}
                }
            }
            self.sync_soon();
            self.sync.asked = None;
            return None;
        }
        let (mut brought, changed) = (0, !out.changes.is_empty());
        for change in out.changes {
            let id = match &change {
                Change::New(item) | Change::Replace { item, .. } => item.id.clone(),
                Change::Close { id, .. } => id.clone(),
            };
            if self.take_change(change, window, cx) {
                brought += usize::from(id != SETTINGS && id != QUICK);
                continue;
            }
            // typed in meanwhile: the next round looks at it once more, as a change on both sides
            match before.known.get(&id) {
                Some(known) => drop(account.known.insert(id, known.clone())),
                None => drop(account.known.remove(&id)),
            }
            account.since = account.since.min(before.since);
            self.sync_soon();
        }
        self.tell_account(&mut account);
        if out.asked && out.fault.is_none() {
            account.last = crate::history::now();
        }
        if brought > 0 {
            notice::tell(format!("{brought} catatan diperbarui dari PC lain"), cx);
        }
        if out.doubled > 0 {
            self.toast("Catatan diubah di dua PC", "Dua versinya disimpan. Versi dari PC lain dibuka di tab terpisah.", false, cx);
        }
        let worth = changed || out.sent > 0 || account.known != before.known || account.since != before.since || before.last == 0;
        self.hub.update(cx, |h, cx| {
            let was = h.status.clone();
            h.account = Some(account.clone());
            match (out.fault, out.left_out.first()) {
                (Some(fault), _) => h.troubled(fault),
                (None, Some((_, fault))) => {
                    let n = out.left_out.len();
                    h.status = Status::Trouble(format!("{n} catatan belum ikut. {}", if *fault == Fault::TooBig { "Batasnya sekitar 1 MB per catatan." } else { "Ruang akun sudah penuh." }));
                }
                (None, None) if out.asked => h.status = Status::Resting,
                _ => {}
            }
            if h.status != was || out.asked {
                cx.notify();
            }
        });
        let (file, account) = { let h = self.hub.read(cx); (h.file.clone(), h.account.clone()?) };
        let snapshot = changed.then(|| {
            self.remembered = None;
            self.snapshot(cx).0
        });
        worth.then_some((snapshot, file, account))
    }

    /// False when it was changed here while the round was under way.
    fn take_change(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match change {
            Change::New(item) | Change::Replace { item, .. } if item.id == QUICK => {
                serde_json::from_str::<Vec<Quick>>(&item.body).is_ok_and(|all| clips::write(&clips::file(), all).inspect_err(|e| log::warn!("teks-cepat.toml: {e}")).is_ok())
            }
            Change::New(item) | Change::Replace { item, .. } if item.id == SETTINGS => {
                let Ok(new) = serde_json::from_str::<Settings>(&item.body) else { return true };
                Settings::update(cx, |s| *s = Settings { ui_scale: s.ui_scale, api: s.api, api_port: s.api_port, ..new });
                true
            }
            Change::New(item) => {
                if let Some(note) = Note::read(&item.body) {
                    self.bring_in(Some(item.id), note, window, cx);
                }
                true
            }
            Change::Replace { item, was } => {
                let Some(tab) = self.note_tab(&item.id, &was, cx) else { return false };
                if let Some(note) = Note::read(&item.body) {
                    tab.update(cx, |t, cx| t.adopt(note, window, cx));
                }
                true
            }
            Change::Close { id, was } => {
                let Some(tab) = self.note_tab(&id, &was, cx) else { return false };
                tab.update(cx, |t, _| t.note_id = None);
                let twin = tab.read(cx).twin(cx);
                for tab in twin.into_iter().chain([tab]) {
                    if let Some((pane, item)) = self.place_of(tab.entity_id(), cx) {
                        self.panes.update(cx, |p, cx| p.close_item(pane, item, true, window, cx));
                    }
                }
                true
            }
        }
    }

    fn note_tab(&self, id: &str, was: &str, cx: &App) -> Option<Entity<EditorTab>> {
        let tab = self.tabs.iter().find(|t| t.read(cx).note_id.as_deref() == Some(id))?;
        let (note, text) = tab.read(cx).note(cx);
        (sync::hash(&Note { text: text.to_string(), ..note }.body()) == was).then(|| tab.clone())
    }

    /// A note in a tab of its own, behind the one in use.
    fn bring_in(&mut self, id: Option<String>, note: Note, window: &mut Window, cx: &mut Context<Self>) {
        let (front, focus) = (self.active_tab(cx), window.focused(cx));
        let taken = note.number == 0 || self.tabs.iter().any(|t| t.read(cx).path().is_none() && !t.read(cx).is_untouched(cx) && t.read(cx).note(cx).0.number == note.number);
        let number = if taken { self.next_untitled } else { note.number };
        self.next_untitled = self.next_untitled.max(number + 1);
        let saved = SavedTab {
            number,
            format: note.format,
            language: note.language,
            pinned: note.pinned,
            name: note.name,
            color: note.color,
            locked: note.locked,
            note: id,
            ..Default::default()
        };
        let tab = cx.new(|cx| {
            let mut tab = EditorTab::from_unsaved(&saved, note.text, None, window, cx);
            tab.forget_backup();
            tab
        });
        let unused = front.as_ref().is_some_and(|t| t.read(cx).is_untouched(cx) && t.read(cx).note_id.is_none());
        if unused {
            self.replace_unused(tab, window, cx);
        } else {
            self.add(tab, window, cx);
            if let Some(front) = front {
                self.select(front.entity_id(), window, cx);
            }
        }
        // (someone may be typing in a popup)
        if self.account.is_some()
            && let Some(focus) = focus
        {
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        self.remember_soon(cx);
    }
}
