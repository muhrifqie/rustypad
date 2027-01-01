//! Soft ticks for copying, pasting, saving: made here as short sine notes, no sound files.

use gpui_kit::App;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tone {
    Copy,
    Cut,
    Paste,
    Save,
    Take,
    Error,
}

pub const VOLUMES: [(f32, &str); 3] = [(0., "Mati"), (0.35, "Pelan"), (1., "Jelas")];

const RATE: f32 = 44_100.;
/// Of full scale, at the loudest setting.
const PEAK: f32 = 0.16;

impl Tone {
    /// Pitch in hertz and length in seconds.
    fn notes(self) -> &'static [(f32, f32)] {
        match self {
            Tone::Copy => &[(1175., 0.05)],
            Tone::Cut => &[(880., 0.035), (659., 0.05)],
            Tone::Paste => &[(784., 0.06)],
            Tone::Save => &[(784., 0.06), (1175., 0.09)],
            Tone::Take => &[(784., 0.05), (988., 0.05), (1319., 0.1)],
            Tone::Error => &[(262., 0.12)],
        }
    }
}

fn wav(tone: Tone, volume: f32) -> Vec<u8> {
    let mut samples: Vec<i16> = Vec::new();
    for &(pitch, seconds) in tone.notes() {
        let count = (seconds * RATE) as usize;
        for i in 0..count {
            let (t, left) = (i as f32 / RATE, (count - i) as f32 / RATE);
            // soft at both ends, or the speaker clicks
            let shape = (t / 0.004).min(1.) * (left / 0.008).min(1.) * (-t * 18.).exp();
            let wave = (t * pitch * std::f32::consts::TAU).sin();
            samples.push((wave * shape * volume * PEAK * i16::MAX as f32) as i16);
        }
    }
    // some devices cut the last moments off
    samples.extend(std::iter::repeat_n(0, (RATE * 0.05) as usize));
    let size = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend((RATE as u32).to_le_bytes());
    out.extend((RATE as u32 * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(samples.into_iter().flat_map(i16::to_le_bytes));
    out
}

#[cfg(windows)]
pub fn play(tone: Tone, volume: f32, cx: &App) {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};

    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    use windows::core::PCWSTR;

    // Windows reads a sound while it plays, so it is never freed; there are only a few.
    static MADE: LazyLock<Mutex<HashMap<(Tone, u32), &'static [u8]>>> = LazyLock::new(Default::default);

    if volume <= 0. {
        return;
    }
    // (opening the sound device can take a moment)
    cx.background_executor()
        .spawn(async move {
            let Ok(mut made) = MADE.lock() else { return };
            let sound = *made.entry((tone, volume.to_bits())).or_insert_with(|| Box::leak(wav(tone, volume).into_boxed_slice()));
            // SAFETY: with SND_MEMORY the name is a pointer to a whole WAV, which lives as long as the program.
            let _ = unsafe { PlaySoundW(PCWSTR(sound.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
        })
        .detach();
}

#[cfg(not(windows))]
pub fn play(tone: Tone, volume: f32, _: &App) {
    let _ = (volume > 0.).then(|| wav(tone, volume));
}
