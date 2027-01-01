//! Smooth scrolling for the whole window: turns of the wheel are caught before anything scrolls and played back as many
//! small ones over the next frames, so every text, table and list glides the same way.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::*;
use inal_ui::{Settings, Theme};
use web_time::Instant;

/// The choices on the settings page: how long a turn of the wheel takes to settle, in seconds.
pub const SMOOTHNESS: [(f32, &str); 4] = [(0., "Mati"), (0.06, "Ringan"), (0.11, "Halus"), (0.18, "Sangat halus")];
pub const SPEEDS: [(f32, &str); 5] = [(0.5, "0,5x"), (1., "1x"), (1.5, "1,5x"), (2., "2x"), (3., "3x")];

/// A browser reports a notch as about 100 pixels; a touchpad sends much smaller steps.
const NOTCH_PIXELS: f32 = 50.;

/// One axis on its way: a critically damped spring, which keeps its speed when another notch arrives.
#[derive(Clone, Copy, Default)]
struct Axis {
    left: f32,
    velocity: f32,
}

impl Axis {
    fn push(&mut self, by: f32) {
        if self.left * by < 0. {
            *self = Self::default();
        }
        self.left += by;
    }

    fn step(&mut self, time: f32, dt: f32, done: f32) -> f32 {
        if time <= 0. || (self.left.abs() < done && (self.velocity * dt).abs() < done) {
            return std::mem::take(self).left;
        }
        let omega = 2. / time;
        let fade = (-omega * dt).exp();
        let rest = (self.left + (omega * self.left - self.velocity) * dt) * fade;
        self.velocity = (self.velocity + omega * (omega * self.left - self.velocity) * dt) * fade;
        let moved = self.left - rest;
        self.left = rest;
        moved
    }

    fn resting(&self) -> bool {
        self.left == 0. && self.velocity == 0.
    }
}

#[derive(Default)]
struct Glide {
    x: Axis,
    y: Axis,
    /// Whether the steps are lines; otherwise pixels.
    lines: bool,
    /// Touchpad movement, which is smooth already and only takes the speed.
    direct: Point<f32>,
    modifiers: Modifiers,
    last: Option<Instant>,
    /// Our own small steps are being sent: they pass.
    sending: bool,
}

#[derive(Clone, Default)]
pub struct Scroller(Rc<RefCell<Glide>>);

impl Scroller {
    /// Goes first among the window's children, so that it hears the wheel before they do.
    pub fn layer(&self) -> impl IntoElement + use<> {
        let this = self.clone();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && this.take(e, window, cx) {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    fn take(&self, e: &ScrollEvent, window: &Window, cx: &App) -> bool {
        let mut glide = self.0.borrow_mut();
        // Ctrl and the wheel zoom
        if glide.sending || e.modifiers.control || e.source != ScrollSource::Pointer {
            return false;
        }
        let (time, speed) = feel(cx);
        let (x, y, lines) = match e.delta {
            ScrollDelta::Lines(d) => (d.x, d.y, true),
            ScrollDelta::Pixels(d) => (f32::from(d.x), f32::from(d.y), false),
        };
        let far = x.abs().max(y.abs());
        let notch = if lines { far >= 1. && x.fract() == 0. && y.fract() == 0. } else { far >= NOTCH_PIXELS };
        if speed == 1. && (time <= 0. || !notch) {
            return false;
        }
        if glide.lines != lines {
            *glide = Glide { lines, last: glide.last, ..Glide::default() };
        }
        glide.modifiers = e.modifiers;
        if notch {
            glide.x.push(x * speed);
            glide.y.push(y * speed);
        } else {
            glide.direct.x += x * speed;
            glide.direct.y += y * speed;
        }
        if glide.last.is_none() {
            glide.last = Some(Instant::now());
            self.next(window);
        }
        true
    }

    fn next(&self, window: &Window) {
        let this = self.clone();
        window.on_next_frame(move |window, cx| this.play(window, cx));
    }

    fn play(&self, window: &mut Window, cx: &mut App) {
        let (time, _) = feel(cx);
        let (delta, modifiers, more) = {
            let mut glide = self.0.borrow_mut();
            let now = Instant::now();
            let dt = glide.last.map_or(0., |last| (now - last).as_secs_f32()).clamp(0.001, 0.05);
            let done = if glide.lines { 0.01 } else { 0.25 };
            let direct = std::mem::take(&mut glide.direct);
            let step = point(glide.x.step(time, dt, done) + direct.x, glide.y.step(time, dt, done) + direct.y);
            let more = !(glide.x.resting() && glide.y.resting());
            glide.last = more.then_some(now);
            glide.sending = true;
            let delta = if glide.lines { ScrollDelta::Lines(step) } else { ScrollDelta::Pixels(point(px(step.x), px(step.y))) };
            (delta, glide.modifiers, more)
        };
        let event = ScrollEvent {
            position: window.mouse_position(),
            delta,
            modifiers,
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        };
        window.dispatch_event(PlatformInput::Scroll(event), cx);
        self.0.borrow_mut().sending = false;
        if more {
            self.next(window);
        }
    }
}

/// The settling time and the speed asked for.
fn feel(cx: &App) -> (f32, f32) {
    let s = Settings::get(cx);
    (if Theme::get(cx).animate() { s.scroll_smooth } else { 0. }, s.scroll_speed)
}

/// The platform spreads a notch over a few frames by itself; done twice it would lag.
pub fn take_over() {
    #[cfg(windows)]
    gpui_platform_windows::SMOOTH_SCROLL.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::Axis;

    #[test]
    fn a_notch_arrives_whole_and_never_turns_back() {
        let mut axis = Axis::default();
        axis.push(3.);
        let mut sum = 0.;
        for frame in 0..200 {
            if frame == 4 {
                axis.push(3.);
            }
            let step = axis.step(0.11, 0.016, 0.01);
            assert!(step >= 0.);
            sum += step;
        }
        assert!(axis.resting());
        assert!((sum - 6.).abs() < 0.001);
    }
}
