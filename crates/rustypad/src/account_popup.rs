//! The popup of the account: signing in and up, and what is kept in step once that is done.

use std::time::Duration;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::icons::{IconName, icon};
use inal_ui::look::Palette;
use inal_ui::widgets::icon_button;
use inal_ui::{TEXT, Theme, ui};

use crate::account::{Hub, HubEvent, Status};
use crate::motion::{Enter, enter};
use crate::sound::Tone;
use crate::sync::{self, ADDRESS, Account, Fault, Overview, SHORTEST_PASSWORD, Trashed};
use crate::{clips, float, history, notice};

const WIDTH: f32 = 760.;
/// Of the tallest usual page, for placing the popup.
const HEIGHT: f32 = 520.;
/// Narrower than this the picture beside the form goes.
const PICTURE_FROM: f32 = 700.;
const SMALL: f32 = 11.5;

pub struct AccountClosed;

#[derive(Clone, PartialEq)]
enum Page {
    SignIn,
    SignUp,
    Recover,
    /// The recovery code of a new account, the only time it is shown.
    Code(String),
    Home(Part),
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Summary,
    Devices,
    Trash,
    Safety,
}

const PARTS: [(Part, &str, IconName); 4] = [
    (Part::Summary, "Ringkasan", IconName::Cloud),
    (Part::Devices, "Perangkat", IconName::Laptop),
    (Part::Trash, "Sampah", IconName::Trash),
    (Part::Safety, "Keamanan", IconName::ShieldCheck),
];

#[derive(Clone, Copy)]
enum Field {
    Email,
    Password,
    Again,
    Code,
    Old,
    Confirm,
}

pub struct AccountPopup {
    focus: FocusHandle,
    scroll: ScrollHandle,
    hub: Entity<Hub>,
    page: Page,
    fields: [Entity<InputState>; 6],
    busy: bool,
    error: Option<SharedString>,
    /// This button was clicked once; the second click does it.
    sure: Option<(SharedString, Task<()>)>,
    overview: Option<Overview>,
    trash: Option<Vec<Trashed>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<AccountClosed> for AccountPopup {}

impl Focusable for AccountPopup {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// A time in the middle of a sentence.
fn when(at: u64) -> String {
    history::when(at, history::now(), history::offset()).replace("Hari", "hari").replace("Kemarin", "kemarin")
}

impl AccountPopup {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let known = hub.read(cx).account.clone();
        let email = known.as_ref().map(|a| a.email.clone()).unwrap_or_default();
        let shortest = format!("Minimal {SHORTEST_PASSWORD} karakter");
        let hidden = |hint: &str, window: &mut Window, cx: &mut Context<Self>| {
            let hint = hint.to_string();
            cx.new(|cx| InputState::new(window, cx).placeholder(hint).masked(true))
        };
        let fields = [
            cx.new(|cx| InputState::new(window, cx).placeholder("nama@email.com").default_value(email.clone())),
            hidden(&shortest, window, cx),
            hidden("Ketik sekali lagi", window, cx),
            cx.new(|cx| InputState::new(window, cx).placeholder("XXXXXX-XXXXXX-XXXXXX-XXXXXX")),
            hidden("Password sekarang", window, cx),
            hidden("Password sekarang", window, cx),
        ];
        let mut subs = vec![cx.observe_global::<Theme>(|_, cx| cx.notify()), cx.observe(&hub, |this: &mut Self, hub, cx| {
            // the session ended elsewhere
            if matches!(this.page, Page::Home(_)) && hub.read(cx).signed_in().is_none() {
                this.page = Page::SignIn;
            }
            cx.notify();
        })];
        for (i, field) in fields.iter().enumerate() {
            subs.push(cx.subscribe_in(field, window, move |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => this.enter(i, window, cx),
                InputEvent::Change => {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            }));
        }
        let signed_in = known.as_ref().is_some_and(Account::signed_in);
        let mut this = Self {
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            hub,
            page: if signed_in { Page::Home(Part::Summary) } else { Page::SignIn },
            fields,
            busy: false,
            error: None,
            sure: None,
            overview: None,
            trash: None,
            _subs: subs,
        };
        if signed_in {
            window.focus(&this.focus, cx);
            this.look(cx);
        } else {
            this.focus_field(if email.is_empty() { Field::Email } else { Field::Password }, window, cx);
        }
        this
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        // the code is shown only once: a click beside the popup must not take it away
        if !self.busy && !matches!(self.page, Page::Code(_)) {
            cx.emit(AccountClosed);
        }
    }

    fn value(&self, field: Field, cx: &App) -> String {
        self.fields[field as usize].read(cx).value().to_string()
    }

    fn focus_field(&self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        self.fields[field as usize].read(cx).focus_handle(cx).focus(window, cx);
    }

    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        for field in [Field::Password, Field::Again, Field::Code, Field::Old, Field::Confirm] {
            self.fields[field as usize].update(cx, |f, cx| f.set_value("", window, cx));
        }
        (self.error, self.sure) = (None, None);
        self.scroll.set_offset(point(px(0.), px(0.)));
        match &page {
            Page::SignIn | Page::SignUp | Page::Recover => {
                let next = if self.value(Field::Email, cx).is_empty() { Field::Email } else if page == Page::Recover { Field::Code } else { Field::Password };
                self.focus_field(next, window, cx);
            }
            _ => window.focus(&self.focus, cx),
        }
        self.page = page;
        if matches!(self.page, Page::Home(_)) {
            self.look(cx);
        }
        cx.notify();
    }

