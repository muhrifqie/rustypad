//! The popup that changes a text by an order in plain words, and shows the outcome before it is used.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::icon_button;
use inal_ui::{Settings, TEXT, Theme, ui};

use crate::ai::{self, Engine, Hidden, ORDERS};
use crate::motion::{Enter, enter};
use crate::{extras, float, tab::veiled};

const WIDTH: f32 = 660.;
/// More lines are not drawn, only counted.
const SHOWN: usize = 400;

pub struct Goods {
    pub text: String,
    pub range: Range<usize>,
    /// Only what was selected.
    pub part: bool,
    /// The text may not be changed where it is.
    pub locked: bool,
}

pub enum AiEvent {
    Close,
    Apply(String),
    NewTab(String),
    Prefs,
}

enum Step {
    Asking,
    Working { stop: Arc<AtomicBool>, _task: Task<()> },
    Done { text: String, lost: usize },
    Failed(String),
}

pub struct AiPopup {
    pub goods: Goods,
    order: Entity<InputState>,
    /// The programs and services that can do it.
    engines: Vec<Engine>,
    engine: Option<Engine>,
    hide: bool,
    hidden: usize,
    step: Step,
    scroll: ScrollHandle,
    _subs: [Subscription; 2],
}

impl EventEmitter<AiEvent> for AiPopup {}

impl AiPopup {
    pub fn new(goods: Goods, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let order = cx.new(|cx| InputState::new(window, cx).placeholder("Tulis perintah, misalnya: urutkan dari termurah"));
        order.update(cx, |i, cx| i.focus(window, cx));
        let subs = [
            cx.subscribe(&order, |this, _, e: &InputEvent, cx| match e {
                InputEvent::PressEnter { .. } => this.start(cx),
                _ => cx.notify(),
            }),
            cx.observe_global::<Theme>(|_, cx| cx.notify()),
        ];
        let settings = Settings::get(cx);
        let (wanted, hide) = (settings.ai_engine.clone(), settings.ai_hide);
        let engines = ai::available();
        let engine = engines.iter().copied().find(|e| e.key() == wanted).or_else(|| engines.first().copied());
        let hidden = Hidden::new(&goods.text, hide).count();
        Self { goods, order, engines, engine, hide, hidden, step: Step::Asking, scroll: ScrollHandle::new(), _subs: subs }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.halt();
        cx.emit(AiEvent::Close);
    }

    fn halt(&mut self) {
        if let Step::Working { stop, .. } = &self.step {
            stop.store(true, Ordering::Release);
            self.step = Step::Asking;
        }
    }

