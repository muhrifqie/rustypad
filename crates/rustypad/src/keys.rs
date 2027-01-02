//! The app's actions and their shortcuts. Typing, moving, copying and undo are the editor's own (gpui-component).

use gpui_kit::component::input::Redo;
use gpui_kit::*;

use crate::text_tools::Tool;
use crate::workspace::TOOL_KEYS;

actions!(
    rustypad,
    [
        NewTab, OpenFile, Save, SaveAs, SaveAll, CloseTab, ReopenTab, PinTab, NextTab, PrevTab, Quit, FindNext, FindPrev, ToggleWrap, ToggleNumbers,
        ToggleSpaces, ZoomIn, ZoomOut, ZoomReset,
        FindInFolder, ChooseFont, ToggleTheme, ToggleComment, SelectNext, SelectSame, CommandPalette, GoToLine, TextMenu,
        BlockUp, BlockDown, BlockLeft, BlockRight, BlockHome, BlockEnd, MarkUsed, MarkDead, MarkActive,
        ToggleBookmark, NextBookmark, PrevBookmark, FilterLines, ToggleTable, SplitRight, SplitDown, ToggleSplit, JoinPanes, NextPane, ShowGuide, ShowPrefs,
        ShowHistory, CompareWith, FindDoubles, Share, TakeAccount,
        QuickJump, ClipHistory, QuickTexts, KeepQuick, ToggleSidebar, ToggleFocus, ToggleOnTop, TogglePreview, ToggleVeil, ToggleLock,
        ToggleMinimap, InsertDate, TextStats, DuplicateTab, ShowAccount,
        ToggleCheck, MakePassword, Print, CheckUpdate, RenewApiToken, AskAi, ShowMail
    ]
);

/// One of `text_tools::Tool`, by its place in `Tool::ALL`.
#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = rustypad, no_json)]
pub struct RunTool(pub usize);

pub const CONTEXT: &str = "Workspace";

