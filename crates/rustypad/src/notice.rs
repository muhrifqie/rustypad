//! A short word in the status bar about what was just done, with a soft sound.

use std::time::Duration;

use gpui_kit::*;
use inal_ui::Settings;

use crate::sound::{self, Tone};

const SHOWN: Duration = Duration::from_millis(2200);

#[derive(Default)]
pub struct Notice {
    pub text: Option<SharedString>,
    /// Tells one notice from the next, so that the same words fade in again.
    pub turn: usize,
    hide: Option<Task<()>>,
}

impl Global for Notice {}

pub fn say(text: impl Into<SharedString>, tone: Tone, cx: &mut App) {
    sound::play(tone, Settings::get(cx).sound, cx);
    tell(text, cx);
}

/// The words without a sound, for what nobody asked for.
pub fn tell(text: impl Into<SharedString>, cx: &mut App) {
    let hide = cx.spawn(async move |cx| {
        cx.background_executor().timer(SHOWN).await;
        cx.update(|cx| cx.default_global::<Notice>().text = None);
    });
    let notice = cx.default_global::<Notice>();
    notice.text = Some(text.into());
    notice.turn += 1;
    notice.hide = Some(hide);
}

/// Says how much the clipboard holds, once the action under way has put it there.
pub fn clipboard(done: &'static str, tone: Tone, cx: &mut App) {
    cx.defer(move |cx| {
        let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()).filter(|t| !t.is_empty()) else { return };
        if !matches!(tone, Tone::Paste) {
            crate::clips::keep(&text, cx);
        }
        say(format!("{done} {}", amount(&text)), tone, cx);
    });
}

fn amount(text: &str) -> String {
    match text.lines().count() {
        0 | 1 => format!("{} karakter", text.trim_end_matches(['\r', '\n']).chars().count()),
        n => format!("{n} baris"),
    }
}
