//! A menu's rows. gpui-kit sets the shortcut smaller than the label; these draw both at the interface's one size.

use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use inal_ui::{TEXT, Theme, ui};

/// A row that runs `action` on the text, with the action's shortcut at its right edge.
pub(crate) fn menu_entry(label: &'static str, action: Box<dyn Action>, editor: &FocusHandle) -> PopupMenuItem {
    let (shown, target, run_on) = (action.boxed_clone(), editor.clone(), editor.clone());
    PopupMenuItem::element(move |window, cx| {
        let keys = Kbd::binding_for_action_in(shown.as_ref(), &target, window)
            .or_else(|| Kbd::global_binding_for_action(shown.as_ref(), window));
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_between()
            .gap(ui(20.))
            .text_size(ui(TEXT))
            .whitespace_nowrap()
            .child(label)
            .children(keys.map(|k| div().text_color(Theme::get(cx).palette().text_secondary).child(k.appearance(false))))
    })
    .accessibility_label(label)
    .on_click(move |_, window, cx| {
        run_on.focus(window, cx);
        window.dispatch_action(action.boxed_clone(), cx);
    })
}

pub(crate) trait Entries {
    fn entry(self, label: &'static str, action: Box<dyn Action>, editor: &FocusHandle) -> Self;
}

impl Entries for PopupMenu {
    fn entry(self, label: &'static str, action: Box<dyn Action>, editor: &FocusHandle) -> Self {
        self.item(menu_entry(label, action, editor))
    }
}
