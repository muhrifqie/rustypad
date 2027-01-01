#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! RustyPad: a text editor built with GPUI, in the look of the rustyfiles family.

mod document;
mod glass;
mod keys;
mod motion;
mod state;
mod tab;
#[cfg(test)]
mod tests;
mod workspace;

use std::path::PathBuf;

use futures::StreamExt as _;
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use inal_ui::look::{self, ThemePref};

const FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/InalSans-Regular.ttf"),
    include_bytes!("../assets/fonts/InalSans-Medium.ttf"),
    include_bytes!("../assets/fonts/InalSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/InalSans-Bold.ttf"),
];

/// gpui-kit's icon catalogue plus RustyPad's own logo.
struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match path {
            workspace::LOGO => Ok(Some(include_bytes!("../assets/icon.svg").as_slice().into())),
            _ => gpui_kit::assets::AllAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        gpui_kit::assets::AllAssets.list(path)
    }
}

/// `rustypad [--theme dark] [file ...]`; rustyfiles passes `--theme` and `--lang` to its add-ons.
fn parse_args(args: impl Iterator<Item = std::ffi::OsString>) -> (Option<String>, Vec<PathBuf>) {
    let (mut theme, mut files) = (None, Vec::new());
    let mut args = args;
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--theme") => theme = args.next().and_then(|t| t.into_string().ok()),
            Some("--lang") => drop(args.next()),
            _ => files.push(std::path::absolute(&a).unwrap_or_else(|_| a.into())),
        }
    }
    (theme, files)
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let (theme_arg, files) = parse_args(std::env::args_os().skip(1));
    let theme_arg = theme_arg.as_deref().map(ThemePref::from_setting);
    // small files read once before the window opens, so its first frame is already in the right colours; a thread keeps
    // them live after that
    let first = look::watch::read_now(theme_arg);
    inal_ui::i18n::init(Some("id"), None);

    gpui_kit::application().with_assets(Assets).run(move |cx| {
        if let Err(e) = cx.text_system().add_fonts(FONTS.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect()) {
            log::warn!("embedded fonts: {e}");
        }
        gpui_kit::init(cx);
        inal_ui::theme::init(&first, look::is_dark(cx.window_appearance()), cx);
        keys::bind_keys(cx);

        let mut updates = look::watch::watch(theme_arg, first.clone());
        cx.spawn(async move |cx| {
            while let Some(update) = updates.next().await {
                cx.update(|cx| inal_ui::theme::apply_update(update, cx));
            }
        })
        .detach();

        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        // the dev preview (tools/preview) shows this window elsewhere: it must not take the keyboard from what is in use
        let front = !cfg!(debug_assertions) || std::env::var_os("RUSTYPAD_BACKGROUND").is_none();
        open_main_window(files, front, cx);
        if front {
            cx.activate(true);
        }
    });
}

fn open_main_window(files: Vec<PathBuf>, front: bool, cx: &mut App) {
    let saved = state::State::load();
    let screens: Vec<state::Rect> = cx
        .displays()
        .iter()
        .map(|d| {
            let b = d.bounds();
            state::Rect { x: b.origin.x.into(), y: b.origin.y.into(), w: b.size.width.into(), h: b.size.height.into() }
        })
        .collect();
    let place = saved.window.and_then(|w| state::fit(&w, &screens).map(|r| (r, w.maximized)));
    let window_bounds = match place {
        Some((r, maximized)) => {
            let b = Bounds::new(point(px(r.x), px(r.y)), size(px(r.w), px(r.h)));
            if maximized { WindowBounds::Maximized(b) } else { WindowBounds::Windowed(b) }
        }
        None => WindowBounds::Windowed(Bounds::centered(None, size(px(state::DEFAULT_WIDTH), px(state::DEFAULT_HEIGHT)), cx)),
    };
    // gpui-kit's title bar draws the caption itself (in the palette's colours) and moves the window
    let base = TitleBar::window_options();
    let options = WindowOptions {
        window_bounds: Some(window_bounds),
        window_min_size: Some(size(px(state::MIN_WIDTH), px(state::MIN_HEIGHT))),
        titlebar: base.titlebar.map(|t| TitlebarOptions { title: Some("RustyPad".into()), ..t }),
        window_background: inal_ui::Theme::get(cx).look.material,
        focus: front,
        ..base
    };
    let opening = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| workspace::Workspace::new(files, saved, window, cx)));
    cx.spawn(async move |_| {
        if let Err(e) = opening.await {
            log::error!("could not open a window: {e}");
        }
    })
    .detach();
}

#[cfg(test)]
mod arg_tests {
    #[test]
    fn flags_are_not_files() {
        let args = ["--theme", "dark", r"C:\a b.txt", "--lang", "id"].map(std::ffi::OsString::from);
        let (theme, files) = super::parse_args(args.into_iter());
        assert_eq!(theme.as_deref(), Some("dark"));
        assert_eq!(files, [std::path::PathBuf::from(r"C:\a b.txt")]);
    }
}
