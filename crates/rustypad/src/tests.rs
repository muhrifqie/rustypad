//! The window driven through its keys, on real files in a temporary folder.

use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::component::input::{Redo, Undo};
// (not a glob: gpui's own `test` macro would shadow the built-in one)
use gpui_kit::{self as gpui, Entity, TestAppContext, VisualTestContext};

use crate::document;
use crate::find_panel::Page;
use crate::session::Session;
use crate::tab::EditorTab;
use crate::workspace::{PopupKind, Workspace};

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rustypad-ui-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn start<'a>(files: Vec<PathBuf>, cx: &'a mut TestAppContext) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    start_in(temp_dir(&format!("data-{}", RUNS.fetch_add(1, Ordering::Relaxed))), files, cx)
}

pub fn own_config() {
    static CONFIG: Once = Once::new();
    // SAFETY: set once, before any test reads it
    CONFIG.call_once(|| unsafe { std::env::set_var("RUSTYPAD_CONFIG_DIR", temp_dir("config")) });
}

/// `data`: where the last run left its tabs.
fn start_in<'a>(data: PathBuf, files: Vec<PathBuf>, cx: &'a mut TestAppContext) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    own_config();
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        inal_ui::theme::init(&inal_ui::look::watch::read_now(None), true, cx);
        crate::keys::bind_keys(cx);
    });
    let (ws, cx) = cx.add_window_view(|window, cx| Workspace::new(files, Session::load(data), window, cx));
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
fn programs_use_the_tabs(cx: &mut TestAppContext) {
    use serde_json::{Value, json};
    let (ws, cx) = start(vec![], cx);
    let call = |method: &str, path: &str, body: Value, cx: &mut VisualTestContext| {
        let call = crate::api::Call { method: method.into(), path: path.split('/').map(Into::into).collect(), body };
        let reply = cx.update(|window, cx| ws.update(cx, |ws, cx| ws.answer(&call, window, cx)));
        cx.run_until_parked();
        (reply.status, reply.body)
    };
    let first = active(&ws, cx);
    first.update_in(cx, |t, window, cx| t.insert("catatan", window, cx));
    let (status, made) = call("POST", "tab", json!({ "nama": "Stok", "teks": "b@contoh.com|1\r\na@contoh.com|2" }), cx);
    assert_eq!((status, made["nama"].as_str(), made["aktif"].as_bool()), (200, Some("Stok"), Some(false)));
    assert!(active(&ws, cx) == first);
    let (_, taken) = call("POST", "akun/Stok/ambil", Value::Null, cx);
    assert_eq!((taken["akun"][0]["teks"].as_str(), taken["sisa"].as_u64()), (Some("b@contoh.com|1"), Some(1)));
    assert_eq!(call("POST", "tab/Stok/alat", json!({ "alat": "urutkan" }), cx).0, 200);
    assert_eq!(call("POST", "tab/Stok/tambah", json!({ "teks": "c@contoh.com|3" }), cx).0, 200);
    let stock = made["id"].to_string();
    assert_eq!(call("GET", &format!("tab/{stock}"), Value::Null, cx).1["teks"], "a@contoh.com|2\nb@contoh.com|1 //digunakan\nc@contoh.com|3");
    // the caret of whoever types stays at its place
    first.update(cx, |t, cx| t.place_caret(3, cx));
    call("PUT", "tab/aktif", json!({ "teks": "baru: catatan" }), cx);
    assert_eq!(first.read_with(cx, |t, cx| t.state.read(cx).cursor()), 9);
    first.update(cx, |t, cx| t.set_locked(true, cx));
    assert_eq!(call("PUT", "tab/aktif", json!({ "teks": "x" }), cx).0, 423);
    assert_eq!(call("GET", "tab/Tidak ada", Value::Null, cx).0, 404);
    assert_eq!(call("POST", "akun/Stok/ambil", json!({ "jumlah": 0 }), cx).0, 400);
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
    assert_eq!(tab.read_with(cx, |t, cx| t.matches(cx).map(|(n, _)| n)), Some(3));
    cx.simulate_keystrokes("tab");
    cx.simulate_input("susu");
    let find = ws.read_with(cx, |ws, _| ws.find.clone());
    find.update_in(cx, |f, window, cx| f.replace_all(window, cx));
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
    ws.update_in(cx, |ws, window, cx| ws.open_paths(vec![a], window, cx));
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

#[gpui::test]
fn unsaved_text_survives_a_restart(cx: &mut TestAppContext) {
    let dir = temp_dir("keep");
    let data = dir.join("data");
    let file = write(&dir.join("a.txt"), b"asli\r\n");
    {
        let (ws, cx) = start_in(data.clone(), vec![file.clone()], cx);
        cx.simulate_input("1");
        cx.simulate_keystrokes("ctrl-n");
        cx.simulate_input("belum disimpan");
        cx.run_until_parked();
        // the window closes without a question
        assert!(cx.simulate_close());
        assert!(!asked(&ws, cx));
    }
    assert_eq!(std::fs::read(&file).unwrap(), b"asli\r\n");
    let (ws, cx) = start_in(data.clone(), vec![], cx);
    assert_eq!(titles(&ws, cx).len(), 2);
    assert_eq!(text(&ws, cx), "belum disimpan");
    assert!(dirty(&ws, cx));
    cx.simulate_keystrokes("ctrl-tab");
    cx.run_until_parked();
    assert_eq!(text(&ws, cx), "1asli\n");
    assert!(dirty(&ws, cx));
    // it is still that file, with its own line ends
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert_eq!(std::fs::read(&file).unwrap(), b"1asli\r\n");
}

#[gpui::test]
fn unsaved_text_is_kept_without_closing(cx: &mut TestAppContext) {
    let data = temp_dir("crash");
    {
        let (_ws, cx) = start_in(data.clone(), vec![], cx);
        cx.simulate_input("listrik mati");
        cx.executor().advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    let (ws, cx) = start_in(data, vec![], cx);
    assert_eq!(text(&ws, cx), "listrik mati");
}

#[gpui::test]
fn discarded_text_does_not_come_back(cx: &mut TestAppContext) {
    let data = temp_dir("discard");
    {
        let (ws, cx) = start_in(data.clone(), vec![], cx);
        cx.simulate_input("buang");
        cx.executor().advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-w");
        cx.run_until_parked();
        ws.update_in(cx, |ws, window, cx| ws.answer_discard(window, cx));
        cx.run_until_parked();
        assert!(cx.simulate_close());
    }
    let (ws, cx) = start_in(data, vec![], cx);
    assert_eq!(text(&ws, cx), "");
}

#[gpui::test]
fn the_find_window_opens_searches_and_closes(cx: &mut TestAppContext) {
    let (ws, cx) = start(vec![], cx);
    cx.simulate_input("satu dua satu");
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("satu");
    cx.run_until_parked();
    assert!(ws.read_with(cx, |ws, _| ws.find_open));
    let tab = active(&ws, cx);
    assert_eq!(tab.read_with(cx, |t, cx| t.matches(cx).map(|(n, _)| n)), Some(2));
    // what is typed goes to the find window, not to the text
    assert_eq!(text(&ws, cx), "satu dua satu");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!ws.read_with(cx, |ws, _| ws.find_open));
    cx.simulate_keystrokes("end");
    cx.simulate_input("!");
    assert_eq!(text(&ws, cx), "satu dua satu!");
}

#[gpui::test]
fn replacing_in_a_folder_asks_first(cx: &mut TestAppContext) {
    let dir = temp_dir("folder");
    let a = write(&dir.join("a.txt"), b"kopi kopi\r\n");
    let b = write(&dir.join("b.txt"), b"teh kopi");
    let (ws, cx) = start(vec![b.clone()], cx);
    ws.update_in(cx, |ws, window, cx| ws.open_find(Page::Folder, window, cx));
    let find = ws.read_with(cx, |ws, _| ws.find.clone());
    find.update_in(cx, |f, window, cx| f.set_folder(dir.clone(), window, cx));
    cx.simulate_input("kopi");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("susu");
    cx.run_until_parked();
    find.update(cx, |f, cx| f.replace_in_folder(cx));
    cx.run_until_parked();
    assert!(asked(&ws, cx));
    assert_eq!(std::fs::read(&a).unwrap(), b"kopi kopi\r\n");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(std::fs::read(&a).unwrap(), b"susu susu\r\n");
    // the open file changes in its tab and waits to be saved
    assert_eq!(std::fs::read(&b).unwrap(), b"teh kopi");
    assert_eq!(text(&ws, cx), "teh susu");
    assert!(dirty(&ws, cx));
}

#[gpui::test]
fn a_shutdown_of_windows_loses_nothing(cx: &mut TestAppContext) {
    let data = temp_dir("shutdown");
    {
        let (_ws, cx) = start_in(data.clone(), vec![], cx);
        // no time passes: nothing was written in the background yet
        cx.simulate_input("baru diketik");
        // not through the window: it is gone afterwards
        TestAppContext::update(cx, |cx| cx.shutdown());
    }
    let kept: Vec<String> = std::fs::read_dir(data.join("unsaved")).unwrap().map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap()).collect();
    assert_eq!(kept, ["baru diketik"]);
}

