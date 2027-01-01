//! What stands around the text: the menus in the title bar, the toolbar, the status bar and the menus they drop.

use std::path::Path;

use gpui_kit::component::TitleBar;
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, Replace, RopeExt as _, Search, SelectAll, Undo};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_panes::{ItemId, PaneId, SplitDirection};
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::icon_button;
use inal_ui::{Settings, TEXT, Theme, size::{FOLLOW, scale}, ui};

use super::{DEFAULT_FONT_SIZE, LOGO, STATUS_HEIGHT, Workspace};
use crate::document::{Encoding, Eol, Format};
use crate::keys;
use crate::language;
use crate::menu::{Entries as _, menu_entry};
use crate::motion::{Enter, enter};
use crate::notes::{Kind, Status};
use crate::tab::status_color;
use crate::text_tools::Tool;

const TITLE_LEFT_PAD: f32 = 12.;
const CAPTION_BUTTONS_W: f32 = 3. * 34.;
/// The logo, the menus and a gap after them, at the normal size.
const MENUS_END: f32 = 360.;
const TOOLBAR_HEIGHT: f32 = 38.;
/// Counting characters walks the whole selection on every frame: past this many bytes its size is shown instead.
const COUNT_LIMIT: usize = 1_000_000;

const ENCODINGS: [Encoding; 5] = [Encoding::Utf8, Encoding::Utf8Bom, Encoding::Utf16Le, Encoding::Utf16Be, Encoding::Windows1252];
const EOLS: [(Eol, &str); 3] = [(Eol::CrLf, "Windows (CRLF)"), (Eol::Lf, "Unix (LF)"), (Eol::Cr, "Mac lama (CR)")];
pub(crate) const THEMES: [(&str, &str); 5] =
    [("inherit", "Ikuti RustyFiles"), ("system", "Ikuti Windows"), ("light", "Terang"), ("dark", "Gelap"), ("black", "Hitam")];
pub(crate) const BACKDROPS: [(&str, &str); 6] = [
    ("inherit", "Ikuti RustyFiles"),
    ("solid", "Polos"),
    ("mica", "Mica"),
    ("micaalt", "Mica pekat"),
    ("acrylic", "Akrilik (buram)"),
    ("glass", "Kaca (HyperGlass)"),
];
pub(crate) const UI_SCALES: [(f32, &str); 5] =
    [(0.9, "Kecil"), (1.0, "Normal"), (1.15, "Besar"), (1.3, "Sangat besar"), (FOLLOW, "Ikut ukuran teks")];
