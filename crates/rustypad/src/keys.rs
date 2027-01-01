//! The app's actions and their shortcuts. Typing, moving, copying and undo are the editor's own (gpui-component).

use gpui_kit::component::input::Redo;
use gpui_kit::*;

actions!(
    rustypad,
    [
        NewTab, OpenFile, Save, SaveAs, SaveAll, CloseTab, NextTab, PrevTab, Quit, FindNext, FindPrev, ToggleWrap, ToggleNumbers,
        ToggleSpaces, ZoomIn, ZoomOut, ZoomReset
    ]
);

pub const CONTEXT: &str = "Workspace";

pub fn bind_keys(cx: &mut App) {
    let ctx = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("ctrl-n", NewTab, ctx),
        KeyBinding::new("ctrl-t", NewTab, ctx),
        KeyBinding::new("ctrl-o", OpenFile, ctx),
        KeyBinding::new("ctrl-s", Save, ctx),
        KeyBinding::new("ctrl-shift-s", SaveAs, ctx),
        KeyBinding::new("ctrl-alt-s", SaveAll, ctx),
        KeyBinding::new("ctrl-w", CloseTab, ctx),
        KeyBinding::new("ctrl-f4", CloseTab, ctx),
        KeyBinding::new("ctrl-tab", NextTab, ctx),
        KeyBinding::new("ctrl-pagedown", NextTab, ctx),
        KeyBinding::new("ctrl-shift-tab", PrevTab, ctx),
        KeyBinding::new("ctrl-pageup", PrevTab, ctx),
        KeyBinding::new("f3", FindNext, ctx),
        KeyBinding::new("shift-f3", FindPrev, ctx),
        KeyBinding::new("alt-z", ToggleWrap, ctx),
        KeyBinding::new("ctrl-=", ZoomIn, ctx),
        KeyBinding::new("ctrl-+", ZoomIn, ctx),
        KeyBinding::new("ctrl-shift-=", ZoomIn, ctx),
        KeyBinding::new("ctrl--", ZoomOut, ctx),
        KeyBinding::new("ctrl-0", ZoomReset, ctx),
        KeyBinding::new("ctrl-shift-z", Redo, Some("Input")),
    ]);
}