#[gpui::test]
fn a_backup_that_failed_is_written_at_close(cx: &mut TestAppContext) {
    let data = temp_dir("failed");
    {
        let (_ws, cx) = start_in(data.clone(), vec![], cx);
        // a file where the folder should be: every write fails
        std::fs::write(data.join("unsaved"), b"").unwrap();
        cx.simulate_input("penting");
        cx.executor().advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
        assert!(_ws.read_with(cx, |ws, _| ws.toasts.iter().any(|t| t.error)));
        // it can't be kept: the window asks and stays
        assert!(!cx.simulate_close());
        cx.simulate_keystrokes("escape");
        std::fs::remove_file(data.join("unsaved")).unwrap();
        assert!(cx.simulate_close());
    }
    let (ws, cx) = start_in(data, vec![], cx);
    assert_eq!(text(&ws, cx), "penting");
}

#[gpui::test]
fn a_picked_language_survives_a_restart(cx: &mut TestAppContext) {
    let data = temp_dir("language");
    {
        let (ws, cx) = start_in(data.clone(), vec![], cx);
        cx.simulate_input("a = 1");
        ws.update(cx, |ws, cx| ws.active_tab(cx).unwrap().update(cx, |t, cx| t.set_language("python", cx)));
        cx.simulate_keystrokes("ctrl-/");
        assert_eq!(text(&ws, cx), "# a = 1");
        assert!(cx.simulate_close());
    }
    let (ws, cx) = start_in(data, vec![], cx);
    assert_eq!(text(&ws, cx), "# a = 1");
    assert_eq!(ws.read_with(cx, |ws, cx| ws.active_tab(cx).unwrap().read(cx).language()), "python");
}

#[gpui::test]
fn a_file_deleted_elsewhere_is_kept_at_close(cx: &mut TestAppContext) {
    let (dir, data) = (temp_dir("deleted"), temp_dir("deleted-data"));
    let file = write(&dir.join("a.txt"), b"satu-satunya");
    {
        let (_ws, cx) = start_in(data.clone(), vec![file.clone()], cx);
        std::fs::remove_file(&file).unwrap();
        assert!(cx.simulate_close());
    }
    let (ws, cx) = start_in(data, vec![], cx);
    assert_eq!(text(&ws, cx), "satu-satunya");
    assert!(dirty(&ws, cx));
}

#[gpui::test]
fn text_commands_by_their_keys(cx: &mut TestAppContext) {
    let dir = temp_dir("tools");
    let file = write(&dir.join("a.py"), b"satu\ndua\ntiga");
    let (ws, cx) = start(vec![file], cx);
    cx.simulate_keystrokes("ctrl-d");
    assert_eq!(text(&ws, cx), "satu\nsatu\ndua\ntiga");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&ws, cx), "satu\ndua\ntiga");
    cx.simulate_keystrokes("ctrl-home alt-down");
    assert_eq!(text(&ws, cx), "dua\nsatu\ntiga");
    cx.simulate_keystrokes("ctrl-/");
    assert_eq!(text(&ws, cx), "dua\n# satu\ntiga");
    // with nothing selected the whole line is cut
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(text(&ws, cx), "dua\ntiga");
    cx.simulate_keystrokes("ctrl-home ctrl-v");
    assert_eq!(text(&ws, cx), "# satu\ndua\ntiga");
    ws.update_in(cx, |ws, window, cx| ws.run_tool(crate::text_tools::Tool::SortDesc, window, cx));
    assert_eq!(text(&ws, cx), "tiga\ndua\n# satu");
}

#[gpui::test]
fn the_same_word_everywhere_gets_a_caret(cx: &mut TestAppContext) {
    let dir = temp_dir("carets");
    let file = write(&dir.join("a.txt"), b"kopi teh kopi susu kopi");
    let (ws, cx) = start(vec![file], cx);
    cx.simulate_keystrokes("alt-j alt-j");
    cx.simulate_input("air");
    assert_eq!(text(&ws, cx), "air teh air susu kopi");
    // typing over a selection is two steps: the replacement, then the rest of the word
    cx.simulate_keystrokes("ctrl-z ctrl-z");
    assert_eq!(text(&ws, cx), "kopi teh kopi susu kopi");
    cx.simulate_keystrokes("ctrl-home ctrl-shift-l");
    cx.simulate_input("jus");
    assert_eq!(text(&ws, cx), "jus teh jus susu jus");
}

