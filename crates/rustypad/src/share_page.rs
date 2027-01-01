//! The tab that makes share links and lists the ones still open.

use std::time::Duration;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_panes::PaneItem;
use inal_ui::icons::{IconName, icon};
use inal_ui::look::Palette;
use inal_ui::{TEXT, Theme, ui};

use crate::share::{self, Book, LIVES, Link, Parcel};
use crate::{float, history};

const PAGE: f32 = 720.;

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

pub struct SharePage {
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

impl Focusable for SharePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SharePage {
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
        page
    }

    pub fn offer(&mut self, goods: Goods, cx: &mut Context<Self>) {
        self.part = goods.part.is_some();
        self.goods = goods;
        self.made = None;
        self.error = None;
        if !self.book.ready() && self.busy.is_none() {
            self.read(cx);
        }
        cx.notify();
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
                let ids = this.book.links.iter().filter(|l| l.once && !l.used).map(|l| l.id.clone()).collect::<Vec<_>>();
                (this.book.address.clone(), ids)
            });
            let Ok((address, ids)) = once else { return };
            if ids.is_empty() {
                return;
            }
            let gone = cx.background_executor().spawn(async move { share::refresh(&address, &ids) }).await;
            let _ = this.update(cx, |this, cx| {
                this.book.links.iter_mut().filter(|l| gone.contains(&l.id)).for_each(|l| l.used = true);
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
        let until = match link.expires {
            0 => "sampai dicabut".into(),
            at => format!("sampai {}", history::when(at, history::now(), history::offset())),
        };
        let mut about = vec![format!("{} baris", link.lines)];
        about.push(if link.used { "sudah dibuka".into() } else if link.once { format!("sekali buka, {until}") } else { until });
        if link.password {
            about.push("berkata sandi".into());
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
                    .child(div().truncate().child(link.name.clone()))
                    .child(div().text_size(ui(11.5)).text_color(p.text_secondary).child(about.join(" · "))),
            )
            .when(!used, |d| d.child(self.copy_button(("copy-link", i), &link.url, false, cx)))
            .child(
                float::button(("revoke", i), label, false, true, cx)
                    .when(sure, |d| d.border_color(p.danger).text_color(p.danger))
                    .on_click(cx.listener(move |this, _, _, cx| this.revoke(id.clone(), used, cx))),
            )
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

fn heading(p: &Palette, title: &'static str, glyph: IconName) -> Div {
    div()
        .flex()
        .items_center()
        .gap(ui(8.))
        .h(ui(38.))
        .text_size(ui(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.text_secondary)
        .child(icon(glyph, ui(14.), p.accent))
        .child(title.to_uppercase())
}

fn line(p: &Palette, label: &'static str, hint: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div().flex().flex_wrap().items_center().justify_between().gap(ui(10.)).px(ui(14.)).py(ui(10.)).child(
        div().min_w(ui(150.)).max_w_full().child(label).child(div().truncate().text_size(ui(11.5)).text_color(p.text_secondary).child(hint.into())),
    )
    .child(control)
}

impl Render for SharePage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        div()
            .id("share-page")
            .track_focus(&self.focus)
            .track_scroll(&self.scroll)
            .size_full()
            .overflow_y_scroll()
            .bg(Theme::get(cx).terminal_background())
            .text_size(ui(TEXT))
            .text_color(p.text)
            .child(
                div().w_full().flex().justify_center().px(ui(20.)).pt(ui(14.)).pb(ui(28.)).child(
                    div()
                        .w_full()
                        .max_w(ui(PAGE))
                        .flex()
                        .flex_col()
                        .child(heading(&p, "Bagikan", IconName::ExternalLink))
                        .when(waiting, |d| d.child(notice(p.accent, "Layanan berbagi belum dipasang, jadi tautan belum bisa dibuat.".into()).mt(px(0.)).mb(ui(10.))))
                        .child(self.render_form(&p, cx))
                        .when_some(self.error.clone(), |d, e| d.child(notice(p.danger, e.into())))
                        .children(made)
                        .child(heading(&p, "Tautan aktif", IconName::ListOrdered).mt(ui(8.)))
                        .child(card(&p).children(rows).when(empty, |d| {
                            d.child(div().px(ui(14.)).py(ui(14.)).text_color(p.text_secondary).child("Belum ada. Tautan yang dibuat muncul di sini dan bisa dicabut kapan saja."))
                        })),
                ),
            )
    }
}

/// The page as the pane group shows it.
pub struct ShareItem(pub Entity<SharePage>);

impl PaneItem for ShareItem {
    fn view(&self) -> AnyView {
        self.0.clone().into()
    }

    fn title(&self, _: &App) -> SharedString {
        "Bagikan".into()
    }

    fn icon(&self, _: &App) -> Option<SharedString> {
        Some(IconName::ExternalLink.path())
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.0.read(cx).focus_handle(cx)
    }

    fn persist_id(&self, _: &App) -> Option<String> {
        Some(self.0.entity_id().as_u64().to_string())
    }
}
