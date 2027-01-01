//! A Markdown text as it will look, in a tab beside the one it is written in.

use std::time::Duration;

use gpui_kit::component::text::TextView;
use gpui_kit::*;
use inal_panes::PaneItem;
use inal_ui::icons::IconName;
use inal_ui::{Theme, ui};

use crate::tab::{EditorTab, veiled};

/// Longer texts are shown up to here: laying one out takes a while with every change.
const LONGEST: usize = 400_000;
const PAUSE: Duration = Duration::from_millis(180);

pub struct Preview {
    pub of: WeakEntity<EditorTab>,
    text: SharedString,
    edits: u64,
    focus: FocusHandle,
    job: Option<Task<()>>,
    _sub: Subscription,
}

impl Preview {
    pub fn new(tab: &Entity<EditorTab>, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(tab, |this, tab, cx| {
            if tab.read(cx).edits() == this.edits {
                return;
            }
            this.edits = tab.read(cx).edits();
            // one look at the end of a pause, not one a letter
            this.job = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PAUSE).await;
                let _ = this.update(cx, |this, cx| {
                    this.text = text_of(&tab, cx);
                    cx.notify();
                });
            }));
        });
        Self { of: tab.downgrade(), text: text_of(tab, cx), edits: tab.read(cx).edits(), focus: cx.focus_handle(), job: None, _sub: sub }
    }
}

fn text_of(tab: &Entity<EditorTab>, cx: &App) -> SharedString {
    let mut text = tab.read(cx).state.read(cx).text().to_string();
    if text.len() > LONGEST {
        let end = (0..=LONGEST).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
        text.truncate(end);
    }
    text.into()
}

impl Focusable for Preview {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        let p = *theme.palette();
        let size = inal_ui::Settings::get(cx).font_size;
        div()
            .id("preview")
            .track_focus(&self.focus)
            .size_full()
            .bg(theme.terminal_background())
            .text_color(p.text)
            .text_size(px(size))
            .line_height(relative(1.6))
            .child(if self.text.trim().is_empty() {
                div().p(ui(24.)).text_color(p.text_secondary).child("Tulis Markdown di sebelah, hasilnya tampil di sini.").into_any_element()
            } else {
                TextView::markdown("preview-text", if veiled(cx) { crate::extras::cover(&self.text).into() } else { self.text.clone() }).scrollable(true).p(ui(24.)).into_any_element()
            })
    }
}

pub struct PreviewItem(pub Entity<Preview>);

impl PaneItem for PreviewItem {
    fn view(&self) -> AnyView {
        self.0.clone().into()
    }

    fn title(&self, cx: &App) -> SharedString {
        self.0.read(cx).of.upgrade().map_or_else(|| "Pratinjau".into(), |t| format!("Pratinjau: {}", t.read(cx).title()).into())
    }

    fn icon(&self, _: &App) -> Option<SharedString> {
        Some(IconName::Eye.path())
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.0.read(cx).focus.clone()
    }

    fn persist_id(&self, _: &App) -> Option<String> {
        Some(self.0.entity_id().as_u64().to_string())
    }
}