#[gpui::test]
fn the_palette_runs_commands_and_goes_to_lines(cx: &mut TestAppContext) {
    let dir = temp_dir("palette");
    let file = write(&dir.join("a.txt"), b"b\na\nc");
    let (ws, cx) = start(vec![file], cx);
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.simulate_input("urutkan baris a");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(text(&ws, cx), "a\nb\nc");
    cx.simulate_keystrokes("ctrl-g");
    cx.simulate_input("3");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.simulate_input("x");
    assert_eq!(text(&ws, cx), "a\nb\nxc");
    cx.simulate_keystrokes("ctrl-shift-p escape");
    cx.run_until_parked();
    assert!(ws.read_with(cx, |ws, _| ws.palette.is_none()));
}

#[gpui::test]
fn a_block_stays_straight_past_short_lines(cx: &mut TestAppContext) {
    let dir = temp_dir("block");
    let file = write(&dir.join("a.txt"), b"awdadaw\nda\n\nawd  ok");
    let (ws, cx) = start(vec![file], cx);
    // from column 4 down over two short lines
    cx.simulate_keystrokes("right right right right alt-shift-down alt-shift-down alt-shift-down");
    cx.simulate_input("xy");
    assert_eq!(text(&ws, cx), "awdaxydaw\nda  xy\n    xy\nawd xy ok");
    // the carets stay a block: one column wider to the left, and out with it
    cx.simulate_keystrokes("alt-shift-left alt-shift-left delete");
    assert_eq!(text(&ws, cx), "awdadaw\nda  \n    \nawd  ok");
    cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z");
    assert_eq!(text(&ws, cx), "awdadaw\nda\n\nawd  ok");
}

#[gpui::test]
fn a_short_line_keeps_its_letters_when_a_block_goes(cx: &mut TestAppContext) {
    let dir = temp_dir("block-back");
    let file = write(&dir.join("a.txt"), b"abcdef\nab\nabcdef");
    let (ws, cx) = start(vec![file], cx);
    cx.simulate_keystrokes("right right right right alt-shift-down alt-shift-down backspace");
    assert_eq!(text(&ws, cx), "abcef\nab\nabcef");
    // a copied block goes back in line by line
    cx.simulate_keystrokes("ctrl-home alt-shift-down alt-shift-down alt-shift-right alt-shift-right ctrl-x");
    assert_eq!(text(&ws, cx), "cef\n\ncef");
    cx.simulate_keystrokes("end alt-shift-home");
    cx.simulate_keystrokes("ctrl-home right right right right ctrl-home alt-shift-down alt-shift-down alt-shift-right alt-shift-right alt-shift-right alt-shift-left alt-shift-left alt-shift-left ctrl-v");
    assert_eq!(text(&ws, cx), "abcef\nab\nabcef");
}

#[gpui::test]
fn alt_and_the_mouse_select_a_block_where_the_pointer_is(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, point, px};
    let dir = temp_dir("block-mouse");
    let file = write(&dir.join("a.txt"), b"awdadaw\nda\n\nawd  ok");
    let (ws, cx) = start(vec![file], cx);
    let place = |at: usize, cx: &VisualTestContext| {
        let b = active(&ws, cx).read_with(cx, |t, cx| t.state.read(cx).range_to_bounds(&(at..at)).expect("on screen"));
        point(b.left() + px(1.), b.center().y)
    };
    let (from, to) = (place(4, cx), place(6, cx));
    for (shift, letter) in [(true, "|"), (false, "-")] {
        let keys = Modifiers { alt: true, shift, ..Default::default() };
        cx.simulate_mouse_down(from, MouseButton::Left, keys);
        // down into the empty part below the text
        cx.simulate_mouse_move(point(to.x, to.y + px(300.)), MouseButton::Left, keys);
        cx.simulate_mouse_up(point(to.x, to.y + px(300.)), MouseButton::Left, keys);
        cx.simulate_input(letter);
        assert_eq!(text(&ws, cx), format!("awda{letter}w\nda  {letter}\n    {letter}\nawd {letter}k"), "shift: {shift}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&ws, cx), "awdadaw\nda\n\nawd  ok");
    }
    // Alt and a click adds a caret
    cx.simulate_keystrokes("ctrl-home");
    let keys = Modifiers { alt: true, ..Default::default() };
    cx.simulate_mouse_down(place(9, cx), MouseButton::Left, keys);
    cx.simulate_mouse_up(place(9, cx), MouseButton::Left, keys);
    cx.simulate_input("+");
    assert_eq!(text(&ws, cx), "+awdadaw\nd+a\n\nawd  ok");
}

#[gpui::test]
fn lines_are_marked_and_counted(cx: &mut TestAppContext) {
    let dir = temp_dir("marks");
    let file = write(&dir.join("a.txt"), b"// akun\na@b.c|satu\na@b.c|dua //punya Budi\n\na@b.c|tiga");
    let (ws, cx) = start(vec![file], cx);
    let counts = |cx: &VisualTestContext| active(&ws, cx).read_with(cx, |t, _| (t.counts().marked, t.counts().open));
    assert_eq!(counts(cx), ([0, 0, 0], 3));
    cx.simulate_keystrokes("down right ctrl-1");
    assert_eq!(text(&ws, cx), "// akun\na@b.c|satu //digunakan\na@b.c|dua //punya Budi\n\na@b.c|tiga");
    assert_eq!(counts(cx), ([1, 0, 0], 2));
    // the caret stayed; another status takes the first one's place, and all lines but headings and blanks get it
    cx.simulate_keystrokes("ctrl-a ctrl-2");
    assert_eq!(text(&ws, cx), "// akun\na@b.c|satu //mati\na@b.c|dua //punya Budi, mati\n\na@b.c|tiga //mati");
    assert_eq!(counts(cx), ([0, 3, 0], 0));
    // once more takes it out
    cx.simulate_keystrokes("ctrl-2");
    assert_eq!(text(&ws, cx), "// akun\na@b.c|satu\na@b.c|dua //punya Budi\n\na@b.c|tiga");
    cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z");
    assert_eq!(text(&ws, cx), "// akun\na@b.c|satu\na@b.c|dua //punya Budi\n\na@b.c|tiga");
}

#[gpui::test]
fn lines_are_picked_copied_and_removed(cx: &mut TestAppContext) {
    use crate::notes::Kind;
    let dir = temp_dir("lines");
    let file = write(&dir.join("a.txt"), b"a@x.id|1 //digunakan\nb@x.id|2\nc@y.id|3\n\nd@x.id|4");
    let (ws, cx) = start(vec![file], cx);
    cx.simulate_keystrokes("ctrl-alt-f");
    let find = ws.read_with(cx, |ws, _| ws.find.clone());
    assert!(find.read_with(cx, |f, _| f.page == Page::Lines));
    cx.simulate_input("x.id");
    find.update(cx, |f, cx| f.set_lines(false, Some(Kind::Open), cx));
    find.update(cx, |f, cx| f.copy_lines(cx));
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("b@x.id|2\nd@x.id|4"));
    find.update_in(cx, |f, window, cx| f.remove_lines(window, cx));
    assert_eq!(text(&ws, cx), "a@x.id|1 //digunakan\nc@y.id|3\n");
    find.update(cx, |f, cx| f.set_lines(true, None, cx));
    find.update(cx, |f, cx| f.open_lines(cx));
    cx.run_until_parked();
    assert_eq!(titles(&ws, cx).len(), 2);
    assert_eq!(text(&ws, cx), "c@y.id|3");
}