pub fn bind_keys(cx: &mut App) {
    let ctx = Some(CONTEXT);
    // as deep as the editor's own shortcuts, and bound later: these win
    let text = Some("Workspace > Input");
    cx.bind_keys([
        KeyBinding::new("ctrl-n", NewTab, ctx),
        KeyBinding::new("ctrl-t", NewTab, ctx),
        KeyBinding::new("ctrl-o", OpenFile, ctx),
        KeyBinding::new("ctrl-s", Save, ctx),
        KeyBinding::new("ctrl-shift-s", SaveAs, ctx),
        KeyBinding::new("ctrl-alt-s", SaveAll, ctx),
        KeyBinding::new("ctrl-w", CloseTab, ctx),
        KeyBinding::new("ctrl-shift-w", ReopenTab, ctx),
        KeyBinding::new("ctrl-alt-p", PinTab, ctx),
        KeyBinding::new("ctrl-f4", CloseTab, ctx),
        KeyBinding::new("ctrl-tab", NextTab, ctx),
        KeyBinding::new("ctrl-pagedown", NextTab, ctx),
        KeyBinding::new("ctrl-shift-tab", PrevTab, ctx),
        KeyBinding::new("ctrl-pageup", PrevTab, ctx),
        KeyBinding::new("f3", FindNext, ctx),
        KeyBinding::new("shift-f3", FindPrev, ctx),
        KeyBinding::new("ctrl-shift-f", FindInFolder, ctx),
        KeyBinding::new("alt-z", ToggleWrap, ctx),
        KeyBinding::new("ctrl-=", ZoomIn, ctx),
        KeyBinding::new("ctrl-+", ZoomIn, ctx),
        KeyBinding::new("ctrl-shift-=", ZoomIn, ctx),
        KeyBinding::new("ctrl--", ZoomOut, ctx),
        KeyBinding::new("ctrl-0", ZoomReset, ctx),
        KeyBinding::new("ctrl-shift-z", Redo, Some("Input")),
        KeyBinding::new("ctrl-shift-p", CommandPalette, ctx),
        KeyBinding::new("f1", ShowGuide, ctx),
        KeyBinding::new("ctrl-,", ShowPrefs, ctx),
        KeyBinding::new("ctrl-alt-h", ShowHistory, ctx),
        KeyBinding::new("ctrl-alt-d", CompareWith, ctx),
        KeyBinding::new("ctrl-alt-e", FindDoubles, ctx),
        KeyBinding::new("ctrl-alt-b", Share, ctx),
        KeyBinding::new("ctrl-alt-u", ShowAccount, ctx),
        KeyBinding::new("ctrl-alt-a", TakeAccount, ctx),
        KeyBinding::new("ctrl-p", QuickJump, ctx),
        KeyBinding::new("ctrl-b", ToggleSidebar, ctx),
        KeyBinding::new("ctrl-shift-v", ClipHistory, ctx),
        KeyBinding::new("ctrl-alt-v", QuickTexts, ctx),
        KeyBinding::new("ctrl-shift-m", TogglePreview, ctx),
        KeyBinding::new("ctrl-alt-m", ToggleMinimap, ctx),
        KeyBinding::new("ctrl-alt-x", ToggleVeil, ctx),
        KeyBinding::new("ctrl-alt-l", ToggleLock, ctx),
        KeyBinding::new("ctrl-alt-t", ToggleOnTop, ctx),
        KeyBinding::new("ctrl-alt-i", TextStats, ctx),
        KeyBinding::new("f11", ToggleFocus, ctx),
        KeyBinding::new("ctrl-alt-k", Print, ctx),
        KeyBinding::new("ctrl-i", AskAi, ctx),
        KeyBinding::new("ctrl-alt-o", ShowMail, ctx),
        KeyBinding::new("f5", InsertDate, text),
        KeyBinding::new("ctrl-enter", ToggleCheck, text),
        KeyBinding::new("ctrl-alt-g", MakePassword, text),
        KeyBinding::new("ctrl-g", GoToLine, text),
        KeyBinding::new("alt-j", SelectNext, text),
        KeyBinding::new("ctrl-1", MarkUsed, text),
        KeyBinding::new("ctrl-2", MarkDead, text),
        KeyBinding::new("ctrl-3", MarkActive, text),
        KeyBinding::new("ctrl-1", MarkUsed, Some("Workspace > Table")),
        KeyBinding::new("ctrl-2", MarkDead, Some("Workspace > Table")),
        KeyBinding::new("ctrl-3", MarkActive, Some("Workspace > Table")),
        KeyBinding::new("ctrl-f2", ToggleBookmark, text),
        KeyBinding::new("f2", NextBookmark, text),
        KeyBinding::new("shift-f2", PrevBookmark, text),
        KeyBinding::new("ctrl-alt-f", FilterLines, ctx),
        KeyBinding::new("ctrl-\\", ToggleSplit, ctx),
        KeyBinding::new("ctrl-shift-\\", SplitDown, ctx),
        KeyBinding::new("f8", NextPane, ctx),
        KeyBinding::new("ctrl-shift-t", ToggleTable, ctx),
        KeyBinding::new("alt-shift-up", BlockUp, text),
        KeyBinding::new("alt-shift-down", BlockDown, text),
        KeyBinding::new("alt-shift-left", BlockLeft, text),
        KeyBinding::new("alt-shift-right", BlockRight, text),
        KeyBinding::new("alt-shift-home", BlockHome, text),
        KeyBinding::new("alt-shift-end", BlockEnd, text),
        KeyBinding::new("ctrl-shift-l", SelectSame, text),
        KeyBinding::new("ctrl-/", ToggleComment, text),
        KeyBinding::new("ctrl-q", ToggleComment, text),
    ]);
    cx.bind_keys(TOOL_KEYS.iter().filter_map(|(tool, keys)| {
        let at = Tool::ALL.iter().position(|t| t == tool)?;
        Some(KeyBinding::new(keys, RunTool(at), text))
    }));
}
