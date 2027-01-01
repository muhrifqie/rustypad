//! RustyPad's own settings (`%APPDATA%\rustypad\settings.toml`). A `Settings` global holds them; the look watcher
//! reloads the file when it changes on disk, and `Settings::update` saves what the settings page changes.
//!
//! The look keys ("theme", "backdrop", "animations") say "inherit" to follow rustyfiles' settings.

use gpui_kit::{App, Global};
use serde::{Deserialize, Serialize};

use crate::look::rf_settings::{Animations, Backdrop, ThemePref};
use crate::look::resolve::Overrides;

pub const INHERIT: &str = "inherit";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "inherit", "system", "light", "dark" or "black".
    pub theme: String,
    /// "inherit", "glass" (HyperGlass), "mica", "micaalt", "acrylic" or "solid".
    pub backdrop: String,
    /// "inherit", "system", "on" or "off".
    pub animations: String,
    /// "inherit" (what rustyfiles passed with --lang, else Windows'), "en" or "tr".
    pub language: String,
    /// The terminal font; the fallbacks in `theme::Fonts` follow it.
    pub font_family: String,
    pub font_size: f32,
    /// Line height as a multiple of the font size.
    pub line_height: f32,
    /// How heavy the terminal's text is: "thin", "light", "normal", "medium", "semibold", "bold" or a number from 100
    /// to 900. Bold text goes heavier by as much.
    pub font_weight: String,
    /// The interface font; empty is the system's.
    pub ui_font_family: String,
    /// How much of the terminal's background is painted over the window material (0 shows all of the glass, 1 none).
    pub terminal_opacity: f32,
    /// The accent as "#RRGGBB"; empty takes the theme's (or rustyfiles', or Windows').
    pub accent: String,
    /// How much colour lies over a see-through backdrop, 0..=100 (rustyfiles' "surface wash"); -1 follows rustyfiles.
    pub tint: i32,
    /// Enable coding font ligatures (`=>`, `!=`, `->`) in the terminal.
    pub font_ligatures: bool,
    /// Long lines wrap at the window's edge.
    pub word_wrap: bool,
    pub line_numbers: bool,
    /// Spaces and tabs are drawn.
    pub show_spaces: bool,
    /// The other places of the selected words, and the pair of the bracket at the caret, are marked.
    pub highlight_same: bool,
    /// An opening bracket or quote brings its closing one (texts opened from then on).
    pub auto_close: bool,
    /// Every save keeps what the file held.
    pub keep_history: bool,
    /// Seconds a turn of the wheel takes to settle; 0 jumps at once.
    pub scroll_smooth: f32,
    /// How far a turn of the wheel goes: 1 is the system's own distance.
    pub scroll_speed: f32,
    /// How loud the small sounds are, from 0 (silent) to 1.
    pub sound: f32,
    /// The row under the text that offers what can be done with it.
    pub smart_hints: bool,
    /// The small picture of the whole text at its right edge.
    pub minimap: bool,
    /// A file that is open is saved by itself a little after typing stops.
    pub auto_save: bool,
    /// A file another program changed is read again, when nothing unsaved is in the way.
    pub auto_reload: bool,
    /// GitHub is asked for a newer version now and then.
    pub check_updates: bool,
    /// Programs on this computer may use the tabs, over HTTP at `api_port`.
    pub api: bool,
    pub api_port: u16,
    /// Who does the AI's work: "glm", "claude" or "codex"; empty takes the first there is.
    pub ai_engine: String,
    pub ai_model: String,
    /// Passwords are taken out of a text before the AI gets it.
    pub ai_hide: bool,
    /// The interface's size: 1 is normal, 0 follows `font_size`.
    pub ui_scale: f32,
}

/// The terminal's default font. Cascadia Mono ships with Windows Terminal; a Mac has none of the Windows fonts, and a
/// missing family falls back to a proportional font that spreads the grid out, so the Mac starts on Menlo (always there).
#[cfg(target_os = "macos")]
pub const DEFAULT_MONO_FONT: &str = "Menlo";
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_MONO_FONT: &str = "Cascadia Mono";

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: INHERIT.into(),
            backdrop: INHERIT.into(),
            animations: INHERIT.into(),
            language: INHERIT.into(),
            font_family: DEFAULT_MONO_FONT.into(),
            font_size: 14.0,
            line_height: 1.4,
            font_weight: "normal".into(),
            ui_font_family: String::new(),
            terminal_opacity: 0.72,
            accent: String::new(),
            tint: -1,
            font_ligatures: false,
            word_wrap: true,
            line_numbers: true,
            show_spaces: false,
            highlight_same: true,
            auto_close: true,
            keep_history: true,
            scroll_smooth: 0.11,
            scroll_speed: 1.0,
            sound: 0.35,
            smart_hints: true,
            minimap: false,
            auto_save: false,
            auto_reload: true,
            check_updates: true,
            api: false,
            api_port: 47800,
            ai_engine: String::new(),
            ai_model: "glm-5.4".into(),
            ai_hide: true,
            ui_scale: 1.0,
        }
    }
}

