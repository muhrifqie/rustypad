//! The interface's one size: every text has the same size, and everything else grows and shrinks with it. The edited
//! text has its own size (`Settings::font_size`).

use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::Pixels;

/// The size of every text of the interface.
pub const TEXT: f32 = 12.5;
/// The choice that makes the interface follow the size of the edited text.
pub const FOLLOW: f32 = 0.;

const DEFAULT_FONT_SIZE: f32 = 14.;
const MIN: f32 = 0.8;
const MAX: f32 = 1.6;

static SCALE: AtomicU32 = AtomicU32::new(1f32.to_bits());

pub fn scale() -> f32 {
    f32::from_bits(SCALE.load(Ordering::Relaxed))
}

/// `choice`: `Settings::ui_scale`.
pub(crate) fn set(choice: f32, font_size: f32) {
    SCALE.store(resolve(choice, font_size).to_bits(), Ordering::Relaxed);
}

fn resolve(choice: f32, font_size: f32) -> f32 {
    let scale = if choice == FOLLOW { font_size / DEFAULT_FONT_SIZE } else { choice };
    if scale.is_finite() { scale.clamp(MIN, MAX) } else { 1. }
}

/// A length of the interface at the chosen size.
pub fn ui(length: f32) -> Pixels {
    gpui_kit::px(length * scale())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_stays_usable() {
        assert_eq!(resolve(1.15, 30.), 1.15);
        assert_eq!(resolve(FOLLOW, 14.), 1.);
        assert_eq!(resolve(FOLLOW, 60.), MAX);
        assert_eq!(resolve(0.1, 14.), MIN);
        assert_eq!(resolve(f32::NAN, 14.), 1.);
    }
}
