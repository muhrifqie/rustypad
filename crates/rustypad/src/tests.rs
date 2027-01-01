//! The window driven through its keys, on real files in a temporary folder.

use std::path::{Path, PathBuf};
use std::sync::Once;

use gpui_kit::component::input::{Redo, Undo};
// (not a glob: gpui's own `test` macro would shadow the built-in one)
use gpui_kit::{self as gpui, Entity, TestAppContext, VisualTestContext};

use crate::document;
use crate::state::State;
use crate::tab::EditorTab;
use crate::workspace::{PopupKind, Workspace};

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rustypad-ui-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn start<'a>(files: Vec<PathBuf>, cx: &'a mut TestAppContext) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    static CONFIG: Once = Once::new();
    // SAFETY: set once, before any test reads it
    CONFIG.call_once(|| unsafe { std::env::set_var("RUSTYPAD_CONFIG_DIR", temp_dir("config")) });
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        inal_ui::theme::init(&inal_ui::look::watch::read_now(None), true, cx);
        crate::keys::bind_keys(cx);
    });
    let (ws, cx) = cx.add_window_view(|window, cx| Workspace::new(files, State::default(), window, cx));
    cx.run_until_parked();
    (ws, cx)
}

fn active(ws: &Entity<Workspace>, cx: &VisualTestContext) -> Entity<EditorTab> {
    ws.read_with(cx, |ws, cx| ws.active_tab(cx).expect("a tab"))
}

fn text(ws: &Entity<Workspace>, cx: &VisualTestContext) -> String {
    active(ws, cx).read_with(cx, |t, cx| t.state.read(cx).value().to_string())
}

fn titles(ws: &Entity<Workspace>, cx: &VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |ws, cx| ws.tabs.iter().map(|t| t.read(cx).title().to_string()).collect())
}

fn dirty(ws: &Entity<Workspace>, cx: &VisualTestContext) -> bool {
    active(ws, cx).read_with(cx, |t, _| t.is_dirty())
}

fn asked(ws: &Entity<Workspace>, cx: &VisualTestContext) -> bool {
    ws.read_with(cx, |ws, _| ws.question.is_some())
}

fn write(path: &Path, bytes: &[u8]) -> PathBuf {
    std::fs::write(path, bytes).unwrap();
    path.to_path_buf()
}

#[gpui::test]
fn open_edit_save_keeps_the_format(cx: &mut TestAppContext) {
    let dir = temp_dir("edit");
    let file = write(&dir.join("a.txt"), b"caf\xE9\r\ndua\r\n");
    let (ws, cx) = start(vec![file.clone()], cx);
    // the file took the empty tab's place
    assert_eq!(titles(&ws, cx), ["a.txt"]);
    assert_eq!(text(&ws, cx), "café\ndua\n");
    cx.simulate_input("X");
    assert!(dirty(&ws, cx));
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert!(!dirty(&ws, cx));
    assert_eq!(std::fs::read(&file).unwrap(), b"Xcaf\xE9\r\ndua\r\n");
}

#[gpui::test]
fn undo_back_to_the_saved_text_is_clean(cx: &mut TestAppContext) {
    let dir = temp_dir("undo");
    let file = write(&dir.join("a.txt"), b"satu");
    let (ws, cx) = start(vec![file], cx);
    cx.simulate_input("ab");
    assert!(dirty(&ws, cx));
    cx.dispatch_action(Undo);
    assert_eq!(text(&ws, cx), "satu");
    assert!(!dirty(&ws, cx));
    cx.dispatch_action(Redo);
    assert_eq!(text(&ws, cx), "absatu");
    assert!(dirty(&ws, cx));
}

#[gpui::test]
fn find_and_replace_all_is_one_undo(cx: &mut TestAppContext) {
    let dir = temp_dir("find");
    let file = write(&dir.join("a.txt"), b"Kopi kopi teh kopi");
    let (ws, cx) = start(vec![file], cx);
    cx.simulate_keystrokes("ctrl-h");
    cx.simulate_input("kopi");
    let tab = active(&ws, cx);
    assert_eq!(tab.read_with(cx, |t, cx| t.state.read(cx).search_session().matcher.len()), 3);
    cx.simulate_keystrokes("tab");
    cx.simulate_input("susu");
    cx.update(|window, cx| tab.update(cx, |t, cx| t.replace_all(window, cx)));
    assert_eq!(text(&ws, cx), "susu susu teh susu");
    assert!(dirty(&ws, cx));
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&ws, cx), "Kopi kopi teh kopi");
    assert!(!dirty(&ws, cx));
}

#[gpui::test]
fn closing_unsaved_text_asks(cx: &mut TestAppContext) {
    let dir = temp_dir("close");
    let file = write(&dir.join("a.txt"), b"isi");
    let (ws, cx) = start(vec![file.clone()], cx);
    cx.simulate_input("Z");
    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    assert!(asked(&ws, cx));
    // typing behind the question goes nowhere
    cx.simulate_input("q");
    cx.simulate_keystrokes("escape");
    assert!(!asked(&ws, cx));
    assert_eq!(text(&ws, cx), "Zisi");
    // the keyboard is back in the editor
    cx.simulate_input("Y");
    assert_eq!(text(&ws, cx), "ZYisi");
    // the window asks too, and stays
    assert!(!cx.simulate_close());
    assert!(asked(&ws, cx));
    cx.simulate_keystrokes("escape");
    // save and close: an empty tab takes its place
    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(std::fs::read(&file).unwrap(), b"ZYisi");
    assert_eq!(titles(&ws, cx), ["Tanpa judul 2"]);
    assert!(cx.simulate_close());
}

