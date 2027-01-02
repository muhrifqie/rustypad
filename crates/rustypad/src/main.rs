#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! RustyPad: a text editor built with GPUI, in the look of the rustyfiles family.

mod accounts;
mod ai;
mod ai_popup;
mod mail;
mod mail_popup;
mod ai_tools;
mod api;
mod block;
mod calc;
mod caret;
mod checks;
mod columns;
mod compare;
mod clips;
mod document;
mod extras;
mod files;
mod find;
mod find_panel;
mod float;
mod folder;
mod font_panel;
mod glass;
mod history;
#[cfg(not(target_family = "wasm"))]
mod instance;
#[cfg(windows)]
mod assoc;
mod keys;
mod language;
mod lines;
mod menu;
mod notes;
mod pairs;
mod minimap;
mod motion;
mod guide;
mod notice;
mod palette;
mod prefs;
mod preview;
mod rename;
mod results;
mod scroll;
mod session;
#[cfg(windows)]
mod setup;
mod share;
mod share_popup;
mod sync;
mod account;
mod account_popup;
mod sidebar;
mod smart;
mod sound;
mod state;
mod tab;
mod table;
mod text_tools;
mod update;
#[cfg(test)]
mod tests;
mod workspace;

use std::path::PathBuf;

#[cfg(not(target_family = "wasm"))]
use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use inal_ui::look::{self, ThemePref};

const FONTS: [&[u8]; 17] = [
    include_bytes!("../assets/fonts/InalSans-Regular.ttf"),
    include_bytes!("../assets/fonts/InalSans-Medium.ttf"),
    include_bytes!("../assets/fonts/InalSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/InalSans-Bold.ttf"),
    // free fonts for code, licences in assets/fonts/code/licenses
    include_bytes!("../assets/fonts/code/JetBrainsMono.ttf"),
    include_bytes!("../assets/fonts/code/FiraCode.ttf"),
    include_bytes!("../assets/fonts/code/SourceCodePro.ttf"),
    include_bytes!("../assets/fonts/code/IBMPlexMono.ttf"),
    include_bytes!("../assets/fonts/code/RobotoMono.ttf"),
    include_bytes!("../assets/fonts/code/UbuntuMono.ttf"),
    include_bytes!("../assets/fonts/code/Inconsolata.ttf"),
    include_bytes!("../assets/fonts/code/SpaceMono.ttf"),
    include_bytes!("../assets/fonts/code/GeistMono.ttf"),
    include_bytes!("../assets/fonts/code/FiraMono.ttf"),
    include_bytes!("../assets/fonts/code/RedHatMono.ttf"),
    include_bytes!("../assets/fonts/code/VictorMono.ttf"),
    include_bytes!("../assets/fonts/code/Hack.ttf"),
];

/// The browser has no Windows fonts: `build.rs` puts copies of the developer's own ones into the preview.
#[cfg(target_family = "wasm")]
const CODE_FONTS: [&[u8]; 4] = [
    include_bytes!(concat!(env!("OUT_DIR"), "/CascadiaMono.ttf")),
    include_bytes!(concat!(env!("OUT_DIR"), "/consola.ttf")),
    include_bytes!(concat!(env!("OUT_DIR"), "/cour.ttf")),
    include_bytes!(concat!(env!("OUT_DIR"), "/arial.ttf")),
];

#[cfg(not(target_family = "wasm"))]
use gpui_kit::assets::AllAssets as Icons;

