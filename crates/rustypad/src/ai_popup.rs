//! The popup for the AI: it changes the text, answers questions about it, picks local tools for it or writes a new one.
//! What comes out is shown before it is used.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::icon_button;
use inal_ui::{Settings, TEXT, Theme, ui};

use crate::ai::{self, Asked, Engine, Hidden, Job, Orders};
use crate::compare::{self, Row};
use crate::motion::{Enter, enter};
use crate::notes::Status;
use crate::tab::{status_color, veiled};
use crate::{ai_tools, extras, float, history};

const WIDTH: f32 = 660.;
/// More lines are not drawn, only counted.
const SHOWN: usize = 400;
/// Longer lines are cut where changes are shown.
const WIDEST: usize = 600;
const RECENT: usize = 3;

pub struct Goods {
    pub text: String,
    pub range: Range<usize>,
    /// Only what was selected.
    pub part: bool,
    /// The text may not be changed where it is.
    pub locked: bool,
    pub language: &'static str,
}

pub enum AiEvent {
    Close,
    Apply(String),
    NewTab(String),
    Prefs,
}

/// What came of an order.
struct Outcome {
    text: String,
    /// Hidden data that did not come back.
    lost: usize,
    /// The local tools that were used.
    did: Vec<String>,
    /// The lines next to those of the text as it is: what happened to them, and their words.
    lines: Vec<(Row, String)>,
    /// Lines changed, gone and new.
    counts: [usize; 3],
}

impl Outcome {
    fn new(old: &str, text: String, lost: usize, did: Vec<String>) -> Self {
        let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), text.lines().collect());
        let rows = compare::rows(&history::compare(&a, &b));
        let mut counts = [0; 3];
        for row in &rows {
            match row {
                Row::Changed(..) => counts[0] += 1,
                Row::Gone(_) => counts[1] += 1,
                Row::New(_) => counts[2] += 1,
                _ => {}
            }
        }
        let cut = |s: &str| s.chars().take(WIDEST).collect::<String>();
        let mut lines = Vec::new();
        for row in compare::folded(&rows).into_iter().take(SHOWN) {
            match row {
                Row::Same(i, _) => lines.push((row, cut(a[i]))),
                Row::Changed(i, j) => {
                    lines.push((Row::Gone(i), cut(a[i])));
                    lines.push((Row::New(j), cut(b[j])));
                }
                Row::Gone(i) => lines.push((row, cut(a[i]))),
                Row::New(j) => lines.push((row, cut(b[j]))),
                Row::Folded(n) => lines.push((row, format!("{n} baris sama"))),
            }
        }
        Outcome { text, lost, did, lines, counts }
    }

    /// Most lines stayed: the changes say more than the whole text.
    fn small(&self) -> bool {
        let changed: usize = self.counts.iter().sum();
        changed > 0 && changed * 2 <= self.text.lines().count()
    }

    fn told(&self) -> String {
        let parts = [(self.counts[0], "berubah"), (self.counts[1], "dihapus"), (self.counts[2], "baru")];
        let parts: Vec<String> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
        if parts.is_empty() { "Tidak ada baris yang berubah".into() } else { format!("Baris: {}", parts.join(", ")) }
    }
}

enum Step {
    Asking,
    Working { stop: Arc<AtomicBool>, _task: Task<()> },
    Done(Outcome),
    Failed(String),
}

enum Answer {
    Text(Outcome),
    /// As it came, and with the hidden data in it.
    Words(String, String),
}

pub struct AiPopup {
    pub goods: Goods,
    order: Entity<InputState>,
    job: Job,
    /// An outcome that the next order goes on from.
    base: Option<String>,
    /// Questions, their answers as they came, and as they are shown.
    turns: Vec<(String, String, String)>,
    orders: Orders,
    /// Where the arrow keys are in the orders given before.
    back: Option<usize>,
    /// The changes are shown, not the whole outcome.
    changes: bool,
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

fn hint(job: Job) -> &'static str {
    match job {
        Job::Change => "Tulis perintah, misalnya: urutkan dari termurah",
        Job::Ask => "Tanya apa saja tentang teks ini",
        Job::Local => "Misalnya: buang yang mati lalu urutkan menurut harga",
        Job::Write => "Mau dibuatkan tulisan apa?",
    }
}