#[gpui::test]
fn bookmarks_follow_their_lines(cx: &mut TestAppContext) {
    let (data, dir) = (temp_dir("bookmarks-data"), temp_dir("bookmarks"));
    let file = write(&dir.join("a.txt"), b"satu\ndua\ntiga\nempat");
    let (ws, cx) = start_in(data, vec![file], cx);
    cx.simulate_keystrokes("down ctrl-f2 down down ctrl-f2 ctrl-home enter f2");
    cx.simulate_input("x");
    assert_eq!(text(&ws, cx), "\nsatu\nxdua\ntiga\nempat");
    cx.simulate_keystrokes("f2");
    cx.simulate_input("y");
    cx.simulate_keystrokes("f2 shift-f2");
    cx.simulate_input("z");
    assert_eq!(text(&ws, cx), "\nsatu\nxdua\ntiga\nzyempat");
}

#[gpui::test]
fn a_table_copies_columns_and_marks_lines(cx: &mut TestAppContext) {
    let dir = temp_dir("table");
    let file = write(&dir.join("a.txt"), b"// akun\na@x.id|satu\nb@x.id|dua");
    let (ws, cx) = start(vec![file], cx);
    cx.simulate_keystrokes("ctrl-shift-t");
    cx.run_until_parked();
    let tab = active(&ws, cx);
    let column = |i: usize, cx: &VisualTestContext| tab.read_with(cx, |t, cx| t.table_column(i, cx));
    assert_eq!(column(0, cx).as_deref(), Some("a@x.id\nb@x.id"));
    assert_eq!(column(1, cx).as_deref(), Some("satu\ndua"));
    // keys do not reach the text behind it
    cx.simulate_input("zzz");
    cx.simulate_keystrokes("down ctrl-1");
    cx.run_until_parked();
    assert_eq!(text(&ws, cx), "// akun\na@x.id|satu\nb@x.id|dua //digunakan");
    cx.simulate_keystrokes("escape");
    assert_eq!(column(0, cx), None);
    cx.simulate_input("> ");
    assert_eq!(text(&ws, cx), "// akun\na@x.id|satu\n> b@x.id|dua //digunakan");
}

