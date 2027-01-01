# RustyPad Fase 1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A native Windows notepad that looks and behaves like the RustyFiles family: open/save, many tabs, undo/redo, find & replace, word wrap.

**Architecture:** Fork of inalterm with the terminal, file tree and Zed-store crates removed. `inal-ui` (theme, settings, watcher) and `inal-panes` (tabs, splits) are kept. The text engine is `EditorState` from gpui-component (rope, undo, matcher, soft wrap), already in the dependency tree; no buffer is written from scratch. File reading and writing is a pure module, run on background threads.

**Tech Stack:** Rust 2024, GPUI (rf-gpui fork), gpui-kit 1.0, encoding_rs.

**Spec:** the owner-approved task brief (Fase 1 list and constraints are copied below).

## Global Constraints

- Repo lives in `D:\BOT\rustypad`, never on C:. MIT; upstream copyright and font licences stay.
- Same stack and pinned revisions as inalterm; theme follows RustyFiles' settings and theme folder.
- UI text Indonesian; identifiers, comments, commits English. Flat UI, blue accent, RustyFiles' look first.
- Nothing slow on the UI thread: disk and encoding work runs in the background.
- Data folder `%APPDATA%\rustypad` (`RUSTYPAD_CONFIG_DIR` overrides it).
- Out of scope: syntax highlighting, settings page, add-on registration, installer, auto-update.

## Review Focus

1. A Windows-1252 or UTF-16 file with CRLF, edited and saved: same encoding, BOM and line endings (Task 2).
2. Text the file's encoding cannot hold (an emoji in Windows-1252): saved as UTF-8 and the user is told, never `?` (Task 2).
3. Closing a tab or the window with unsaved text: asks first; cancel keeps everything (Task 4).
4. The file changed on disk since it was opened: saving asks before overwriting (Tasks 2, 4).
5. A binary file: refused with a message, not shown as garbage that a save would damage (Task 2).

## Files

- `crates/inal-ui/src/{paths,settings}.rs` modify: data folder, drop terminal keys, add `word_wrap`, `line_numbers`
- `crates/rustypad/src/document.rs` decode, encode, load, save (no GPUI)
- `crates/rustypad/src/tab.rs` one open file: editor state, dirty flag, find bar
- `crates/rustypad/src/workspace.rs` window: title bar, panes, status bar, questions, toasts
- `crates/rustypad/src/{main,keys,state,glass}.rs` start, shortcuts, remembered window and files, HyperGlass

### Task 1: Skeleton

**Interfaces:** Produces `Settings { word_wrap: bool, line_numbers: bool, .. }`.

- [x] Remove `inal-term`, `inal-tree`, `inal-zed`, `inalterm`, their workflows, scripts and pictures; add `crates/rustypad`; rename remote `origin` to `upstream`.
- [x] Trim `Settings` to look and editor keys; `word_wrap` and `line_numbers` default to `true`.
- [x] Run `cargo test -p inal-ui -p inal-panes`. Expected: PASS.
- [x] Commit.

### Task 2: Document module

**Interfaces:** Produces
`decode(&[u8]) -> Result<Decoded, OpenError>`, `encode(&str, Format) -> (Vec<u8>, Format)`,
`load(&Path) -> Result<Loaded, OpenError>`, `save(&Path, &str, Format) -> io::Result<(Format, Stamp)>`,
`Stamp::of(&Path) -> Option<Stamp>`, `Format { encoding: Encoding, eol: Eol }`.

- [x] Failing tests: round trip for UTF-8, UTF-8 BOM, UTF-16 LE/BE, Windows-1252, each with LF and CRLF; `encode("😀", Windows1252)` returns format UTF-8; NUL bytes without BOM give `OpenError::Binary`; an empty file round trips; `save` over an existing file leaves no temporary behind; the stamp differs after an outside write.
- [x] Implement. Editor text always uses `\n`. Save goes to a temporary next to the target, then `ReplaceFileW` (keeps permissions).
- [x] Run `cargo test -p rustypad document`. Expected: PASS. Commit.

### Task 3: Editor tab with find bar

**Interfaces:** Consumes Task 2. Produces `EditorTab::{untitled, from_loaded, title, is_dirty, save_to, open_find, close_find}` and `TabItem: PaneItem` whose `can_close` is `!is_dirty`.

- [x] Failing tests (GPUI test window): inserting text makes it dirty and undo makes it clean; replace all changes every match and one undo restores them; saving clears dirty.
- [x] Implement; the find bar drives `set_search_query` / `next_search_match` / `replace_*`.
- [x] Run `cargo test -p rustypad tab`. Expected: PASS. Commit.

### Task 4: Workspace

**Interfaces:** Consumes Task 3. Produces `Workspace::new(Start, &mut Window, &mut Context<Self>)`.

- [x] Failing tests: closing a dirty tab asks and cancel keeps it; opening a file replaces the untouched empty tab; opening the same file twice shows one tab; saving a file changed on disk asks.
- [x] Implement title bar, status bar, questions, toasts, drop of files, remembered files, zoom, shortcuts: Ctrl+N/T, O, S, Shift+S, W, F, H, Tab, +, -, 0, F3, Alt+Z.
- [x] Run `cargo test -p rustypad`. Expected: PASS. Commit.

### Task 5: Build and one real run

- [ ] `cargo build` and a release build; start the program on a real file, capture its window, check a large file opens without freezing.
- [x] README with credits. Commit.