impl AiPopup {
    pub fn new(goods: Goods, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let job = if goods.text.trim().is_empty() { Job::Write } else { Job::Change };
        let order = cx.new(|cx| InputState::new(window, cx).placeholder(hint(job)));
        order.update(cx, |i, cx| i.focus(window, cx));
        let subs = [
            cx.subscribe_in(&order, window, |this, _, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => this.start(window, cx),
                _ => cx.notify(),
            }),
            cx.observe_global::<Theme>(|_, cx| cx.notify()),
        ];
        let settings = Settings::get(cx);
        let (wanted, hide) = (settings.ai_engine.clone(), settings.ai_hide);
        let engines = ai::available();
        let engine = engines.iter().copied().find(|e| e.key() == wanted).or_else(|| engines.first().copied());
        let hidden = Hidden::new(&goods.text, hide).count();
        Self {
            goods,
            order,
            job,
            base: None,
            turns: Vec::new(),
            orders: Orders::load(),
            back: None,
            changes: false,
            engines,
            engine,
            hide,
            hidden,
            step: Step::Asking,
            scroll: ScrollHandle::new(),
            _subs: subs,
        }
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

    /// The text the next order is about.
    fn source(&self) -> &str {
        self.base.as_deref().unwrap_or(&self.goods.text)
    }

    fn set_base(&mut self, base: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.halt();
        self.base = base;
        self.turns.clear();
        if self.goods.text.trim().is_empty() {
            self.job = if self.base.is_some() { Job::Change } else { Job::Write };
        }
        self.hidden = Hidden::new(self.source(), self.hide).count();
        self.write("", window, cx);
    }

    fn set_job(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        if self.job != job {
            self.halt();
            self.job = job;
            self.back = None;
            self.step = Step::Asking;
            self.order.update(cx, |i, cx| i.set_placeholder(hint(job), window, cx));
        }
        self.order.update(cx, |i, cx| i.focus(window, cx));
        cx.notify();
    }

    fn write(&mut self, order: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (order, job) = (order.to_string(), self.job);
        self.order.update(cx, |i, cx| {
            i.set_placeholder(hint(job), window, cx);
            i.set_value(order, window, cx);
            i.focus(window, cx);
        });
        cx.notify();
    }

    /// Through the orders given before, as in a terminal.
    fn walk(&mut self, older: bool, window: &mut Window, cx: &mut Context<Self>) {
        let all: Vec<String> = Orders::of(&self.orders.recent, self.job).map(str::to_string).collect();
        self.back = match (self.back, older) {
            (None, true) => Some(0),
            (Some(i), true) => Some(i + 1),
            (None | Some(0), false) => None,
            (Some(i), false) => Some(i - 1),
        };
        self.back = self.back.map(|i| i.min(all.len().saturating_sub(1))).filter(|_| !all.is_empty());
        let order = self.back.map_or("", |i| all[i].as_str());
        self.write(order, window, cx);
    }