/// How much of the window's own colour lies over the material (`Settings::tint`).
const TINTS: [(i32, &str); 4] = [(-1, "Bawaan"), (20, "Bening"), (50, "Sedang"), (85, "Pekat")];
const MENUS: [(PopupKind, &str); 6] = [
    (PopupKind::File, "Berkas"),
    (PopupKind::Edit, "Edit"),
    (PopupKind::Find, "Cari"),
    (PopupKind::View, "Tampilan"),
    (PopupKind::Tools, "Alat"),
    (PopupKind::Encode, "Enkode"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PopupKind {
    File,
    Edit,
    Find,
    View,
    Tools,
    Encode,
    /// The status bar's own three.
    StatusLanguage,
    StatusEol,
    StatusEncoding,
    /// The list of open tabs, and one tab's menu: both open at the pointer.
    Tabs(Point<Pixels>),
    Tab { pane: PaneId, item: ItemId, at: Point<Pixels> },
    /// The text's own menu, at the pointer as well.
    Text(Point<Pixels>),
}

pub(crate) struct Popup {
    pub(crate) kind: PopupKind,
    menu: Entity<PopupMenu>,
    _sub: Subscription,
}

impl Workspace {
    // ---- menus -----------------------------------------------------------------------------------------------------

    pub(crate) fn open_popup(&mut self, kind: PopupKind, window: &mut Window, cx: &mut Context<Self>) {
        // (the settings page has no text: its menus show what a new text would)
        let tab = self.active_tab(cx);
        let table = tab.as_ref().is_some_and(|t| t.read(cx).is_table());
        let single = match kind {
            PopupKind::Tab { pane, item, .. } => self.tab_at(pane, item, cx).is_some_and(|t| t.read(cx).twin(cx).is_none() && !t.read(cx).is_untouched(cx)),
            _ => false,
        };
        let split = self.is_split(cx);
        let (format, language) = tab.as_ref().map_or((Format::default(), "text"), |t| (t.read(cx).format(), t.read(cx).language()));
        let editor = self.panes.read(cx).active_item().map_or_else(|| self.focus_handle.clone(), |i| i.focus_handle(cx));
        let settings = Settings::get(cx).clone();
        let (backdrop, own_tint, ui_scale) = (settings.backdrop.clone(), settings.tint, settings.ui_scale);
        let weak = cx.weak_entity();
        let tabs: Vec<(PaneId, ItemId, SharedString, bool)> = {
            let panes = self.panes.read(cx);
            let active = panes.active_item_id();
            panes
                .panes()
                .into_iter()
                .flat_map(|pane| panes.pane_items(pane).into_iter().map(move |(id, i)| (pane, id, i)))
                .map(|(pane, id, i)| {
                    let mark = if i.can_close(cx) { "" } else { "● " };
                    (pane, id, format!("{mark}{}", i.title(cx)).into(), active == Some(id))
                })
                .collect()
        };
        let pinned = matches!(kind, PopupKind::Tab { pane, item, .. } if self.tab_at(pane, item, cx).is_some_and(|t| t.read(cx).pinned));
        let path = match kind {
            PopupKind::Tab { pane, item, .. } => {
                let id = self.panes.read(cx).pane_items(pane).into_iter().find(|(i, _)| *i == item).map(|(_, i)| i.view().entity_id());
                id.and_then(|id| self.path_of(id, cx))
            }
            _ => None,
        };
        let menu = PopupMenu::build(window, cx, |m, window, cx| {
            let m = m.action_context(editor.clone()).min_w(ui(200.));
            match kind {
                PopupKind::File => m
                    .entry("Baru", Box::new(keys::NewTab), &editor)
                    .entry("Buka…", Box::new(keys::OpenFile), &editor)
                    .separator()
                    .entry("Simpan", Box::new(keys::Save), &editor)
                    .entry("Simpan sebagai…", Box::new(keys::SaveAs), &editor)
                    .entry("Simpan semua", Box::new(keys::SaveAll), &editor)
                    .entry("Bagikan lewat tautan…", Box::new(keys::Share), &editor)
                    .separator()
                    .entry("Riwayat versi…", Box::new(keys::ShowHistory), &editor)
                    .entry("Bandingkan dengan…", Box::new(keys::CompareWith), &editor)
                    .separator()
                    .entry("Pengaturan", Box::new(keys::ShowPrefs), &editor)
                    .separator()
                    .entry("Tutup tab", Box::new(keys::CloseTab), &editor)
                    .entry("Buka lagi tab yang ditutup", Box::new(keys::ReopenTab), &editor)
                    .entry("Keluar", Box::new(keys::Quit), &editor),
                PopupKind::Edit => m
                    .entry("Urungkan", Box::new(Undo), &editor)
                    .entry("Ulangi", Box::new(Redo), &editor)
                    .separator()
                    .entry("Potong", Box::new(Cut), &editor)
                    .entry("Salin", Box::new(Copy), &editor)
                    .entry("Tempel", Box::new(Paste), &editor)
                    .separator()
                    .entry("Pilih semua", Box::new(SelectAll), &editor)
                    .entry("Pilih kata yang sama berikutnya", Box::new(keys::SelectNext), &editor)
                    .entry("Pilih semua kata yang sama", Box::new(keys::SelectSame), &editor)
                    .separator()
                    .entry("Komentar / batal komentar", Box::new(keys::ToggleComment), &editor)
                    .entry("Tandai digunakan", Box::new(keys::MarkUsed), &editor)
                    .entry("Tandai mati", Box::new(keys::MarkDead), &editor)
                    .entry("Tandai aktif", Box::new(keys::MarkActive), &editor),
                PopupKind::Text(_) => m
                    .entry("Urungkan", Box::new(Undo), &editor)
                    .entry("Ulangi", Box::new(Redo), &editor)
                    .separator()
                    .entry("Potong", Box::new(Cut), &editor)
                    .entry("Salin", Box::new(Copy), &editor)
                    .entry("Tempel", Box::new(Paste), &editor)
                    .separator()
                    .entry("Pilih semua", Box::new(SelectAll), &editor)
                    .separator()
                    .entry("Tandai digunakan", Box::new(keys::MarkUsed), &editor)
                    .entry("Tandai mati", Box::new(keys::MarkDead), &editor)
                    .entry("Tandai aktif", Box::new(keys::MarkActive), &editor),
                PopupKind::Find => m
                    .entry("Cari…", Box::new(Search), &editor)
                    .entry("Ganti…", Box::new(Replace), &editor)
                    .entry("Cari di folder…", Box::new(keys::FindInFolder), &editor)
                    .separator()
                    .entry("Berikutnya", Box::new(keys::FindNext), &editor)
                    .entry("Sebelumnya", Box::new(keys::FindPrev), &editor)
                    .separator()
                    .entry("Ke baris…", Box::new(keys::GoToLine), &editor)
                    .entry("Saring baris…", Box::new(keys::FilterLines), &editor)
                    .separator()
                    .entry("Pasang / lepas penanda", Box::new(keys::ToggleBookmark), &editor)
                    .entry("Penanda berikutnya", Box::new(keys::NextBookmark), &editor)
                    .entry("Penanda sebelumnya", Box::new(keys::PrevBookmark), &editor),
                PopupKind::View => m
                    .entry("Bagi layar ke kanan", Box::new(keys::SplitRight), &editor)
                    .entry("Bagi layar ke bawah", Box::new(keys::SplitDown), &editor)
                    .when(split, |m| m.entry("Gabungkan layar", Box::new(keys::JoinPanes), &editor).entry("Ke panel sebelah", Box::new(keys::NextPane), &editor))
                    .separator()
                    .item(menu_entry("Mode tabel", Box::new(keys::ToggleTable), &editor).checked(table))
                    .item(menu_entry("Bungkus kata", Box::new(keys::ToggleWrap), &editor).checked(settings.word_wrap))
                    .item(menu_entry("Nomor baris", Box::new(keys::ToggleNumbers), &editor).checked(settings.line_numbers))
                    .item(menu_entry("Tampilkan spasi", Box::new(keys::ToggleSpaces), &editor).checked(settings.show_spaces))
                    .separator()
                    .entry("Perbesar teks", Box::new(keys::ZoomIn), &editor)
                    .entry("Perkecil teks", Box::new(keys::ZoomOut), &editor)
                    .entry("Ukuran teks normal", Box::new(keys::ZoomReset), &editor)
                    .separator()
                    .entry("Font…", Box::new(keys::ChooseFont), &editor)
                    .submenu("Ukuran tampilan", window, cx, move |m, _, _| {
                        UI_SCALES.into_iter().fold(m, |m, (scale, label)| {
                            m.item(
                                PopupMenuItem::new(label)
                                    .checked(ui_scale == scale)
                                    .on_click(move |_, _, cx| Settings::update(cx, |s| s.ui_scale = scale)),
                            )
                        })
                    })
                    .submenu("Tema", window, cx, move |m, _, _| {
                        THEMES.into_iter().fold(m, |m, (key, label)| {
                            m.item(
                                PopupMenuItem::new(label)
                                    .checked(settings.theme == key)
                                    .on_click(move |_, _, cx| Settings::update(cx, |s| s.theme = key.into())),
                            )
                        })
                    })
                    .submenu("Latar jendela", window, cx, move |m, _, _| {
                        let m = BACKDROPS.into_iter().fold(m, |m, (key, label)| {
                            m.item(
                                PopupMenuItem::new(label)
                                    .checked(backdrop == key)
                                    .on_click(move |_, _, cx| Settings::update(cx, |s| s.backdrop = key.into())),
                            )
                        });
                        TINTS.into_iter().fold(m.separator().label("Kepekatan"), |m, (tint, label)| {
                            m.item(
                                PopupMenuItem::new(label)
                                    .checked(own_tint == tint)
                                    .on_click(move |_, _, cx| Settings::update(cx, |s| s.tint = tint)),
                            )
                        })
                    }),
                PopupKind::Tools => {
                    let m = m.entry("Semua perintah…", Box::new(keys::CommandPalette), &editor).entry("Panduan pintasan…", Box::new(keys::ShowGuide), &editor).entry("Ambil akun berikutnya", Box::new(keys::TakeAccount), &editor).entry("Cari akun dobel", Box::new(keys::FindDoubles), &editor).separator();
                    let m = Tool::ALL.iter().enumerate().fold(m, |m, (i, tool)| {
                        // a line between the groups: lines, order, letters, formats
                        let m = if matches!(tool, Tool::SortAsc | Tool::Upper | Tool::JsonFormat) { m.separator() } else { m };
                        m.entry(tool.label(), Box::new(keys::RunTool(i)), &editor)
                    });
                    m.max_h(ui(860.).min(window.viewport_size().height - ui(80.))).scrollable(true)
                }
                PopupKind::Encode => eol_items(encoding_items(m.label("Enkode"), format, &weak).separator().label("Akhir baris"), format, &weak),
                PopupKind::StatusEncoding => encoding_items(m, format, &weak),
                PopupKind::StatusLanguage => {
                    let m = m.max_h(ui(620.).min(window.viewport_size().height - ui(80.))).scrollable(true);
                    language::ALL.into_iter().fold(m, |m, (name, label)| {
                        let weak = weak.clone();
                        m.item(PopupMenuItem::new(label).checked(name == language).on_click(move |_, _, cx| {
                            weak.update(cx, |this, cx| this.active_tab(cx).map(|t| t.update(cx, |t, cx| t.set_language(name, cx)))).ok();
                        }))
                    })
                }
                PopupKind::StatusEol => eol_items(m, format, &weak),
                PopupKind::Tabs(_) => tabs.into_iter().fold(m.max_w(ui(360.)).max_h(ui(420.)).scrollable(true), |m, (pane, item, title, active)| {
                    let weak = weak.clone();
                    m.item(PopupMenuItem::new(title).checked(active).on_click(move |_, window, cx| {
                        weak.update(cx, |this, cx| this.panes.update(cx, |p, cx| p.select_tab(pane, item, window, cx))).ok();
                    }))
                }),
                PopupKind::Tab { pane, item, .. } => {
                    let m = m.when(single, |m| {
                        let weak = weak.clone();
                        m.item(PopupMenuItem::new("Tampilkan juga di sisi lain").on_click(move |_, window, cx| {
                            weak.update(cx, |this, cx| this.show_twice(pane, item, SplitDirection::Right, window, cx)).ok();
                        }))
                        .separator()
                    });
                    let more = tabs.iter().filter(|t| t.0 == pane).count() > 1;
                    let m = {
                        let (weak, rename) = (weak.clone(), weak.clone());
                        m.item(PopupMenuItem::new(if pinned { "Lepas sematan" } else { "Sematkan tab" }).on_click(move |_, _, cx| {
                            weak.update(cx, |this, cx| this.toggle_pin(pane, item, cx)).ok();
                        }))
                        .item(PopupMenuItem::new("Ganti nama tab…").on_click(move |_, window, cx| {
                            rename.update(cx, |this, cx| {
                                if let Some(tab) = this.tab_at(pane, item, cx) {
                                    this.open_rename(tab, window, cx);
                                }
                            })
                            .ok();
                        }))
                        .separator()
                    };
                    let on_panes = |label: &'static str, f: fn(&mut inal_panes::PaneGroup, PaneId, ItemId, &mut Window, &mut Context<inal_panes::PaneGroup>)| {
                        let weak = weak.clone();
                        PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            weak.update(cx, |this, cx| this.panes.update(cx, |p, cx| f(p, pane, item, window, cx))).ok();
                        })
                    };
                    let m = m
                        .item(on_panes("Tutup", |p, pane, item, window, cx| p.close_item(pane, item, false, window, cx)))
                        .item(on_panes("Tutup tab lain", |p, pane, item, window, cx| p.close_other_items(pane, item, window, cx)))
                        .item(on_panes("Tutup tab di kanan", |p, pane, item, window, cx| p.close_items_right_of(pane, item, window, cx)))
                        .separator();
                    let m = [("Pindah ke kanan", SplitDirection::Right), ("Pindah ke bawah", SplitDirection::Down)].into_iter().filter(|_| more).fold(m, |m, (label, dir)| {
                        let weak = weak.clone();
                        m.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            weak.update(cx, |this, cx| this.split_tab(pane, item, dir, window, cx)).ok();
                        }))
                    });
                    match path {
                        Some(path) => m.separator().item(PopupMenuItem::new("Salin lokasi berkas").on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
                            crate::notice::say("Lokasi berkas disalin", crate::sound::Tone::Copy, cx);
                        })),
                        None => m,
                    }
                }
            }
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        let sub = cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, window, cx| {
            // (another menu may have taken its place meanwhile)
            if this.popup.as_ref().is_some_and(|p| p.menu == *menu) {
                this.close_popup(window, cx);
            }
        });
        self.popup = Some(Popup { kind, menu, _sub: sub });
        cx.notify();
    }

    fn close_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = self.popup.take() else { return };
        // what was chosen may have moved the keyboard already, to the find bar for one
        if self.question.is_none() && popup.menu.read(cx).focus_handle(cx).contains_focused(window, cx) {
            self.focus_editor(window, cx);
        }
        cx.notify();
    }

    fn toggle_popup(&mut self, kind: PopupKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open(kind) { self.close_popup(window, cx) } else { self.open_popup(kind, window, cx) }
    }

    fn is_open(&self, kind: PopupKind) -> bool {
        self.popup.as_ref().is_some_and(|p| p.kind == kind)
    }

    /// The open menu, for the button that dropped it to carry. `up`: it opens above the button.
    fn popup_under(&self, kind: PopupKind, up: bool, cx: &App) -> Option<AnyElement> {
        let popup = self.popup.as_ref().filter(|p| p.kind == kind)?;
        let (anchor, from) = if up { (Anchor::BottomRight, Enter::Up) } else { (Anchor::TopLeft, Enter::Down) };
        let menu = enter("popup", div().occlude().child(popup.menu.clone()), from, cx);
        let menu = deferred(anchored().anchor(anchor).snap_to_window_with_margin(ui(8.)).child(menu)).with_priority(1);
        // the menu hangs from this empty box at the button's edge
        Some(div().absolute().map(|d| if up { d.top(ui(-4.)).right_0() } else { d.bottom(ui(-4.)).left_0() }).child(menu).into_any_element())
    }

    /// The menus that open at the pointer.
    pub(super) fn render_pointer_popup(&self, cx: &App) -> Option<AnyElement> {
        let popup = self.popup.as_ref()?;
        let (PopupKind::Tabs(at) | PopupKind::Text(at) | PopupKind::Tab { at, .. }) = popup.kind else { return None };
        let menu = enter("popup", div().occlude().child(popup.menu.clone()), Enter::Down, cx);
        Some(deferred(anchored().position(at).snap_to_window_with_margin(ui(8.)).child(menu)).with_priority(1).into_any_element())
    }

    fn set_format(&mut self, format: Format, cx: &mut Context<Self>) {
        if let Some(t) = self.active_tab(cx) {
            t.update(cx, |t, cx| t.set_format(format, cx));
        }
    }

    // ---- title bar -------------------------------------------------------------------------------------------------

    pub(super) fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let (title, dirty) = (self.file_name(cx), self.title(cx).1);
        // gpui-kit's title bar never shrinks what it is given: the bar gets exactly the room left of the caption buttons
        let bar_w = (f32::from(window.viewport_size().width) - TITLE_LEFT_PAD - CAPTION_BUTTONS_W).max(0.);
        let any_open = self.popup.as_ref().is_some_and(|p| MENUS.iter().any(|(k, _)| *k == p.kind));
        let mut menus = div().flex().flex_none().items_center().gap(px(1.));
        for (i, (kind, label)) in MENUS.into_iter().enumerate() {
            let open = self.is_open(kind);
            menus = menus.child(
                div()
                    .id(("menu", i))
                    .relative()
                    // a hitbox of its own, so the title bar's drag area does not take the click
                    .occlude()
                    .h(ui(24.))
                    .px(ui(8.))
                    .flex()
                    .items_center()
                    .rounded(ui(6.))
                    .text_size(ui(TEXT))
                    .text_color(if open { p.text } else { p.text_secondary })
                    .when(open, |d| d.bg(p.pressed))
                    .hover(move |s| s.bg(p.hover).text_color(p.text))
                    .child(label)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.toggle_popup(kind, window, cx);
                        }),
                    )
                    // with one menu open, the pointer moves along the bar from menu to menu
                    .on_hover(cx.listener(move |this, over: &bool, window, cx| {
                        if *over && any_open && !this.is_open(kind) {
                            this.open_popup(kind, window, cx);
                        }
                    }))
                    .children(self.popup_under(kind, false, cx)),
            );
        }
        // The name stands in the middle of the window. The two sides grow alike, each from what the bar leaves out at
        // the other end, and the left one never goes under the menus: a narrow window pushes the name right.
        let side = |from: f32, least: f32| div().flex_grow_1().flex_shrink_1().flex_basis(px(from)).min_w(px(least));
        TitleBar::new()
            .bg(p.titlebar_bg)
            .border_color(Hsla { a: 0.0, ..p.divider })
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .w(px(bar_w))
                    .min_w_0()
                    .overflow_hidden()
                    .h_full()
                    .items_center()
                    .gap(ui(10.))
                    .child(svg().path(LOGO).size(ui(16.)).flex_none().text_color(p.accent))
                    .child(menus)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .right_0()
                            .flex()
                            .items_center()
                            .text_size(ui(TEXT))
                            .text_color(p.text_secondary)
                            .child(side(CAPTION_BUTTONS_W, MENUS_END * scale()))
                            .child(
                                div()
                                    .flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap(ui(7.))
                                    .when(dirty, |d| d.child(div().size(ui(6.)).flex_none().rounded_full().bg(p.accent)))
                                    .child(div().min_w_0().truncate().child(title)),
                            )
                            .child(side(TITLE_LEFT_PAD, 12.)),
                    ),
            )
            .into_any_element()
    }

    /// The active file's name alone: its tab and the taskbar tell the rest.
    fn file_name(&self, cx: &App) -> SharedString {
        self.panes.read(cx).active_item().map_or_else(|| "RustyPad".into(), |i| i.title(cx))
    }

    /// The active file's full path (or its name) and whether it has unsaved changes.
    pub(super) fn title(&self, cx: &App) -> (SharedString, bool) {
        let Some(tab) = self.active_tab(cx) else { return (self.file_name(cx), false) };
        let tab = tab.read(cx);
        (tab.path().map_or_else(|| tab.title(), |p| p.display().to_string().into()), tab.is_dirty())
    }

    // ---- toolbar ---------------------------------------------------------------------------------------------------

    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let (wrap, numbers, spaces) = {
            let s = Settings::get(cx);
            (s.word_wrap, s.line_numbers, s.show_spaces)
        };
        let can_save = self.active_tab(cx).is_some_and(|t| t.read(cx).is_dirty() || t.read(cx).path().is_none());
        let table = self.active_tab(cx).is_some_and(|t| t.read(cx).is_table());
        let split = self.is_split(cx);
        let can_save_all = self.unsaved(cx).next().is_some();
        let weak = cx.weak_entity();
        // every button runs the action its menu entry and shortcut run, on the text
        let button = |id: &'static str, glyph: IconName, tip: &'static str, keys: Option<&'static str>, action: Box<dyn Action>| {
            let weak = weak.clone();
            icon_button(id, glyph).tooltip(tip).maybe_keys(keys).on_click(move |_, window, cx| {
                weak.update(cx, |this, cx| this.focus_editor(window, cx)).ok();
                window.dispatch_action(action.boxed_clone(), cx);
            })
        };
        let line = || div().w(px(1.)).h(ui(16.)).mx(ui(6.)).flex_none().bg(p.divider);
        // the wheel reaches what a narrow window cuts off
        let tools = div()
            .id("tools")
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .overflow_x_scroll()
            .gap(ui(2.))
            .child(button("new", IconName::FilePlus, "Baru", Some("ctrl-n"), Box::new(keys::NewTab)))
            .child(button("open", IconName::FolderOpen, "Buka", Some("ctrl-o"), Box::new(keys::OpenFile)))
            .child(button("save", IconName::Save, "Simpan", Some("ctrl-s"), Box::new(keys::Save)).disabled(!can_save))
            .child(button("save-all", IconName::SaveAll, "Simpan semua", Some("ctrl-alt-s"), Box::new(keys::SaveAll)).disabled(!can_save_all))
            .child(button("share", IconName::ExternalLink, "Bagikan lewat tautan", Some("ctrl-alt-b"), Box::new(keys::Share)))
            .child(button("close", IconName::SquareX, "Tutup tab", Some("ctrl-w"), Box::new(keys::CloseTab)))
            .child(line())
            .child(button("cut", IconName::Scissors, "Potong", Some("ctrl-x"), Box::new(Cut)))
            .child(button("copy", IconName::Copy, "Salin", Some("ctrl-c"), Box::new(Copy)))
            .child(button("paste", IconName::ClipboardPaste, "Tempel", Some("ctrl-v"), Box::new(Paste)))
            .child(line())
            .child(button("undo", IconName::Undo2, "Urungkan", Some("ctrl-z"), Box::new(Undo)))
            .child(button("redo", IconName::Redo2, "Ulangi", Some("ctrl-y"), Box::new(Redo)))
            .child(line())
            .child(button("find", IconName::Search, "Cari", Some("ctrl-f"), Box::new(Search)))
            .child(button("replace", IconName::Replace, "Ganti", Some("ctrl-h"), Box::new(Replace)))
            .child(button("find-folder", IconName::FolderSearch, "Cari di folder", Some("ctrl-shift-f"), Box::new(keys::FindInFolder)))
            .child(line())
            .child(button("zoom-in", IconName::ZoomIn, "Perbesar teks", Some("ctrl-+"), Box::new(keys::ZoomIn)))
            .child(button("zoom-out", IconName::ZoomOut, "Perkecil teks", Some("ctrl--"), Box::new(keys::ZoomOut)))
            .child(line())
            .child(button("mark", IconName::CircleCheck, "Tandai digunakan", Some("ctrl-1"), Box::new(keys::MarkUsed)))
            .child(button("lines", IconName::Funnel, "Saring baris", Some("ctrl-alt-f"), Box::new(keys::FilterLines)))
            .child(button("table", IconName::Table2, "Mode tabel", Some("ctrl-shift-t"), Box::new(keys::ToggleTable)).active(table))
            .child(button("split", IconName::Columns2, if split { "Gabungkan layar" } else { "Bagi layar" }, Some("ctrl-\\"), Box::new(keys::ToggleSplit)).active(split))
            .child(line())
            .child(button("wrap", IconName::TextWrap, "Bungkus kata", Some("alt-z"), Box::new(keys::ToggleWrap)).active(wrap))
            .child(button("spaces", IconName::Pilcrow, "Tampilkan spasi", None, Box::new(keys::ToggleSpaces)).active(spaces))
            .child(button("numbers", IconName::ListOrdered, "Nomor baris", None, Box::new(keys::ToggleNumbers)).active(numbers))
            .child(line())
            .child(button("guide", IconName::Keyboard, "Panduan pintasan", Some("f1"), Box::new(keys::ShowGuide)))
            .child(button("palette", IconName::Command, "Semua perintah", Some("ctrl-shift-p"), Box::new(keys::CommandPalette)))
            .child(button("font", IconName::ALargeSmall, "Font", None, Box::new(keys::ChooseFont)));
        div()
            .id("toolbar")
            .flex()
            .flex_none()
            .items_center()
            .h(ui(TOOLBAR_HEIGHT))
            .px(ui(8.))
            .gap(ui(2.))
            // a click here leaves the keyboard in the text
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(tools)
            .child(button("prefs", IconName::Settings, "Pengaturan", Some("ctrl-,"), Box::new(keys::ShowPrefs)).active(self.prefs.as_ref().is_some_and(|(p, _)| self.panes.read(cx).active_item().is_some_and(|i| i.view().entity_id() == p.entity_id()))))
            .child(button(
                "theme",
                if p.dark { IconName::Sun } else { IconName::Moon },
                if p.dark { "Mode terang" } else { "Mode gelap" },
                None,
                Box::new(keys::ToggleTheme),
            ))
            .into_any_element()
    }

    // ---- status bar ------------------------------------------------------------------------------------------------

    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = *Theme::get(cx).palette();
        let bar = div()
            .id("status-bar")
            .flex()
            .flex_none()
            .items_center()
            .h(ui(STATUS_HEIGHT))
            .px(ui(4.))
            .text_size(ui(TEXT))
            .text_color(p.text_secondary)
            .border_t_1()
            .border_color(p.divider)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
        let Some(tab) = self.active_tab(cx) else { return bar.into_any_element() };
        let tab = tab.read(cx);
        let editor = tab.state.read(cx);
        let text = editor.text();
        let at = editor.cursor_position();
        let selection = editor.selected_range();
        let selected = match selection.len() {
            0 => None,
            n if n > COUNT_LIMIT => Some(format!("{} byte terpilih", dots(n))),
            _ => Some(format!("{} terpilih", dots(text.slice(selection).chars().count()))),
        };
        let kind: SharedString = if self.opening > 0 { "Membuka…".into() } else { file_kind(tab.language(), tab.path()) };
        let size = format!("{} byte", dots(text.len()));
        let lines = format!("{} baris", dots(text.lines_len()));
        let place = format!("Baris {}, Kolom {}", dots(at.line as usize + 1), dots(at.character as usize + 1));
        let counts = tab.counts();
        let (format, font_size) = (tab.format(), tab.font_size(cx));
        let eol = EOLS.iter().find(|(e, _)| *e == format.eol).map_or("", |(_, l)| *l);

        let line = || div().w(px(1.)).h(ui(12.)).flex_none().bg(p.divider);
        let cell = || div().flex().flex_none().items_center().h_full().px(ui(10.));
        let button = |id: &'static str| {
            cell().id(id).relative().h(ui(20.)).px(ui(8.)).mx(ui(2.)).rounded(ui(5.)).cursor_pointer().hover(move |s| s.bg(p.hover).text_color(p.text))
        };
        let dropping = |id: &'static str, kind: PopupKind, label: SharedString, cx: &mut Context<Self>| {
            let open = self.is_open(kind);
            button(id)
                .when(open, |d| d.bg(p.pressed).text_color(p.text))
                .child(label)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.toggle_popup(kind, window, cx);
                    }),
                )
                .children(self.popup_under(kind, true, cx))
        };
        // what the lines are marked as; a click goes to the next such line
        let marks = (counts.marked != [0; 3]).then(|| {
            let marked = Status::ALL.into_iter().map(|s| (Kind::Marked(s), counts.marked[s as usize], s.word(), status_color(s, p.dark)));
            let all = marked.chain([(Kind::Open, counts.open, "tanpa tanda", p.text_secondary)]).filter(|(_, n, ..)| *n > 0);
            div().flex().min_w_0().h_full().items_center().overflow_hidden().child(line()).children(all.enumerate().map(|(i, (kind, n, word, color))| {
                button("status-mark")
                    .id(("status-mark", i))
                    .gap(ui(6.))
                    .child(div().size(ui(7.)).flex_none().rounded_full().bg(color))
                    .child(format!("{} {word}", dots(n)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(tab) = this.active_tab(cx) {
                            tab.update(cx, |t, cx| t.next_line(kind, window, cx));
                        }
                    }))
            }))
        });
        let said = cx.try_global::<crate::notice::Notice>().and_then(|n| Some((n.text.clone()?, n.turn))).map(|(text, turn)| {
            let words = div().flex().items_center().gap(ui(6.)).text_color(p.text).child(icon(IconName::Check, ui(12.), p.accent)).child(div().truncate().child(text));
            crate::motion::fade(("notice", turn), words, cx)
        });
        bar.child(dropping("status-language", PopupKind::StatusLanguage, kind, cx))
            .when(self.backup_failed, |d| d.child(line()).child(cell().text_color(p.danger).child("Cadangan otomatis gagal")))
            .child(line())
            .child(cell().child(size))
            .child(line())
            .child(cell().child(lines))
            .children(marks)
            .child(div().flex_1().min_w_0().flex().justify_center().overflow_hidden().children(said))
            .when_some(selected, |d, s| d.child(cell().text_color(p.accent).child(s)).child(line()))
            .child(cell().child(place))
            .child(line())
            .child(dropping("status-eol", PopupKind::StatusEol, eol.into(), cx))
            .child(line())
            .child(dropping("status-encoding", PopupKind::StatusEncoding, format.encoding.label().into(), cx))
            .child(line())
            .child(
                button("status-zoom")
                    .child(format!("{}%", (font_size / DEFAULT_FONT_SIZE * 100.).round()))
                    .tooltip(|window, cx| inal_ui::widgets::tooltip("Kembali ke ukuran normal".into(), Some("ctrl-0".into()), window, cx))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom(Some(this.panes.read(cx).active_pane()), None, cx))),
            )
            .into_any_element()
    }
}