#[gpui::test]
fn the_carets_of_a_block_stay_on_their_lines(cx: &mut TestAppContext) {
    let dir = temp_dir("block-step");
    let file = write(&dir.join("a.txt"), b"satu dua\nx\n\ntiga empat");
    let (ws, cx) = start(vec![file], cx);
    let select = "ctrl-home right right alt-shift-down alt-shift-down alt-shift-down alt-shift-right alt-shift-right";
    for (keys, then) in [
        ("right", "satu| dua\nx   |\n    |\ntiga| empat"),
        ("left", "sa|tu dua\nx |\n  |\nti|ga empat"),
        ("left left", "s|atu dua\nx|\n |\nt|iga empat"),
        ("right right", "satu |dua\nx    |\n     |\ntiga |empat"),
        ("home", "|satu dua\n|x\n|\n|tiga empat"),
        ("end", "satu dua|\nx|\n|\ntiga empat|"),
        ("ctrl-right ctrl-right ctrl-right", "satu dua|\nx|\n|\ntiga empat|"),
        ("end ctrl-left", "satu |dua\n|x\n|\ntiga |empat"),
        ("end left right right", "satu dua|\nx|\n|\ntiga empat|"),
    ] {
        cx.simulate_keystrokes(select);
        cx.simulate_keystrokes(keys);
        cx.simulate_input("|");
        assert_eq!(text(&ws, cx), then, "{keys}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(text(&ws, cx), "satu dua\nx\n\ntiga empat", "{keys}");
    }
}

#[gpui::test]
fn a_split_window_comes_back_and_joins(cx: &mut TestAppContext) {
    let dir = temp_dir("split");
    let data = dir.join("data");
    let files = ["a", "b", "c"].map(|n| write(&dir.join(format!("{n}.txt")), n.as_bytes()));
    let panes = |ws: &Entity<Workspace>, cx: &VisualTestContext| {
        ws.read_with(cx, |ws, cx| {
            let root = ws.panes.read(cx).serialize(cx).root;
            let name = |id: &str| ws.tabs.iter().find(|t| t.entity_id().as_u64().to_string() == id).map(|t| t.read(cx).title().to_string());
            let inal_panes::SerializedNode::Split { children, .. } = root.renamed(&name) else { return vec![root.renamed(&name).items().into_iter().cloned().collect::<Vec<_>>().join(" ")] };
            children.iter().map(|c| c.items().into_iter().cloned().collect::<Vec<_>>().join(" ")).collect()
        })
    };
    {
        let (ws, cx) = start_in(data.clone(), files.to_vec(), cx);
        // the tab in front moves over, with its text
        ws.update_in(cx, |ws, window, cx| {
            let (pane, item) = (ws.panes.read(cx).active_pane(), ws.panes.read(cx).active_item_id().unwrap());
            ws.split_tab(pane, item, inal_panes::SplitDirection::Right, window, cx);
        });
        cx.run_until_parked();
        assert_eq!(panes(&ws, cx), ["a.txt b.txt", "c.txt"]);
        cx.simulate_input("x");
        assert_eq!(text(&ws, cx), "xc");
        cx.simulate_keystrokes("f8");
        assert_eq!(text(&ws, cx), "b");
        cx.run_until_parked();
        assert!(cx.simulate_close());
    }
    let (ws, cx) = start_in(data, vec![], cx);
    assert_eq!(panes(&ws, cx), ["a.txt b.txt", "c.txt"]);
    assert_eq!(text(&ws, cx), "b");
    cx.simulate_keystrokes("f8");
    assert_eq!(text(&ws, cx), "xc");
    cx.simulate_keystrokes("ctrl-\\");
    assert_eq!(panes(&ws, cx), ["a.txt b.txt c.txt"]);
    assert_eq!(text(&ws, cx), "xc");
    assert!(dirty(&ws, cx));
}

#[gpui::test]
fn closing_every_other_side_joins_the_window(cx: &mut TestAppContext) {
    let dir = temp_dir("split-one");
    let file = write(&dir.join("a.txt"), b"a");
    let (ws, cx) = start(vec![file], cx);
    cx.simulate_keystrokes("ctrl-shift-\\ ctrl-shift-\\");
    assert_eq!(titles(&ws, cx).len(), 3);
    assert_eq!(text(&ws, cx), "");
    cx.simulate_keystrokes("ctrl-w ctrl-w");
    cx.run_until_parked();
    assert!(!ws.read_with(cx, |ws, cx| ws.is_split(cx)));
    assert_eq!(text(&ws, cx), "a");
}

fn both(ws: &Entity<Workspace>, cx: &VisualTestContext) -> Vec<(String, bool)> {
    ws.read_with(cx, |ws, cx| ws.tabs.iter().map(|t| (t.read(cx).state.read(cx).text().to_string(), t.read(cx).is_dirty())).collect())
}

#[gpui::test]
fn one_file_on_two_sides_is_one_text(cx: &mut TestAppContext) {
    let dir = temp_dir("twin");
    let file = write(&dir.join("a.txt"), b"satu\ndua");
    let (ws, cx) = start(vec![file.clone()], cx);
    cx.simulate_keystrokes("ctrl-home ctrl-\\ ctrl-end");
    cx.simulate_input("abc");
    let same = |t: &str, dirty: bool| vec![(t.to_string(), dirty); 2];
    assert_eq!(both(&ws, cx), same("satu\nduaabc", true));
    // the other side stayed where it was
    cx.simulate_keystrokes("f8");
    cx.simulate_input("(");
    assert_eq!(both(&ws, cx), same("(satu\nduaabc", true));
    // undone from the copy: first the newest change, wherever it was made; typed letters are one step
    cx.simulate_keystrokes("f8 ctrl-z");
    cx.run_until_parked();
    assert_eq!(both(&ws, cx), same("satu\nduaabc", true));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    assert_eq!(both(&ws, cx), same("satu\ndua", false));
    cx.simulate_keystrokes("ctrl-y");
    cx.run_until_parked();
    assert_eq!(both(&ws, cx), same("satu\nduaabc", true));
    // several carets at once
    cx.simulate_keystrokes("ctrl-home alt-shift-down");
    cx.simulate_input("-");
    assert_eq!(both(&ws, cx), same("-satu\n-duaabc", true));
    // saved from either side, it is saved on both
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert_eq!(both(&ws, cx), same("-satu\n-duaabc", false));
    assert_eq!(std::fs::read(&file).unwrap(), b"-satu\n-duaabc");
}

#[gpui::test]
fn closing_one_view_keeps_the_other(cx: &mut TestAppContext) {
    for first in [true, false] {
        let dir = temp_dir("twin-close");
        let file = write(&dir.join("a.txt"), b"a");
        let (ws, cx) = start(vec![file], cx);
        cx.simulate_input("x");
        cx.simulate_keystrokes("ctrl-\\");
        cx.simulate_input("y");
        if first {
            cx.simulate_keystrokes("f8");
        }
        cx.simulate_keystrokes("ctrl-w");
        cx.run_until_parked();
        // no question: nothing is lost
        assert!(!asked(&ws, cx));
        assert_eq!(both(&ws, cx), [("xya".to_string(), true)], "first: {first}");
        cx.simulate_keystrokes("ctrl-z ctrl-z");
        assert_eq!(text(&ws, cx), "a");
        cx.simulate_input("z");
        cx.simulate_keystrokes("ctrl-w");
        assert!(asked(&ws, cx));
    }
}

#[gpui::test]
fn two_views_and_their_sizes_survive_a_restart(cx: &mut TestAppContext) {
    let dir = temp_dir("twin-keep");
    let data = dir.join("data");
    let file = write(&dir.join("a.txt"), b"a");
    let sizes = |ws: &Entity<Workspace>, cx: &VisualTestContext| ws.read_with(cx, |ws, cx| ws.tabs.iter().map(|t| (t.read(cx).is_copy(), t.read(cx).zoom())).collect::<Vec<_>>());
    {
        let (ws, cx) = start_in(data.clone(), vec![file], cx);
        cx.simulate_keystrokes("ctrl-\\");
        cx.simulate_input("x");
        cx.simulate_keystrokes("f8 ctrl-= ctrl-=");
        assert_eq!(sizes(&ws, cx), [(false, 2.), (true, 0.)]);
        cx.run_until_parked();
        assert!(cx.simulate_close());
    }
    let (ws, cx) = start_in(data, vec![], cx);
    assert_eq!(both(&ws, cx), vec![("xa".to_string(), true); 2]);
    assert_eq!(sizes(&ws, cx), [(false, 2.), (true, 0.)]);
    // one side again: one size again
    cx.simulate_keystrokes("ctrl-\\");
    cx.run_until_parked();
    assert_eq!(sizes(&ws, cx), [(false, 0.)]);
    assert_eq!(text(&ws, cx), "xa");
}

#[gpui::test]
fn the_guide_names_every_shortcut(cx: &mut TestAppContext) {
    let (ws, cx) = start(vec![], cx);
    cx.simulate_keystrokes("f1");
    assert!(ws.read_with(cx, |ws, _| ws.guide.is_some()));
    let listed: Vec<&'static str> = crate::guide::GROUPS.iter().flat_map(|(_, all)| all.iter()).map(|(k, _)| *k).collect();
    cx.update(|_, cx| {
        let map = cx.key_bindings();
        let map = map.borrow();
        let name = |k: &gpui_kit::Keystroke| format!("{:?} {}", k.modifiers, k.key);
        let keys = |b: &gpui_kit::KeyBinding| b.keystrokes().iter().map(|k| name(k.inner())).collect::<Vec<_>>().join(" ");
        let bound: Vec<(String, String)> = map.bindings().map(|b| (keys(b), format!("{}{:?}", b.action().name(), b.action()))).collect();
        let norm = |k: &'static str| gpui_kit::Keystroke::parse(k).map(|k| name(&k)).unwrap_or_default();
        let listed: Vec<String> = listed.iter().map(|k| norm(k)).collect();
        for k in &listed {
            let mouse = ["geser", "klik", "gulir"].iter().any(|m| k.ends_with(m));
            assert!(mouse || bound.iter().any(|(b, _)| b == k), "{k} does nothing");
        }
        for (k, action) in bound.iter().filter(|(_, a)| a.starts_with("rustypad::")) {
            assert!(bound.iter().any(|(b, a)| a == action && listed.contains(b)), "{k} ({action}) is not in the guide");
        }
    });
    cx.simulate_keystrokes("escape");
    assert!(ws.read_with(cx, |ws, _| ws.guide.is_none()));
    cx.simulate_input("a");
    assert_eq!(text(&ws, cx), "a");
}

#[gpui::test]
fn the_settings_page_is_one_tab_and_the_window_works_around_it(cx: &mut TestAppContext) {
    use crate::workspace::PopupKind;
    let dir = temp_dir("prefs");
    let data = dir.join("data");
    let file = write(&dir.join("a.txt"), b"isi");
    {
        let (ws, cx) = start_in(data.clone(), vec![file], cx);
        let count = |cx: &VisualTestContext| ws.read_with(cx, |ws, cx| ws.panes.read(cx).items().count());
        cx.simulate_keystrokes("ctrl-,");
        cx.run_until_parked();
        assert_eq!(count(cx), 2);
        assert!(ws.read_with(cx, |ws, cx| ws.active_tab(cx).is_none() && ws.panes.read(cx).active_item().is_some_and(|i| i.title(cx) == "Pengaturan")));
        cx.simulate_keystrokes("ctrl-,");
        assert_eq!(count(cx), 2, "opened twice");
        // typing goes nowhere, and menus, the guide and the find window still open
        cx.simulate_input("x");
        for kind in [PopupKind::File, PopupKind::View, PopupKind::Encode] {
            ws.update_in(cx, |ws, window, cx| ws.open_popup(kind, window, cx));
            cx.run_until_parked();
            assert!(ws.read_with(cx, |ws, _| ws.popup.is_some()), "{kind:?}");
            cx.simulate_keystrokes("escape");
        }
        cx.simulate_keystrokes("f1 escape ctrl-f escape");
        // beside a text, joined again, and split while the window closes
        cx.simulate_keystrokes("ctrl-\\");
        cx.run_until_parked();
        assert!(ws.read_with(cx, |ws, cx| ws.is_split(cx)));
        cx.simulate_keystrokes("ctrl-\\");
        cx.run_until_parked();
        assert!(ws.read_with(cx, |ws, cx| !ws.is_split(cx)));
        assert!(ws.read_with(cx, |ws, cx| ws.active_tab(cx).is_none()), "the page stays in front");
        cx.simulate_keystrokes("ctrl-w");
        cx.run_until_parked();
        assert!(ws.read_with(cx, |ws, _| ws.prefs.is_none()));
        assert_eq!(text(&ws, cx), "isi");
        cx.simulate_keystrokes("ctrl-, ctrl-\\");
        cx.run_until_parked();
        assert!(cx.simulate_close());
    }
    let (ws, cx) = start_in(data, vec![], cx);
    assert_eq!(titles(&ws, cx), ["a.txt"]);
    assert_eq!(text(&ws, cx), "isi");
}

#[gpui::test]
fn an_older_version_is_compared_and_comes_back(cx: &mut TestAppContext) {
    use crate::compare::CompareEvent;
    let dir = temp_dir("versions");
    let file = write(&dir.join("akun.txt"), b"a@x.id|1\nb@x.id|2");
    let (ws, cx) = start(vec![file.clone()], cx);
    cx.simulate_keystrokes("ctrl-alt-h");
    cx.run_until_parked();
    assert!(ws.read_with(cx, |ws, _| ws.palette.is_none() && ws.toasts.len() == 1), "nothing was saved yet");
    cx.simulate_input("x");
    cx.simulate_keystrokes("ctrl-s");
    cx.run_until_parked();
    assert_eq!(crate::history::list(&crate::history::dir(), &file).len(), 2);
    // the oldest is the last in the list
    cx.simulate_keystrokes("ctrl-alt-h");
    cx.run_until_parked();
    assert!(ws.read_with(cx, |ws, _| ws.palette.is_some()));
    cx.simulate_keystrokes("up enter");
    cx.run_until_parked();
    let compare = ws.read_with(cx, |ws, _| ws.compares[0].0.clone());
    assert_eq!(compare.read_with(cx, |c, _| c.counts()), [1, 0, 0]);
    let tab = ws.read_with(cx, |ws, _| ws.tabs[0].clone());
    compare.update(cx, |_, cx| cx.emit(CompareEvent::Restore { tab: tab.clone(), text: "a@x.id|1\nb@x.id|2".into() }));
    cx.run_until_parked();
    assert_eq!(text(&ws, cx), "a@x.id|1\nb@x.id|2");
    assert!(dirty(&ws, cx));
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(compare.read_with(cx, |c, _| c.counts()), [0; 3], "it follows the tab");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&ws, cx), "xa@x.id|1\nb@x.id|2");
}

