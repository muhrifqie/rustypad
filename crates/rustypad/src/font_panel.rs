//! The font window: every installed font, drawn in itself. A click puts it on the text at once.

use std::sync::{Arc, OnceLock};

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::icon_button;
use inal_ui::{Settings, TEXT, Theme, ui};

use crate::float::{self, Float, Floating, checkbox};

const WIDTH: f32 = 380.;
const ROW: f32 = 32.;
const LIST: f32 = 340.;

/// Name, and whether every letter is as wide as the next.
type Fonts = Arc<Vec<(SharedString, bool)>>;
static FONTS: OnceLock<Fonts> = OnceLock::new();

pub struct FontClosed;

pub struct FontPanel {
    fonts: Fonts,
    filter: Entity<InputState>,
    mono_only: bool,
    scroll: UniformListScrollHandle,
    float: Float,
    _subs: Vec<Subscription>,
}

impl EventEmitter<FontClosed> for FontPanel {}

impl FontPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Cari font"));
        filter.update(cx, |i, cx| i.focus(window, cx));
        let subs = vec![
            cx.subscribe(&filter, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.observe_global::<Theme>(|_, cx| cx.notify()),
        ];
        let fonts = FONTS.get().cloned().unwrap_or_default();
        if fonts.is_empty() {
            // measuring opens every font once: not on the UI thread
            let system = cx.text_system().clone();
            let read = cx.background_executor().spawn(async move {
                let size = px(100.);
                let mono = |name: &str| {
                    let id = system.resolve_font(&font(name.to_string()));
                    match (system.advance(id, size, 'i'), system.advance(id, size, 'W')) {
                        (Ok(i), Ok(w)) => i.width > px(0.) && (i.width - w.width).abs() < px(0.5),
                        _ => false,
                    }
                };
                let names = system.all_font_names();
                // (names with @ are for vertical text)
                let fonts = names.into_iter().filter(|n| !n.starts_with(['@', '.'])).map(|n| (SharedString::from(n.clone()), mono(&n))).collect();
                Arc::new(fonts)
            });
            cx.spawn(async move |this, cx| {
                let fonts: Fonts = read.await;
                let _ = FONTS.set(fonts.clone());
                let _ = this.update(cx, |this, cx| {
                    this.fonts = fonts;
                    this.reveal(cx);
                    cx.notify();
                });
            })
            .detach();
        }
        let this = Self { fonts, filter, mono_only: true, scroll: UniformListScrollHandle::new(), float: Float::default(), _subs: subs };
        this.reveal(cx);
        this
    }

    fn shown(&self, cx: &App) -> Vec<SharedString> {
        let find = self.filter.read(cx).value().to_lowercase();
        let take = |(name, mono): &&(SharedString, bool)| (*mono || !self.mono_only) && name.to_lowercase().contains(&find);
        self.fonts.iter().filter(take).map(|(n, _)| n.clone()).collect()
    }

    fn reveal(&self, cx: &App) {
        let now = &Settings::get(cx).font_family;
        if let Some(i) = self.shown(cx).iter().position(|f| f.eq_ignore_ascii_case(now)) {
            self.scroll.scroll_to_item(i, ScrollStrategy::Center);
        }
    }
}

impl Floating for FontPanel {
    fn float(&mut self) -> &mut Float {
        &mut self.float
    }

    fn close(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(FontClosed);
    }
}

impl Focusable for FontPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.filter.read(cx).focus_handle(cx)
    }
}

impl Render for FontPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let (now, size) = {
            let s = Settings::get(cx);
            (s.font_family.clone(), s.font_size)
        };
        let fonts = self.shown(cx);
        let empty = fonts.is_empty();
        let reading = self.fonts.is_empty();
        let n = fonts.len();
        let list = uniform_list("fonts", n, move |range, _, _| {
            range
                .map(|i| {
                    let (name, on) = (fonts[i].clone(), fonts[i].eq_ignore_ascii_case(&now));
                    let choose = name.to_string();
                    let row = div()
                        .id(i)
                        .h(ui(ROW))
                        .px(ui(10.))
                        .flex()
                        .items_center()
                        .gap(ui(8.))
                        .rounded(ui(6.))
                        .cursor_pointer()
                        .map(|d| if on { d.bg(Hsla { a: 0.14, ..p.accent }) } else { d.hover(move |s| s.bg(p.hover)) })
                        .child(div().flex_1().min_w_0().truncate().text_size(ui(14.)).font_family(name.clone()).child(name))
                        .when(on, |d| d.child(icon(IconName::Check, ui(13.), p.accent)))
                        .on_click(move |_, _, cx| Settings::update(cx, |s| s.font_family = choose.clone()));
                    // (a list row is only as wide as what is in it)
                    div().w_full().px(ui(6.)).child(row)
                })
                .collect()
        })
        .track_scroll(&self.scroll)
        .h(ui(LIST));
        let focused = self.filter.read(cx).focus_handle(cx).is_focused(window);
        let zoom = |by: f32| move |_: &ClickEvent, _: &mut Window, cx: &mut App| Settings::update(cx, |s| s.font_size += by);
        let body = div()
            .flex()
            .flex_col()
            .child(
                div().p(ui(12.)).pb(ui(8.)).flex().items_center().gap(ui(8.)).child(
                    float::field(focused, false, cx)
                        .child(Input::new(&self.filter).small().appearance(false).bordered(false).focus_bordered(false).w_full().text_size(ui(TEXT))),
                )
                .child(icon_button("font-smaller", IconName::Minus).tooltip("Perkecil").on_click(zoom(-1.)))
                .child(div().w(ui(44.)).flex_none().text_center().child(format!("{size} pt")))
                .child(icon_button("font-bigger", IconName::Plus).tooltip("Perbesar").on_click(zoom(1.))),
            )
            .map(|d| {
                if empty {
                    d.child(div().h(ui(LIST)).flex().items_center().justify_center().text_color(p.text_secondary).child(if reading {
                        "Membaca font…"
                    } else {
                        "Tidak ada font dengan nama itu"
                    }))
                } else {
                    d.child(list)
                }
            })
            .child(
                div().px(ui(14.)).py(ui(8.)).border_t_1().border_color(p.divider).flex().child(
                    checkbox("font-mono", "Hanya yang lebar hurufnya sama", self.mono_only, cx).on_click(cx.listener(|this, _, _, cx| {
                        this.mono_only = !this.mono_only;
                        this.reveal(cx);
                        cx.notify();
                    })),
                ),
            )
            .into_any_element();
        let header = div().font_weight(FontWeight::MEDIUM).child("Font").into_any_element();
        float::card(self, "font-window", WIDTH, false, header, body, window, cx)
    }
}