    /// Enter goes to the next field that is still empty, and from the last one it sends.
    fn enter(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let order: &[Field] = match self.page {
            Page::SignIn => &[Field::Email, Field::Password],
            Page::SignUp => &[Field::Email, Field::Password, Field::Again],
            Page::Recover => &[Field::Email, Field::Code, Field::Password, Field::Again],
            Page::Home(_) if at == Field::Confirm as usize => return,
            Page::Home(_) => &[Field::Old, Field::Password, Field::Again],
            Page::Code(_) => return,
        };
        match order.iter().find(|f| self.value(**f, cx).is_empty()) {
            Some(next) => self.focus_field(*next, window, cx),
            None if matches!(self.page, Page::Home(_)) => self.change_password(window, cx),
            None => self.send(window, cx),
        }
    }

    fn refuse(&mut self, why: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.error = Some(why.into());
        cx.notify();
    }

    /// The new password, when both fields agree on one that will do.
    fn new_password(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let (new, again) = (self.value(Field::Password, cx), self.value(Field::Again, cx));
        if new.chars().count() < SHORTEST_PASSWORD {
            self.refuse(format!("Password minimal {SHORTEST_PASSWORD} karakter."), cx);
        } else if new != again {
            self.refuse("Dua password itu tidak sama.", cx);
        } else {
            return Some(new);
        }
        None
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(email) = sync::clean_email(&self.value(Field::Email, cx)) else { return self.refuse("Alamat emailnya belum lengkap.", cx) };
        let address = self.hub.read(cx).account.as_ref().map_or_else(|| ADDRESS.to_string(), |a| a.address.clone());
        let page = self.page.clone();
        let (password, code) = (self.value(Field::Password, cx), self.value(Field::Code, cx));
        if page != Page::SignIn && self.new_password(cx).is_none() {
            return;
        }
        if password.is_empty() {
            return self.refuse("Passwordnya belum diisi.", cx);
        }
        (self.busy, self.error) = (true, None);
        let recovering = page == Page::Recover;
        let job = cx.background_executor().spawn(async move {
            match page {
                Page::SignUp => sync::sign_up(&address, &email, &password).map(|(a, code)| (a, Some(code))),
                Page::Recover => sync::recover(&address, &email, &code, &password).map(|a| (a, None)),
                _ => sync::sign_in(&address, &email, &password).map(|a| (a, None)),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let done = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match done {
                    Ok((account, code)) => {
                        this.hub.update(cx, |h, cx| h.enter(account, cx));
                        notice::say("Berhasil masuk", Tone::Save, cx);
                        this.go(code.map_or(Page::Home(Part::Summary), Page::Code), window, cx);
                    }
                    Err(Fault::Denied) if recovering => this.refuse("Email atau kode pemulihan salah.", cx),
                    Err(Fault::Offline) => this.refuse("Layanan tidak bisa dihubungi. Cek koneksi internet.", cx),
                    Err(e) => this.refuse(e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Asks for what the pages show.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.hub.read(cx).signed_in().cloned() else { return };
        let job = cx.background_executor().spawn(async move { (sync::overview(&account), sync::trash(&account)) });
        cx.spawn(async move |this, cx| {
            let (overview, trash) = job.await;
            let _ = this.update(cx, |this, cx| {
                match overview {
                    Ok(o) => this.overview = Some(o),
                    Err(Fault::SignedOut) => this.hub.update(cx, |h, cx| {
                        h.troubled(Fault::SignedOut);
                        h.save(cx);
                        cx.notify();
                    }),
                    Err(e) => this.error = Some(e.to_string().into()),
                }
                this.trash = trash.ok().or(this.trash.take());
                cx.notify();
            });
        })
        .detach();
    }

    /// Something only the service can do, for the account in use.
    fn order(
        &mut self,
        job: impl FnOnce(&Account) -> Result<(), Fault> + Send + 'static,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self.hub.read(cx).signed_in().cloned().filter(|_| !self.busy) else { return };
        (self.busy, self.error, self.sure) = (true, None, None);
        let job = cx.background_executor().spawn(async move { job(&account) });
        cx.spawn_in(window, async move |this, cx| {
            let done = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match done {
                    Ok(()) => then(this, window, cx),
                    Err(Fault::Denied) => this.refuse("Password sekarang salah.", cx),
                    Err(Fault::Offline) => this.refuse("Layanan tidak bisa dihubungi. Cek koneksi internet.", cx),
                    Err(e) => this.refuse(e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn change_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.value(Field::Old, cx);
        if old.is_empty() {
            return self.refuse("Isi dulu password yang sekarang.", cx);
        }
        let Some(new) = self.new_password(cx) else { return };
        self.order(
            move |a| sync::change_password(a, &old, &new),
            |this, window, cx| {
                notice::say("Password diganti, PC lain dikeluarkan", Tone::Save, cx);
                this.go(Page::Home(Part::Safety), window, cx);
            },
            window,
            cx,
        );
    }

    fn twice(&mut self, id: impl Into<SharedString>, cx: &mut Context<Self>) -> bool {
        let id = id.into();
        if self.sure.take().is_some_and(|(was, _)| was == id) {
            return true;
        }
        let forget = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |this, cx| {
                this.sure = None;
                cx.notify();
            });
        });
        self.sure = Some((id, forget));
        cx.notify();
        false
    }

    fn is_sure(&self, id: &str) -> bool {
        self.sure.as_ref().is_some_and(|(was, _)| was == id)
    }

    // ---- parts -----------------------------------------------------------------------------------------------------

    fn field(&self, field: Field, glyph: IconName, window: &Window, cx: &App) -> Div {
        let p = Theme::get(cx).palette();
        let state = &self.fields[field as usize];
        let focused = state.read(cx).focus_handle(cx).is_focused(window);
        let hidden = !matches!(field, Field::Email | Field::Code);
        let input = Input::new(state).small().appearance(false).bordered(false).focus_bordered(false).w_full().text_size(ui(TEXT));
        float::field(focused, false, cx)
            .flex_none()
            .w_full()
            .h(ui(34.))
            .pl(ui(10.))
            .rounded(ui(8.))
            .child(icon(glyph, ui(14.), if focused { p.accent } else { p.text_tertiary }))
            .child(div().flex_1().min_w_0().child(if hidden { input.mask_toggle() } else { input }))
    }

    fn labelled(&self, label: &'static str, field: Field, glyph: IconName, window: &Window, cx: &App) -> Div {
        let p = Theme::get(cx).palette();
        div().flex().flex_col().gap(ui(5.)).child(div().text_size(ui(SMALL)).text_color(p.text_secondary).child(label)).child(self.field(field, glyph, window, cx))
    }

    /// Four cells that fill as the password gets harder to guess.
    fn meter(&self, cx: &App) -> Div {
        let p = Theme::get(cx).palette();
        let level = sync::strength(&self.value(Field::Password, cx));
        let (word, color) = [("", p.text_tertiary), ("Terlalu lemah", p.danger), ("Cukup", p.text_secondary), ("Kuat", p.accent), ("Sangat kuat", p.accent)][level];
        div()
            .flex()
            .items_center()
            .gap(ui(4.))
            .h(ui(14.))
            .children((0..4).map(|i| div().flex_1().h(ui(3.)).rounded_full().bg(if i < level { color } else { p.divider })))
            .child(div().w(ui(84.)).flex().justify_end().text_size(ui(SMALL)).text_color(color).child(word))
    }

    fn big_button(&self, id: &'static str, label: &'static str, waiting: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        float::button(id, if self.busy { waiting } else { label }, true, !self.busy, cx).w_full().h(ui(34.)).rounded(ui(8.)).justify_center().font_weight(FontWeight::MEDIUM)
    }

    fn link(&self, id: &'static str, label: &'static str, to: Page, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = *Theme::get(cx).palette();
        div().id(id).flex_none().text_color(p.accent).cursor_pointer().hover(|s| s.opacity(0.75)).child(label).on_click(cx.listener(move |this, _, window, cx| {
            if !this.busy {
                this.go(to.clone(), window, cx);
            }
        }))
    }

    fn trouble(&self, cx: &App) -> Option<Div> {
        let p = *Theme::get(cx).palette();
        let words = self.error.clone()?;
        Some(
            div()
                .flex()
                .items_center()
                .gap(ui(8.))
                .px(ui(10.))
                .py(ui(8.))
                .rounded(ui(8.))
                .border_1()
                .border_color(Hsla { a: 0.5, ..p.danger })
                .bg(Hsla { a: 0.08, ..p.danger })
                .child(icon(IconName::TriangleAlert, ui(14.), p.danger).flex_none())
                .child(div().flex_1().min_w_0().child(words)),
        )
    }

    // ---- signed out ------------------------------------------------------------------------------------------------

    /// Two computers and the locked cloud between them.
    fn picture(&self, p: &Palette) -> Div {
        let soft = |a: f32| Hsla { a, ..p.accent };
        let round = |glyph: IconName, size: f32, main: bool| {
            div()
                .flex_none()
                .size(ui(size))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .map(|d| if main { d.bg(p.accent).border_color(p.accent) } else { d.bg(Hsla { a: 1., ..p.card_bg }).border_color(soft(0.45)) })
                .child(icon(glyph, ui(size * 0.46), if main { p.accent_text } else { p.accent }))
        };
        let dots = || div().flex_1().flex().items_center().justify_center().gap(ui(5.)).children((0..3).map(|_| div().size(ui(3.)).rounded_full().bg(soft(0.6))));
        let point = |glyph: IconName, title: &'static str, text: &'static str| {
            div()
                .flex()
                .gap(ui(10.))
                .child(div().mt(ui(2.)).flex_none().child(icon(glyph, ui(15.), p.accent)))
                .child(div().flex_1().min_w_0().child(div().font_weight(FontWeight::MEDIUM).child(title)).child(div().text_size(ui(SMALL)).text_color(p.text_secondary).child(text)))
        };
        div()
            .flex_none()
            .w(ui(290.))
            .p(ui(24.))
            .flex()
            .flex_col()
            .justify_center()
            .gap(ui(18.))
            .bg(soft(if p.dark { 0.09 } else { 0.06 }))
            .border_r_1()
            .border_color(p.divider)
            .child(div().flex().items_center().mb(ui(6.)).child(round(IconName::Laptop, 42., false)).child(dots()).child(round(IconName::Cloud, 60., true)).child(dots()).child(round(IconName::Laptop, 42., false)))
            .child(div().text_size(ui(17.)).font_weight(FontWeight::SEMIBOLD).child("Catatan yang sama di semua PC"))
            .child(point(IconName::RefreshCw, "Jalan sendiri", "Ketik di satu PC, muncul di PC lain dalam hitungan detik."))
            .child(point(IconName::Lock, "Cuma pemilik yang bisa baca", "Isi dikunci di PC ini sebelum dikirim."))
            .child(point(IconName::CloudOff, "Aman saat offline", "Tetap bisa menulis. Perubahan menyusul begitu online."))
    }

    fn form(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let (title, hint, label, waiting) = match self.page {
            Page::SignUp => ("Buat akun", "Gratis. Email dipakai sebagai nama masuk.", "Buat akun", "Membuat kunci akun…"),
            Page::Recover => ("Pulihkan akun", "Pakai kode yang muncul saat akun dibuat.", "Ganti password dan masuk", "Membuka kunci…"),
            _ => ("Masuk", "Lanjutkan catatan dari PC lain.", "Masuk", "Memeriksa…"),
        };
        let new = self.page != Page::SignIn;
        let switch = |on: bool, id: &'static str, label: &'static str, to: Page, cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex_1()
                .h(ui(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(ui(7.))
                .border_1()
                .cursor_pointer()
                .map(|d| {
                    if on {
                        d.border_color(p.accent).text_color(p.accent).bg(Hsla { a: 0.13, ..p.accent }).font_weight(FontWeight::MEDIUM)
                    } else {
                        d.border_color(transparent_black()).text_color(p.text_secondary).hover(move |s| s.text_color(p.text))
                    }
                })
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !this.busy {
                        this.go(to.clone(), window, cx);
                    }
                }))
        };
        let ended = matches!(self.hub.read(cx).status, Status::Trouble(_)) && self.page == Page::SignIn && self.error.is_none();
        div()
            .flex_1()
            .min_w_0()
            .p(ui(24.))
            .flex()
            .flex_col()
            .gap(ui(12.))
            .when(self.page != Page::Recover, |d| {
                d.child(
                    div()
                        .flex()
                        .p(ui(3.))
                        .mr(ui(30.))
                        .rounded(ui(9.))
                        .bg(p.tile_bg)
                        .child(switch(self.page == Page::SignIn, "to-sign-in", "Masuk", Page::SignIn, cx))
                        .child(switch(self.page == Page::SignUp, "to-sign-up", "Daftar", Page::SignUp, cx)),
                )
            })
            .child(div().mt(ui(4.)).child(div().text_size(ui(18.)).font_weight(FontWeight::SEMIBOLD).child(title)).child(div().text_color(p.text_secondary).child(hint)))
            .when(ended, |d| d.child(div().text_color(p.danger).child("Sesi di PC ini sudah berakhir. Masuk lagi untuk lanjut.")))
            .child(self.labelled("Email", Field::Email, IconName::Mail, window, cx))
            .when(self.page == Page::Recover, |d| d.child(self.labelled("Kode pemulihan", Field::Code, IconName::KeyRound, window, cx)))
            .child(self.labelled(if self.page == Page::Recover { "Password baru" } else { "Password" }, Field::Password, IconName::Lock, window, cx))
            .when(new, |d| d.child(self.meter(cx)).child(self.labelled("Ulangi password", Field::Again, IconName::Lock, window, cx)))
            .children(self.trouble(cx))
            .child(self.big_button("account-send", label, waiting, cx).when(!self.busy, |d| d.on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))))
            .child(match self.page {
                Page::SignIn => div().flex().justify_center().child(self.link("forgot", "Lupa password?", Page::Recover, cx)),
                Page::Recover => div().flex().justify_center().child(self.link("back", "Kembali ke halaman masuk", Page::SignIn, cx)),
                _ => div().text_size(ui(SMALL)).text_color(p.text_secondary).child("Password tidak bisa dilihat atau direset oleh siapa pun. Setelah ini ada kode pemulihan, simpan baik-baik."),
            })
    }

    fn code_page(&self, code: &str, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let (text, file) = (code.to_string(), code.to_string());
        let email = self.hub.read(cx).account.as_ref().map(|a| a.email.clone()).unwrap_or_default();
        let name = "RustyPad kode pemulihan.txt";
        div()
            .p(ui(28.))
            .flex()
            .flex_col()
            .items_center()
            .gap(ui(14.))
            .child(div().size(ui(56.)).flex().items_center().justify_center().rounded_full().bg(Hsla { a: 0.14, ..p.accent }).child(icon(IconName::KeyRound, ui(26.), p.accent)))
            .child(div().text_size(ui(18.)).font_weight(FontWeight::SEMIBOLD).child("Simpan kode pemulihan ini"))
            .child(div().max_w(ui(440.)).text_center().text_color(p.text_secondary).child("Kalau lupa password, hanya kode ini yang bisa membuka catatan di akun. Kodenya cuma muncul sekali."))
            .child(
                div()
                    .px(ui(20.))
                    .py(ui(14.))
                    .rounded(ui(10.))
                    .border_1()
                    .border_color(p.accent)
                    .bg(p.tile_bg)
                    .font_family(Theme::get(cx).fonts.mono_family.clone())
                    .text_size(ui(17.))
                    .child(code.to_string()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(ui(8.))
                    .child(float::button("code-copy", "Salin", false, true, cx).on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        notice::say("Kode disalin", Tone::Copy, cx);
                    }))
                    .child(float::button("code-file", "Simpan ke berkas…", false, true, cx).on_click(cx.listener(move |_, _, _, cx| {
                        let asked = cx.prompt_for_new_path(&std::env::home_dir().map(|h| h.join("Documents")).unwrap_or_default(), Some(name));
                        let words = format!("Kode pemulihan akun RustyPad\r\nEmail: {email}\r\nKode: {file}\r\n");
                        cx.spawn(async move |_, cx| {
                            let Ok(Ok(Some(path))) = asked.await else { return };
                            let done = cx.background_executor().spawn(async move { std::fs::write(path, words) }).await;
                            cx.update(|cx| match done {
                                Ok(()) => notice::say("Kode tersimpan", Tone::Save, cx),
                                Err(e) => notice::say(format!("Gagal menyimpan: {e}"), Tone::Error, cx),
                            });
                        })
                        .detach();
                    })))
                    .child(float::button("code-done", "Sudah disimpan", true, true, cx).on_click(cx.listener(|this, _, window, cx| this.go(Page::Home(Part::Summary), window, cx)))),
            )
    }

    // ---- signed in -------------------------------------------------------------------------------------------------

    fn home(&self, part: Part, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let hub = self.hub.read(cx);
        let Some(account) = hub.signed_in().cloned() else { return div() };
        let (says, status) = (hub.says(), hub.status.clone());
        let working = status == Status::Working;
                let (dot, line) = match &status {
            Status::Trouble(why) => (p.danger, why.clone()),
            Status::Offline => (p.text_tertiary, Fault::Offline.to_string()),
            _ if account.last > 0 && !working => (p.accent, format!("{says}, {}", when(account.last))),
            _ => (p.accent, says),
        };
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(ui(14.))
            .pr(ui(34.))
            .child(avatar(&account.email, 46., &p))
            .child(
                div().flex_1().min_w(ui(180.)).child(div().truncate().text_size(ui(16.)).font_weight(FontWeight::SEMIBOLD).child(account.email.clone())).child(
                    div().flex().items_center().gap(ui(7.)).text_color(p.text_secondary).child(div().size(ui(7.)).flex_none().rounded_full().bg(dot)).child(div().flex_1().min_w_0().child(line)),
                ),
            )
            .child(float::button("sync-now", if working { "Menyinkronkan…" } else { "Sinkronkan sekarang" }, true, !working, cx).when(!working, |d| {
                d.on_click(cx.listener(|this, _, _, cx| {
                    this.hub.update(cx, |_, cx| cx.emit(HubEvent::Sync));
                    this.look(cx);
                }))
            }));
        let parts = div().flex().flex_wrap().gap(ui(4.)).border_b_1().border_color(p.divider).children(PARTS.into_iter().enumerate().map(|(i, (to, label, glyph))| {
            let on = to == part;
            let count = match to {
                Part::Devices => self.overview.as_ref().map(|o| o.devices.len()),
                Part::Trash => self.trash.as_ref().map(Vec::len).filter(|n| *n > 0),
                _ => None,
            };
            div()
                .id(("account-part", i))
                .h(ui(34.))
                .px(ui(10.))
                .flex()
                .items_center()
                .gap(ui(7.))
                .mb(px(-1.))
                .border_b_2()
                .border_color(if on { p.accent } else { transparent_black() })
                .text_color(if on { p.text } else { p.text_secondary })
                .when(on, |d| d.font_weight(FontWeight::MEDIUM))
                .cursor_pointer()
                .hover(move |s| s.text_color(p.text))
                .child(icon(glyph, ui(14.), if on { p.accent } else { p.text_tertiary }))
                .child(label)
                .children(count.map(|n| div().px(ui(6.)).rounded_full().bg(p.tile_bg).text_size(ui(SMALL)).text_color(p.text_secondary).child(n.to_string())))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !this.busy {
                        this.go(Page::Home(to), window, cx);
                    }
                }))
        }));
        let body = match part {
            Part::Summary => self.summary(&account, cx),
            Part::Devices => self.devices(cx),
            Part::Trash => self.bin(cx),
            Part::Safety => self.safety(window, cx),
        };
        div().p(ui(22.)).flex().flex_col().gap(ui(16.)).child(head).child(parts).children(self.trouble(cx)).child(body)
    }

    fn summary(&self, account: &Account, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let tile = |glyph: IconName, label: &'static str, value: String, under: AnyElement| {
            div()
                .flex_1()
                .min_w(ui(170.))
                .p(ui(14.))
                .rounded(ui(10.))
                .border_1()
                .border_color(p.divider)
                .bg(p.tile_bg)
                .flex()
                .flex_col()
                .gap(ui(6.))
                .child(div().flex().items_center().gap(ui(7.)).text_color(p.text_secondary).child(icon(glyph, ui(14.), p.accent)).child(label))
                .child(div().text_size(ui(20.)).font_weight(FontWeight::SEMIBOLD).child(value))
                .child(div().text_size(ui(SMALL)).text_color(p.text_secondary).child(under))
        };
        let o = self.overview.as_ref();
        let number = |n: Option<usize>| n.map_or("…".to_string(), |n| n.to_string());
        let share = o.filter(|o| o.most > 0).map_or(0., |o| (o.bytes as f32 / o.most as f32).clamp(0., 1.));
        let bar = div().mt(ui(5.)).h(ui(4.)).w_full().rounded_full().bg(p.divider).child(div().h_full().w(relative(share)).rounded_full().bg(if share > 0.9 { p.danger } else { p.accent }));
        let since = o.filter(|o| o.created > 0).map_or(String::new(), |o| format!("Akun dibuat {}", history::when(o.created, history::now(), history::offset())));
        let tiles = div()
            .flex()
            .flex_wrap()
            .gap(ui(10.))
            .child(tile(IconName::FileText, "Di akun", number(o.map(|o| o.items)), div().child("catatan, teks cepat, pengaturan").into_any_element()))
            .child(tile(IconName::Cloud, "Terpakai", o.map_or("…".into(), |o| megabytes(o.bytes)), div().child(format!("dari {}", megabytes(o.map_or(0, |o| o.most)))).child(bar).into_any_element()))
            .child(tile(IconName::Laptop, "Perangkat", number(o.map(|o| o.devices.len())), div().child("sedang masuk").into_any_element()));
        let switch = |id: &'static str, glyph: IconName, title: &'static str, hint: &'static str, on: bool, flip: fn(&mut Account), cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(ui(12.))
                .px(ui(14.))
                .py(ui(10.))
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover))
                .child(icon(glyph, ui(16.), if on { p.accent } else { p.text_tertiary }).flex_none())
                .child(div().flex_1().min_w_0().child(title).child(div().text_size(ui(SMALL)).text_color(p.text_secondary).child(hint)))
                .child(knob(on, &p))
                .on_click(cx.listener(move |this, _, _, cx| this.hub.update(cx, |h, cx| h.choose(flip, cx))))
        };
        div()
            .flex()
            .flex_col()
            .gap(ui(14.))
            .child(tiles)
            .child(
                card(&p)
                    .overflow_hidden()
                    .child(switch("sync-notes", IconName::FileText, "Catatan", "Tab yang belum jadi berkas: isi, nama, warna, sematan, dan kunci", account.notes, |a| a.notes = !a.notes, cx))
                    .child(rule(&p))
                    .child(switch("sync-quick", IconName::ClipboardPaste, "Teks cepat", "Balasan yang disimpan di Ctrl+Alt+V", account.quick, |a| a.quick = !a.quick, cx))
                    .child(rule(&p))
                    .child(switch("sync-settings", IconName::Settings, "Pengaturan", "Tema, font, dan pilihan editor. Ukuran tampilan tetap per PC", account.settings, |a| a.settings = !a.settings, cx)),
            )
            .child(
                div()
                    .flex()
                    .gap(ui(8.))
                    .text_size(ui(SMALL))
                    .text_color(p.text_secondary)
                    .child(icon(IconName::Info, ui(13.), p.text_tertiary).flex_none())
                    .child(div().flex_1().min_w_0().child(format!("Berkas yang dibuka dari disk tidak ikut. Menutup catatan menghapusnya di semua PC, dan bisa diambil lagi dari Sampah selama 30 hari. {since}"))),
            )
    }

    fn devices(&self, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let Some(o) = &self.overview else { return empty(&p, IconName::Laptop, "Memuat daftar perangkat…", "") };
                card(&p).children(o.devices.iter().enumerate().map(|(i, d)| {
            let (id, mark) = (d.id.clone(), SharedString::from(format!("kick-{}", d.id)));
            let sure = self.is_sure(&mark);
            row(&p, i)
                .child(icon(IconName::Laptop, ui(18.), if d.here { p.accent } else { p.text_secondary }).flex_none())
                .child(
                    div()
                        .flex_1()
                        .min_w(ui(160.))
                        .child(div().flex().items_center().gap(ui(8.)).child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(d.device.clone())).when(d.here, |x| {
                            x.child(div().flex_none().px(ui(7.)).rounded_full().bg(Hsla { a: 0.14, ..p.accent }).text_size(ui(SMALL)).text_color(p.accent).child("PC ini"))
                        }))
                        .child(div().text_size(ui(SMALL)).text_color(p.text_secondary).child(format!("Terakhir aktif {}. Masuk sejak {}", when(d.last), when(d.created)))),
                )
                .when(!d.here, |x| {
                    x.child(float::button(("kick", i), if sure { "Klik lagi untuk keluarkan" } else { "Keluarkan" }, false, !self.busy, cx).when(sure, |d| d.border_color(p.danger).text_color(p.danger)).on_click(
                        cx.listener(move |this, _, window, cx| {
                            if this.twice(mark.clone(), cx) {
                                let id = id.clone();
                                this.order(move |a| sync::kick(a, &id), |this, _, cx| this.look(cx), window, cx);
                            }
                        }),
                    ))
                })
        }))
    }

    fn bin(&self, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let hide = crate::tab::veiled(cx);
        let Some(all) = &self.trash else { return empty(&p, IconName::Trash, "Memuat isi sampah…", "") };
        if all.is_empty() {
            return empty(&p, IconName::Trash, "Sampah kosong", "Catatan yang ditutup disimpan di sini selama 30 hari.");
        }
        card(&p).children(all.iter().enumerate().map(|(i, t)| {
            let note = t.note.clone();
            let short = clips::short(&t.note.text);
            let short = if hide { crate::extras::cover(&short) } else { short };
            row(&p, i)
                .child(icon(IconName::FileText, ui(16.), p.text_secondary).flex_none())
                .child(
                    div()
                        .flex_1()
                        .min_w(ui(160.))
                        .child(div().truncate().font_weight(FontWeight::MEDIUM).child(t.note.title()))
                        .child(div().truncate().text_size(ui(SMALL)).text_color(p.text_secondary).child(short))
                        .child(div().text_size(ui(SMALL)).text_color(p.text_tertiary).child(format!("Dihapus {}", when(t.updated)))),
                )
                .child(float::button(("take-back", i), "Kembalikan", false, true, cx).on_click(cx.listener(move |this, _, _, cx| {
                    let note = note.clone();
                    this.hub.update(cx, |_, cx| cx.emit(HubEvent::TakeBack(note)));
                })))
        }))
    }

    fn safety(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let title = |title: &'static str, hint: &'static str| div().child(div().font_weight(FontWeight::MEDIUM).child(title)).child(div().text_size(ui(SMALL)).text_color(p.text_secondary).child(hint));
        let gone = self.is_sure("delete-account");
        let confirm = !self.value(Field::Confirm, cx).is_empty() && !self.busy;
        div()
            .flex()
            .flex_col()
            .gap(ui(12.))
            .child(
                card(&p)
                    .p(ui(14.))
                    .gap(ui(10.))
                    .child(title("Ganti password", "PC lain akan keluar dan perlu masuk lagi. Kode pemulihan tetap berlaku."))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(ui(10.))
                            .child(self.labelled("Password sekarang", Field::Old, IconName::Lock, window, cx).flex_1().min_w(ui(190.)))
                            .child(self.labelled("Password baru", Field::Password, IconName::KeyRound, window, cx).flex_1().min_w(ui(190.)))
                            .child(self.labelled("Ulangi password baru", Field::Again, IconName::KeyRound, window, cx).flex_1().min_w(ui(190.))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(ui(14.))
                            .child(self.meter(cx).flex_1())
                            .child(float::button("change-password", if self.busy { "Memproses…" } else { "Ganti password" }, true, !self.busy, cx).on_click(cx.listener(|this, _, window, cx| this.change_password(window, cx)))),
                    ),
            )
            .child(
                card(&p).p(ui(14.)).flex_row().items_center().gap(ui(12.)).child(title("Keluar dari PC ini", "Catatan di PC ini tetap ada, hanya tidak disinkronkan lagi.").flex_1().min_w_0()).child(
                    float::button("sign-out", "Keluar", false, !self.busy, cx).on_click(cx.listener(|this, _, window, cx| {
                        let Some(account) = this.hub.read(cx).signed_in().cloned().filter(|_| !this.busy) else { return };
                        // (without a connection the session simply ends by itself one day)
                        cx.background_executor().spawn(async move { sync::sign_out(&account).inspect_err(|e| log::warn!("signing out: {e}")).ok() }).detach();
                        this.hub.update(cx, |h, cx| h.leave(false, cx));
                        this.overview = None;
                        this.trash = None;
                        notice::say("Sudah keluar", Tone::Cut, cx);
                        this.go(Page::SignIn, window, cx);
                    })),
                ),
            )
            .child(
                card(&p)
                    .p(ui(14.))
                    .gap(ui(10.))
                    .border_color(Hsla { a: 0.4, ..p.danger })
                    .child(title("Hapus akun", "Semua catatan di server dihapus permanen. Yang terbuka di PC ini tetap ada."))
                    .child(
                        div().flex().flex_wrap().items_center().gap(ui(10.)).child(self.field(Field::Confirm, IconName::Lock, window, cx).flex_1().min_w(ui(190.))).child(
                            float::button("delete-account", if gone { "Klik lagi untuk hapus" } else { "Hapus akun" }, false, confirm, cx)
                                .when(confirm, |d| {
                                    d.border_color(p.danger).text_color(p.danger).on_click(cx.listener(|this, _, window, cx| {
                                        if !this.twice("delete-account", cx) {
                                            return;
                                        }
                                        let password = this.value(Field::Confirm, cx);
                                        this.order(
                                            move |a| sync::delete_account(a, &password),
                                            |this, window, cx| {
                                                this.hub.update(cx, |h, cx| h.leave(true, cx));
                                                notice::say("Akun dihapus", Tone::Cut, cx);
                                                this.go(Page::SignIn, window, cx);
                                            },
                                            window,
                                            cx,
                                        );
                                    }))
                                }),
                        ),
                    ),
            )
    }
}