#[gpui::test]
fn accounts_listed_twice_are_found_in_all_tabs(cx: &mut TestAppContext) {
    let dir = temp_dir("doubles");
    let files = [("a.txt", "a@x.id|1\nb@x.id|2"), ("b.txt", "c@x.id\nA@x.id|3")].map(|(n, t)| write(&dir.join(n), t.as_bytes()));
    let (ws, cx) = start(files.to_vec(), cx);
    cx.simulate_keystrokes("ctrl-alt-e");
    cx.run_until_parked();
    let results = ws.read_with(cx, |ws, _| ws.results.as_ref().unwrap().0.clone());
    assert_eq!(results.read_with(cx, |r, _| r.matches), 2);
    // two sides of a split window are compared at once
    cx.update(|window, cx| ws.update(cx, |ws, cx| {
        let (pane, item) = (ws.panes.read(cx).active_pane(), ws.panes.read(cx).active_item_id().unwrap());
        ws.split_tab(pane, item, inal_panes::SplitDirection::Right, window, cx);
    }));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-alt-d");
    cx.run_until_parked();
    assert_eq!(ws.read_with(cx, |ws, cx| ws.compares[0].0.read(cx).counts()), [2, 0, 0]);
    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    assert!(ws.read_with(cx, |ws, _| ws.compares.is_empty()));
}