impl Global for Settings {}

/// Why settings.toml can't be read (`None`: it can). The settings in use are then the last good ones, or the defaults
/// after a start, so the window tells it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsError(pub Option<String>);

impl Global for SettingsError {}

impl Settings {
    /// Reads the file. A key that can't be read keeps its default and the rest still apply; a file that isn't TOML is
    /// an error, told in one line ("line 4: invalid escape sequence").
    pub fn parse(text: &str) -> Result<Settings, String> {
        let user: toml::Table = text.parse().map_err(|e| mistake(text, &e))?;
        let mut good = toml::Table::new();
        for (k, v) in user {
            let mut trial = good.clone();
            trial.insert(k.clone(), v);
            if trial.clone().try_into::<Settings>().is_ok() {
                good = trial;
            } else {
                log::warn!("settings.toml: `{k}` has a value that can't be read; using the default");
            }
        }
        good.try_into::<Settings>().map(Settings::sanitized).map_err(|e| e.to_string())
    }

    /// Numbers inside the range that makes sense.
    pub fn sanitized(mut self) -> Settings {
        let d = Settings::default();
        let fix = |v: f32, lo: f32, hi: f32, dflt: f32| if v.is_finite() { v.clamp(lo, hi) } else { dflt };
        self.font_size = fix(self.font_size, 6.0, 72.0, d.font_size);
        self.line_height = fix(self.line_height, 0.8, 3.0, d.line_height);
        self.terminal_opacity = fix(self.terminal_opacity, 0.0, 1.0, d.terminal_opacity);
        self.scroll_smooth = fix(self.scroll_smooth, 0.0, 0.5, d.scroll_smooth);
        self.scroll_speed = fix(self.scroll_speed, 0.25, 5.0, d.scroll_speed);
        self.sound = fix(self.sound, 0.0, 1.0, d.sound);
        self.tint = self.tint.clamp(-1, 100);
        if self.accent_color().is_none() {
            self.accent.clear();
        }
        if self.font_family.trim().is_empty() {
            self.font_family = d.font_family;
        }
        self
    }

    /// The terminal text's weight, 100..=900 (400 for anything that can't be read).
    pub fn font_weight_value(&self) -> f32 {
        let w = self.font_weight.trim().to_ascii_lowercase();
        match w.as_str() {
            "thin" => 100.,
            "extralight" | "extra-light" => 200.,
            "light" => 300.,
            "medium" => 500.,
            "semibold" | "semi-bold" | "demibold" => 600.,
            "bold" => 700.,
            "extrabold" | "extra-bold" => 800.,
            "black" | "heavy" => 900.,
            n => n.parse::<f32>().ok().filter(|v| v.is_finite()).map_or(400., |v| v.clamp(100., 900.)),
        }
    }