    fn why_not(&self) -> Option<String> {
        (matches!(self.job, Job::Change | Job::Ask) && self.source().len() > ai::LONGEST).then(|| {
            format!("Teksnya terlalu panjang untuk dikirim (batas sekitar {} KB). Pilih sebagian dulu, atau pakai Alat lokal yang tidak punya batas ini.", ai::LONGEST / 1000)
        })
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let order = self.order.read(cx).value().trim().to_string();
        let Some(engine) = self.engine.filter(|_| !order.is_empty() && self.why_not().is_none() && !matches!(self.step, Step::Working { .. })) else { return };
        self.orders.used(self.job, &order);
        self.orders.save();
        self.back = None;
        let (job, source, old) = (self.job, self.source().to_string(), self.goods.text.clone());
        let hide = self.hide;
        let before = self.turns.iter().map(|(q, raw, _)| (q.clone(), raw.clone())).collect();
        let model = Settings::get(cx).ai_model.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let work = cx.background_executor().spawn({
            let (stop, order) = (stop.clone(), order.clone());
            async move {
                let hidden = Hidden::new(&source, hide && matches!(job, Job::Change | Job::Ask));
                let text = match job {
                    Job::Change | Job::Ask => hidden.text.clone(),
                    Job::Local => ai_tools::shape(&source),
                    Job::Write => String::new(),
                };
                let answer = ai::run(engine, &model, &Asked { job, order, text, before }, &stop)?;
                Ok::<_, String>(match job {
                    Job::Ask => Answer::Words(answer.clone(), hidden.restore(&answer).0),
                    Job::Change => {
                        let (text, lost) = hidden.restore(&answer);
                        Answer::Text(Outcome::new(&old, text, lost, Vec::new()))
                    }
                    Job::Local => {
                        let steps = ai_tools::plan(&answer)?;
                        let text = ai_tools::carry_out(&steps, &source)?;
                        Answer::Text(Outcome::new(&old, text, 0, steps.iter().map(ai_tools::told).collect()))
                    }
                    Job::Write => Answer::Text(Outcome::new(&old, answer, 0, Vec::new())),
                })
            }
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let done = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let mut top = px(0.);
                this.step = match done {
                    Ok(Answer::Text(outcome)) => {
                        this.changes = outcome.small() && !this.goods.text.trim().is_empty();
                        Step::Done(outcome)
                    }
                    Ok(Answer::Words(raw, shown)) => {
                        this.turns.push((order, raw, shown));
                        this.write("", window, cx);
                        // (the newest answer is at the end)
                        top = px(-1e6);
                        Step::Asking
                    }
                    Err(why) => Step::Failed(why),
                };
                this.scroll.set_offset(point(px(0.), top));
                cx.notify();
            });
        });
        self.step = Step::Working { stop, _task: task };
        cx.notify();
    }

    /// What can be copied or put into a tab.
    fn result(&self) -> Option<String> {
        match &self.step {
            Step::Done(outcome) => Some(outcome.text.clone()),
            _ => self.turns.last().map(|(_, _, answer)| answer.clone()).filter(|_| self.job == Job::Ask),
        }
    }

    fn sheet(&self, cx: &App) -> Stateful<Div> {
        let p = *Theme::get(cx).palette();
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
            .line_height(relative(1.5))
    }

    fn render_outcome(&self, outcome: &Outcome, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let veil = veiled(cx);
        let cover = |text: &str| if veil { extras::cover(text) } else { text.to_string() };
        let mono = Theme::get(cx).fonts.mono(FontWeight::NORMAL, FontStyle::Normal);
        let lines = outcome.text.lines().count();
        let sheet = self.sheet(cx).font(mono).text_size(ui(12.5));
        let sheet = if self.changes {
            sheet.px(px(0.)).children(outcome.lines.iter().map(|(row, line)| {
                let (sign, color) = match row {
                    Row::Gone(_) => ("-", Some(p.danger)),
                    Row::New(_) => ("+", Some(status_color(Status::Active, p.dark))),
                    _ => (" ", None),
                };
                if matches!(row, Row::Folded(_)) {
                    return div().px(ui(12.)).bg(p.hover).text_color(p.text_secondary).child(line.clone());
                }
                div()
                    .flex()
                    .px(ui(12.))
                    .when_some(color, |d, color| d.bg(Hsla { a: 0.13, ..color }))
                    .child(div().flex_none().w(ui(16.)).text_color(color.unwrap_or(p.text_secondary)).child(sign))
                    .child(div().flex_1().min_w_0().when(color.is_none(), |d| d.text_color(p.text_secondary)).child(cover(line)))
            }))
        } else {
            sheet.child(cover(&outcome.text.lines().take(SHOWN).collect::<Vec<_>>().join("\n")))
        };
        let views = (!self.goods.text.trim().is_empty() && outcome.counts != [0; 3]).then(|| {
            div().flex().gap(ui(2.)).children([(false, "Hasil"), (true, "Perubahan")].into_iter().enumerate().map(|(i, (changes, label))| {
                float::choice(("ai-view", i), label, self.changes == changes, cx).on_click(cx.listener(move |this, _, _, cx| {
                    this.changes = changes;
                    cx.notify();
                }))
            }))
        });
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(ui(8.))
            .when(!outcome.did.is_empty(), |d| {
                d.child(div().flex_none().text_size(ui(11.5)).text_color(p.text_secondary).child(format!("Dikerjakan di PC ini: {}", outcome.did.join(", lalu "))))
            })
            .child(sheet)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap_x(ui(14.))
                    .text_size(ui(11.5))
                    .text_color(p.text_secondary)
                    .children(views)
                    .child(if self.goods.text.trim().is_empty() { format!("{lines} baris") } else { outcome.told() })
                    .when(lines > SHOWN, |d| d.child(format!("Yang tampil {SHOWN} baris pertama")))
                    .when(outcome.lost > 0, |d| {
                        d.child(div().text_color(p.danger).child(format!("{} data tersembunyi tidak ada di hasil. Periksa sebelum mengganti teks", outcome.lost)))
                    }),
            )
    }

    fn render_turns(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = *Theme::get(cx).palette();
        let veil = veiled(cx);
        self.sheet(cx).flex().flex_col().gap(ui(12.)).children(self.turns.iter().map(|(question, _, answer)| {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(ui(3.))
                .child(div().font_weight(FontWeight::MEDIUM).text_color(p.accent).child(question.clone()))
                .child(if veil { extras::cover(answer) } else { answer.clone() })
        }))
    }

    /// Favourites, orders that suit the text, and the last ones given.
    fn render_orders(&self, working: bool, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let loved: Vec<String> = Orders::of(&self.orders.loved, self.job).map(str::to_string).collect();
        let fit: Vec<String> = ai::orders(self.job, self.source(), self.goods.language).iter().map(|o| o.to_string()).filter(|o| !loved.contains(o)).collect();
        let recent: Vec<String> = Orders::of(&self.orders.recent, self.job).map(str::to_string).filter(|o| !loved.contains(o) && !fit.contains(o)).take(RECENT).collect();
        let marked = loved.into_iter().map(|o| (Some(IconName::StarFill), o)).chain(fit.into_iter().map(|o| (None, o))).chain(recent.into_iter().map(|o| (Some(IconName::RotateCcw), o)));
        div().flex().flex_none().flex_wrap().gap(ui(6.)).children(marked.enumerate().map(|(i, (mark, order))| {
            let short = if order.chars().count() > 44 { order.chars().take(43).collect::<String>() + "…" } else { order.clone() };
            float::button(("ai-order", i), "", false, !working, cx)
                .h(ui(24.))
                .px(ui(9.))
                .text_size(ui(11.5))
                .when_some(mark, |d, mark| d.child(icon(mark, ui(11.), p.text_secondary)))
                .child(div().when(mark.is_some(), |d| d.ml(ui(5.))).child(short))
                .when(!working, |d| {
                    d.on_click(cx.listener(move |this, _, window, cx| {
                        this.write(&order, window, cx);
                        this.start(window, cx);
                    }))
                })
        }))
    }
}

