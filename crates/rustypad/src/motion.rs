//! How things come in: a short fade and a small slide, none when the Animations setting (or Windows) turns motion off.

use std::time::Duration;

use gpui_kit::*;
use inal_ui::Theme;
use inal_ui::motion::ease::ease_out_cubic;

const ENTER: Duration = Duration::from_millis(140);
const SLIDE: f32 = 8.;

/// Where it comes from.
#[derive(Clone, Copy)]
pub enum Enter {
    Down,
    Up,
    Left,
}

fn timing(cx: &App) -> Animation {
    Animation::new(if Theme::get(cx).animate() { ENTER } else { Duration::ZERO }).with_easing(ease_out_cubic)
}

pub fn enter(id: impl Into<ElementId>, el: Div, from: Enter, cx: &App) -> AnyElement {
    el.relative()
        .with_animation(id, timing(cx), move |el, t| {
            let away = px(SLIDE * (1. - t));
            let el = el.opacity(t);
            match from {
                Enter::Down => el.top(-away),
                Enter::Up => el.top(away),
                Enter::Left => el.left(away * 3.),
            }
        })
        .into_any_element()
}

/// Opens to `height`, pushing what is under it down.
pub fn unfold(id: impl Into<ElementId>, child: AnyElement, height: f32, cx: &App) -> AnyElement {
    div()
        .flex_none()
        .overflow_hidden()
        .child(child)
        .with_animation(id, timing(cx), move |el, t| el.h(px(height * t)).opacity(t))
        .into_any_element()
}

/// Only fades, and keeps its own place.
pub fn fade(id: impl Into<ElementId>, el: Div, cx: &App) -> AnyElement {
    el.with_animation(id, timing(cx), |el, t| el.opacity(t)).into_any_element()
}
