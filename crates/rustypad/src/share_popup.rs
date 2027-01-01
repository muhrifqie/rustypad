//! The popup that makes share links and lists the ones still open.

use std::time::Duration;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::icons::{IconName, icon};
use inal_ui::look::Palette;
use inal_ui::widgets::icon_button;
use inal_ui::{TEXT, Theme, ui};

use crate::share::{self, Book, LIVES, Link, Parcel};
use crate::motion::{Enter, enter};
use crate::{float, history};

const WIDTH: f32 = 680.;

/// What there is to share: the whole text, and the selected lines when there are any.
pub struct Goods {
    pub name: String,
    pub whole: String,
    pub part: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Busy {
    Reading,
    Making,
    Revoking,
}

pub struct ShareClosed;

pub struct SharePopup {
    focus: FocusHandle,
    scroll: ScrollHandle,
    goods: Goods,
    part: bool,
    life: usize,
    password: Entity<InputState>,
    book: Book,
    busy: Option<Busy>,
    made: Option<String>,
    /// What was just copied, for a moment.
    copied: Option<(String, Task<()>)>,
    sure: Option<(String, Task<()>)>,
    error: Option<String>,
    _subs: [Subscription; 2],
}

impl EventEmitter<ShareClosed> for SharePopup {}

impl Focusable for SharePopup {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SharePopup {
    pub fn new(goods: Goods, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password = cx.new(|cx| InputState::new(window, cx).placeholder("Kosongkan kalau tidak perlu").masked(true));
        let subs = [cx.subscribe(&password, |_, _, _: &InputEvent, cx| cx.notify()), cx.observe_global::<Theme>(|_, cx| cx.notify())];
        let mut page = Self {
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            part: goods.part.is_some(),
            goods,
            life: LIVES.len() - 1,
            password,
            book: Book::default(),
            busy: None,
            made: None,
            copied: None,
            sure: None,
            error: None,
            _subs: subs,
        };
        page.read(cx);
        window.focus(&page.focus, cx);
        page
    }