#[gpui::test]
fn a_file_is_open_once(cx: &mut TestAppContext) {
    let dir = temp_dir("once");
    let a = write(&dir.join("a.txt"), b"a");
    let b = write(&dir.join("b.txt"), b"b");
    let (ws, cx) = start(vec![a.clone(), b], cx);
    assert_eq!(titles(&ws, cx), ["a.txt", "b.txt"]);
    assert_eq!(text(&ws, cx), "b");
    ws.update_in(cx, |ws, window, cx| ws.open_paths(vec![a], None, window, cx));
    cx.run_until_parked();
    assert_eq!(titles(&ws, cx), ["a.txt", "b.txt"]);
    assert_eq!(text(&ws, cx), "a");
}

#[gpui::test]
fn a_file_changed_on_disk_is_not_overwritten_unasked(cx: &mut TestAppContext) {
    let dir = temp_dir("disk");
    let file = write(&dir.join("a.txt"), b"asli");
    let (ws, cx) = start(vec![file.clone()], cx);
    cx.simulate_input("1");
    std::fs::write(&file, b"dari program lain").unwrap();
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert!(asked(&ws, cx));
    assert_eq!(std::fs::read(&file).unwrap(), b"dari program lain");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(std::fs::read(&file).unwrap(), b"1asli");
    assert!(!dirty(&ws, cx));
}

#[gpui::test]
fn a_new_text_gets_a_file(cx: &mut TestAppContext) {
    let dir = temp_dir("new");
    let (ws, cx) = start(vec![], cx);
    cx.simulate_input("halo");
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    let file = dir.join("halo.txt");
    cx.simulate_new_path_selection(|_| Some(file.clone()));
    cx.run_until_parked();
    assert_eq!(std::fs::read(&file).unwrap(), b"halo");
    assert_eq!(titles(&ws, cx), ["halo.txt"]);
}

#[gpui::test]
fn a_binary_file_is_refused(cx: &mut TestAppContext) {
    let dir = temp_dir("binary");
    let file = write(&dir.join("a.exe"), b"MZ\0\x01");
    let (ws, cx) = start(vec![file], cx);
    assert_eq!(titles(&ws, cx), ["Tanpa judul 1"]);
    assert!(ws.read_with(cx, |ws, _| ws.toasts.iter().any(|t| t.error)));
    assert!(document::decode(b"MZ\0\x01").is_err());
}

#[gpui::test]
fn a_new_line_ending_is_a_change_to_save(cx: &mut TestAppContext) {
    let dir = temp_dir("eol");
    let file = write(&dir.join("a.txt"), b"satu\r\ndua\r\n");
    let (ws, cx) = start(vec![file.clone()], cx);
    let tab = active(&ws, cx);
    let was = tab.read_with(cx, |t, _| t.format());
    tab.update(cx, |t, cx| t.set_format(document::Format { eol: document::Eol::Lf, ..was }, cx));
    assert!(dirty(&ws, cx));
    tab.update(cx, |t, cx| t.set_format(was, cx));
    assert!(!dirty(&ws, cx));
    tab.update(cx, |t, cx| t.set_format(document::Format { eol: document::Eol::Lf, ..was }, cx));
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert!(!dirty(&ws, cx));
    assert_eq!(std::fs::read(&file).unwrap(), b"satu\ndua\n");
}

#[gpui::test]
fn save_all_writes_every_changed_file(cx: &mut TestAppContext) {
    let dir = temp_dir("all");
    let files: Vec<PathBuf> = ["a.txt", "b.txt"].iter().map(|n| write(&dir.join(n), b"x")).collect();
    let (ws, cx) = start(files.clone(), cx);
    cx.simulate_input("1");
    cx.simulate_keystrokes("ctrl-tab");
    cx.run_until_parked();
    cx.simulate_input("1");
    cx.simulate_keystrokes("ctrl-alt-s");
    cx.run_until_parked();
    for f in files {
        assert_eq!(std::fs::read(f).unwrap(), b"1x");
    }
    assert!(!dirty(&ws, cx));
}

#[gpui::test]
fn a_menu_runs_its_entry_on_the_text_and_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let (ws, cx) = start(vec![], cx);
    cx.simulate_input("halo");
    let open = |kind, cx: &mut VisualTestContext| {
        ws.update_in(cx, |ws, window, cx| ws.open_popup(kind, window, cx));
        cx.run_until_parked();
    };
    open(PopupKind::Edit, cx);
    // the first entry is undo
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert_eq!(text(&ws, cx), "");
    open(PopupKind::File, cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(ws.read_with(cx, |ws, _| ws.popup.is_none()));
    cx.simulate_input("lagi");
    assert_eq!(text(&ws, cx), "lagi");
}