// gpui-kit downloads its icons in a browser; the preview works without a network
#[cfg(target_family = "wasm")]
gpui_kit::assets::icon_assets!(Icons, [
    ALargeSmall, Sparkles, Calculator, Download, ArrowDown, ArrowUp, ArrowUpDown, Asterisk, Ban, BookOpen, Calendar, CaseSensitive, Check,
    Cloud, CloudAlert, CloudCheck, CloudOff, CloudUpload, KeyRound, Laptop, LogOut, Mail, ShieldCheck, Trash, RotateCcw, MonitorSmartphone,
    ChevronDown, ChevronLeft, ChevronRight, ChevronUp, ChevronsUpDown, CircleCheck, CircleX, ClipboardPaste,
    Close, Columns2, Command, Copy, Delete, Ellipsis, ExternalLink, Eye, EyeOff, File, FilePlus, FileText,
    Folder, FolderOpen, FolderSearch, Lock, Map, Expand, ClipboardList, Funnel, Github, GripVertical, Inbox, Info, Inspector, Keyboard, ListOrdered, Loader,
    Maximize, Mic, Minimize, Minus, Moon, Palette, PanelBottom, PanelBottomOpen, PanelLeft, PanelLeftClose, Pin,
    PanelLeftOpen, PanelRight, PanelRightClose, PanelRightOpen, Pilcrow, Plus, Puzzle, Redo2, RefreshCw,
    Replace, Rows2, Save, SaveAll, Scissors, Search, Settings, SortAscending, SortDescending, Square,
    SquareTerminal, SquareX, Star, StarFill, Sun, Table2, TextWrap, TriangleAlert, Undo2, User, WholeWord, WindowClose, X,
    WindowMaximize, WindowMinimize, WindowRestore, ZoomIn, ZoomOut
]);

/// gpui-kit's icon catalogue plus RustyPad's own logo.
struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match path {
            workspace::LOGO => Ok(Some(include_bytes!("../assets/icon.svg").as_slice().into())),
            _ => Icons.load(path),
        }
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Icons.list(path)
    }
}

/// `rustypad [--theme dark] [file ...]`; rustyfiles passes `--theme` and `--lang` to its add-ons.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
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

#[cfg(not(target_family = "wasm"))]
fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    #[cfg(windows)]
    if setup::run() {
        return;
    }
    let (theme_arg, files) = parse_args(std::env::args_os().skip(1));
    let Some(instance) = instance::claim(&inal_ui::paths::data_dir(), &files) else { return };
    let theme_arg = theme_arg.as_deref().map(ThemePref::from_setting);
    // small files read once before the window opens, so its first frame is already in the right colours; a thread keeps
    // them live after that
    let first = look::watch::read_now(theme_arg);

    gpui_kit::application().with_assets(Assets).run(move |cx| {
        set_up(&first, cx);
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

        open_main_window(files, instance.requests, cx);
        cx.activate(true);
    });
}

/// The dev preview (tools/preview): the same program in a browser, on one thread and with sample texts for files.
#[cfg(target_family = "wasm")]
fn main() {
    gpui_kit::platform::web_init();
    let first = look::watch::read_now(Some(ThemePref::Dark));
    gpui_kit::platform::single_threaded_web().with_assets(Assets).run(move |cx| {
        let fonts = CODE_FONTS.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect();
        if let Err(e) = cx.text_system().add_fonts(fonts) {
            log::warn!("code fonts: {e}");
        }
        set_up(&first, cx);
        open_main_window(Vec::new(), futures::channel::mpsc::unbounded().1, cx);
        cx.activate(true);
    });
}

fn set_up(first: &look::watch::Update, cx: &mut App) {
    inal_ui::i18n::init(Some("id"), None);
    if let Err(e) = cx.text_system().add_fonts(FONTS.iter().map(|f| std::borrow::Cow::Borrowed(*f)).collect()) {
        log::warn!("embedded fonts: {e}");
    }
    gpui_kit::init(cx);
    inal_ui::theme::init(first, look::is_dark(cx.window_appearance()), cx);
    keys::bind_keys(cx);
}

fn open_main_window(files: Vec<PathBuf>, requests: UnboundedReceiver<Vec<PathBuf>>, cx: &mut App) {
    let session = session::Session::load(inal_ui::paths::data_dir());
    let screens: Vec<state::Rect> = cx
        .displays()
        .iter()
        .map(|d| {
            let b = d.bounds();
            state::Rect { x: b.origin.x.into(), y: b.origin.y.into(), w: b.size.width.into(), h: b.size.height.into() }
        })
        .collect();
    let place = session.state.window.and_then(|w| state::fit(&w, &screens).map(|r| (r, w.maximized)));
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
        ..base
    };
    scroll::take_over();
    // goes on waiting for codes after a restart
    mail::desk(cx);
    let opening = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| {
            let mut ws = workspace::Workspace::new(files, session, window, cx);
            ws.listen(requests, window, cx);
            ws
        })
    });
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