    /// Not while a link is being made or revoked: its outcome still has to be written down.
    fn close(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.busy, Some(Busy::Making | Busy::Revoking)) {
            cx.emit(ShareClosed);
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        self.busy = Some(Busy::Reading);
        let job = cx.background_executor().spawn(async { share::load() });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let once = this.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok(book) => this.book = book,
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
                let ids = this.book.links.iter().filter(|l| !l.used).map(|l| l.id.clone()).collect::<Vec<_>>();
                (this.book.address.clone(), ids)
            });
            let Ok((address, ids)) = once else { return };
            if ids.is_empty() {
                return;
            }
            let seen = cx.background_executor().spawn(async move { share::refresh(&address, &ids) }).await;
            let _ = this.update(cx, |this, cx| {
                for (id, seen) in seen {
                    let Some(link) = this.book.links.iter_mut().find(|l| l.id == id) else { continue };
                    match seen {
                        Some(seen) => {
                            (link.opens, link.last) = (seen.opens, seen.last);
                            link.created = if seen.created > 0 { seen.created } else { link.created };
                        }
                        None => link.used = true,
                    }
                }
                if this.busy.is_none() {
                    this.keep();
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() || !self.book.ready() {
            return;
        }
        let text = self.goods.part.as_ref().filter(|_| self.part).unwrap_or(&self.goods.whole).clone();
        if text.trim().is_empty() {
            self.error = Some("Teksnya kosong, belum ada yang bisa dibagikan.".into());
            return cx.notify();
        }
        let parcel = Parcel { name: self.goods.name.clone(), text, password: self.password.read(cx).value().to_string(), life: LIVES[self.life].0 };
        let (address, token) = (self.book.address.clone(), self.book.token.clone());
        (self.busy, self.error, self.made) = (Some(Busy::Making), None, None);
        let job = cx.background_executor().spawn(async move { share::make(&address, &token, &parcel) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok(link) => {
                        this.made = Some(link.url.clone());
                        this.copy(link.url.clone(), cx);
                        this.book.links.insert(0, link);
                        this.keep();
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn keep(&mut self) {
        if let Err(e) = share::save(&self.book) {
            self.error = Some(e);
        }
    }

    fn copy(&mut self, url: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
        crate::notice::say("Tautan disalin", crate::sound::Tone::Copy, cx);
        self.copied = Some((url, Self::later(cx, |this| this.copied = None)));
        cx.notify();
    }

    fn later(cx: &mut Context<Self>, act: fn(&mut Self)) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| {
                act(this);
                cx.notify();
            });
        })
    }

    /// The second click revokes; a link that is used up is only taken off the list.
    fn revoke(&mut self, id: String, used: bool, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        if used {
            self.forget(&id);
            return cx.notify();
        }
        if self.sure.take().is_none_or(|(was, _)| was != id) {
            self.sure = Some((id, Self::later(cx, |this| this.sure = None)));
            return cx.notify();
        }
        let (address, token, which) = (self.book.address.clone(), self.book.token.clone(), id.clone());
        (self.busy, self.error) = (Some(Busy::Revoking), None);
        let job = cx.background_executor().spawn(async move { share::revoke(&address, &token, &which) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                match result {
                    Ok(()) => this.forget(&id),
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn forget(&mut self, id: &str) {
        if let Some(at) = self.book.links.iter().position(|l| l.id == id) {
            let link = self.book.links.remove(at);
            if self.made.as_ref() == Some(&link.url) {
                self.made = None;
            }
            self.keep();
        }
    }

    // ---- drawing ---------------------------------------------------------------------------------------------------

    fn choices(&self, name: &'static str, all: Vec<(SharedString, bool)>, chosen: usize, pick: fn(&mut Self, usize), cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        div().flex().flex_wrap().gap(ui(6.)).children(all.into_iter().enumerate().map(|(i, (label, enabled))| {
            let on = i == chosen;
            float::button((name, i), label, false, enabled, cx)
                .when(on, |d| d.border_color(p.accent).text_color(p.accent).bg(Hsla { a: 0.13, ..p.accent }))
                .when(enabled, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        pick(this, i);
                        cx.notify();
                    }))
                })
        }))
    }

    fn copy_button(&self, id: impl Into<ElementId>, url: &str, main: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let copied = self.copied.as_ref().is_some_and(|(was, _)| was == url);
        let url = url.to_string();
        float::button(id, if copied { "Tersalin" } else { "Salin" }, main, true, cx)
            .on_click(cx.listener(move |this, _, _, cx| this.copy(url.clone(), cx)))
    }

    fn render_form(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let count = |text: &str| text.lines().count();
        let part = match &self.goods.part {
            Some(text) => format!("Baris terpilih ({})", count(text)),
            None => "Baris terpilih (belum ada)".into(),
        };
        let what = vec![(format!("Seluruh teks ({} baris)", count(&self.goods.whole)).into(), true), (part.into(), self.goods.part.is_some())];
        let lives = LIVES.iter().map(|(_, l)| (SharedString::from(*l), true)).collect();
        let ready = self.book.ready() && self.busy.is_none();
        let label = if self.busy == Some(Busy::Making) { "Mengunci dan mengirim…" } else { "Buat tautan" };
        let field = div().w(ui(260.)).max_w_full().h(ui(30.)).flex().items_center().rounded(ui(7.)).border_1().border_color(edge(p)).bg(p.tile_bg).child(
            Input::new(&self.password).small().appearance(false).bordered(false).focus_bordered(false).mask_toggle().w_full().text_size(ui(TEXT)),
        );
        card(p)
            .child(line(p, "Isi", self.goods.name.clone(), self.choices("what", what, self.part as usize, |this, i| this.part = i == 1, cx)))
            .child(rule(p))
            .child(line(p, "Masa berlaku", "Sekali buka: hangus begitu dibaca. Tanpa batas: sampai dicabut", self.choices("life", lives, self.life, |this, i| this.life = i, cx)))
            .child(rule(p))
            .child(line(p, "Kata sandi", "Kirim terpisah dari tautannya", field))
            .child(rule(p))
            .child(
                div().flex().flex_wrap().items_center().justify_between().gap(ui(12.)).px(ui(14.)).py(ui(12.)).child(
                    div().flex_1().min_w(ui(180.)).text_size(ui(11.5)).text_color(p.text_secondary).child("Dikunci di PC ini sebelum dikirim. Siapa pun yang memegang tautannya bisa membaca isinya."),
                )
                .child(float::button("make", label, true, ready, cx).when(ready, |d| d.on_click(cx.listener(|this, _, _, cx| this.make(cx))))),
            )
    }

