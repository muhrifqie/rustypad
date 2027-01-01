//! The small window that asks for a name: of a tab (only what it shows changes, never the file's name) or of a new quick
//! text.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use inal_ui::{TEXT, Theme, ui};

use crate::float::{self, Float, Floating};
use crate::clips::{self, Quick};
use crate::sound::Tone;
use crate::tab::EditorTab;

const WIDTH: f32 = 380.;
const LONGEST: usize = 80;

pub struct RenameClosed;

enum Job {
    Tab(Entity<EditorTab>),
    Quick(String),
}

pub struct Rename {
    job: Job,
    name: Entity<InputState>,
    float: Float,
    _subs: Vec<Subscription>,
}

impl EventEmitter<RenameClosed> for Rename {}

impl Rename {
    pub fn new(tab: Entity<EditorTab>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (shown, own) = (tab.read(cx).title(), tab.read(cx).own_title());
        Self::ask(Job::Tab(tab), shown, own, window, cx)
    }

    /// `text` becomes a quick text.
    pub fn quick(text: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = clips::short(&text).chars().take(40).collect::<String>();
        Self::ask(Job::Quick(text), name.into(), "Nama teks cepat".into(), window, cx)
    }

    fn ask(job: Job, shown: SharedString, own: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(own).default_value(shown));
        name.update(cx, |i, cx| {
            i.focus(window, cx);
            i.select_all(window, cx);
        });
        let subs = vec![
            cx.subscribe(&name, |this, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    this.save(cx);
                }
            }),
            cx.observe_global::<Theme>(|_, cx| cx.notify()),
        ];
        Self { job, name, float: Float::default(), _subs: subs }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let name: String = self.name.read(cx).value().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LONGEST).collect();
        match &self.job {
            Job::Tab(tab) => tab.update(cx, |t, cx| t.rename(name, cx)),
            Job::Quick(_) if name.is_empty() => return,
            Job::Quick(text) => match clips::add(&clips::file(), Quick { name, text: text.clone() }) {
                Ok(()) => crate::notice::say("Teks cepat disimpan", Tone::Save, cx),
                Err(e) => crate::notice::say(format!("Gagal menyimpan teks cepat: {e}"), Tone::Error, cx),
            },
        }
        cx.emit(RenameClosed);
    }
}

impl Floating for Rename {
    fn float(&mut self) -> &mut Float {
        &mut self.float
    }

    fn close(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(RenameClosed);
    }
}

impl Focusable for Rename {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.read(cx).focus_handle(cx)
    }
}

impl Render for Rename {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let focused = self.name.read(cx).focus_handle(cx).is_focused(window);
        let (title, hint) = match &self.job {
            Job::Tab(tab) if tab.read(cx).path().is_some() => ("Ganti nama tab", "Nama berkasnya di disk tidak berubah. Kosongkan untuk kembali ke nama berkas."),
            Job::Tab(_) => ("Ganti nama tab", "Kosongkan untuk kembali ke nama awal."),
            Job::Quick(_) => ("Simpan teks cepat", "Buka lagi kapan saja dengan Ctrl+Alt+V. Nama yang sama menimpa yang lama."),
        };
        let body = div()
            .p(ui(12.))
            .flex()
            .flex_col()
            .gap(ui(10.))
            .child(
                div().flex().items_center().gap(ui(8.)).child(
                    float::field(focused, false, cx)
                        .child(Input::new(&self.name).small().appearance(false).bordered(false).focus_bordered(false).w_full().text_size(ui(TEXT))),
                )
                .child(float::button("rename-save", "Simpan", true, true, cx).on_click(cx.listener(|this, _, _, cx| this.save(cx)))),
            )
            .child(div().text_color(p.text_secondary).child(hint))
            .into_any_element();
        let header = div().font_weight(FontWeight::MEDIUM).child(title).into_any_element();
        float::card(self, "rename-window", WIDTH, false, header, body, window, cx)
    }
}