/// The first letter of the address, in a circle.
pub fn avatar(email: &str, size: f32, p: &Palette) -> Div {
    let letter: String = email.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    div().flex_none().size(ui(size)).flex().items_center().justify_center().rounded_full().bg(p.accent).text_color(p.accent_text).text_size(ui(size * 0.46)).font_weight(FontWeight::SEMIBOLD).child(letter)
}

fn megabytes(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1e6).replace('.', ",").replace(",0 MB", " MB"),
    }
}

fn knob(on: bool, p: &Palette) -> Div {
    div()
        .relative()
        .flex_none()
        .w(ui(38.))
        .h(ui(22.))
        .rounded_full()
        .border_1()
        .map(|d| if on { d.bg(p.accent).border_color(p.accent) } else { d.bg(p.tile_bg).border_color(p.text_tertiary) })
        .child(div().absolute().top(ui(3.) - px(1.)).left(ui(if on { 19. } else { 3. }) - px(1.)).size(ui(16.)).rounded_full().bg(if on { p.accent_text } else { p.text_secondary }))
}

fn card(p: &Palette) -> Div {
    div().w_full().flex().flex_col().rounded(ui(10.)).border_1().border_color(p.divider).bg(p.card_bg)
}

fn rule(p: &Palette) -> Div {
    div().h(px(1.)).w_full().bg(p.divider)
}