    fn why_not(&self) -> Option<String> {
        let long = self.goods.text.len() > ai::LONGEST;
        if self.goods.text.trim().is_empty() {
            Some("Tab ini masih kosong.".into())
        } else if long {
            Some(format!("Teksnya terlalu panjang untuk sekali kirim (batas sekitar {} KB). Pilih sebagian dulu.", ai::LONGEST / 1000))
        } else {
            None
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let order = self.order.read(cx).value().trim().to_string();
        let Some(engine) = self.engine.filter(|_| !order.is_empty() && self.why_not().is_none() && !matches!(self.step, Step::Working { .. })) else { return };
        let hidden = Hidden::new(&self.goods.text, self.hide);
        let model = Settings::get(cx).ai_model.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let job = cx.background_executor().spawn({
            let stop = stop.clone();
            async move { ai::run(engine, &model, &order, &hidden.text, &stop).map(|answer| hidden.restore(&answer)) }
        });
        let task = cx.spawn(async move |this, cx| {
            let done = job.await;
            let _ = this.update(cx, |this, cx| {
                this.step = match done {
                    Ok((text, lost)) => Step::Done { text, lost },
                    Err(why) => Step::Failed(why),
                };
                this.scroll.set_offset(point(px(0.), px(0.)));
                cx.notify();
            });
        });
        self.step = Step::Working { stop, _task: task };
        cx.notify();
    }

    fn render_result(&self, text: &str, lost: usize, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let shown = if veiled(cx) { extras::cover(text) } else { text.to_string() };
        let lines = text.lines().count();
        let before = self.goods.text.lines().count();
        let mono = Theme::get(cx).fonts.mono(FontWeight::NORMAL, FontStyle::Normal);
        let cut = lines > SHOWN;
        let head = if shown.lines().count() > SHOWN { shown.lines().take(SHOWN).collect::<Vec<_>>().join("\n") } else { shown };
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(ui(8.))
            .child(
                div()
                    .id("ai-result")
                    .track_scroll(&self.scroll)
                    .overflow_y_scroll()
                    .max_h(ui(300.))
                    .p(ui(12.))
                    .rounded(ui(8.))
                    .border_1()
                    .border_color(p.divider)
                    .bg(p.tile_bg)
                    .font(mono)
                    .text_size(ui(12.5))
                    .line_height(relative(1.5))
                    .child(head),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(ui(14.))
                    .text_size(ui(11.5))
                    .text_color(p.text_secondary)
                    .child(format!("{before} baris jadi {lines} baris"))
                    .when(cut, |d| d.child(format!("Yang tampil {SHOWN} baris pertama")))
                    .when(lost > 0, |d| d.child(div().text_color(p.danger).child(format!("{lost} data tersembunyi tidak ada di hasil. Periksa sebelum mengganti teks")))),
            )
    }
}

impl Render for AiPopup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let view = window.viewport_size();
        let working = matches!(self.step, Step::Working { .. });
        let why_not = self.why_not();
        let ready = !working && why_not.is_none() && self.engine.is_some() && !self.order.read(cx).value().trim().is_empty();
        let model = Settings::get(cx).ai_model.clone();
        let focused = self.order.read(cx).focus_handle(cx).is_focused(window);
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(ui(10.))
            .px(ui(18.))
            .pt(ui(14.))
            .pb(ui(10.))
            .child(icon(IconName::Sparkles, ui(16.), p.accent))
            .child(div().text_size(ui(16.)).font_weight(FontWeight::MEDIUM).child("Perintah AI"))
            .child(div().flex_1().truncate().text_color(p.text_secondary).child(format!(
                "{}, {} baris",
                if self.goods.part { "Teks terpilih" } else { "Seluruh teks" },
                self.goods.text.lines().count()
            )))
            .child(icon_button("ai-close", IconName::X).tooltip("Tutup").keys("escape").on_click(cx.listener(|this, _, _, cx| this.close(cx))));
        let go = float::button("ai-go", if working { "Batal" } else { "Jalankan" }, !working, working || ready, cx).on_click(cx.listener(move |this, _, _, cx| {
            if working {
                this.halt();
                cx.notify();
            } else {
                this.start(cx);
            }
        }));
        let field = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(ui(8.))
            .child(float::field(focused, false, cx).h(ui(34.)).child(Input::new(&self.order).small().appearance(false).bordered(false).focus_bordered(false).w_full().text_size(ui(TEXT))))
            .child(go.h(ui(34.)));
        let presets = div().flex().flex_none().flex_wrap().gap(ui(6.)).children(ORDERS.iter().enumerate().map(|(i, order)| {
            float::button(("ai-order", i), *order, false, !working, cx).h(ui(24.)).px(ui(9.)).text_size(ui(11.5)).when(!working, |d| {
                d.on_click(cx.listener(move |this, _, window, cx| {
                    this.order.update(cx, |i, cx| i.set_value(*order, window, cx));
                    this.start(cx);
                }))
            })
        }));
        let engines = div().flex().items_center().gap(ui(2.)).children(self.engines.clone().into_iter().enumerate().map(|(i, engine)| {
            float::choice(("ai-engine", i), engine.label(), self.engine == Some(engine), cx).on_click(cx.listener(move |this, _, _, cx| {
                this.halt();
                this.engine = Some(engine);
                Settings::update(cx, |s| s.ai_engine = engine.key().into());
                cx.notify();
            }))
        }));
        let hide = float::checkbox("ai-hide", "Sembunyikan password", self.hide, cx).on_click(cx.listener(|this, _, _, cx| {
            this.halt();
            this.hide ^= true;
            this.hidden = Hidden::new(&this.goods.text, this.hide).count();
            cx.notify();
        }));
        let to = match self.engine {
            Some(Engine::Glm) => format!("Dikirim ke GLM ({model})"),
            Some(engine) => format!("Dikirim lewat {} di PC ini", engine.label()),
            None => String::new(),
        };
        let note = match (self.hide, self.hidden) {
            (false, _) => "password ikut terkirim kalau ada".to_string(),
            (true, 0) => "tidak ada password yang dikenali".into(),
            (true, n) => format!("{n} data rahasia disembunyikan"),
        };
        let options = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(ui(12.))
            .child(engines)
            .child(hide)
            .child(div().flex_1().min_w(ui(200.)).text_size(ui(11.5)).text_color(if self.hide { p.text_secondary } else { p.danger }).child(format!("{to}, {note}")));
        let notice = |color: Hsla, text: String| div().flex_none().px(ui(14.)).py(ui(9.)).rounded(ui(8.)).border_1().border_color(color).child(text);
        let body = div().flex().flex_col().min_h_0().gap(ui(12.)).px(ui(18.)).pb(ui(18.));
        let body = if self.engines.is_empty() {
            body.child(notice(p.divider, "Belum ada AI yang bisa dipakai. Isi key GLM di Pengaturan, atau pasang dan login ke Claude atau Codex di PC ini.".into()))
                .child(div().flex().justify_end().child(float::button("ai-prefs", "Buka Pengaturan", true, true, cx).on_click(cx.listener(|_, _, _, cx| cx.emit(AiEvent::Prefs)))))
        } else {
            let body = body.child(field).child(presets).child(options).when_some(why_not, |d, why| d.child(notice(p.danger, why)));
            match &self.step {
                Step::Asking => body,
                Step::Working { .. } => body.child(div().flex().items_center().gap(ui(8.)).text_color(p.text_secondary).child(icon(IconName::Sparkles, ui(14.), p.accent)).child("Sedang dikerjakan…")),
                Step::Failed(why) => body.child(notice(p.danger, why.clone())),
                Step::Done { text, lost } => {
                    let give = |make: fn(String) -> AiEvent| {
                        cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                            if let Step::Done { text, .. } = &this.step {
                                cx.emit(make(text.clone()));
                            }
                        })
                    };
                    let (apply, fresh) = (give(AiEvent::Apply), give(AiEvent::NewTab));
                    let locked = self.goods.locked;
                    body.child(self.render_result(text, *lost, cx)).child(
                        div()
                            .flex()
                            .flex_none()
                            .justify_end()
                            .gap(ui(8.))
                            .child(float::button("ai-copy", "Salin", false, true, cx).on_click(cx.listener(|this, _, _, cx| {
                                if let Step::Done { text, .. } = &this.step {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                                    crate::notice::say("Hasil disalin", crate::sound::Tone::Copy, cx);
                                }
                            })))
                            .child(float::button("ai-tab", "Ke tab baru", false, true, cx).on_click(fresh))
                            .child(float::button("ai-apply", if locked { "Tab dikunci" } else { "Ganti teks" }, true, !locked, cx).when(!locked, |d| d.on_click(apply))),
                    )
                }
            }
        };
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
            .id("ai")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .justify_center()
            // (from the top: it grows downwards when the answer comes)
            .pt(ui(72.).min(view.height * 0.1))
            .bg(hsla(0., 0., 0., if p.dark { 0.45 } else { 0.25 }))
            .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                // an answer that was waited for is not lost to a stray click
                if matches!(this.step, Step::Asking | Step::Failed(_)) {
                    this.close(cx);
                }
            }))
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
            .child(div().flex_none().h(px(0.)).child(div().occlude().on_any_mouse_down(|_, _, cx| cx.stop_propagation()).child(enter("ai-card", card, Enter::Down, cx))))
    }
}