    /// The accent the user chose, as 0xRRGGBB.
    pub fn accent_color(&self) -> Option<u32> {
        let h = self.accent.trim().trim_start_matches('#');
        (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten()
    }

    /// The tint the user chose (`None` follows rustyfiles).
    pub fn own_tint(&self) -> Option<u8> {
        u8::try_from(self.tint).ok()
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// The file's contents, `None` when there is none.
    pub fn load() -> Option<Result<Settings, String>> {
        let path = crate::paths::settings_file();
        match std::fs::read_to_string(&path) {
            Ok(text) => Some(Settings::parse(&text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => Some(Err(e.to_string())),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = crate::paths::settings_file();
        // a file with a typo was never read: keep it, or everything the user set in it is gone
        if let Some(Err(e)) = Settings::load() {
            log::warn!("settings.toml could not be read ({e}): kept as settings.toml.bak");
            std::fs::copy(&path, path.with_extension("toml.bak"))?;
        }
        crate::paths::write_atomic(&path, self.to_toml().as_bytes())
    }

    /// The look keys as overrides of rustyfiles' settings.
    pub fn overrides(&self) -> Overrides {
        fn own(v: &str) -> Option<&str> {
            let v = v.trim();
            (!v.eq_ignore_ascii_case(INHERIT) && !v.is_empty()).then_some(v)
        }
        Overrides {
            theme: own(&self.theme).map(ThemePref::from_setting),
            backdrop: own(&self.backdrop).and_then(Backdrop::parse),
            animations: own(&self.animations).and_then(Animations::parse),
        }
    }

    pub fn get(cx: &App) -> &Settings {
        cx.global::<Settings>()
    }

    /// Changes the settings, saves them (on a background thread) and tells every observer of the global. The theme is
    /// re-resolved by `theme::init`'s observer.
    pub fn update(cx: &mut App, f: impl FnOnce(&mut Settings)) {
        let mut next = cx.global::<Settings>().clone();
        f(&mut next);
        let next = next.sanitized();
        if &next == cx.global::<Settings>() {
            return;
        }
        // Saves run on threads; a newer change makes an older, still waiting save a no-op, so the file always ends
        // with the last value even when changes come fast (a slider being dragged).
        static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let generation = GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let copy = next.clone();
        #[cfg(target_family = "wasm")]
        let _ = (copy, generation, &WRITING);
        #[cfg(not(target_family = "wasm"))]
        std::thread::spawn(move || {
            let _one_at_a_time = WRITING.lock();
            if GENERATION.load(std::sync::atomic::Ordering::SeqCst) != generation {
                return;
            }
            if let Err(e) = copy.save() {
                log::warn!("saving settings.toml: {e}");
            }
        });
        cx.set_global(next);
    }
}

/// A mistake in the file's TOML and its line; the parser's own text takes several lines.
fn mistake(text: &str, e: &toml::de::Error) -> String {
    let what = e.message().lines().next().unwrap_or_default();
    match e.span().and_then(|at| text.get(..at.start)) {
        Some(before) => format!("line {}: {what}", before.matches('\n').count() + 1),
        None => what.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_is_defaults() {
        assert_eq!(Settings::parse("").unwrap(), Settings::default());
    }

    #[test]
    fn a_bad_key_keeps_its_default_only() {
        let s = Settings::parse("font_size = \"big\"\nfont_family = \"Consolas\"\nunknown = 3").unwrap();
        assert_eq!(s.font_size, Settings::default().font_size);
        assert_eq!(s.font_family, "Consolas");
    }

    #[test]
    fn a_mistake_is_told_in_one_line_with_its_place() {
        let mistake = Settings::parse("font_size = 15.0\n\n\nfont_family = \"E:\\work\"\n").unwrap_err();
        assert!(mistake.starts_with("line 4: "), "{mistake}");
        assert_eq!(mistake.lines().count(), 1, "{mistake}");
    }

    #[test]
    fn numbers_are_clamped() {
        let s = Settings::parse("font_size = 500.0\nterminal_opacity = -1.0").unwrap();
        assert_eq!((s.font_size, s.terminal_opacity), (72.0, 0.0));
    }

    #[test]
    fn accent_and_tint_are_checked() {
        let s = Settings::parse("accent = \"#12AB4f\"\ntint = 400").unwrap();
        assert_eq!(s.accent_color(), Some(0x12AB4F));
        assert_eq!(s.own_tint(), Some(100));
        let s = Settings::parse("accent = \"teal\"\ntint = -9").unwrap();
        assert_eq!((s.accent.as_str(), s.own_tint()), ("", None));
    }

    #[test]
    fn font_weights() {
        let w = |v: &str| Settings { font_weight: v.into(), ..Default::default() }.font_weight_value();
        assert_eq!((w("Bold"), w("semibold"), w("normal"), w("650"), w("5000"), w("x")), (700., 600., 400., 650., 900., 400.));
    }

    #[test]
    fn round_trip() {
        let s = Settings { backdrop: "glass".into(), font_size: 15.0, ..Settings::default() };
        assert_eq!(Settings::parse(&s.to_toml()).unwrap(), s);
    }

    #[test]
    fn inherit_means_no_override() {
        assert_eq!(Settings::default().overrides(), Overrides::default());
        let s = Settings { backdrop: "glass".into(), theme: "dark".into(), animations: "off".into(), ..Default::default() };
        let o = s.overrides();
        assert_eq!(o.backdrop, Some(Backdrop::Glass));
        assert_eq!(o.theme, Some(ThemePref::Dark));
        assert_eq!(o.animations, Some(Animations::Off));
    }
}
