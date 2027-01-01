//! Small windows inside the window: a card over the text that is dragged by its header.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::{TEXT, Theme, ui};
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::icon_button;

use crate::motion::{Enter, enter};

/// Under the title bar and the toolbar.
const TOP: f32 = 78.;
const MARGIN: f32 = 16.;
/// This much of the card stays above the window's lower edge.
const KEEP: f32 = 64.;

#[derive(Default)]
pub struct Float {
    /// Where the user put it; until then it is at the top right.
    at: Option<Point<Pixels>>,
    /// Where in the card it is held.
    held: Option<Point<Pixels>>,
}

pub trait Floating: Render + Focusable + Sized {
    fn float(&mut self) -> &mut Float;
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

fn place(at: Option<Point<Pixels>>, width: Pixels, window: &Window) -> Point<Pixels> {
    let view = window.viewport_size();
    let at = at.unwrap_or_else(|| point(view.width - width - ui(MARGIN), ui(TOP)));
    point(at.x.min(view.width - width).max(px(0.)), at.y.min(view.height - ui(KEEP)).max(px(0.)))
}

/// The card: `header` and a close button above, `body` under them. `dim`: see-through while it is not in use.
pub fn card<T: Floating>(
    this: &mut T,
    id: &'static str,
    width: f32,
    dim: bool,
    header: AnyElement,
    body: AnyElement,
    window: &mut Window,
    cx: &mut Context<T>,
) -> AnyElement {
    let p = *Theme::get(cx).palette();
    let width = ui(width).min(window.viewport_size().width - ui(MARGIN));
    let at = place(this.float().at, width, window);
    let held = this.float().held;
    let entity = cx.entity();
    // while it is held it follows the pointer everywhere, not only over the card
    let follow = canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let Some(held) = held else { return };
            let drag = entity.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    cx.stop_propagation();
                    let to = place(Some(e.position - held), width, window);
                    drag.update(cx, |this, cx| {
                        this.float().at = Some(to);
                        cx.notify();
                    });
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    entity.update(cx, |this, cx| {
                        this.float().held = None;
                        cx.notify();
                    });
                }
            });
        },
    )
    .absolute()
    .size_0();
    let head = div()
        .id("float-head")
        .flex()
        .items_center()
        .gap(ui(8.))
        .h(ui(32.))
        .pl(ui(8.))
        .pr(ui(4.))
        .border_b_1()
        .border_color(p.divider)
        .map(|d| if held.is_some() { d.cursor_grabbing() } else { d.cursor_grab() })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                // the keyboard stays where it is
                window.prevent_default();
                this.float().held = Some(e.position - at);
                cx.notify();
            }),
        )
        .child(icon(IconName::GripVertical, ui(13.), p.text_tertiary))
        .child(div().flex_1().min_w_0().flex().items_center().child(header))
        .child(icon_button("float-close", IconName::X).size(ui(24.)).tooltip("Tutup").keys("escape").on_click(cx.listener(|this, _, window, cx| this.close(window, cx))));
    let card = div()
        .w(width)
        .rounded(ui(8.))
        .overflow_hidden()
        .bg(Hsla { a: if dim { 0.55 } else { 1. }, ..p.card_bg })
        .border_1()
        .border_color(if p.dark { p.border } else { Hsla { a: 0.16, ..p.border } })
        .text_size(ui(TEXT))
        .text_color(p.text)
        .when(dim, |d| d.opacity(0.7))
        .child(head)
        .child(body)
        .child(follow);
    div()
        .id(id)
        .absolute()
        .left(at.x)
        .top(at.y)
        .occlude()
        .child(enter((id, 0usize), card, Enter::Down, cx))
        .into_any_element()
}

// ---- the parts both windows are made of ----------------------------------------------------------------------------

/// A small frame for an input.
pub fn field(focused: bool, wrong: bool, cx: &App) -> Div {
    let p = Theme::get(cx).palette();
    div()
        .flex_1()
        .min_w_0()
        .h(ui(27.))
        .flex()
        .items_center()
        .rounded(ui(6.))
        .border_1()
        .border_color(if wrong { p.danger } else if focused { p.accent } else { Hsla { a: p.border.a.max(0.14), ..p.border } })
        .bg(p.tile_bg)
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, main: bool, enabled: bool, cx: &App) -> Stateful<Div> {
    let p = *Theme::get(cx).palette();
    div()
        .id(id)
        .flex_none()
        .h(ui(27.))
        .px(ui(12.))
        .flex()
        .items_center()
        .rounded(ui(6.))
        .border_1()
        .map(|d| {
            if main && enabled {
                d.bg(p.accent).border_color(p.accent).text_color(p.accent_text).hover(move |s| s.bg(Hsla { a: 0.88, ..p.accent }))
            } else {
                d.bg(p.tile_bg)
                    .border_color(Hsla { a: p.border.a.max(0.12), ..p.border })
                    .text_color(if enabled { p.text } else { p.text_tertiary })
                    .when(enabled, |d| d.hover(move |s| s.bg(p.hover)).active(move |s| s.bg(p.pressed)))
            }
        })
        .when(enabled, |d| d.cursor_pointer())
        .child(label.into())
}

pub fn checkbox(id: &'static str, label: &'static str, on: bool, cx: &App) -> Stateful<Div> {
    let p = *Theme::get(cx).palette();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(ui(7.))
        .h(ui(26.))
        .cursor_pointer()
        .text_color(if on { p.text } else { p.text_secondary })
        .hover(move |s| s.text_color(p.text))
        .child(
            div()
                .size(ui(15.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(ui(4.))
                .border_1()
                .map(|d| if on { d.bg(p.accent).border_color(p.accent) } else { d.bg(p.tile_bg).border_color(p.text_tertiary) })
                .when(on, |d| d.child(icon(IconName::Check, ui(11.), p.accent_text))),
        )
        .child(label)
}

/// One of a row of choices.
pub fn choice(id: (&'static str, usize), label: &'static str, on: bool, cx: &App) -> Stateful<Div> {
    let p = *Theme::get(cx).palette();
    div()
        .id(id)
        .flex_none()
        .h(ui(24.))
        .px(ui(8.))
        .flex()
        .items_center()
        .rounded(ui(6.))
        .cursor_pointer()
        .map(|d| {
            if on {
                d.bg(Hsla { a: 0.14, ..p.accent }).text_color(p.accent).font_weight(FontWeight::MEDIUM)
            } else {
                d.text_color(p.text_secondary).hover(move |s| s.bg(p.hover).text_color(p.text))
            }
        })
        .child(label)
}