#[gpui::test]
fn a_closed_tab_comes_back(cx: &mut TestAppContext) {
    let dir = temp_dir("reopen");
    let file = write(&dir.join("a.txt"), b"isi");
    let (ws, cx) = start(vec![file], cx);
    // a tab pinned and never changed is read from its file again
    cx.simulate_keystrokes("ctrl-alt-p ctrl-w");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-w");
    cx.run_until_parked();
    assert_eq!(text(&ws, cx), "isi");
    assert!(active(&ws, cx).read_with(cx, |t, _| t.pinned));
    // text that was thrown away comes back too, still unsaved
    cx.simulate_input("Z");
    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    ws.update_in(cx, |ws, window, cx| ws.answer_discard(window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-w");
    cx.run_until_parked();
    assert!(text(&ws, cx).contains('Z'));
    assert!(dirty(&ws, cx));
}

#[gpui::test]
fn a_tab_takes_another_name(cx: &mut TestAppContext) {
    let dir = temp_dir("rename");
    let file = write(&dir.join("a.txt"), b"isi");
    let (ws, cx) = start(vec![file.clone()], cx);
    let tab = active(&ws, cx);
    ws.update_in(cx, |ws, window, cx| ws.open_rename(tab.clone(), window, cx));
    cx.run_until_parked();
    cx.simulate_input("Stok akun");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(titles(&ws, cx), ["Stok akun"]);
    assert!(file.exists());
    // the keyboard is back in the editor, and the name outlives closing
    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-w");
    cx.run_until_parked();
    assert_eq!(titles(&ws, cx), ["Stok akun"]);
    tab.update(cx, |t, cx| t.rename(String::new(), cx));
    assert_eq!(tab.read_with(cx, |t, _| t.title()), "a.txt");
}

#[gpui::test]
fn a_locked_tab_keeps_its_text(cx: &mut TestAppContext) {
    let dir = temp_dir("lock");
    let (ws, cx) = start(vec![write(&dir.join("a.txt"), b"isi")], cx);
    cx.simulate_keystrokes("ctrl-alt-l");
    cx.simulate_input("X");
    cx.simulate_keystrokes("backspace delete enter tab shift-tab ctrl-backspace ctrl-delete ctrl-z ctrl-d ctrl-shift-k f5 ctrl-alt-l");
    cx.run_until_parked();
    assert_eq!(text(&ws, cx), "isi");
    // opened again it takes what is typed
    cx.simulate_input("X");
    assert!(text(&ws, cx).contains('X'));
}

#[gpui::test]
fn what_was_copied_before_is_pasted(cx: &mut TestAppContext) {
    let dir = temp_dir("clips");
    let (ws, cx) = start(vec![write(&dir.join("a.txt"), b"satu\ndua\n")], cx);
    cx.simulate_keystrokes("ctrl-home ctrl-c down ctrl-c ctrl-end");
    cx.run_until_parked();
    // the newest stands first, the one before it second
    cx.simulate_keystrokes("ctrl-shift-v down enter");
    cx.run_until_parked();
    assert_eq!(text(&ws, cx).trim_end(), "satu\ndua\nsatu");
}

#[gpui::test]
fn a_changed_file_is_read_again_and_a_changed_text_saved(cx: &mut TestAppContext) {
    let dir = temp_dir("watch");
    let file = write(&dir.join("a.txt"), b"lama");
    let (ws, cx) = start(vec![file.clone()], cx);
    let wait = |cx: &mut VisualTestContext, times: usize| {
        for _ in 0..times {
            cx.executor().advance_clock(std::time::Duration::from_secs(2));
            cx.run_until_parked();
        }
    };
    write(&file, b"baru dari luar");
    wait(cx, 2);
    assert_eq!(text(&ws, cx), "baru dari luar");
    assert!(!dirty(&ws, cx));
    // unsaved text is never replaced
    cx.simulate_input("X");
    write(&file, b"lain lagi sekali");
    wait(cx, 2);
    assert!(text(&ws, cx).contains('X'));
    // and only a file nobody else changed saves itself
    cx.update(|_, cx| inal_ui::Settings::update(cx, |s| s.auto_save = true));
    wait(cx, 4);
    assert_eq!(std::fs::read(&file).unwrap(), b"lain lagi sekali");
    let other = write(&dir.join("b.txt"), b"");
    ws.update_in(cx, |ws, window, cx| ws.open_paths(vec![other.clone()], window, cx));
    cx.run_until_parked();
    cx.simulate_input("tersimpan");
    wait(cx, 4);
    assert_eq!(std::fs::read(&other).unwrap(), b"tersimpan");
    assert!(!dirty(&ws, cx));
    cx.update(|_, cx| inal_ui::Settings::update(cx, |s| s.auto_save = false));
}

#[gpui::test]
fn files_are_jumped_to_and_lists_taken_out(cx: &mut TestAppContext) {
    let dir = temp_dir("jump");
    let (a, b) = (write(&dir.join("a.txt"), b"x@y.id|1\nz@y.id|2"), write(&dir.join("zebra.txt"), b"garis"));
    let (ws, cx) = start(vec![a], cx);
    ws.update_in(cx, |ws, window, cx| ws.show_folder(dir.clone(), window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-p");
    cx.run_until_parked();
    cx.simulate_input("zebra");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(text(&ws, cx), "garis");
    assert!(ws.read_with(cx, |ws, cx| ws.active_tab(cx).unwrap().read(cx).path() == Some(&b)));
    cx.simulate_keystrokes("ctrl-shift-tab");
    ws.update_in(cx, |ws, window, cx| ws.extract(crate::extras::Extract::Emails, window, cx));
    cx.run_until_parked();
    assert_eq!(text(&ws, cx), "x@y.id\nz@y.id");
    assert_eq!(titles(&ws, cx).last().unwrap(), "Daftar email");
}

#[gpui::test]
fn the_preview_opens_beside_and_closes(cx: &mut TestAppContext) {
    let dir = temp_dir("preview");
    let (ws, cx) = start(vec![write(&dir.join("a.md"), b"# Judul\n\n- satu")], cx);
    cx.simulate_keystrokes("ctrl-shift-m");
    cx.run_until_parked();
    assert!(ws.read_with(cx, |ws, cx| ws.is_split(cx)));
    // the keyboard stays in the text
    cx.simulate_input("X");
    assert!(text(&ws, cx).contains('X'));
    cx.simulate_keystrokes("ctrl-shift-m");
    cx.run_until_parked();
    assert!(!ws.read_with(cx, |ws, cx| ws.is_split(cx)));
}

#[gpui::test]
fn colour_and_lock_outlive_a_restart(cx: &mut TestAppContext) {
    let dir = temp_dir("colour");
    let (ws, cx) = start(vec![write(&dir.join("a.txt"), b"isi")], cx);
    active(&ws, cx).update(cx, |t, cx| {
        t.color = Some(3);
        t.set_locked(true, cx);
    });
    cx.simulate_keystrokes("ctrl-w");
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-shift-w");
    cx.run_until_parked();
    assert!(active(&ws, cx).read_with(cx, |t, _| t.color == Some(3) && t.is_locked()));
}

#[gpui::test]
fn focus_mode_ends_with_escape(cx: &mut TestAppContext) {
    let (ws, cx) = start(Vec::new(), cx);
    cx.simulate_keystrokes("f11");
    cx.run_until_parked();
    assert!(ws.read_with(cx, |ws, _| ws.focus_mode));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!ws.read_with(cx, |ws, _| ws.focus_mode));
}

/// Two computers and the real service: `npx wrangler dev` in `share/`, then RUSTYPAD_SYNC_TEST=http://localhost:8787/t
/// and `cargo test -- --ignored`.
#[gpui::test]
#[ignore = "needs the sync service"]
fn two_computers_keep_their_notes_in_step(cx: &mut TestAppContext) {
    use crate::sync::{self, Account, Fault};
    let address = std::env::var("RUSTYPAD_SYNC_TEST").expect("the service's address");
    let email = format!("{}@contoh.id", sync::random_hex());
    let (one, code) = sync::sign_up(&address, &email, "password pertama").unwrap();
    assert_eq!(sync::sign_up(&address, &email, "password pertama").unwrap_err(), Fault::Taken);
    assert_eq!(sync::sign_in(&address, &email, "password lain").unwrap_err(), Fault::Denied);
    let two = sync::sign_in(&address, &email, "password pertama").unwrap();
    assert_eq!(one.key, two.key);

    let only_notes = |a: Account| Account { quick: false, settings: false, ..a };
    let (a, cx) = start(vec![], cx);
    let b = {
        let data = temp_dir("sync-b");
        let (b, _) = cx.add_window_view(|window, cx| Workspace::new(vec![], Session::load(data), window, cx));
        b
    };
    // one round, the network included
    let settle = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update(cx, |ws, cx| ws.hub.update(cx, |_, cx| cx.emit(crate::account::HubEvent::Sync)));
        for _ in 0..400 {
            cx.run_until_parked();
            if !ws.read_with(cx, |ws, _| ws.is_syncing()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("the round does not end");
    };
    let texts = |ws: &Entity<Workspace>, cx: &VisualTestContext| {
        let mut all: Vec<String> = ws.read_with(cx, |ws, cx| ws.tabs.iter().map(|t| t.read(cx).state.read(cx).value().to_string()).filter(|t| !t.is_empty()).collect());
        all.sort();
        all
    };
    let set = |ws: &Entity<Workspace>, at: usize, text: &str, cx: &mut VisualTestContext| {
        let tab = ws.read_with(cx, |ws, _| ws.tabs[at].clone());
        cx.update(|window, cx| tab.update(cx, |t, cx| t.replace_text(text.into(), window, cx)));
        cx.run_until_parked();
    };
    set(&a, 0, "email|password contoh", cx);
    a.update(cx, |ws, cx| ws.hub.update(cx, |h, cx| h.enter(only_notes(one), cx)));
    settle(&a, cx);
    settle(&a, cx);
    b.update(cx, |ws, cx| ws.hub.update(cx, |h, cx| h.enter(only_notes(two.clone()), cx)));
    settle(&b, cx);
    settle(&b, cx);
    assert_eq!(texts(&b, cx), ["email|password contoh"]);

    // a change goes the other way
    set(&b, 0, "diubah di b", cx);
    settle(&b, cx);
    settle(&a, cx);
    assert_eq!(texts(&a, cx), ["diubah di b"]);

    // both at once: nothing is lost
    set(&a, 0, "versi a", cx);
    set(&b, 0, "versi b", cx);
    settle(&a, cx);
    settle(&b, cx);
    settle(&a, cx);
    assert_eq!(texts(&a, cx), ["versi a", "versi b"]);
    assert_eq!(texts(&b, cx), texts(&a, cx));

    // closed here, gone there, and in the trash
    let (pane, item) = a.read_with(cx, |ws, cx| {
        let tab = ws.tabs.iter().find(|t| t.read(cx).state.read(cx).value() == "versi b").unwrap().entity_id();
        ws.panes.read(cx).panes().into_iter().find_map(|p| ws.panes.read(cx).pane_items(p).into_iter().find(|(_, i)| i.view().entity_id() == tab).map(|(i, _)| (p, i))).unwrap()
    });
    cx.update(|window, cx| a.update(cx, |ws, cx| ws.panes.update(cx, |p, cx| p.close_item(pane, item, true, window, cx))));
    cx.run_until_parked();
    settle(&a, cx);
    settle(&b, cx);
    assert_eq!(texts(&b, cx), ["versi a"]);
    assert_eq!(sync::trash(&two).unwrap().into_iter().map(|t| t.note.text).collect::<Vec<_>>(), ["versi b"]);

    // the recovery code opens the same notes, and ends the other sessions
    assert_eq!(sync::recover(&address, &email, "AAAAAA", "password kedua").unwrap_err(), Fault::Denied);
    let three = sync::recover(&address, &email, &code, "password kedua").unwrap();
    assert_eq!(three.key, two.key);
    assert_eq!(sync::overview(&two).unwrap_err(), Fault::SignedOut);
    let seen = sync::overview(&three).unwrap();
    assert!(seen.items == 1 && seen.devices.len() == 1 && seen.devices[0].here);
    sync::change_password(&three, "password kedua", "password ketiga").unwrap();
    assert_eq!(sync::delete_account(&three, "password kedua").unwrap_err(), Fault::Denied);
    sync::delete_account(&three, "password ketiga").unwrap();
    assert!(sync::sign_in(&address, &email, "password ketiga").is_err());
}

#[gpui::test]
fn everything_follows_a_file_renamed_in_the_panel(cx: &mut TestAppContext) {
    use crate::sidebar::Job;
    let dir = temp_dir("panel");
    let data = dir.join("data");
    std::fs::create_dir_all(dir.join("f")).unwrap();
    let old = write(&dir.join("f").join("nordvpn.txt"), b"asli");
    let other = write(&dir.join("f").join("ada.txt"), b"lain");
    let new = dir.join("f").join("NordVPN baru.txt");
    let names = || {
        let mut all: Vec<String> = std::fs::read_dir(dir.join("f")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        all.sort();
        all
    };
    {
        let (ws, cx) = start_in(data.clone(), vec![old.clone()], cx);
        cx.simulate_input("1");
        cx.simulate_keystrokes("ctrl-s");
        cx.simulate_input("2");
        cx.run_until_parked();
        ws.update_in(cx, |ws, window, cx| {
            ws.pin_file(&old, cx);
            ws.show_folder(dir.join("f"), window, cx);
        });
        cx.run_until_parked();
        let name = |path: &Path, pinned, to: &str, cx: &mut VisualTestContext| {
            let side = ws.read_with(cx, |ws, _| ws.sidebar.clone().unwrap());
            side.update_in(cx, |s, window, cx| s.start(Job::Rename { path: path.into(), pinned }, window, cx));
            cx.run_until_parked();
            cx.simulate_input(to);
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        };
        // a taken name changes nothing, and escape gives up
        name(&old, false, "ada", cx);
        assert_eq!(names(), ["ada.txt", "nordvpn.txt"]);
        cx.simulate_keystrokes("escape");
        // the ending was not selected
        name(&old, true, "NordVPN baru", cx);
        assert_eq!(names(), ["NordVPN baru.txt", "ada.txt"]);
        assert_eq!(titles(&ws, cx), ["NordVPN baru.txt"]);
        assert!(dirty(&ws, cx));
        assert!(!crate::history::list(&crate::history::dir(), &new).is_empty());
        assert!(crate::history::list(&crate::history::dir(), &old).is_empty());
        // the keyboard is back in the text, and saving writes the new file only
        cx.simulate_input("3");
        cx.simulate_keystrokes("ctrl-s");
        cx.run_until_parked();
        assert_eq!(names(), ["NordVPN baru.txt", "ada.txt"]);
        assert_eq!(std::fs::read(&new).unwrap(), b"123asli");
        cx.simulate_input("4");
        cx.run_until_parked();
        // only its case
        name(&new, false, "nordvpn BARU", cx);
        assert_eq!(names(), ["ada.txt", "nordvpn BARU.txt"]);
        assert!(cx.simulate_close());
    }
    let (ws, cx) = start_in(data, vec![], cx);
    assert_eq!((titles(&ws, cx), text(&ws, cx)), (vec!["nordvpn BARU.txt".into()], "1234asli".into()));
    assert!(ws.read_with(cx, |ws, _| ws.session.state.pinned == [dir.join("f").join("nordvpn BARU.txt")] && ws.session.state.recent[0].ends_with("nordvpn BARU.txt")));
    let side = ws.read_with(cx, |ws, _| ws.sidebar.clone().unwrap());
    side.update_in(cx, |s, window, cx| s.start(Job::New(dir.join("f")), window, cx));
    cx.run_until_parked();
    cx.simulate_input("catatan");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(names(), ["ada.txt", "catatan.txt", "nordvpn BARU.txt"]);
    assert_eq!(titles(&ws, cx).last().unwrap(), "catatan.txt");
    assert_eq!(std::fs::read(&other).unwrap(), b"lain");
}