fn encoding_items(m: PopupMenu, format: Format, ws: &WeakEntity<Workspace>) -> PopupMenu {
    ENCODINGS.into_iter().fold(m, |m, encoding| {
        let ws = ws.clone();
        m.item(PopupMenuItem::new(encoding.label()).checked(format.encoding == encoding).on_click(move |_, _, cx| {
            ws.update(cx, |this, cx| this.set_format(Format { encoding, ..format }, cx)).ok();
        }))
    })
}

fn eol_items(m: PopupMenu, format: Format, ws: &WeakEntity<Workspace>) -> PopupMenu {
    EOLS.into_iter().fold(m, |m, (eol, label)| {
        let ws = ws.clone();
        m.item(PopupMenuItem::new(label).checked(format.eol == eol).on_click(move |_, _, cx| {
            ws.update(cx, |this, cx| this.set_format(Format { eol, ..format }, cx)).ok();
        }))
    })
}

/// 1234567 as "1.234.567".
pub(super) fn dots(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

fn file_kind(language: &str, path: Option<&Path>) -> SharedString {
    if let Some((_, label)) = language::ALL.iter().find(|(l, _)| *l == language && language != "text") {
        return (*label).into();
    }
    let ext = path.and_then(Path::extension).map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "" | "txt" => "Teks biasa".into(),
        "log" => "Log".into(),
        "ps1" => "PowerShell".into(),
        "bat" | "cmd" => "Batch".into(),
        other => other.to_uppercase().into(),
    }
}

#[cfg(test)]
mod chrome_tests {
    #[test]
    fn thousands_get_dots() {
        assert_eq!([0, 999, 1000, 26_300_000].map(super::dots), ["0", "999", "1.000", "26.300.000"]);
    }
}