impl Render for AiPopup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let view = window.viewport_size();
        let working = matches!(self.step, Step::Working { .. });
        let why_not = self.why_not();
        let order = self.order.read(cx).value().trim().to_string();
        let ready = !working && why_not.is_none() && self.engine.is_some() && !order.is_empty();
        let model = Settings::get(cx).ai_model.clone();
        let focused = self.order.read(cx).focus_handle(cx).is_focused(window);
        let about = match (&self.base, self.job) {
            (Some(text), _) => format!("Hasil tadi, {} baris", text.lines().count()),
            (None, Job::Write) => "Tab ini masih kosong".into(),
            (None, _) => format!("{}, {} baris", if self.goods.part { "Teks terpilih" } else { "Seluruh teks" }, self.goods.text.lines().count()),
        };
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
            .child(div().flex_1().truncate().text_color(p.text_secondary).child(about))
            .child(icon_button("ai-close", IconName::X).tooltip("Tutup").keys("escape").on_click(cx.listener(|this, _, _, cx| this.close(cx))));
        let verb = match self.job {
            _ if working => "Batal",
            Job::Ask => "Tanya",
            Job::Write => "Tulis",
            _ => "Jalankan",
        };
        let go = float::button("ai-go", verb, !working, working || ready, cx).on_click(cx.listener(move |this, _, window, cx| {
            if working {
                this.halt();
                cx.notify();
            } else {
                this.start(window, cx);
            }
        }));
        let loved = Orders::of(&self.orders.loved, self.job).any(|o| o == order);
        let star = icon_button("ai-love", if loved { IconName::StarFill } else { IconName::Star })
            .tooltip(if loved { "Hapus dari favorit" } else { "Simpan perintah ini sebagai favorit" })
            .active(loved)
            .disabled(order.is_empty())
            .on_click(cx.listener(|this, _, _, cx| {
                let order = this.order.read(cx).value().trim().to_string();
                if !order.is_empty() {
                    this.orders.love(this.job, &order);
                    this.orders.save();
                    cx.notify();
                }
            }));
        let field = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(ui(8.))
            .child(float::field(focused, false, cx).h(ui(34.)).child(Input::new(&self.order).small().appearance(false).bordered(false).focus_bordered(false).w_full().text_size(ui(TEXT))))
            .child(star)
            .child(go.h(ui(34.)));
        let jobs = (!self.goods.text.trim().is_empty()).then(|| {
            div().flex().gap(ui(2.)).children(Job::SHOWN.into_iter().enumerate().map(|(i, (job, label))| {
                float::choice(("ai-job", i), label, self.job == job, cx).on_click(cx.listener(move |this, _, window, cx| this.set_job(job, window, cx)))
            }))
        });
        let engines = div().flex().items_center().gap(ui(2.)).children(self.engines.clone().into_iter().enumerate().map(|(i, engine)| {
            float::choice(("ai-engine", i), engine.label(), self.engine == Some(engine), cx).on_click(cx.listener(move |this, _, _, cx| {
                this.halt();
                this.engine = Some(engine);
                Settings::update(cx, |s| s.ai_engine = engine.key().into());
                cx.notify();
            }))
        }));
        let top = div().flex().flex_none().items_center().children(jobs).child(div().flex_1()).child(engines);
        let hide = float::checkbox("ai-hide", "Sembunyikan password", self.hide, cx).on_click(cx.listener(|this, _, _, cx| {
            this.halt();
            this.hide ^= true;
            // (the marks in earlier answers would mean something else)
            this.turns.clear();
            this.hidden = Hidden::new(this.source(), this.hide).count();
            cx.notify();
        }));
        let to = match self.engine {
            Some(Engine::Glm) => format!("GLM ({model})"),
            Some(engine) => format!("{} di PC ini", engine.label()),
            None => String::new(),
        };
        let sends = matches!(self.job, Job::Change | Job::Ask);
        let note = match (self.job, self.hide, self.hidden) {
            (Job::Write, ..) => format!("Dikirim ke {to}"),
            (Job::Local, ..) => format!("Isi teks tidak dikirim. {to} hanya menerima perintah dan bentuk tabelnya, termasuk judul kolom"),
            (_, false, _) => format!("Dikirim ke {to}, password ikut terkirim kalau ada"),
            (_, true, 0) => format!("Dikirim ke {to}, tidak ada password yang dikenali"),
            (_, true, n) => format!("Dikirim ke {to}, {n} data rahasia disembunyikan"),
        };
        let options = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(ui(12.))
            .when(sends, |d| d.child(hide))
            .child(div().flex_1().min_w(ui(200.)).text_size(ui(11.5)).text_color(if sends && !self.hide { p.danger } else { p.text_secondary }).child(note));
        let notice = |color: Hsla, text: String| div().flex_none().px(ui(14.)).py(ui(9.)).rounded(ui(8.)).border_1().border_color(color).child(text);
        let body = div().flex().flex_col().min_h_0().gap(ui(12.)).px(ui(18.)).pb(ui(18.));
        let body = if self.engines.is_empty() {
            body.child(notice(p.divider, "Belum ada AI yang bisa dipakai. Isi key GLM di Pengaturan, atau pasang dan login ke Claude atau Codex di PC ini.".into()))
                .child(div().flex().justify_end().child(float::button("ai-prefs", "Buka Pengaturan", true, true, cx).on_click(cx.listener(|_, _, _, cx| cx.emit(AiEvent::Prefs)))))
        } else {
            let chat = self.job == Job::Ask && !self.turns.is_empty();
            let body = body
                .child(top)
                .when(chat, |d| d.child(self.render_turns(cx)))
                .child(field)
                .child(self.render_orders(working, cx))
                .child(options)
                .when_some(why_not, |d, why| d.child(notice(p.danger, why)));
            let body = match &self.step {
                Step::Asking => body,
                Step::Working { .. } => {
                    body.child(div().flex().items_center().gap(ui(8.)).text_color(p.text_secondary).child(icon(IconName::Sparkles, ui(14.), p.accent)).child("Sedang dikerjakan…"))
                }
                Step::Failed(why) => body.child(notice(p.danger, why.clone())),
                Step::Done(outcome) => body.child(self.render_outcome(outcome, cx)),
            };
            let give = |make: fn(String) -> AiEvent| {
                cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                    if let Some(text) = this.result() {
                        cx.emit(make(text));
                    }
                })
            };
            let (apply, fresh) = (give(AiEvent::Apply), give(AiEvent::NewTab));
            let (locked, done) = (self.goods.locked, matches!(self.step, Step::Done(_)));
            let original = self.base.is_some() && !working;
            body.when(original || self.result().is_some() && !working, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .gap(ui(8.))
                        .when(done && self.base != self.result(), |d| {
                            d.child(float::button("ai-more", "Lanjutkan dari hasil ini", false, true, cx).on_click(cx.listener(|this, _, window, cx| {
                                let text = this.result();
                                this.set_base(text, window, cx);
                            })))
                        })
                        .when(original, |d| {
                            d.child(float::button("ai-back", "Mulai dari teks asli", false, true, cx).on_click(cx.listener(|this, _, window, cx| {
                                this.set_base(None, window, cx);
                                this.step = Step::Asking;
                            })))
                        })
                        .child(div().flex_1())
                        .when(self.result().is_some(), |d| {
                            d.child(float::button("ai-copy", "Salin", false, true, cx).on_click(cx.listener(|this, _, _, cx| {
                                if let Some(text) = this.result() {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                                    crate::notice::say("Hasil disalin", crate::sound::Tone::Copy, cx);
                                }
                            })))
                            .child(float::button("ai-tab", "Ke tab baru", false, true, cx).on_click(fresh))
                        })
                        .when(done, |d| {
                            let label = if locked { "Tab dikunci" } else if self.goods.text.trim().is_empty() { "Taruh di tab ini" } else { "Ganti teks" };
                            d.child(float::button("ai-apply", label, true, !locked, cx).when(!locked, |d| d.on_click(apply)))
                        }),
                )
            })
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
                if matches!(this.step, Step::Asking | Step::Failed(_)) && this.turns.is_empty() && this.base.is_none() {
                    this.close(cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                cx.stop_propagation();
                this.close(cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                cx.stop_propagation();
                this.walk(true, window, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                cx.stop_propagation();
                this.walk(false, window, cx);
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