    fn render_link(&self, i: usize, link: &Link, p: &Palette, cx: &mut Context<Self>) -> Div {
        let sure = self.sure.as_ref().is_some_and(|(was, _)| *was == link.id);
        let when = |at| history::when(at, history::now(), history::offset());
        let mut what = vec![format!("{} baris", link.lines)];
        if link.bytes > 0 {
            what.push(size(link.bytes));
        }
        what.push(if link.password { "pakai kata sandi" } else { "tanpa kata sandi" }.into());
        let mut times = Vec::new();
        if link.created > 0 {
            times.push(("Dibuat", when(link.created)));
        }
        times.push(("Berlaku", match (link.used, link.once, link.expires) {
            (true, true, _) => "sudah dibuka, hangus".into(),
            (true, false, _) => "sudah tidak ada".into(),
            (_, true, _) => "sekali buka".into(),
            (_, _, 0) => "sampai dicabut".into(),
            (.., at) => format!("sampai {}", when(at)),
        }));
        if !link.once {
            times.push(("Dibuka", match link.opens {
                0 => "belum pernah".into(),
                n if link.last > 0 => format!("{n} kali, terakhir {}", when(link.last)),
                n => format!("{n} kali"),
            }));
        }
        let (id, used) = (link.id.clone(), link.used);
        let label = if used { "Hapus" } else if sure { "Klik lagi untuk cabut" } else { "Cabut" };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(ui(8.))
            .px(ui(14.))
            .py(ui(9.))
            .when(i > 0, |d| d.border_t_1().border_color(p.divider))
            .child(
                div()
                    .flex_1()
                    .min_w(ui(150.))
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(link.name.clone()))
                    .child(div().text_size(ui(11.5)).text_color(p.text_secondary).child(what.join(", ")))
                    .child(div().mt(ui(5.)).flex().flex_wrap().gap_x(ui(16.)).gap_y(ui(2.)).text_size(ui(11.5)).children(times.into_iter().map(|(label, text)| {
                        div().flex().gap(ui(5.)).child(div().text_color(p.text_secondary).child(label)).child(text)
                    }))),
            )
            .when(!used, |d| d.child(self.copy_button(("copy-link", i), &link.url, false, cx)))
            .child(
                float::button(("revoke", i), label, false, true, cx)
                    .when(sure, |d| d.border_color(p.danger).text_color(p.danger))
                    .on_click(cx.listener(move |this, _, _, cx| this.revoke(id.clone(), used, cx))),
            )
    }
}

fn size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} byte"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.).replace('.', ","),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.).replace('.', ","),
    }
}

fn card(p: &Palette) -> Div {
    div().w_full().flex().flex_col().rounded(ui(10.)).border_1().border_color(p.divider).bg(p.card_bg)
}

fn rule(p: &Palette) -> Div {
    div().h(px(1.)).w_full().bg(p.divider)
}

fn edge(p: &Palette) -> Hsla {
    Hsla { a: p.border.a.max(0.14), ..p.border }
}

