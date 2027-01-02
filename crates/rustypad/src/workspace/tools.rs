//! The text commands, the command palette and going to a line.

use std::rc::Rc;

use gpui_kit::*;

use super::{PopupKind, Workspace};
use crate::guide::{Guide, GuideClosed};
use crate::keys;
use crate::prefs::{EditFile, Prefs, PrefsItem};
use crate::notes::Status;
use crate::palette::{Entry, Palette, PaletteEvent};
use crate::ai_popup::{self, AiEvent, AiPopup};
use crate::mail_popup::{MailEvent, MailPopup};
use crate::share_popup::{Goods, ShareClosed, SharePopup};
use crate::text_tools::Tool;

pub(crate) const TOOL_KEYS: [(Tool, &str); 9] = [
    (Tool::Duplicate, "ctrl-d"),
    (Tool::DeleteLine, "ctrl-shift-k"),
    (Tool::MoveUp, "alt-up"),
    (Tool::MoveDown, "alt-down"),
    (Tool::JoinLines, "ctrl-j"),
    (Tool::Calculate, "f9"),
    (Tool::Upper, "ctrl-shift-u"),
    (Tool::Lower, "ctrl-u"),
    (Tool::JsonFormat, "ctrl-alt-j"),
];

impl Workspace {
    pub(crate) fn run_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab(cx) else { return };
        if let Err(e) = tab.update(cx, |t, cx| t.run_tool(tool, window, cx)) {
            self.toast(tool.label(), e, true, cx);
        }
    }

    /// The shortcuts change the text only while the keyboard is in it, not from a field of the find window.
    fn in_text(&self, window: &Window, cx: &App) -> bool {
        self.active_tab(cx).is_some_and(|t| t.read(cx).focus_handle(cx).is_focused(window))
    }

    fn go_to_bookmark(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab(cx) else { return };
        if !tab.update(cx, |t, cx| t.go_to_bookmark(back, cx)) {
            self.toast("Penanda baris", "Belum ada penanda. Ctrl+F2 menandai baris kursor.", false, cx);
        }
    }

    fn mark_lines(&mut self, status: Status, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab(cx).filter(|_| self.in_text(window, cx)) else { return };
        if !tab.update(cx, |t, cx| t.mark_lines(status, window, cx)) {
            self.toast("Tandai baris", "Tanda status hanya untuk teks biasa dan Markdown.", false, cx);
        }
    }

    pub(super) fn tool_actions(&self, d: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        d.on_action(cx.listener(|this, a: &keys::RunTool, window, cx| {
            if this.in_text(window, cx) {
                this.run_tool(Tool::ALL[a.0], window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &keys::ToggleComment, window, cx| {
            let Some(tab) = this.active_tab(cx).filter(|_| this.in_text(window, cx)) else { return };
            if !tab.update(cx, |t, cx| t.toggle_comment(window, cx)) {
                this.toast("Komentar", "Jenis berkas ini tidak punya komentar per baris.", false, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &keys::ToggleCheck, window, cx| {
            if let Some(tab) = this.active_tab(cx).filter(|_| this.in_text(window, cx)) {
                tab.update(cx, |t, cx| t.toggle_check(window, cx));
            }
        }))
        .on_action(cx.listener(|this, _: &keys::MakePassword, window, cx| {
            let Some(tab) = this.active_tab(cx).filter(|_| this.in_text(window, cx)) else { return };
            #[cfg(windows)]
            {
                use ring::rand::SecureRandom as _;
                let random = ring::rand::SystemRandom::new();
                let new = crate::extras::password(|bytes| random.fill(bytes).is_ok());
                match new {
                    Some(new) => {
                        tab.update(cx, |t, cx| t.insert(&new, window, cx));
                        crate::notice::say("Password acak disisipkan", crate::sound::Tone::Save, cx);
                    }
                    None => this.toast("Buat password", "Windows tidak memberi angka acak. Coba lagi.", true, cx),
                }
            }
            #[cfg(not(windows))]
            {
                let _ = tab;
                crate::notice::say("Buat password hanya ada di aplikasi Windows", crate::sound::Tone::Error, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &keys::Print, _, cx| this.print(cx)))
        .on_action(cx.listener(|this, _: &keys::RenewApiToken, window, cx| {
            #[cfg(windows)]
            this.renew_api_token(window, cx);
            #[cfg(not(windows))]
            let _ = (this, window, cx);
        }))
        .on_action(cx.listener(|this, _: &keys::AskAi, window, cx| this.open_ai(window, cx)))
        .on_action(cx.listener(|this, _: &keys::ShowMail, window, cx| this.open_mail(window, cx)))
        .on_action(cx.listener(|this, _: &keys::CheckUpdate, window, cx| this.step_update(window, cx)))
        .on_action(cx.listener(|this, _: &keys::ToggleBookmark, window, cx| {
            if let Some(tab) = this.active_tab(cx).filter(|_| this.in_text(window, cx)) {
                tab.update(cx, |t, cx| t.toggle_bookmark(cx));
            }
        }))
        .on_action(cx.listener(|this, _: &keys::NextBookmark, _, cx| this.go_to_bookmark(false, cx)))
        .on_action(cx.listener(|this, _: &keys::PrevBookmark, _, cx| this.go_to_bookmark(true, cx)))
        .on_action(cx.listener(|this, _: &keys::ToggleTable, window, cx| {
            if let Some(tab) = this.active_tab(cx) {
                tab.update(cx, |t, cx| t.toggle_table(window, cx));
            }
        }))
        .on_action(cx.listener(|this, _: &keys::MarkUsed, window, cx| this.mark_lines(Status::Used, window, cx)))
        .on_action(cx.listener(|this, _: &keys::MarkDead, window, cx| this.mark_lines(Status::Dead, window, cx)))
        .on_action(cx.listener(|this, _: &keys::MarkActive, window, cx| this.mark_lines(Status::Active, window, cx)))
        .on_action(cx.listener(|this, _: &keys::SelectNext, window, cx| {
            if let Some(tab) = this.active_tab(cx).filter(|_| this.in_text(window, cx)) {
                tab.update(cx, |t, cx| t.select_next(cx));
            }
        }))
        .on_action(cx.listener(|this, _: &keys::SelectSame, window, cx| {
            if let Some(tab) = this.active_tab(cx).filter(|_| this.in_text(window, cx)) {
                tab.update(cx, |t, cx| t.select_same(cx));
            }
        }))
        .on_action(cx.listener(|this, _: &keys::TextMenu, window, cx| this.open_popup(PopupKind::Text(window.mouse_position()), window, cx)))
        .on_action(cx.listener(|this, _: &keys::ShowGuide, window, cx| this.toggle_guide(window, cx)))
        .on_action(cx.listener(|this, _: &keys::ShowHistory, window, cx| this.show_history(window, cx)))
        .on_action(cx.listener(|this, _: &keys::CompareWith, window, cx| this.compare_with(window, cx)))
        .on_action(cx.listener(|this, _: &keys::FindDoubles, window, cx| this.find_doubles(window, cx)))
        .on_action(cx.listener(|this, _: &keys::TakeAccount, window, cx| this.take_account(window, cx)))
        .on_action(cx.listener(|this, _: &keys::Share, window, cx| this.open_share(window, cx)))
        .on_action(cx.listener(|this, _: &keys::ShowPrefs, window, cx| this.open_prefs(window, cx)))
        .on_action(cx.listener(|this, _: &keys::CommandPalette, window, cx| this.open_palette("", window, cx)))
        .on_action(cx.listener(|this, _: &keys::GoToLine, window, cx| this.open_palette(":", window, cx)))
    }

    fn entries(&self, cx: &mut Context<Self>) -> Vec<Entry> {
        let action = |label: &'static str, detail: &'static str, keys: &'static str, action: Box<dyn Action>| Entry {
            label: label.into(),
            detail: detail.into(),
            keys: (!keys.is_empty()).then(|| keys.into()),
            run: Rc::new(move |window, cx| window.dispatch_action(action.boxed_clone(), cx)),
        };
        use gpui_kit::component::input::{Redo, Replace, Search, Undo};
        let mut all = vec![
            action("Baru", "Berkas", "ctrl-n", Box::new(keys::NewTab)),
            action("Buka…", "Berkas", "ctrl-o", Box::new(keys::OpenFile)),
            action("Simpan", "Berkas", "ctrl-s", Box::new(keys::Save)),
            action("Simpan sebagai…", "Berkas", "ctrl-shift-s", Box::new(keys::SaveAs)),
            action("Simpan semua", "Berkas", "ctrl-alt-s", Box::new(keys::SaveAll)),
            action("Riwayat versi…", "Berkas", "ctrl-alt-h", Box::new(keys::ShowHistory)),
            action("Bandingkan dengan…", "Berkas", "ctrl-alt-d", Box::new(keys::CompareWith)),
            action("Bagikan lewat tautan", "Berkas", "ctrl-alt-b", Box::new(keys::Share)),
            action("Akun dan sinkron", "Berkas", "ctrl-alt-u", Box::new(keys::ShowAccount)),
            action("Cetak…", "Berkas", "ctrl-alt-k", Box::new(keys::Print)),
            action("Ambil akun berikutnya", "Alat teks", "ctrl-alt-a", Box::new(keys::TakeAccount)),
            action("Cari akun dobel", "Alat teks", "ctrl-alt-e", Box::new(keys::FindDoubles)),
            action("Tutup tab", "Berkas", "ctrl-w", Box::new(keys::CloseTab)),
            action("Buka lagi tab yang ditutup", "Berkas", "ctrl-shift-w", Box::new(keys::ReopenTab)),
            action("Sematkan atau lepas tab", "Berkas", "ctrl-alt-p", Box::new(keys::PinTab)),
            action("Urungkan", "Edit", "ctrl-z", Box::new(Undo)),
            action("Ulangi", "Edit", "ctrl-y", Box::new(Redo)),
            action("Pilih kata yang sama berikutnya", "Edit", "alt-j", Box::new(keys::SelectNext)),
            action("Pilih semua kata yang sama", "Edit", "ctrl-shift-l", Box::new(keys::SelectSame)),
            action("Komentar / batal komentar", "Edit", "ctrl-/", Box::new(keys::ToggleComment)),
            action("Tandai digunakan", "Edit", "ctrl-1", Box::new(keys::MarkUsed)),
            action("Tandai mati", "Edit", "ctrl-2", Box::new(keys::MarkDead)),
            action("Tandai aktif", "Edit", "ctrl-3", Box::new(keys::MarkActive)),
            action("Ke baris…", "Cari", "ctrl-g", Box::new(keys::GoToLine)),
            action("Cari…", "Cari", "ctrl-f", Box::new(Search)),
            action("Ganti…", "Cari", "ctrl-h", Box::new(Replace)),
            action("Cari di folder…", "Cari", "ctrl-shift-f", Box::new(keys::FindInFolder)),
            action("Saring baris…", "Cari", "ctrl-alt-f", Box::new(keys::FilterLines)),
            action("Pasang / lepas penanda baris", "Cari", "ctrl-f2", Box::new(keys::ToggleBookmark)),
            action("Ke penanda berikutnya", "Cari", "f2", Box::new(keys::NextBookmark)),
            action("Ke penanda sebelumnya", "Cari", "shift-f2", Box::new(keys::PrevBookmark)),
            action("Bagi layar / gabungkan lagi", "Tampilan", "ctrl-\\", Box::new(keys::ToggleSplit)),
            action("Bagi layar ke kanan", "Tampilan", "", Box::new(keys::SplitRight)),
            action("Bagi layar ke bawah", "Tampilan", "ctrl-shift-\\", Box::new(keys::SplitDown)),
            action("Ke panel sebelah", "Tampilan", "f8", Box::new(keys::NextPane)),
            action("Panduan pintasan keyboard", "Bantuan", "f1", Box::new(keys::ShowGuide)),
            action("Pengaturan", "Bantuan", "ctrl-,", Box::new(keys::ShowPrefs)),
            action("Mode tabel", "Tampilan", "ctrl-shift-t", Box::new(keys::ToggleTable)),
            action("Lompat ke tab atau berkas…", "Berkas", "ctrl-p", Box::new(keys::QuickJump)),
            action("Panel folder", "Tampilan", "ctrl-b", Box::new(keys::ToggleSidebar)),
            action("Pratinjau Markdown", "Tampilan", "ctrl-shift-m", Box::new(keys::TogglePreview)),
            action("Peta dokumen", "Tampilan", "ctrl-alt-m", Box::new(keys::ToggleMinimap)),
            action("Mode sensor: tutup password", "Tampilan", "ctrl-alt-x", Box::new(keys::ToggleVeil)),
            action("Mode fokus (layar penuh)", "Tampilan", "f11", Box::new(keys::ToggleFocus)),
            action("Jendela selalu di atas", "Tampilan", "ctrl-alt-t", Box::new(keys::ToggleOnTop)),
            action("Kunci / buka kunci tab", "Berkas", "ctrl-alt-l", Box::new(keys::ToggleLock)),
            action("Gandakan tab", "Berkas", "", Box::new(keys::DuplicateTab)),
            action("Riwayat salin…", "Edit", "ctrl-shift-v", Box::new(keys::ClipHistory)),
            action("Teks cepat…", "Edit", "ctrl-alt-v", Box::new(keys::QuickTexts)),
            action("Simpan pilihan jadi teks cepat…", "Edit", "", Box::new(keys::KeepQuick)),
            action("Sisipkan tanggal dan jam", "Edit", "f5", Box::new(keys::InsertDate)),
            action("Perintah AI…", "Alat teks", "ctrl-i", Box::new(keys::AskAi)),
            action("Email OTP: buat email dan tunggu kode…", "Alat teks", "ctrl-alt-o", Box::new(keys::ShowMail)),
            action("Centang daftar", "Edit", "ctrl-enter", Box::new(keys::ToggleCheck)),
            action("Buat password acak", "Edit", "ctrl-alt-g", Box::new(keys::MakePassword)),
            action("Cek pembaruan", "Bantuan", "", Box::new(keys::CheckUpdate)),
            action("Statistik teks", "Alat teks", "ctrl-alt-i", Box::new(keys::TextStats)),
            action("Bungkus kata", "Tampilan", "alt-z", Box::new(keys::ToggleWrap)),
            action("Nomor baris", "Tampilan", "", Box::new(keys::ToggleNumbers)),
            action("Tampilkan spasi", "Tampilan", "", Box::new(keys::ToggleSpaces)),
            action("Ganti font…", "Tampilan", "", Box::new(keys::ChooseFont)),
            action("Ganti mode terang / gelap", "Tampilan", "", Box::new(keys::ToggleTheme)),
            action("Perbesar teks", "Tampilan", "ctrl-+", Box::new(keys::ZoomIn)),
            action("Perkecil teks", "Tampilan", "ctrl--", Box::new(keys::ZoomOut)),
            action("Ukuran teks normal", "Tampilan", "ctrl-0", Box::new(keys::ZoomReset)),
        ];
        let weak = cx.weak_entity();
        for tool in Tool::ALL.iter().copied() {
            let weak = weak.clone();
            all.push(Entry {
                label: tool.label().into(),
                detail: "Alat teks".into(),
                keys: TOOL_KEYS.iter().find(|(t, _)| *t == tool).map(|(_, k)| (*k).into()),
                run: Rc::new(move |window, cx| {
                    weak.update(cx, |this, cx| this.run_tool(tool, window, cx)).ok();
                }),
            });
        }
        all.extend(self.extract_entries(cx));
        all.extend(self.tab_entries(cx));
        all
    }

    /// One for each open tab: it brings the tab to the front.
    pub(super) fn tab_entries(&self, cx: &mut Context<Self>) -> Vec<Entry> {
        let weak = cx.weak_entity();
        let mut all = Vec::new();
        for tab in &self.tabs {
            let (weak, id) = (weak.clone(), tab.entity_id());
            let t = tab.read(cx);
            all.push(Entry {
                label: t.title(),
                detail: t.path().and_then(|p| p.parent()).map_or("Tab".into(), |p| p.display().to_string().into()),
                keys: None,
                run: Rc::new(move |window, cx| {
                    weak.update(cx, |this, cx| {
                        if let Some((pane, item)) = this.place_of(id, cx) {
                            this.panes.update(cx, |p, cx| p.select_tab(pane, item, window, cx));
                        }
                    })
                    .ok();
                }),
            });
        }
        all
    }

    pub(crate) fn open_palette(&mut self, start: &str, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.entries(cx);
        self.show_palette(entries, start, "Ketik perintah, nama tab, atau :nomor baris", window, cx);
    }

    pub(super) fn show_palette(&mut self, entries: Vec<Entry>, start: &str, hint: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let palette = cx.new(|cx| Palette::new(entries, start, hint, window, cx));
        let sub = cx.subscribe_in(&palette, window, |this, _, e: &PaletteEvent, window, cx| {
            this.close_palette(window, cx);
            match e {
                PaletteEvent::Closed => {}
                // (it may change this very view, which is in use until this is over)
                PaletteEvent::Run(entry) => {
                    let run = entry.run.clone();
                    window.defer(cx, move |window, cx| run(window, cx));
                }
                PaletteEvent::GoTo { line, column } => {
                    if let Some(t) = this.active_tab(cx) {
                        t.update(cx, |t, cx| t.go_to(*line, *column, window, cx));
                    }
                }
            }
        });
        self.palette = Some((palette, sub));
        cx.notify();
    }

    fn toggle_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.guide.take().is_some() {
            self.focus_editor(window, cx);
        } else {
            self.palette = None;
            let guide = cx.new(|cx| Guide::new(window, cx));
            let sub = cx.subscribe_in(&guide, window, |this, _, _: &GuideClosed, window, cx| {
                this.guide = None;
                this.focus_editor(window, cx);
                cx.notify();
            });
            self.guide = Some((guide, sub));
        }
        cx.notify();
    }

    /// The popup that shares the text in front.
    fn open_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.share.is_some() {
            return;
        }
        self.palette = None;
        self.guide = None;
        let goods = self.active_tab(cx).map(|tab| {
            let tab = tab.read(cx);
            let state = tab.state.read(cx);
            let whole = state.text().to_string();
            let mut rows: Vec<_> = state
                .selections()
                .into_iter()
                .filter(|(r, _)| !r.is_empty())
                .map(|(r, _)| {
                    let start = whole[..r.start].rfind('\n').map_or(0, |i| i + 1);
                    // a selection that ends at a line's start leaves that line out
                    let end = if whole[..r.end].ends_with('\n') { r.end } else { whole[r.end..].find('\n').map_or(whole.len(), |i| r.end + i + 1) };
                    start..end
                })
                .collect();
            rows.sort_by_key(|r| r.start);
            rows.dedup_by(|next, last| {
                let joins = next.start < last.end;
                last.end = if joins { last.end.max(next.end) } else { last.end };
                joins
            });
            let part: String = rows.into_iter().map(|r| &whole[r]).collect();
            Goods { name: tab.title().to_string(), part: (!part.is_empty()).then(|| part.trim_end_matches(['\r', '\n']).to_string()), whole }
        });
        let goods = goods.unwrap_or_else(|| Goods { name: "Tanpa judul".into(), whole: String::new(), part: None });
        let popup = cx.new(|cx| SharePopup::new(goods, window, cx));
        let sub = cx.subscribe_in(&popup, window, |this, _, _: &ShareClosed, window, cx| {
            this.share = None;
            this.focus_editor(window, cx);
            cx.notify();
        });
        self.share = Some((popup, sub));
        cx.notify();
    }

    /// The popup that changes the selection, or the whole text, by an order in words.
    fn open_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab(cx).filter(|_| self.ai.is_none()) else { return };
        (self.palette, self.guide) = (None, None);
        let goods = {
            let t = tab.read(cx);
            let (text, selection) = (t.state.read(cx).text(), t.state.read(cx).selected_range());
            let part = !selection.is_empty();
            let range = if part { selection } else { 0..text.len() };
            ai_popup::Goods { text: text.slice(range.clone()).to_string(), range, part, locked: t.is_locked(), language: t.language() }
        };
        let popup = cx.new(|cx| AiPopup::new(goods, window, cx));
        let sub = cx.subscribe_in(&popup, window, move |this, popup, e: &AiEvent, window, cx| {
            match e {
                AiEvent::Close => {}
                AiEvent::Prefs => {
                    this.ai = None;
                    this.open_prefs(window, cx);
                    return cx.notify();
                }
                AiEvent::Apply(new) => {
                    let (range, old) = { let g = &popup.read(cx).goods; (g.range.clone(), g.text.clone()) };
                    let same = { let t = tab.read(cx).state.read(cx).text(); range.end <= t.len() && t.slice(range.clone()).to_string() == old };
                    // (another program or the API may have changed it meanwhile)
                    if !same {
                        return this.toast("Teksnya sudah berubah", "Pakai tombol Ke tab baru supaya tidak ada yang tertimpa.", true, cx);
                    }
                    let select = range.start..range.start + new.len();
                    tab.update(cx, |t, cx| t.swap(range, new.clone(), select, window, cx));
                    crate::notice::say("Teks diganti. Ctrl+Z mengembalikan", crate::sound::Tone::Save, cx);
                }
                AiEvent::NewTab(new) => {
                    this.new_tab(window, cx);
                    if let Some(tab) = this.active_tab(cx) {
                        tab.update(cx, |t, cx| {
                            t.rename("Hasil AI".into(), cx);
                            t.fill(new.clone(), window, cx);
                        });
                    }
                }
            }
            this.ai = None;
            this.focus_editor(window, cx);
            cx.notify();
        });
        self.ai = Some((popup, sub));
        cx.notify();
    }

    /// Looks for the codes of addresses that stand in a text.
    pub(super) fn check_mail(&mut self, emails: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_mail(window, cx);
        crate::mail::desk(cx).update(cx, |d, cx| d.check(emails, cx));
    }

    /// The popup with throwaway addresses and their codes.
    fn open_mail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mail.is_some() {
            return;
        }
        (self.palette, self.guide) = (None, None);
        let popup = cx.new(|cx| MailPopup::new(window, cx));
        let sub = cx.subscribe_in(&popup, window, |this, _, e: &MailEvent, window, cx| {
            match e {
                MailEvent::Close => {}
                MailEvent::Write(lines) => {
                    if this.active_tab(cx).is_none_or(|t| t.read(cx).is_locked()) {
                        this.new_tab(window, cx);
                    }
                    if let Some(tab) = this.active_tab(cx) {
                        tab.update(cx, |t, cx| {
                            // on lines of their own, below the one with the caret
                            let (at, new) = {
                                let s = t.state.read(cx);
                                let (text, caret) = (s.text().to_string(), s.selected_range().end);
                                let start = text[..caret].rfind('\n').map_or(0, |i| i + 1);
                                let end = text[caret..].find('\n').map_or(text.len(), |i| caret + i);
                                let end = if text[..end].ends_with('\r') { end - 1 } else { end };
                                (end.max(start), if end > start { format!("\n{}", lines.trim_end()) } else { lines.trim_end().to_string() })
                            };
                            let caret = at + new.len();
                            t.swap(at..at, new, caret..caret, window, cx);
                        });
                    }
                }
                MailEvent::Read(letter) => {
                    this.new_tab(window, cx);
                    if let Some(tab) = this.active_tab(cx) {
                        tab.update(cx, |t, cx| {
                            t.rename("Email masuk".into(), cx);
                            t.fill(letter.clone(), window, cx);
                        });
                    }
                }
            }
            this.mail = None;
            this.focus_editor(window, cx);
            cx.notify();
        });
        self.mail = Some((popup, sub));
        cx.notify();
    }

    /// The settings page, in a tab of its own; there is one.
    pub(crate) fn open_prefs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        if let Some((pane, item)) = self.prefs.as_ref().and_then(|(p, _)| self.place_of(p.entity_id(), cx)) {
            return self.panes.update(cx, |p, cx| p.select_tab(pane, item, window, cx));
        }
        let prefs = cx.new(|cx| Prefs::new(window, cx));
        let sub = cx.subscribe_in(&prefs, window, |_, _, _: &EditFile, window, cx| {
            let (path, settings) = (inal_ui::paths::settings_file(), inal_ui::Settings::get(cx).clone());
            let file = path.clone();
            // until something is changed there is no file
            let ready = cx.background_executor().spawn(async move { if file.exists() { Ok(()) } else { settings.save() } });
            cx.spawn_in(window, async move |this, cx| {
                let ready = ready.await;
                let _ = this.update_in(cx, |this, window, cx| match ready {
                    Ok(()) => this.open_paths(vec![path], window, cx),
                    Err(e) => this.toast("Gagal menulis settings.toml", e.to_string(), true, cx),
                });
            })
            .detach();
        });
        self.prefs = Some((prefs.clone(), sub));
        self.panes.update(cx, |p, cx| p.add_tab(Box::new(PrefsItem(prefs)), window, cx));
        cx.notify();
    }

    pub(super) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.focus_editor(window, cx);
        cx.notify();
    }
}
