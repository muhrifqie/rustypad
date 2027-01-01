//! The settings page: a tab with every setting in cards, and its sections listed at the left. What is changed applies at
//! once and is saved by `Settings::update`.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_panes::PaneItem;
use inal_ui::icons::{IconName, icon};
use inal_ui::motion::{Clock, Motion, Spring, springs};
use inal_ui::widgets::{icon_button, kbd_hint};
use inal_ui::{Settings, TEXT, Theme, ui};

use crate::workspace::{BACKDROPS, THEMES, UI_SCALES};
use crate::api::Api;
use crate::update::Update;
use crate::{float, keys};

const PAGE: f32 = 780.;
const NAV: f32 = 176.;
const NAV_ROW: f32 = 30.;
/// Narrower than this the sections are not listed, and than this a control goes under its label.
const NAV_FROM: f32 = 820.;
const ROW_FROM: f32 = 620.;
const PILL: Spring = Spring::critical(38.);

const SECTIONS: [(&str, IconName); 7] = [
    ("Tampilan", IconName::Palette),
    ("Teks", IconName::ALargeSmall),
    ("Editor", IconName::TextWrap),
    ("Data", IconName::FolderOpen),
    ("AI", IconName::Sparkles),
    ("API", IconName::SquareTerminal),
    ("Bantuan", IconName::Keyboard),
];
const ANIMATIONS: [(&str, &str); 4] = [("inherit", "RustyFiles"), ("system", "Windows"), ("on", "Nyala"), ("off", "Mati")];
const WEIGHTS: [(&str, &str); 5] = [("light", "Tipis"), ("normal", "Normal"), ("medium", "Sedang"), ("semibold", "Agak tebal"), ("bold", "Tebal")];
const UI_FONTS: [(&str, &str); 3] = [("", "Bawaan"), ("Segoe UI", "Segoe UI"), ("Arial", "Arial")];
const ACCENTS: [(&str, &str); 8] = [
    ("#2F7CF6", "Biru"),
    ("#0EA5B7", "Toska"),
    ("#1F9D55", "Hijau"),
    ("#C98A04", "Kuning"),
    ("#E8590C", "Jingga"),
    ("#E03131", "Merah"),
    ("#D6336C", "Merah muda"),
    ("#7C5CFC", "Ungu"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Slide {
    Tint,
    Paper,
    Line,
}

impl Slide {
    fn range(self) -> (f32, f32) {
        if self == Slide::Line { (1., 2.2) } else { (0., 100.) }
    }

    fn value(self, s: &Settings) -> f32 {
        match self {
            // (following RustyFiles: the knob waits in the middle)
            Slide::Tint => s.own_tint().map_or(50., f32::from),
            Slide::Paper => s.terminal_opacity * 100.,
            Slide::Line => s.line_height,
        }
    }

    /// `at`: 0 is the left end, 1 the right one.
    fn set(self, at: f32, s: &mut Settings) {
        let (low, high) = self.range();
        let v = low + (high - low) * at.clamp(0., 1.);
        match self {
            Slide::Tint => s.tint = v.round() as i32,
            Slide::Paper => s.terminal_opacity = v.round() / 100.,
            Slide::Line => s.line_height = (v * 20.).round() / 20.,
        }
    }
}

/// settings.toml is to be opened as a text.
pub struct EditFile;

pub struct Prefs {
    focus: FocusHandle,
    scroll: ScrollHandle,
    hex: Entity<InputState>,
    /// A new key for GLM, until it is saved.
    glm: Entity<InputState>,
    engines: Vec<crate::ai::Engine>,
    width: Rc<Cell<Pixels>>,
    tracks: [Rc<Cell<Bounds<Pixels>>>; 3],
    held: Option<Slide>,
    /// The section that was clicked, until the page is scrolled by hand.
    picked: Option<usize>,
    gliding: bool,
    /// This button was clicked once; the second click does it.
    sure: Option<(&'static str, Task<()>)>,
    clock: Clock,
    motions: HashMap<&'static str, Motion>,
    _subs: [Subscription; 4],
}

impl EventEmitter<EditFile> for Prefs {}

impl Focusable for Prefs {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Prefs {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let now = Settings::get(cx).accent.clone();
        let hex = cx.new(|cx| InputState::new(window, cx).placeholder("#RRGGBB").default_value(now));
        let glm = cx.new(|cx| InputState::new(window, cx).placeholder("Tempel key di sini").masked(true));
        let subs = [
            cx.subscribe_in(&glm, window, |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => this.keep_glm(window, cx),
                _ => cx.notify(),
            }),
            cx.subscribe(&hex, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change)
                    && let Some(color) = this.typed(cx)
                {
                    Settings::update(cx, |s| s.accent = color);
                }
                cx.notify();
            }),
            cx.observe_global_in::<Settings>(window, |this, window, cx| {
                let now = Settings::get(cx).accent.clone();
                // (not under the fingers of someone typing one)
                if this.typed(cx).unwrap_or_default() != now && !this.hex.read(cx).focus_handle(cx).is_focused(window) {
                    this.hex.update(cx, |i, cx| i.set_value(now, window, cx));
                }
                cx.notify();
            }),
            cx.observe_global::<Theme>(|_, cx| cx.notify()),
        ];
        Self {
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            hex,
            glm,
            engines: crate::ai::available(),
            width: Rc::default(),
            tracks: std::array::from_fn(|_| Rc::default()),
            held: None,
            picked: None,
            gliding: false,
            sure: None,
            clock: Clock::new(),
            motions: HashMap::new(),
            _subs: subs,
        }
    }

    fn keep_glm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.glm.read(cx).value().to_string();
        if !key.trim().is_empty() {
            self.set_glm(&key, "Key GLM disimpan, terkunci untuk akun Windows ini", window, cx);
        }
    }

    fn set_glm(&mut self, key: &str, said: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        match crate::ai::set_key(key) {
            Ok(()) => crate::notice::say(said, crate::sound::Tone::Save, cx),
            Err(why) => crate::notice::say(why, crate::sound::Tone::Error, cx),
        }
        self.glm.update(cx, |i, cx| i.set_value("", window, cx));
        self.engines = crate::ai::available();
        cx.notify();
    }

    /// The colour in the field, once it is a whole one.
    fn typed(&self, cx: &App) -> Option<String> {
        let text = self.hex.read(cx).value();
        let digits = text.trim().trim_start_matches('#');
        (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("#{}", digits.to_uppercase()))
    }

    /// Where the thing called `name` is on its way to `to`.
    fn glide(&mut self, name: &'static str, spring: Spring, to: f32, cx: &App) -> f32 {
        let (now, animate) = (self.clock.now(), Theme::get(cx).animate());
        let m = self.motions.entry(name).or_insert_with(|| Motion::at(spring, to));
        m.set_target(to, now, animate);
        m.value(now)
    }

    fn go_to(&mut self, section: usize, cx: &mut Context<Self>) {
        let Some(item) = self.scroll.bounds_for_item(section) else { return };
        let end = -f32::from(self.scroll.max_offset().y);
        let to = f32::from(self.scroll.bounds().top() - item.top()).clamp(end.min(0.), 0.);
        let now = self.clock.now();
        let mut m = Motion::at(springs::SMOOTH, self.scroll.offset().y.into());
        m.set_target(to, now, Theme::get(cx).animate());
        self.motions.insert("page", m);
        (self.picked, self.gliding) = (Some(section), true);
        cx.notify();
    }

    /// The section being read.
    fn here(&self) -> usize {
        if let Some(i) = self.picked {
            return i;
        }
        let y = self.scroll.bounds().top() - self.scroll.offset().y + ui(80.);
        (0..SECTIONS.len()).rev().find(|i| self.scroll.bounds_for_item(*i).is_some_and(|b| b.top() <= y)).unwrap_or(0)
    }

    fn slide_to(&mut self, slide: Slide, x: Pixels, cx: &mut Context<Self>) {
        let track = self.tracks[slide as usize].get();
        if track.size.width > px(0.) {
            Settings::update(cx, |s| slide.set((x - track.left()) / track.size.width, s));
        }
    }

    fn twice(&mut self, id: &'static str, act: impl FnOnce(&mut Context<Self>), cx: &mut Context<Self>) {
        if self.sure.take().is_some_and(|(was, _)| was == id) {
            act(cx);
        } else {
            self.sure = Some((id, cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let _ = this.update(cx, |this, cx| {
                    this.sure = None;
                    cx.notify();
                });
            })));
        }
        cx.notify();
    }

    fn twice_button(&self, id: &'static str, label: &'static str, act: fn(&mut Context<Self>), cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let sure = self.sure.as_ref().is_some_and(|(was, _)| *was == id);
        float::button(id, if sure { "Klik lagi untuk yakin" } else { label }, false, true, cx)
            .when(sure, |d| d.border_color(p.danger).text_color(p.danger))
            .on_click(cx.listener(move |this, _, _, cx| this.twice(id, act, cx)))
            .into_any_element()
    }

    // ---- controls --------------------------------------------------------------------------------------------------

    /// Equal cells, and a frame that glides to the chosen one.
    fn segments<T: Copy + PartialEq + 'static>(
        &mut self,
        name: &'static str,
        cell: f32,
        all: &[(T, &'static str)],
        on: impl Fn(&T, &Settings) -> bool,
        set: fn(&mut Settings, T),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let chosen = all.iter().position(|(v, _)| on(v, Settings::get(cx)));
        // in a narrow pane the cells share what there is
        let room = (self.width.get() - ui(76.)) / all.len() as f32;
        let wide = ui(cell).min(room.max(ui(38.)));
        let pill = chosen.map(|i| self.glide(name, PILL, i as f32, cx));
        div()
            .relative()
            .flex()
            .flex_none()
            .h(ui(28.))
            .rounded(ui(7.))
            .border_1()
            .border_color(edge(&p))
            .bg(p.tile_bg)
            .when_some(pill, |d, at| {
                d.child(div().absolute().top(px(-1.)).bottom(px(-1.)).left(wide * at - px(1.)).w(wide + px(2.)).rounded(ui(7.)).border_1().border_color(p.accent).bg(Hsla { a: 0.13, ..p.accent }))
            })
            .children(all.iter().enumerate().map(|(i, (value, label))| {
                let value = *value;
                div()
                    .id((name, i))
                    .relative()
                    .w(wide)
                    .h_full()
                    .px(ui(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .map(|d| {
                        if chosen == Some(i) {
                            d.text_color(p.accent).font_weight(FontWeight::MEDIUM)
                        } else {
                            d.text_color(p.text_secondary).hover(move |s| s.text_color(p.text))
                        }
                    })
                    .child(div().min_w_0().truncate().child(*label))
                    .on_click(cx.listener(move |_, _, _, cx| Settings::update(cx, |s| set(s, value))))
            }))
            .into_any_element()
    }

    fn switch(&mut self, name: &'static str, on: bool, flip: fn(&mut Settings), cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let at = self.glide(name, springs::LIVELY, if on { 1. } else { 0. }, cx);
        div()
            .id(name)
            .relative()
            .flex_none()
            .w(ui(38.))
            .h(ui(22.))
            .rounded_full()
            .border_1()
            .cursor_pointer()
            .map(|d| {
                if on {
                    d.bg(p.accent).border_color(p.accent).hover(move |s| s.bg(Hsla { a: 0.88, ..p.accent }))
                } else {
                    d.bg(p.tile_bg).border_color(p.text_tertiary).hover(move |s| s.bg(p.hover))
                }
            })
            .child(div().absolute().top(ui(3.) - px(1.)).left(ui(3.) - px(1.) + ui(16.) * at).size(ui(16.)).rounded_full().bg(if on { p.accent_text } else { p.text_secondary }))
            .on_click(move |_, _, cx| Settings::update(cx, flip))
            .into_any_element()
    }

    fn slider(&mut self, slide: Slide, label: String, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let (low, high) = slide.range();
        let at = ((slide.value(Settings::get(cx)) - low) / (high - low)).clamp(0., 1.);
        let track = self.tracks[slide as usize].clone();
        let held = self.held == Some(slide);
        let knob = ui(14.);
        let quiet = slide == Slide::Tint && Settings::get(cx).own_tint().is_none();
        let color = if quiet { p.text_tertiary } else { p.accent };
        let page = cx.entity();
        let follow = canvas(
            move |bounds, _, _| track.set(bounds),
            move |_, _, window, _| {
                // (always listening: a quick drag is over before the next frame)
                let drag = page.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && drag.read(cx).held == Some(slide) {
                        cx.stop_propagation();
                        drag.update(cx, |this, cx| this.slide_to(slide, e.position.x, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && page.read(cx).held == Some(slide) {
                        page.update(cx, |this, cx| {
                            this.held = None;
                            cx.notify();
                        });
                    }
                });
            },
        )
        .absolute()
        .inset_0();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(ui(10.))
            .child(
                div()
                    .id(("slider", slide as usize))
                    .relative()
                    .w(ui(180.))
                    .h(ui(22.))
                    .cursor_pointer()
                    .child(div().absolute().top(ui(9.)).left_0().right_0().h(ui(4.)).rounded_full().bg(edge(&p)))
                    .child(div().absolute().top(ui(9.)).left_0().w(relative(at)).h(ui(4.)).rounded_full().bg(color))
                    .child(follow)
                    .child(
                        div().absolute().inset_0().right(knob).child(
                            div().absolute().left(relative(at)).top(ui(4.)).size(knob).rounded_full().border_2().border_color(color).bg(Hsla { a: 1., ..if held { color } else { p.card_bg } }),
                        ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            this.held = Some(slide);
                            this.slide_to(slide, e.position.x, cx);
                            cx.notify();
                        }),
                    ),
            )
            .child(div().w(ui(48.)).flex().justify_end().text_color(p.text_secondary).child(label))
            .into_any_element()
    }

    fn accents(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let now = Settings::get(cx).accent_color();
        let focused = self.hex.read(cx).focus_handle(cx).is_focused(window);
        let wrong = self.typed(cx).is_none() && !self.hex.read(cx).value().trim().is_empty();
        let swatches = ACCENTS.iter().enumerate().map(|(i, (hex, name))| {
            let code = u32::from_str_radix(&hex[1..], 16).unwrap_or_default();
            let on = now == Some(code);
            div()
                .id(("accent", i))
                .size(ui(24.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_2()
                .border_color(if on { rgb(code).into() } else { transparent_black() })
                .cursor_pointer()
                .hover(move |s| s.border_color(rgb(code)))
                .child(div().size(ui(16.)).rounded_full().bg(rgb(code)))
                .tooltip(move |window, cx| inal_ui::widgets::tooltip((*name).into(), None, window, cx))
                .on_click(move |_, _, cx| Settings::update(cx, |s| s.accent = (*hex).into()))
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(ui(6.))
            .child(float::choice(("accent-own", 0), "Bawaan", now.is_none(), cx).on_click(|_, _, cx| Settings::update(cx, |s| s.accent.clear())))
            .children(swatches)
            .child(
                float::field(focused, wrong, cx)
                    .flex_none()
                    .w(ui(88.))
                    .border_color(if wrong { p.danger } else if focused { p.accent } else { edge(&p) })
                    .child(Input::new(&self.hex).small().appearance(false).bordered(false).focus_bordered(false).w_full().text_size(ui(TEXT))),
            )
            .into_any_element()
    }

    fn size_stepper(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let size = Settings::get(cx).font_size;
        let step = |id: &'static str, glyph: IconName, by: f32| icon_button(id, glyph).size(ui(26.)).on_click(move |_, _, cx| Settings::update(cx, |s| s.font_size += by));
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(ui(28.))
            .rounded(ui(7.))
            .border_1()
            .border_color(edge(&p))
            .bg(p.tile_bg)
            .child(step("size-less", IconName::Minus, -1.))
            .child(div().w(ui(52.)).flex().justify_center().child(format!("{} px", short(size))))
            .child(step("size-more", IconName::Plus, 1.))
            .into_any_element()
    }

    /// Runs one of the window's actions from here.
    fn act(&self, id: &'static str, label: &'static str, action: Box<dyn Action>, cx: &Context<Self>) -> AnyElement {
        let focus = self.focus.clone();
        float::button(id, label, false, true, cx)
            .on_click(move |_, window, cx| {
                focus.focus(window, cx);
                window.dispatch_action(action.boxed_clone(), cx);
            })
            .into_any_element()
    }

    // ---- sections --------------------------------------------------------------------------------------------------

    fn look(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = Settings::get(cx).clone();
        let short = |all: &[(&'static str, &'static str)]| -> Vec<(&'static str, &'static str)> {
            all.iter().map(|(v, l)| (*v, l.trim_start_matches("Ikuti ").split(" (").next().unwrap_or(l))).collect()
        };
        let solid = !Theme::get(cx).see_through();
        let tint = if s.own_tint().is_none() { "Bawaan".into() } else { format!("{}%", s.tint) };
        let (themes, backdrops) = (short(&THEMES), short(&BACKDROPS));
        let tint_control = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(ui(8.))
            .when(s.own_tint().is_some(), |d| {
                d.child(float::button("tint-own", "Bawaan", false, true, cx).h(ui(24.)).on_click(|_, _, cx| Settings::update(cx, |s| s.tint = -1)))
            })
            .child(self.slider(Slide::Tint, tint, cx))
            .into_any_element();
        vec![
            self.row("Tema", "RustyFiles dan Windows: ikut pilihan di sana", false, cx, |this, cx| this.segments("theme", 78., &themes, |v, s| s.theme == *v, |s, v| s.theme = v.into(), cx)),
            self.row("Latar jendela", "Bahan di belakang jendela", false, cx, |this, cx| {
                this.segments("backdrop", 78., &backdrops, |v, s| s.backdrop == *v, |s, v| s.backdrop = v.into(), cx)
            }),
            self.row("Kepekatan warna", "Warna di atas latar yang tembus", solid, cx, |_, _| tint_control),
            self.row("Kepekatan area teks", "Makin kecil, latar makin kelihatan di balik teks", solid, cx, |this, cx| {
                this.slider(Slide::Paper, format!("{}%", (s.terminal_opacity * 100.).round()), cx)
            }),
            self.row("Warna aksen", "Pilih warna atau ketik kodenya", false, cx, |this, cx| this.accents(window, cx)),
            self.row("Animasi", "Gerakan menu, tab, dan kursor", false, cx, |this, cx| {
                this.segments("animations", 82., &ANIMATIONS, |v, s| s.animations == *v, |s, v| s.animations = v.into(), cx)
            }),
            self.row("Ukuran tampilan", "Menu, tab, dan tombol", false, cx, |this, cx| {
                let all = UI_SCALES.map(|(v, l)| (v, if v == inal_ui::size::FOLLOW { "Ikut teks" } else { l }));
                this.segments("ui-scale", 88., &all, |v, s| s.ui_scale == *v, |s, v| s.ui_scale = v, cx)
            }),
        ]
    }

    fn type_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = Settings::get(cx).clone();
        let p = *Theme::get(cx).palette();
        let fonts = Theme::get(cx).fonts.clone();
        let paper = Theme::get(cx).terminal_background();
        let sample = div()
            .mx(ui(14.))
            .mb(ui(12.))
            .mt(ui(4.))
            .px(ui(14.))
            .py(ui(10.))
            .rounded(ui(7.))
            .border_1()
            .border_color(p.divider)
            .bg(paper)
            .overflow_hidden()
            .whitespace_nowrap()
            .font(fonts.mono(FontWeight::NORMAL, FontStyle::Normal))
            .text_size(px(s.font_size))
            .line_height(relative(s.line_height))
            .text_color(p.text)
            .child("satu@contoh.com|sandi123")
            .child("0O 1lI {} [] => != -> ===")
            .child(div().text_color(p.text_tertiary).child("// Komentar: cepat, ringan, rapi"))
            .into_any_element();
        vec![
            self.row("Font teks", s.font_family.clone(), false, cx, |this, cx| this.act("font", "Ganti font…", Box::new(keys::ChooseFont), cx)),
            self.row("Ukuran teks", "Sama dengan Ctrl dan gulir. Layar terbagi punya ukuran sendiri per sisi", false, cx, |this, cx| this.size_stepper(cx)),
            self.row("Jarak baris", "", false, cx, |this, cx| this.slider(Slide::Line, format!("{}×", short(s.line_height)), cx)),
            self.row("Ketebalan", "Font yang cuma punya satu ketebalan tidak berubah", false, cx, |this, cx| {
                this.segments("weight", 84., &WEIGHTS, |v, s| s.font_weight.trim() == *v, |s, v| s.font_weight = v.into(), cx)
            }),
            self.row("Ligatur", "Gabungkan => dan != jadi satu simbol, kalau fontnya punya", false, cx, |this, cx| this.switch("ligatures", s.font_ligatures, |s| s.font_ligatures ^= true, cx)),
            self.row("Font menu dan tombol", "", false, cx, |this, cx| {
                this.segments("ui-font", 84., &UI_FONTS, |v, s| s.ui_font_family.trim() == *v, |s, v| s.ui_font_family = v.into(), cx)
            }),
            div().pt(ui(8.)).child(sample).into_any_element(),
        ]
    }

    fn editor_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = Settings::get(cx).clone();
        let rows: [(&'static str, &'static str, &'static str, bool, fn(&mut Settings)); 9] = [
            ("hints", "Saran pintar", "Baris tipis di bawah teks: buka link, salin sel, lihat tabel, terakhir diubah", s.smart_hints, |s| s.smart_hints ^= true),
            ("auto-save", "Simpan otomatis", "Berkas yang sudah punya nama disimpan sendiri beberapa detik setelah berhenti mengetik", s.auto_save, |s| s.auto_save ^= true),
            ("auto-reload", "Muat ulang otomatis", "Berkas yang diubah program lain dibaca lagi. Kursor di akhir teks ikut turun, cocok untuk log", s.auto_reload, |s| s.auto_reload ^= true),
            ("minimap", "Peta dokumen", "Gambar kecil seluruh teks di sisi kanan. Klik untuk melompat", s.minimap, |s| s.minimap ^= true),
            ("wrap", "Bungkus kata", "Baris panjang dilipat di tepi jendela", s.word_wrap, |s| s.word_wrap ^= true),
            ("numbers", "Nomor baris", "", s.line_numbers, |s| s.line_numbers ^= true),
            ("spaces", "Tampilkan spasi", "Spasi dan tab digambar sebagai titik dan panah", s.show_spaces, |s| s.show_spaces ^= true),
            ("same", "Sorot kata yang sama", "Saat kata dipilih, kata yang sama ikut ditandai. Juga pasangan kurung", s.highlight_same, |s| s.highlight_same ^= true),
            ("close", "Tutup kurung otomatis", "Ketik ( langsung dapat ). Berlaku untuk tab yang dibuka setelah ini", s.auto_close, |s| s.auto_close ^= true),
        ];
        let mut all = vec![
            self.row("Gulir halus", "Roda mouse meluncur, di teks, tabel, dan daftar. Ikut mati kalau Animasi mati", false, cx, |this, cx| {
                this.segments("scroll-smooth", 88., &crate::scroll::SMOOTHNESS, |v, s| s.scroll_smooth == *v, |s, v| s.scroll_smooth = v, cx)
            }),
            self.row("Kecepatan gulir", "1x mengikuti setelan mouse di Windows", false, cx, |this, cx| {
                this.segments("scroll-speed", 56., &crate::scroll::SPEEDS, |v, s| s.scroll_speed == *v, |s, v| s.scroll_speed = v, cx)
            }),
        ];
        all.push(self.row("Suara", "Bunyi halus saat salin, tempel, dan simpan", false, cx, |this, cx| {
            this.segments("sound", 72., &crate::sound::VOLUMES, |v, s| s.sound == *v, |s, v| s.sound = v, cx)
        }));
        all.extend(rows.into_iter().map(|(id, label, hint, on, flip)| self.row(label, hint, false, cx, |this, cx| this.switch(id, on, flip, cx))));
        all
    }

    fn data_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let keep = Settings::get(cx).keep_history;
        let dir = inal_ui::paths::data_dir();
        let shown = dir.display().to_string();
        vec![
            #[cfg(windows)]
            {
                let ours = crate::assoc::is_default();
                let hint = if ours { "Berkas .txt sudah dibuka dengan RustyPad" } else { "Gantikan Notepad. Pilih RustyPad di jendela Windows yang terbuka" };
                self.row("Pembuka berkas teks", hint, false, cx, |_, cx| {
                    float::button("default-app", if ours { "Atur jenis berkas" } else { "Jadikan bawaan" }, !ours, true, cx)
                        .on_click(|_, _, cx| match std::env::current_exe().and_then(|exe| crate::assoc::register(&exe)) {
                            Ok(()) => cx.open_url(crate::assoc::CHOOSE),
                            Err(e) => crate::notice::say(format!("Gagal mendaftar ke Windows: {e}"), crate::sound::Tone::Error, cx),
                        })
                        .into_any_element()
                })
            },
            self.row("Folder data", shown, false, cx, |_, cx| {
                // (a browser has no folder to open)
                float::button("data-folder", "Buka folder", false, !cfg!(target_family = "wasm"), cx)
                    .on_click(move |_, _, cx| {
                        if !cfg!(target_family = "wasm") {
                            let _ = std::fs::create_dir_all(&dir);
                            cx.open_with_system(&dir);
                        }
                    })
                    .into_any_element()
            }),
            self.row("Berkas pengaturan", "settings.toml, bisa diubah langsung di sini", false, cx, |_, cx| {
                float::button("settings-file", "Buka di tab", false, true, cx).on_click(cx.listener(|_, _, _, cx| cx.emit(EditFile))).into_any_element()
            }),
            self.row("Riwayat versi", "Tiap simpan menyimpan isi berkas, 50 versi terakhir. Buka dengan Ctrl+Alt+H", false, cx, |this, cx| {
                this.switch("history", keep, |s| s.keep_history ^= true, cx)
            }),
            self.row("Hapus semua riwayat", "Versi lama dari semua berkas. Berkasnya sendiri tidak tersentuh", false, cx, |this, cx| {
                this.twice_button("history-clear", "Hapus riwayat", clear_history, cx)
            }),
            self.row("Kembalikan ke bawaan", "Semua pengaturan di halaman ini. Tab dan isi berkas tidak tersentuh", false, cx, |this, cx| {
                this.twice_button("reset", "Kembalikan", |cx| Settings::update(cx, |s| *s = Settings::default()), cx)
            }),
        ]
    }

    fn ai_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use crate::ai::{Engine, MODELS};
        let (hide, has) = (Settings::get(cx).ai_hide, crate::ai::has_key());
        let found: Vec<&str> = self.engines.iter().filter(|e| **e != Engine::Glm).map(|e| e.label()).collect();
        let found = if found.is_empty() { "Belum ada. Claude dan Codex dikenali otomatis kalau terpasang".to_string() } else { format!("{} ditemukan, memakai login yang sudah ada", found.join(" dan ")) };
        let typed = !self.glm.read(cx).value().trim().is_empty();
        let focused = self.glm.read(cx).focus_handle(cx).is_focused(window);
        let hint = if has { "Tersimpan dan terkunci di PC ini. Tempel yang baru untuk mengganti" } else { "Dari z.ai. Disimpan terkunci di PC ini, tidak ikut sinkron" };
        vec![
            self.row("Perintah AI", "Pilih teks lalu tulis perintahnya. Hasil tampil dulu sebelum mengganti teks", false, cx, |_, _| kbd_hint("ctrl-i").flex_none().into_any_element()),
            self.row("Key GLM", hint, false, cx, |this, cx| {
                div()
                    .flex()
                    .items_center()
                    .gap(ui(8.))
                    .child(float::field(focused, false, cx).flex_none().w(ui(190.)).child(Input::new(&this.glm).small().appearance(false).bordered(false).focus_bordered(false).w_full().text_size(ui(TEXT))))
                    .child(float::button("glm-save", "Simpan", true, typed, cx).when(typed, |d| d.on_click(cx.listener(|this, _, window, cx| this.keep_glm(window, cx)))))
                    .when(has, |d| d.child(float::button("glm-drop", "Hapus", false, true, cx).on_click(cx.listener(|this, _, window, cx| this.set_glm("", "Key GLM dihapus", window, cx)))))
                    .into_any_element()
            }),
            self.row("Model GLM", "Nama model lain bisa ditulis di berkas pengaturan (ai_model)", false, cx, |this, cx| {
                this.segments("ai-model", 76., &MODELS, |v, s| s.ai_model == *v, |s, v| s.ai_model = v.into(), cx)
            }),
            self.row("AI di PC ini", found, false, cx, |_, cx| {
                float::button("ai-look", "Cari lagi", false, true, cx)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.engines = crate::ai::available();
                        cx.notify();
                    }))
                    .into_any_element()
            }),
            self.row("Sembunyikan password dari AI", "Diganti penanda sebelum dikirim, lalu dikembalikan di hasilnya", false, cx, |this, cx| this.switch("ai-hide", hide, |s| s.ai_hide ^= true, cx)),
        ]
    }

    fn api_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let on = Settings::get(cx).api;
        let state = cx.try_global::<Api>().cloned().unwrap_or_default();
        let hint: SharedString = match &state {
            Api::Failed(why) => why.clone().into(),
            _ if cfg!(target_family = "wasm") => "Hanya ada di aplikasi Windows".into(),
            _ => "Bot dan skrip di PC ini bisa membaca dan mengubah tab. Yang punya token bisa melihat semua isinya".into(),
        };
        let mut all = vec![self.row("API lokal", hint, false, cx, |this, cx| this.switch("api", on, |s| s.api ^= true, cx))];
        let copy = |id: &'static str, text: String, said: &'static str, cx: &App| {
            float::button(id, "Salin", false, true, cx).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                crate::notice::say(said, crate::sound::Tone::Copy, cx);
            })
        };
        if let Api::On { url, token } = state {
            let example = format!("Invoke-RestMethod {url}/tab -Headers @{{ Authorization = 'Bearer {token}' }}");
            all.push(self.row("Alamat", url.clone(), false, cx, |_, cx| copy("api-url", url, "Alamat disalin", cx).into_any_element()));
            all.push(self.row("Token", "Juga ada di api.json di folder data. Ganti kalau pernah terlihat orang lain", false, cx, |this, cx| {
                let renew = this.act("api-renew", "Ganti", Box::new(keys::RenewApiToken), cx);
                div().flex().gap(ui(8.)).child(renew).child(copy("api-token", token, "Token disalin", cx)).into_any_element()
            }));
            all.push(self.row("Contoh perintah", "PowerShell: daftar semua tab, sudah berisi token", false, cx, |_, cx| copy("api-example", example, "Contoh disalin", cx).into_any_element()));
        }
        all.push(self.row("Panduan API", "Semua alamat dan contoh untuk Python, Node, dan PowerShell", false, cx, |_, cx| {
            float::button("api-guide", "Buka panduan", false, true, cx).on_click(|_, _, cx| cx.open_url("https://github.com/muhrifqie/rustypad/blob/main/docs/api.md")).into_any_element()
        }));
        all
    }

    fn help_rows(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let with = |keys: &'static str, button: AnyElement| div().flex().items_center().gap(ui(10.)).child(kbd_hint(keys).flex_none()).child(button).into_any_element();
        vec![
            self.row("Pintasan keyboard", "Panduan bergambar semua tombol", false, cx, |this, cx| with("f1", this.act("prefs-guide", "Buka panduan", Box::new(keys::ShowGuide), cx))),
            self.row("Semua perintah", "Cari perintah dengan mengetik", false, cx, |this, cx| with("ctrl-shift-p", this.act("prefs-palette", "Cari perintah", Box::new(keys::CommandPalette), cx))),
            self.row("Versi", concat!("RustyPad ", env!("CARGO_PKG_VERSION")), false, cx, |this, cx| {
                let label = match cx.try_global::<Update>() {
                    None | Some(Update::None) => "Cek pembaruan",
                    Some(Update::Ready(_)) => "Pasang versi baru",
                    Some(Update::Fetching(_)) => "Mengunduh…",
                    Some(Update::Installed(_)) => "Buka ulang",
                };
                this.act("prefs-update", label, Box::new(keys::CheckUpdate), cx)
            }),
            self.row("Cek pembaruan otomatis", "Saat dibuka dan tiap 12 jam. Hanya memberi tahu, tidak memasang sendiri", false, cx, |this, cx| {
                let on = Settings::get(cx).check_updates;
                this.switch("check-updates", on, |s| s.check_updates ^= true, cx)
            }),
        ]
    }

    /// `off`: it has no effect now.
    fn row(&mut self, label: &'static str, hint: impl Into<SharedString>, off: bool, cx: &mut Context<Self>, control: impl FnOnce(&mut Self, &mut Context<Self>) -> AnyElement) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let narrow = self.width.get() < ui(ROW_FROM);
        let hint = if off { "Tidak terasa di latar polos".into() } else { hint.into() };
        let control = control(self, cx);
        div()
            .flex()
            .when(narrow, |d| d.flex_col().items_start().gap(ui(8.)))
            .when(!narrow, |d| d.items_center().justify_between().gap(ui(20.)))
            .min_h(ui(50.))
            .px(ui(14.))
            .py(ui(9.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .when(!narrow, |d| d.flex_1())
                    .gap(ui(2.))
                    .child(div().child(label))
                    .when(!hint.is_empty(), |d| d.child(div().text_size(ui(11.5)).text_color(p.text_secondary).child(hint))),
            )
            .child(div().flex_none().max_w_full().when(off, |d| d.opacity(0.5)).child(control))
            .into_any_element()
    }

    fn render_nav(&mut self, here: usize, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let at = self.glide("nav", PILL, here as f32, cx);
        div().flex_none().w(ui(NAV)).pt(ui(54.)).pl(ui(12.)).child(
            div()
                .relative()
                .flex()
                .flex_col()
                .child(div().absolute().left_0().right_0().top(ui(NAV_ROW) * at).h(ui(NAV_ROW)).rounded(ui(7.)).bg(Hsla { a: 0.13, ..p.accent }))
                .children(SECTIONS.iter().enumerate().map(|(i, (label, glyph))| {
                    let on = i == here;
                    div()
                        .id(("section", i))
                        .relative()
                        .flex()
                        .items_center()
                        .gap(ui(9.))
                        .h(ui(NAV_ROW))
                        .px(ui(10.))
                        .rounded(ui(7.))
                        .cursor_pointer()
                        .map(|d| if on { d.text_color(p.accent).font_weight(FontWeight::MEDIUM) } else { d.text_color(p.text_secondary).hover(move |s| s.bg(p.hover).text_color(p.text)) })
                        .child(icon(*glyph, ui(15.), if on { p.accent } else { p.text_secondary }))
                        .child(*label)
                        .on_click(cx.listener(move |this, _, _, cx| this.go_to(i, cx)))
                })),
        )
    }
}

