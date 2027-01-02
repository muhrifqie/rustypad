//! The thin row under the text: what could be done with it right now, and when its file was last changed.

use std::time::Duration;

use gpui_kit::component::input::RopeExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::icons::{IconName, icon};
use inal_ui::{Settings, Theme, ui};

use super::chrome::dots;
use super::{EditorTab, Workspace};
use crate::smart::{self, Findings};
use crate::sound::Tone;
use crate::text_tools::Tool;
use crate::{history, keys, mail, notice};

const HEIGHT: f32 = 26.;
const LONGEST_LINE: usize = 4_000;
const LONGEST_SUM: usize = 20_000;

#[derive(Default)]
pub(crate) struct Hints {
    /// The tab and the edit that were looked at.
    of: Option<(EntityId, u64)>,
    found: Findings,
    task: Option<Task<()>>,
}

enum Act {
    Do(Box<dyn Action>),
    Tool(Tool),
    Copy { what: String, text: String },
    Link(String),
    Mail(Vec<String>),
}

struct Hint {
    glyph: IconName,
    label: String,
    act: Act,
}

impl Workspace {
    fn look_again(&mut self, tab: &Entity<EditorTab>, cx: &mut Context<Self>) {
        let now = (tab.entity_id(), tab.read(cx).edits());
        if self.hints.of == Some(now) {
            return;
        }
        if self.hints.of.is_none_or(|(id, _)| id != now.0) {
            self.hints.found = Findings::default();
        }
        self.hints.of = Some(now);
        let (text, sign) = (tab.read(cx).state.read(cx).text().clone(), tab.read(cx).note_sign());
        self.hints.task = (text.len() <= smart::LONGEST).then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(350)).await;
                let found = cx.background_executor().spawn(async move { smart::look(&text.to_string(), sign) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.hints.found = found;
                    cx.notify();
                });
            })
        });
    }

    /// The addresses that WaroengMail can look into: in the selection, else on the lines it touches.
    pub(super) fn mails_here(&self, tab: &Entity<EditorTab>, cx: &mut App) -> Vec<String> {
        let found = {
            let tab = tab.read(cx);
            let state = tab.state.read(cx);
            let text = state.text();
            if tab.is_table() {
                return Vec::new();
            }
            let chosen: Vec<_> = state.selections().into_iter().map(|(r, _)| r).collect();
            if chosen.iter().map(|r| r.len()).sum::<usize>() > LONGEST_SUM {
                return Vec::new();
            }
            let inside = chosen.iter().map(|r| text.slice(r.clone()).to_string()).collect::<Vec<_>>().join("\n");
            let inside = mail::addresses_in(&inside);
            if inside.is_empty() {
                let mut rows: Vec<_> = chosen.iter().flat_map(|r| text.offset_to_point(r.start).row..=text.offset_to_point(r.end).row).collect();
                rows.dedup();
                let lines = rows.into_iter().map(|r| text.slice_line(r)).filter(|l| l.len() <= LONGEST_LINE).map(|l| l.to_string());
                mail::addresses_in(&lines.collect::<Vec<_>>().join("\n"))
            } else {
                inside
            }
        };
        mail::desk(cx).update(cx, |d, cx| d.ours(found, cx))
    }

    fn hints_for(&self, tab: &EditorTab, cx: &App) -> Vec<Hint> {
        let found = &self.hints.found;
        let state = tab.state.read(cx);
        let text = state.text();
        let selection = state.selected_range();
        let mut all = Vec::new();
        // (a hint shows what it would copy)
        if crate::tab::veiled(cx) {
            return all;
        }
        if (1..LONGEST_SUM).contains(&selection.len())
            && let Some((count, total)) = smart::sum(&text.slice(selection.clone()).to_string())
        {
            let total = format!("Rp{}", dots(total as usize));
            all.push(Hint { glyph: IconName::Plus, label: format!("Jumlah {count} baris: {total}"), act: Act::Copy { what: "Jumlah".into(), text: total } });
        }
        let row = text.offset_to_point(state.cursor()).row;
        let line = text.slice_line(row);
        if !tab.is_table() && line.len() <= LONGEST_LINE {
            let start = text.line_start_offset(row);
            let line = line.to_string();
            if let Some(url) = smart::link(&line, state.cursor().saturating_sub(start)) {
                all.push(Hint { glyph: IconName::ExternalLink, label: format!("Buka {}", smart::host(url)), act: Act::Link(url.into()) });
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if selection.is_empty()
                && !tab.is_locked()
                && let Some(found) = crate::calc::find(line)
                && crate::calc::solve(line).is_some_and(|new| new != line)
            {
                all.push(Hint { glyph: IconName::Calculator, label: format!("Hitung: {}", found.result), act: Act::Tool(Tool::Calculate) });
            }
            for (what, text) in smart::cells(line, found, tab.note_sign()) {
                all.push(Hint { glyph: IconName::Copy, label: format!("Salin {what}"), act: Act::Copy { what, text } });
            }
        }
        if found.free > 0 {
            all.push(Hint { glyph: IconName::User, label: format!("Ambil akun (sisa {})", dots(found.free)), act: Act::Do(Box::new(keys::TakeAccount)) });
        }
        if found.separator.is_some() && !tab.is_table() {
            all.push(Hint { glyph: IconName::Table2, label: "Lihat sebagai tabel".into(), act: Act::Do(Box::new(keys::ToggleTable)) });
        }
        if found.doubles > 0 {
            all.push(Hint { glyph: IconName::TriangleAlert, label: format!("{} akun dobel", dots(found.doubles)), act: Act::Do(Box::new(keys::FindDoubles)) });
        }
        if found.json {
            all.push(Hint { glyph: IconName::TextWrap, label: "Rapikan JSON".into(), act: Act::Tool(Tool::JsonFormat) });
        }
        all
    }

    fn follow(&mut self, act: &Act, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            Act::Do(action) => {
                self.focus_editor(window, cx);
                window.dispatch_action(action.boxed_clone(), cx);
            }
            Act::Tool(tool) => self.run_tool(*tool, window, cx),
            Act::Link(url) => cx.open_url(url),
            Act::Mail(emails) => self.check_mail(emails.clone(), window, cx),
            Act::Copy { what, text } => {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                notice::say(format!("{what} disalin"), Tone::Copy, cx);
            }
        }
    }

    pub(super) fn render_hints(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab = self.active_tab(cx).filter(|_| Settings::get(cx).smart_hints)?;
        self.look_again(&tab, cx);
        let p = *Theme::get(cx).palette();
        let mails = self.mails_here(&tab, cx);
        let tab = tab.read(cx);
        let changed = tab.changed_at().map(|at| format!("Diubah {}", smart::ago(at, history::now(), history::offset())));
        let mut hints = self.hints_for(tab, cx);
        if !mails.is_empty() {
            let label = if mails.len() == 1 { "Cek kode".to_string() } else { format!("Cek kode {} email", mails.len()) };
            hints.insert(0, Hint { glyph: IconName::Mail, label, act: Act::Mail(mails) });
        }
        let chip = |id: ElementId| {
            div().id(id).flex().flex_none().items_center().gap(ui(5.)).h(ui(20.)).px(ui(7.)).rounded(ui(5.)).cursor_pointer().hover(move |s| s.bg(p.hover).text_color(p.text))
        };
        let row = div()
            .id("hints")
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(ui(8.))
            .h(ui(HEIGHT))
            .px(ui(6.))
            .text_size(ui(11.5))
            .text_color(p.text_secondary)
            .border_t_1()
            .border_color(p.divider)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(div().id("hints-all").flex().flex_1().min_w_0().items_center().gap(ui(2.)).overflow_x_scroll().children(hints.into_iter().enumerate().map(|(i, hint)| {
                let Hint { glyph, label, act } = hint;
                let whole = if let Act::Link(url) = &act { Some(SharedString::from(url.clone())) } else { None };
                chip(("hint", i).into())
                    .child(icon(glyph, ui(12.), p.accent))
                    .child(label)
                    .when_some(whole, |d, url| d.tooltip(move |window, cx| inal_ui::widgets::tooltip(url.clone(), None, window, cx)))
                    .on_click(cx.listener(move |this, _, window, cx| this.follow(&act, window, cx)))
            })))
            .child(match changed {
                Some(label) => chip("changed".into())
                    .child(label)
                    .tooltip(|window, cx| inal_ui::widgets::tooltip("Lihat riwayat versi".into(), Some("ctrl-alt-h".into()), window, cx))
                    .on_click(cx.listener(|this, _, window, cx| this.show_history(window, cx)))
                    .into_any_element(),
                None => div().flex_none().px(ui(7.)).child("Belum jadi berkas").into_any_element(),
            });
        Some(row.into_any_element())
    }

    pub(super) fn take_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab(cx) else { return };
        match tab.update(cx, |t, cx| t.take_account(window, cx)) {
            Ok(left) => notice::say(format!("Akun disalin dan ditandai digunakan, sisa {left}"), Tone::Take, cx),
            Err(why) => notice::say(why, Tone::Error, cx),
        }
    }
}
