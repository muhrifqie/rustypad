//! The popup with the throwaway addresses and the codes that arrived for them.

use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::icons::{IconName, icon};
use inal_ui::look::Palette;
use inal_ui::widgets::icon_button;
use inal_ui::{TEXT, Theme, ui};

use crate::mail::{self, Address, COUNTS, Desk};
use crate::motion::{Enter, enter};
use crate::sound::Tone;
use crate::{float, history, notice};

const WIDTH: f32 = 740.;

pub enum MailEvent {
    Close,
    /// Lines for the text in front.
    Write(String),
    /// A letter to read, in a tab of its own.
    Read(String),
}

pub struct MailPopup {
    focus: FocusHandle,
    scroll: ScrollHandle,
    menu_scroll: ScrollHandle,
    desk: Entity<Desk>,
    count: usize,
    /// The row of the open list of domains that the keys are on.
    menu: Option<usize>,
    copied: Option<(String, Task<()>)>,
    /// The address, or with no name all of them, that one more click takes off the list.
    sure: Option<(Option<String>, Task<()>)>,
    reading: Option<String>,
    _subs: [Subscription; 2],
}

impl EventEmitter<MailEvent> for MailPopup {}

impl Focusable for MailPopup {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MailPopup {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let desk = mail::desk(cx);
        desk.update(cx, |d, cx| d.open(cx));
        let subs = [cx.observe(&desk, |_, _, cx| cx.notify()), cx.observe_global::<Theme>(|_, cx| cx.notify())];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { focus, scroll: ScrollHandle::new(), menu_scroll: ScrollHandle::new(), desk, count: 1, menu: None, copied: None, sure: None, reading: None, _subs: subs }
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

    fn copy(&mut self, text: String, what: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        notice::say(format!("{what} disalin"), Tone::Copy, cx);
        self.copied = Some((text, Self::later(cx, |this| this.copied = None)));
        cx.notify();
    }

    fn forget(&mut self, token: Option<String>, cx: &mut Context<Self>) {
        if self.sure.take().is_some_and(|(was, _)| was == token) {
            self.desk.update(cx, |d, cx| d.forget(token.as_deref(), cx));
        } else {
            self.sure = Some((token, Self::later(cx, |this| this.sure = None)));
        }
        cx.notify();
    }