impl Render for Prefs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        self.clock.tick(web_time::Instant::now());
        let now = self.clock.now();
        if self.gliding
            && let Some(m) = self.motions.get("page")
        {
            self.scroll.set_offset(point(px(0.), px(m.value(now))));
            self.gliding = m.running(now);
        }
        let here = self.here();
        let nav = (self.width.get() >= ui(NAV_FROM)).then(|| self.render_nav(here, cx));
        let cards = [self.look(window, cx), self.type_rows(cx), self.editor_rows(cx), self.data_rows(cx), self.ai_rows(window, cx), self.api_rows(cx), self.help_rows(cx)];
        let sections = cards.into_iter().zip(SECTIONS).enumerate().map(|(i, (rows, (title, glyph)))| {
            div().w_full().flex().flex_none().justify_center().px(ui(20.)).when(i == 0, |d| d.pt(ui(14.))).pb(ui(if i + 1 == SECTIONS.len() { 28. } else { 8. })).child(
                div()
                    .w_full()
                    .max_w(ui(PAGE))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(ui(8.))
                            .h(ui(38.))
                            .text_size(ui(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_secondary)
                            .child(icon(glyph, ui(14.), p.accent))
                            .child(title.to_uppercase()),
                    )
                    .child(div().rounded(ui(10.)).border_1().border_color(p.divider).bg(p.card_bg).children(
                        rows.into_iter().enumerate().map(|(i, row)| div().when(i > 0, |d| d.border_t_1().border_color(p.divider)).child(row)),
                    )),
            )
        });
        let sections: Vec<_> = sections.collect();
        if self.gliding || self.motions.values().any(|m| m.running(now)) {
            window.request_animation_frame();
        }
        let (width, page) = (self.width.clone(), cx.entity());
        let measure = canvas(
            move |bounds, window, _| {
                if width.replace(bounds.size.width) != bounds.size.width {
                    window.on_next_frame(move |_, cx| page.update(cx, |_, cx| cx.notify()));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        div()
            .id("prefs")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .bg(Theme::get(cx).terminal_background())
            .text_size(ui(TEXT))
            .text_color(p.text)
            .child(measure)
            .children(nav)
            .child(
                div()
                    .id("prefs-page")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll(cx.listener(|this, _, _, cx| {
                        (this.picked, this.gliding) = (None, false);
                        cx.notify();
                    }))
                    .children(sections),
            )
    }
}

fn clear_history(cx: &mut Context<Prefs>) {
    cx.background_executor()
        .spawn(async {
            if let Err(e) = std::fs::remove_dir_all(crate::history::dir())
                && e.kind() != std::io::ErrorKind::NotFound
            {
                log::warn!("clearing the history: {e}");
            }
        })
        .detach();
}

fn edge(p: &inal_ui::look::Palette) -> Hsla {
    Hsla { a: p.border.a.max(0.14), ..p.border }
}

/// 1.4 as "1,4" and 14 as "14".
fn short(v: f32) -> String {
    format!("{}", (v * 100.).round() / 100.).replace('.', ",")
}

/// The settings page as the pane group shows it.
pub struct PrefsItem(pub Entity<Prefs>);

impl PaneItem for PrefsItem {
    fn view(&self) -> AnyView {
        self.0.clone().into()
    }

    fn title(&self, _: &App) -> SharedString {
        "Pengaturan".into()
    }

    fn icon(&self, _: &App) -> Option<SharedString> {
        Some(IconName::Settings.path())
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.0.read(cx).focus_handle(cx)
    }

    fn persist_id(&self, _: &App) -> Option<String> {
        Some(self.0.entity_id().as_u64().to_string())
    }
}

#[cfg(test)]
mod prefs_tests {
    use super::{Slide, short};
    use inal_ui::Settings;

    #[test]
    fn a_slider_covers_its_range_in_steps() {
        let mut s = Settings::default();
        for (slide, at, want) in [(Slide::Tint, 0.333, 33.), (Slide::Tint, 4., 100.), (Slide::Paper, 0., 0.), (Slide::Line, 0.5, 1.6), (Slide::Line, -1., 1.)] {
            slide.set(at, &mut s);
            assert!((slide.value(&s) - want).abs() < 0.001, "{slide:?} {at}");
        }
        assert_eq!([short(1.4), short(14.), short(1.25)], ["1,4", "14", "1,25"]);
    }
}