fn line(p: &Palette, label: &'static str, hint: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div().flex().flex_wrap().items_center().justify_between().gap(ui(10.)).px(ui(14.)).py(ui(10.)).child(
        div().min_w(ui(150.)).max_w_full().child(label).child(div().truncate().text_size(ui(11.5)).text_color(p.text_secondary).child(hint.into())),
    )
    .child(control)
}

impl Render for SharePopup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let waiting = !self.book.ready() && self.busy != Some(Busy::Reading);
        let notice = |color: Hsla, text: SharedString| {
            div().mt(ui(10.)).px(ui(14.)).py(ui(9.)).rounded(ui(8.)).border_1().border_color(color).child(text)
        };
        let made = self.made.clone().map(|url| {
            card(&p).mt(ui(10.)).border_color(p.accent).child(
                div()
                    .flex()
                    .items_center()
                    .gap(ui(10.))
                    .px(ui(14.))
                    .py(ui(10.))
                    .child(div().flex_1().min_w_0().truncate().child(url.clone()))
                    .child(self.copy_button("copy-made", &url, true, cx)),
            )
        });
        let rows: Vec<_> = self.book.links.iter().enumerate().map(|(i, l)| self.render_link(i, l, &p, cx)).collect();
        let empty = rows.is_empty();
        let view = window.viewport_size();
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(ui(10.))
            .px(ui(18.))
            .pt(ui(14.))
            .pb(ui(10.))
            .child(icon(IconName::ExternalLink, ui(16.), p.accent))
            .child(div().flex_1().text_size(ui(16.)).font_weight(FontWeight::MEDIUM).child("Bagikan lewat tautan"))
            .child(icon_button("share-close", IconName::X).tooltip("Tutup").keys("escape").on_click(cx.listener(|this, _, _, cx| this.close(cx))));
        let body = div()
            .id("share-body")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(ui(18.))
            .pb(ui(18.))
            .flex()
            .flex_col()
            .when(waiting, |d| d.child(notice(p.accent, "Layanan berbagi belum dipasang, jadi tautan belum bisa dibuat.".into()).mt(px(0.)).mb(ui(10.))))
            .child(self.render_form(&p, cx).flex_none())
            .when_some(self.error.clone(), |d, e| d.child(notice(p.danger, e.into()).flex_none()))
            .children(made.map(Styled::flex_none))
            .child(
                div().flex().flex_none().items_center().gap(ui(8.)).h(ui(40.)).mt(ui(4.)).font_weight(FontWeight::MEDIUM).child("Tautan aktif").when(!empty, |d| {
                    d.child(div().font_weight(FontWeight::NORMAL).text_color(p.text_secondary).child(rows.len().to_string()))
                }),
            )
            .child(card(&p).flex_none().children(rows).when(empty, |d| {
                d.child(div().px(ui(14.)).py(ui(14.)).text_color(p.text_secondary).child("Belum ada. Tautan yang dibuat muncul di sini dan bisa dicabut kapan saja."))
            }));
        let card = div()
            .w(ui(WIDTH).min(view.width - ui(32.)))
            .max_h(view.height - ui(48.))
            .flex()
            .flex_col()
            .rounded(ui(10.))
            .bg(Hsla { a: 1., ..p.card_bg })
            .border_1()
            .border_color(p.divider)
            .text_size(ui(TEXT))
            .text_color(p.text)
            .child(head)
            .child(body);
        div()
            .id("share")
            .track_focus(&self.focus)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(hsla(0., 0., 0., if p.dark { 0.45 } else { 0.25 }))
            .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                this.close(cx);
            }))
            // the password field turns the key into an action, the popup itself gets it as it is
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                cx.stop_propagation();
                this.close(cx);
            }))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                // (only this key: on Windows a key that was stopped types nothing)
                if e.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close(cx);
                }
            }))
            .child(div().occlude().on_any_mouse_down(|_, _, cx| cx.stop_propagation()).child(enter("share-card", card, Enter::Down, cx)))
    }
}