    fn read(&mut self, token: String, id: String, cx: &mut Context<Self>) {
        if self.reading.is_some() {
            return;
        }
        self.reading = Some(token.clone());
        let job = cx.background_executor().spawn(async move { mail::read(&token, &id) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                match result {
                    Ok(full) => cx.emit(MailEvent::Read(full.plain())),
                    Err(e) => this.desk.update(cx, |d, cx| {
                        d.error = Some(e);
                        cx.notify();
                    }),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn chip(&self, id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = *Theme::get(cx).palette();
        float::button(id, label, false, true, cx).when(on, |d| d.border_color(p.accent).text_color(p.accent).bg(Hsla { a: 0.13, ..p.accent }))
    }

    /// What the list of domains offers: a different one for each address, then each of them.
    fn offers(&self, cx: &App) -> Vec<Option<String>> {
        std::iter::once(None).chain(self.desk.read(cx).domains.iter().cloned().map(Some)).collect()
    }

    fn toggle_menu(&mut self, cx: &mut Context<Self>) {
        let (offers, chosen) = (self.offers(cx), &self.desk.read(cx).book.domain);
        self.menu = (self.menu.is_none() && offers.len() > 1).then(|| offers.iter().position(|o| o == chosen).unwrap_or(0));
        cx.notify();
    }

    fn pick(&mut self, at: usize, cx: &mut Context<Self>) {
        self.menu = None;
        if let Some(domain) = self.offers(cx).into_iter().nth(at) {
            self.desk.update(cx, |d, cx| {
                d.book.domain = domain;
                d.keep();
                cx.notify();
            });
        }
        cx.notify();
    }

    fn render_domains(&self, p: &Palette, view: Size<Pixels>, cx: &mut Context<Self>) -> Div {
        const WIDE: f32 = 250.;
        const MIXED: &str = "Campur (beda tiap email)";
        let p = *p;
        let desk = self.desk.read(cx);
        let chosen = desk.book.domain.clone();
        let label = match &chosen {
            _ if desk.domains.is_empty() && desk.error.is_some() => "Daftar domain belum terbaca".to_string(),
            _ if desk.domains.is_empty() => "Memuat domain…".into(),
            Some(domain) => domain.clone(),
            None => MIXED.into(),
        };
        let button = float::button("domains", "", false, true, cx)
            .w(ui(WIDE))
            .justify_between()
            .when(self.menu.is_some(), |d| d.border_color(p.accent))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(icon(IconName::ChevronDown, ui(13.), p.text_secondary))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_menu(cx)));
        let Some(at) = self.menu else { return div().child(button) };
        let rows = self.offers(cx).into_iter().enumerate().map(|(i, offer)| {
            let on = offer == chosen;
            div()
                .id(("domain", i))
                .flex()
                .flex_none()
                .items_center()
                .h(ui(28.))
                .px(ui(9.))
                .rounded(ui(5.))
                .cursor_pointer()
                .when(i == at, |d| d.bg(p.hover))
                .hover(move |s| s.bg(p.hover))
                .child(div().flex_1().min_w_0().truncate().child(offer.unwrap_or_else(|| MIXED.into())))
                .when(on, |d| d.text_color(p.accent).child(icon(IconName::Check, ui(13.), p.accent)))
                .on_click(cx.listener(move |this, _, _, cx| this.pick(i, cx)))
        });
        let list = div()
            .id("domain-list")
            .occlude()
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .track_scroll(&self.menu_scroll)
            .mt(ui(4.))
            .w(ui(WIDE))
            .max_h(ui(300.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p(ui(4.))
            .rounded(ui(8.))
            .border_1()
            .border_color(p.divider)
            .bg(Hsla { a: 1., ..p.card_bg })
            .text_size(ui(TEXT))
            .text_color(p.text)
            .children(rows.collect::<Vec<_>>());
        // a click anywhere else only closes the list
        let around = div().w(view.width).h(view.height).occlude().on_any_mouse_down(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.menu = None;
            cx.notify();
        }));
        div()
            .child(button)
            .child(deferred(anchored().position(point(px(0.), px(0.))).child(around)).with_priority(1))
            .child(deferred(anchored().snap_to_window_with_margin(ui(8.)).child(list)).with_priority(2))
    }

    fn render_form(&self, p: &Palette, view: Size<Pixels>, cx: &mut Context<Self>) -> Div {
        let desk = self.desk.read(cx);
        let (making, ready, copy) = (desk.making, desk.ready(), desk.book.copy);
        let counts = div().flex().gap(ui(6.)).children(
            COUNTS.iter().map(|n| self.chip(("count", *n), n.to_string(), self.count == *n, cx).on_click(cx.listener(|this, _, _, cx| { this.count = *n; cx.notify(); }))).collect::<Vec<_>>(),
        );
        let label = if making { "Memproses…".to_string() } else { format!("Buat {} email", self.count) };
        let title = |text: &'static str| div().flex_none().w(ui(64.)).h(ui(27.)).flex().items_center().text_color(p.text_secondary).child(text);
        card(p)
            .child(div().flex().gap(ui(10.)).px(ui(14.)).pt(ui(12.)).child(title("Domain")).child(self.render_domains(p, view, cx)))
            .child(
                div().flex().flex_wrap().items_center().gap(ui(10.)).px(ui(14.)).py(ui(12.)).child(title("Jumlah")).child(counts).child(div().flex_1()).child(
                    float::button("make", label, true, ready, cx).when(ready, |d| {
                        d.on_click(cx.listener(|this, _, _, cx| {
                            let count = this.count;
                            this.desk.update(cx, |d, cx| d.make(count, cx));
                        }))
                    }),
                ),
            )
            .child(
                div().px(ui(14.)).py(ui(10.)).border_t_1().border_color(p.divider).child(
                    float::checkbox("auto-copy", "Salin kode otomatis begitu masuk", copy, cx).on_click(cx.listener(|this, _, _, cx| {
                        this.desk.update(cx, |d, cx| {
                            d.book.copy = !d.book.copy;
                            d.keep();
                            cx.notify();
                        })
                    })),
                ),
            )
    }

    fn render_address(&self, i: usize, a: &Address, p: &Palette, cx: &mut Context<Self>) -> Div {
        let just = |text: &str| self.copied.as_ref().is_some_and(|(was, _)| was == text);
        let sure = self.sure.as_ref().is_some_and(|(was, _)| was.as_ref() == Some(&a.token));
        let waiting = a.waiting();
        let best = a.best();
        let news = match best {
            Some(l) => {
                let from = l.from.split('<').next().unwrap_or_default().trim().trim_matches('"');
                let from = if from.is_empty() { l.from.as_str() } else { from };
                format!("{from}: {}, {}", l.subject, history::when(l.at, history::now(), history::offset()))
            }
            None if waiting => "Menunggu email…".into(),
            None => "Belum ada email. Sudah tidak dipantau.".into(),
        };
        let (email, token) = (a.email.clone(), a.token.clone());
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(ui(8.))
            .px(ui(14.))
            .py(ui(9.))
            .when(i > 0, |d| d.border_t_1().border_color(p.divider))
            .child(
                div().flex_1().min_w(ui(210.)).child(div().truncate().font_weight(FontWeight::MEDIUM).child(a.email.clone())).child(
                    div().flex().items_center().gap(ui(6.)).text_size(ui(11.5)).text_color(p.text_secondary).when(waiting, |d| d.child(div().flex_none().size(ui(6.)).rounded_full().bg(p.accent))).child(div().min_w_0().truncate().child(news)),
                ),
            )
            .when_some(a.code().map(str::to_string), |d, code| {
                d.child(
                    float::button(("code", i), if just(&code) { "Tersalin".to_string() } else { code.clone() }, true, true, cx)
                        .text_size(ui(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .on_click(cx.listener(move |this, _, _, cx| this.copy(code.clone(), "Kode", cx))),
                )
            })
            .child(
                float::button(("copy", i), if just(&a.email) { "Tersalin" } else { "Salin email" }, false, true, cx)
                    .on_click(cx.listener(move |this, _, _, cx| this.copy(email.clone(), "Email", cx))),
            )
            .when_some(best.map(|l| l.id.clone()), |d, id| {
                let token = token.clone();
                let label = if self.reading.as_ref() == Some(&token) { "Membuka…" } else { "Baca" };
                d.child(float::button(("read", i), label, false, true, cx).on_click(cx.listener(move |this, _, _, cx| this.read(token.clone(), id.clone(), cx))))
            })
            .when(!waiting, |d| {
                let token = token.clone();
                d.child(float::button(("again", i), "Pantau lagi", false, true, cx).on_click(cx.listener(move |this, _, _, cx| {
                    this.desk.update(cx, |d, cx| d.wait_again(&token, cx))
                })))
            })
            .child(
                float::button(("forget", i), if sure { "Yakin?" } else { "Hapus" }, false, true, cx)
                    .when(sure, |d| d.border_color(p.danger).text_color(p.danger))
                    .on_click(cx.listener(move |this, _, _, cx| this.forget(Some(token.clone()), cx))),
            )
    }
}

fn card(p: &Palette) -> Div {
    div().w_full().flex().flex_col().flex_none().rounded(ui(10.)).border_1().border_color(p.divider).bg(p.card_bg)
}

impl Render for MailPopup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let (addresses, error) = { let d = self.desk.read(cx); (d.book.addresses.clone(), d.error.clone()) };
        let rows: Vec<_> = addresses.iter().enumerate().map(|(i, a)| self.render_address(i, a, &p, cx)).collect();
        let (empty, total) = (rows.is_empty(), rows.len());
        let sure = self.sure.as_ref().is_some_and(|(was, _)| was.is_none());
        let emails = addresses.iter().map(|a| a.email.as_str()).collect::<Vec<_>>().join("\n");
        let written = mail::lines(&addresses);
        let view = window.viewport_size();
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(ui(10.))
            .px(ui(18.))
            .pt(ui(14.))
            .pb(ui(10.))
            .child(icon(IconName::Mail, ui(16.), p.accent))
            .child(div().flex_1().text_size(ui(16.)).font_weight(FontWeight::MEDIUM).child("Email OTP"))
            .child(icon_button("mail-close", IconName::X).tooltip("Tutup").keys("escape").on_click(cx.listener(|_, _, _, cx| cx.emit(MailEvent::Close))));
        let tools = div().flex().flex_none().flex_wrap().items_center().gap(ui(8.)).py(ui(8.)).mt(ui(4.)).child(
            div().flex_1().flex().gap(ui(8.)).font_weight(FontWeight::MEDIUM).child("Alamat").when(!empty, |d| d.child(div().font_weight(FontWeight::NORMAL).text_color(p.text_secondary).child(total.to_string()))),
        )
        .when(!empty, |d| {
            d.child(float::button("copy-all", "Salin semua email", false, true, cx).on_click(cx.listener(move |this, _, _, cx| this.copy(emails.clone(), "Semua email", cx))))
                .child(float::button("write-all", "Tulis ke tab", false, true, cx).on_click(cx.listener(move |_, _, _, cx| cx.emit(MailEvent::Write(written.clone())))))
                .child(
                    float::button("forget-all", if sure { "Yakin kosongkan?" } else { "Kosongkan" }, false, true, cx)
                        .when(sure, |d| d.border_color(p.danger).text_color(p.danger))
                        .on_click(cx.listener(|this, _, _, cx| this.forget(None, cx))),
                )
        });
        let body = div()
            .id("mail-body")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(ui(18.))
            .pb(ui(18.))
            .flex()
            .flex_col()
            .child(self.render_form(&p, view, cx))
            .when_some(error, |d, e| d.child(div().flex_none().mt(ui(10.)).px(ui(14.)).py(ui(9.)).rounded(ui(8.)).border_1().border_color(p.danger).child(e)))
            .child(tools)
            .child(card(&p).children(rows).when(empty, |d| {
                d.child(div().px(ui(14.)).py(ui(14.)).text_color(p.text_secondary).child("Belum ada. Buat beberapa sekaligus, lalu pakai untuk mendaftar. Kodenya muncul di baris masing-masing, juga saat jendela ini ditutup."))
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
            .id("mail")
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(hsla(0., 0., 0., if p.dark { 0.45 } else { 0.25 }))
            .on_any_mouse_down(cx.listener(|_, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                cx.emit(MailEvent::Close);
            }))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let count = this.offers(cx).len();
                match (e.keystroke.key.as_str(), this.menu) {
                    ("escape", None) => cx.emit(MailEvent::Close),
                    ("escape", _) => this.menu = None,
                    ("down", None) => this.toggle_menu(cx),
                    ("down", Some(at)) => this.menu = Some((at + 1) % count),
                    ("up", Some(at)) => this.menu = Some((at + count - 1) % count),
                    ("enter", Some(at)) => this.pick(at, cx),
                    _ => return,
                }
                if let Some(at) = this.menu {
                    this.menu_scroll.scroll_to_item(at);
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(div().occlude().on_any_mouse_down(|_, _, cx| cx.stop_propagation()).child(enter("mail-card", card, Enter::Down, cx)))
    }
}