fn row(p: &Palette, i: usize) -> Div {
    div().flex().flex_wrap().items_center().gap(ui(12.)).px(ui(14.)).py(ui(10.)).when(i > 0, |d| d.border_t_1().border_color(p.divider))
}

fn empty(p: &Palette, glyph: IconName, title: &'static str, hint: &'static str) -> Div {
    card(p)
        .items_center()
        .gap(ui(6.))
        .py(ui(30.))
        .child(icon(glyph, ui(26.), p.text_tertiary))
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(div().text_size(ui(SMALL)).text_color(p.text_secondary).child(hint))
}

impl Render for AccountPopup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let view = window.viewport_size();
        let page = match self.page.clone() {
            Page::Code(code) => self.code_page(&code, cx),
            Page::Home(part) => self.home(part, window, cx),
            _ => div().flex().when(view.width > ui(PICTURE_FROM), |d| d.child(self.picture(&p))).child(self.form(window, cx)),
        };
        let must_stay = matches!(self.page, Page::Code(_));
        // hung from the top: pages differ in height, and the tabs must stay under the mouse
        let top = ((view.height - ui(HEIGHT)) / 2.).max(ui(24.));
        let card = div()
            .relative()
            .w(ui(WIDTH).min(view.width - ui(32.)))
            .max_h(view.height - top - ui(24.))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(ui(12.))
            .bg(Hsla { a: 1., ..p.card_bg })
            .border_1()
            .border_color(p.divider)
            .text_size(ui(TEXT))
            .text_color(p.text)
            .child(div().id("account-body").track_scroll(&self.scroll).min_h_0().overflow_y_scroll().child(page))
            .when(!must_stay, |d| {
                d.child(div().absolute().top(ui(12.)).right(ui(12.)).child(icon_button("account-close", IconName::X).tooltip("Tutup").keys("escape").on_click(cx.listener(|this, _, _, cx| this.close(cx)))))
            });
        div()
            .id("account")
            .track_focus(&self.focus)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_start()
            .justify_center()
            .bg(hsla(0., 0., 0., if p.dark { 0.45 } else { 0.25 }))
            .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                this.close(cx);
            }))
            // the fields turn the key into an action, the popup itself gets it as it is
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                cx.stop_propagation();
                this.close(cx);
            }))
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                // (only these keys: on Windows a key that was stopped types nothing)
                match e.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        this.close(cx);
                    }
                    "tab" => {
                        cx.stop_propagation();
                        window.prevent_default();
                        this.next_field(e.keystroke.modifiers.shift, window, cx);
                    }
                    _ => {}
                }
            }))
            .child(div().mt(top).occlude().on_any_mouse_down(|_, _, cx| cx.stop_propagation()).child(enter("account-card", card, Enter::Down, cx)))
    }
}

impl AccountPopup {
    fn next_field(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let order: &[Field] = match self.page {
            Page::SignIn => &[Field::Email, Field::Password],
            Page::SignUp => &[Field::Email, Field::Password, Field::Again],
            Page::Recover => &[Field::Email, Field::Code, Field::Password, Field::Again],
            Page::Home(Part::Safety) => &[Field::Old, Field::Password, Field::Again, Field::Confirm],
            _ => return,
        };
        let here = order.iter().position(|f| self.fields[*f as usize].read(cx).focus_handle(cx).is_focused(window));
        let n = order.len();
        let to = here.map_or(0, |i| if back { (i + n - 1) % n } else { (i + 1) % n });
        self.focus_field(order[to], window, cx);
    }
}
