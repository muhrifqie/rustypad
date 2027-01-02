//! The shortcut guide: a drawn keyboard whose used keys light up, and every shortcut under it, by what it is for.
//! Holding or clicking Ctrl, Shift and Alt, or clicking a key, leaves only the shortcuts with them.

use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use inal_ui::icons::{IconName, icon};
use inal_ui::widgets::{icon_button, kbd_hint};
use inal_ui::{TEXT, Theme, ui};

use crate::float;
use crate::motion::{Enter, enter};

const WIDTH: f32 = 940.;
const PAD: f32 = 20.;

type Group = (&'static str, &'static [(&'static str, &'static str)]);

pub const GROUPS: [Group; 9] = [
    ("Berkas dan tab", &[
        ("ctrl-n", "Tab baru"),
        ("ctrl-o", "Buka berkas"),
        ("ctrl-p", "Lompat ke tab atau berkas"),
        ("ctrl-b", "Panel folder"),
        ("ctrl-alt-l", "Kunci tab"),
        ("ctrl-s", "Simpan"),
        ("ctrl-shift-s", "Simpan sebagai"),
        ("ctrl-alt-s", "Simpan semua"),
        ("ctrl-alt-h", "Riwayat versi"),
        ("ctrl-alt-d", "Bandingkan"),
        ("ctrl-alt-b", "Bagikan lewat tautan"),
        ("ctrl-alt-o", "Email OTP"),
        ("ctrl-alt-u", "Akun dan sinkron"),
        ("ctrl-alt-k", "Cetak"),
        ("ctrl-w", "Tutup tab"),
        ("ctrl-shift-w", "Buka lagi tab yang ditutup"),
        ("ctrl-alt-p", "Sematkan atau lepas tab"),
        ("ctrl-tab", "Tab berikutnya"),
        ("ctrl-shift-tab", "Tab sebelumnya"),
    ]),
    ("Blok kolom", &[
        ("alt-shift-down", "Blok ke bawah"),
        ("alt-shift-up", "Blok ke atas"),
        ("alt-shift-right", "Lebarkan ke kanan"),
        ("alt-shift-left", "Lebarkan ke kiri"),
        ("alt-shift-home", "Sampai awal baris"),
        ("alt-shift-end", "Sampai ujung terpanjang"),
        ("alt-geser", "Blok dengan mouse"),
        ("alt-klik", "Tambah satu kursor"),
        ("ctrl-right", "Semua kursor maju satu kata"),
        ("end", "Semua kursor ke ujung barisnya"),
    ]),
    ("Cari", &[
        ("ctrl-f", "Cari"),
        ("ctrl-h", "Ganti"),
        ("ctrl-alt-f", "Saring baris"),
        ("ctrl-shift-f", "Cari di folder"),
        ("f3", "Hasil berikutnya"),
        ("shift-f3", "Hasil sebelumnya"),
        ("ctrl-g", "Ke nomor baris"),
    ]),
    ("Ubah baris", &[
        ("ctrl-d", "Gandakan baris"),
        ("ctrl-shift-k", "Hapus baris"),
        ("alt-up", "Pindah ke atas"),
        ("alt-down", "Pindah ke bawah"),
        ("ctrl-j", "Gabungkan baris"),
        ("f9", "Hitung"),
        ("ctrl-i", "Perintah AI"),
        ("ctrl-enter", "Centang daftar"),
        ("ctrl-/", "Jadikan komentar"),
        ("ctrl-shift-u", "HURUF BESAR"),
        ("ctrl-u", "huruf kecil"),
        ("ctrl-alt-j", "Rapikan JSON"),
    ]),
    ("Status akun", &[("ctrl-1", "Digunakan"), ("ctrl-2", "Mati"), ("ctrl-3", "Aktif"), ("ctrl-alt-a", "Ambil akun berikutnya"), ("ctrl-alt-e", "Cari akun dobel")]),
    ("Penanda baris", &[("ctrl-f2", "Pasang atau lepas"), ("f2", "Penanda berikutnya"), ("shift-f2", "Penanda sebelumnya")]),
    ("Tampilan", &[
        ("ctrl-\\", "Bagi layar, gabungkan lagi"),
        ("ctrl-shift-\\", "Bagi ke bawah"),
        ("f8", "Ke sisi sebelah"),
        ("ctrl-shift-t", "Mode tabel"),
        ("ctrl-shift-m", "Pratinjau Markdown"),
        ("ctrl-alt-m", "Peta dokumen"),
        ("ctrl-alt-x", "Sensor password"),
        ("f11", "Mode fokus"),
        ("ctrl-alt-t", "Selalu di atas"),
        ("alt-z", "Bungkus kata"),
        ("ctrl-=", "Perbesar teks"),
        ("ctrl--", "Perkecil teks"),
        ("ctrl-0", "Ukuran normal"),
        ("ctrl-gulir", "Ubah ukuran di sisi itu"),
    ]),
    ("Pilih dan urungkan", &[
        ("ctrl-a", "Pilih semua"),
        ("alt-j", "Kata sama berikutnya"),
        ("ctrl-shift-l", "Semua kata sama"),
        ("ctrl-z", "Urungkan"),
        ("ctrl-y", "Ulangi"),
        ("ctrl-c", "Salin, atau satu baris"),
        ("ctrl-x", "Potong, atau satu baris"),
        ("ctrl-v", "Tempel"),
        ("ctrl-shift-v", "Riwayat salin"),
        ("ctrl-alt-v", "Teks cepat"),
        ("f5", "Sisipkan tanggal dan jam"),
        ("ctrl-alt-g", "Buat password"),
        ("ctrl-alt-i", "Statistik teks"),
    ]),
    ("Bantuan", &[("f1", "Panduan ini"), ("ctrl-shift-p", "Semua perintah"), ("ctrl-,", "Pengaturan")]),
];

/// Name, label and width in keys. An empty name is a gap.
type Key = (&'static str, &'static str, f32);

const KEYBOARD: [&[Key]; 6] = [
    &[
        ("escape", "Esc", 1.), ("", "", 1.), ("f1", "F1", 1.), ("f2", "F2", 1.), ("f3", "F3", 1.), ("f4", "F4", 1.), ("", "", 0.5), ("f5", "F5", 1.), ("f6", "F6", 1.),
        ("f7", "F7", 1.), ("f8", "F8", 1.), ("", "", 0.5), ("f9", "F9", 1.), ("f10", "F10", 1.), ("f11", "F11", 1.), ("f12", "F12", 1.),
    ],
    &[
        ("`", "`", 1.), ("1", "1", 1.), ("2", "2", 1.), ("3", "3", 1.), ("4", "4", 1.), ("5", "5", 1.), ("6", "6", 1.), ("7", "7", 1.), ("8", "8", 1.), ("9", "9", 1.),
        ("0", "0", 1.), ("-", "-", 1.), ("=", "=", 1.), ("backspace", "Bksp", 2.), ("", "", 0.4), ("insert", "Ins", 1.), ("home", "Home", 1.), ("pageup", "PgUp", 1.),
    ],
    &[
        ("tab", "Tab", 1.5), ("q", "Q", 1.), ("w", "W", 1.), ("e", "E", 1.), ("r", "R", 1.), ("t", "T", 1.), ("y", "Y", 1.), ("u", "U", 1.), ("i", "I", 1.), ("o", "O", 1.),
        ("p", "P", 1.), ("[", "[", 1.), ("]", "]", 1.), ("\\", "\\", 1.5), ("", "", 0.4), ("delete", "Del", 1.), ("end", "End", 1.), ("pagedown", "PgDn", 1.),
    ],
    &[
        ("capslock", "Caps", 1.75), ("a", "A", 1.), ("s", "S", 1.), ("d", "D", 1.), ("f", "F", 1.), ("g", "G", 1.), ("h", "H", 1.), ("j", "J", 1.), ("k", "K", 1.),
        ("l", "L", 1.), (";", ";", 1.), ("'", "'", 1.), ("enter", "Enter", 2.25),
    ],
    &[
        ("shift", "Shift", 2.25), ("z", "Z", 1.), ("x", "X", 1.), ("c", "C", 1.), ("v", "V", 1.), ("b", "B", 1.), ("n", "N", 1.), ("m", "M", 1.), (",", ",", 1.),
        (".", ".", 1.), ("/", "/", 1.), ("shift", "Shift", 2.75), ("", "", 1.4), ("up", "↑", 1.),
    ],
    &[
        ("ctrl", "Ctrl", 1.5), ("win", "Win", 1.25), ("alt", "Alt", 1.5), ("space", "", 6.5), ("alt", "Alt", 1.5), ("menu", "Menu", 1.25), ("ctrl", "Ctrl", 1.5), ("", "", 0.4),
        ("left", "←", 1.), ("down", "↓", 1.), ("right", "→", 1.),
    ],
];
const UNITS: f32 = 18.4;
const MODIFIERS: [&str; 3] = ["ctrl", "shift", "alt"];

/// The modifiers of `ctrl-shift-x`, in the order of `MODIFIERS`, and its key.
fn parts(keys: &str) -> ([bool; 3], &str) {
    let (mods, key) = match keys.strip_suffix("--") {
        Some(mods) => (mods, "-"),
        None => keys.rsplit_once('-').unwrap_or(("", keys)),
    };
    (MODIFIERS.map(|m| mods.split('-').any(|part| part == m)), key)
}

pub struct GuideClosed;

pub struct Guide {
    search: Entity<InputState>,
    /// Ctrl, Shift and Alt: clicked, and held down.
    clicked: [bool; 3],
    held: [bool; 3],
    key: Option<&'static str>,
    _subs: [Subscription; 2],
}

impl EventEmitter<GuideClosed> for Guide {}

impl Guide {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Cari pintasan"));
        search.update(cx, |i, cx| i.focus(window, cx));
        let subs = [
            cx.subscribe(&search, |_, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe_global::<Theme>(|_, cx| cx.notify()),
        ];
        Self { search, clicked: [false; 3], held: [false; 3], key: None, _subs: subs }
    }

    fn mods(&self) -> [bool; 3] {
        std::array::from_fn(|i| self.clicked[i] || self.held[i])
    }

    fn press(&mut self, key: &'static str, cx: &mut Context<Self>) {
        match MODIFIERS.iter().position(|m| *m == key) {
            Some(i) => self.clicked[i] ^= true,
            None => self.key = (self.key != Some(key)).then_some(key),
        }
        cx.notify();
    }

    fn passes(&self, keys: &str, label: &str, query: &str) -> bool {
        let (mods, key) = parts(keys);
        let wanted = self.mods();
        (wanted == [false; 3] || wanted == mods)
            && self.key.is_none_or(|k| k == key)
            && (query.is_empty() || label.to_lowercase().contains(query) || keys.replace('-', " ").contains(&query.replace('+', " ")))
    }

    fn render_keyboard(&self, unit: Pixels, query: &str, cx: &mut Context<Self>) -> Div {
        let p = *Theme::get(cx).palette();
        let (mods, gap) = (self.mods(), ui(4.));
        let used: Vec<&str> = GROUPS.iter().flat_map(|(_, all)| all.iter()).map(|(k, l)| (parts(k), k, l)).filter(|((m, _), k, l)| {
            // (the picked key itself is left out here, so its neighbours stay lit)
            (mods == [false; 3] || mods == *m) && (query.is_empty() || l.to_lowercase().contains(query) || k.contains(query))
        }).map(|((_, key), ..)| key).collect();
        let rows = KEYBOARD.iter().enumerate().map(|(r, row)| {
            div().flex().when(r == 0, |d| d.mb(ui(5.))).children(row.iter().enumerate().map(|(i, (name, label, wide))| {
                let slot = div().w(unit * *wide).h(unit * 0.86).flex_none();
                if name.is_empty() {
                    return slot.into_any_element();
                }
                let held = MODIFIERS.iter().position(|m| m == name).is_some_and(|i| mods[i]) || self.key == Some(*name);
                let lit = used.contains(name);
                let cap = div()
                    .id(("key", r * 100 + i))
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(ui(5.))
                    .border_1()
                    .text_size(if label.chars().count() > 2 { ui(10.) } else { ui(TEXT) })
                    .cursor_pointer()
                    .map(|d| {
                        if held {
                            d.bg(p.accent).border_color(p.accent).text_color(p.card_bg)
                        } else if lit {
                            d.bg(Hsla { a: 0.14, ..p.accent }).border_color(Hsla { a: 0.5, ..p.accent }).text_color(p.accent).hover(move |s| s.bg(Hsla { a: 0.26, ..p.accent }))
                        } else {
                            d.border_color(p.divider).text_color(p.text_tertiary).hover(move |s| s.bg(p.hover))
                        }
                    })
                    .child(*label)
                    .on_click(cx.listener(move |this, _, _, cx| this.press(name, cx)));
                slot.pr(gap).pb(gap).child(cap).into_any_element()
            }))
        });
        div().flex().flex_col().children(rows)
    }

    fn render_list(&self, columns: usize, query: &str, cx: &App) -> Div {
        let p = *Theme::get(cx).palette();
        let mut sides: Vec<(usize, Vec<AnyElement>)> = (0..columns).map(|_| (0, Vec::new())).collect();
        for (title, all) in GROUPS {
            let rows: Vec<_> = all.iter().filter(|(keys, label)| self.passes(keys, label, query)).collect();
            if rows.is_empty() {
                continue;
            }
            // the next group goes where there is the most room
            let Some(side) = sides.iter_mut().min_by_key(|(n, _)| *n) else { continue };
            side.0 += rows.len() + 2;
            let group = div()
                .flex()
                .flex_col()
                .pb(ui(14.))
                .child(div().pb(ui(4.)).text_color(p.accent).font_weight(FontWeight::MEDIUM).child(title))
                .children(rows.into_iter().map(|(keys, label)| {
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(ui(8.))
                        .h(ui(26.))
                        .border_b_1()
                        .border_color(p.divider)
                        .child(div().min_w_0().truncate().text_color(p.text).child(*label))
                        .child(kbd_hint(keys).flex_none().text_size(ui(11.)).text_color(p.text))
                }));
            side.1.push(group.into_any_element());
        }
        if sides.iter().all(|(n, _)| *n == 0) {
            return div().py(ui(24.)).text_color(p.text_secondary).child("Tidak ada pintasan dengan tombol itu.");
        }
        div().flex().gap(ui(24.)).children(sides.into_iter().map(|(_, groups)| div().flex_1().min_w_0().flex().flex_col().children(groups)))
    }
}

impl Render for Guide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *Theme::get(cx).palette();
        let view = window.viewport_size();
        let width = ui(WIDTH).min(view.width - ui(32.));
        let unit = (width - ui(PAD * 2.)) / UNITS;
        let columns = ((width / ui(270.)) as usize).clamp(1, 3);
        let query = self.search.read(cx).value().trim().to_lowercase();
        let filtered = self.mods() != [false; 3] || self.key.is_some();
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(ui(12.))
            .pb(ui(14.))
            .child(div().flex_1().text_size(ui(16.)).font_weight(FontWeight::MEDIUM).child("Pintasan keyboard"))
            .child(
                float::field(true, false, cx)
                    .flex_none()
                    .w(ui(220.))
                    .h(ui(28.))
                    .child(icon(IconName::Search, ui(14.), p.text_secondary))
                    .child(div().flex_1().min_w_0().child(Input::new(&self.search).small().appearance(false).bordered(false).focus_bordered(false).w_full().text_size(ui(TEXT)))),
            )
            .child(icon_button("guide-close", IconName::X).tooltip("Tutup").keys("escape").on_click(cx.listener(|_, _, _, cx| cx.emit(GuideClosed))));
        let note = div()
            .flex()
            .flex_none()
            .items_center()
            .h(ui(30.))
            .text_color(p.text_secondary)
            .child(div().flex_1().child("Tahan atau klik Ctrl, Shift, Alt. Klik tombol untuk melihat gunanya."))
            .when(filtered, |d| {
                d.child(float::button("guide-all", "Tampilkan semua", false, true, cx).h(ui(24.)).on_click(cx.listener(|this, _, _, cx| {
                    (this.clicked, this.key) = ([false; 3], None);
                    cx.notify();
                })))
            });
        let card = div()
            .w(width)
            .max_h(view.height - ui(48.))
            .flex()
            .flex_col()
            .p(ui(PAD))
            .rounded(ui(10.))
            .bg(Hsla { a: 1., ..p.card_bg })
            .border_1()
            .border_color(p.divider)
            .text_size(ui(TEXT))
            .text_color(p.text)
            .child(head)
            .child(self.render_keyboard(unit, &query, cx).flex_none())
            .child(note)
            .child(div().id("guide-list").flex_1().min_h_0().pt(ui(6.)).overflow_y_scroll().child(self.render_list(columns, &query, cx)));
        div()
            .id("guide")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(hsla(0., 0., 0., if p.dark { 0.45 } else { 0.25 }))
            .on_modifiers_changed(cx.listener(|this, e: &ModifiersChangedEvent, _, cx| {
                this.held = [e.modifiers.control, e.modifiers.shift, e.modifiers.alt];
                cx.notify();
            }))
            .on_any_mouse_down(cx.listener(|_, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                cx.emit(GuideClosed);
            }))
            .capture_action(cx.listener(|_, _: &Escape, _, cx| {
                cx.stop_propagation();
                cx.emit(GuideClosed);
            }))
            .child(div().occlude().on_any_mouse_down(|_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            }).child(enter("guide-card", card, Enter::Down, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::{GROUPS, KEYBOARD, UNITS, parts};

    #[test]
    fn keys_are_read() {
        assert_eq!(parts("ctrl-shift-\\"), ([true, true, false], "\\"));
        assert_eq!(parts("ctrl--"), ([true, false, false], "-"));
        assert_eq!(parts("f2"), ([false; 3], "f2"));
    }

    #[test]
    fn every_key_is_on_the_keyboard() {
        let mouse = ["geser", "klik", "gulir"];
        for (keys, _) in GROUPS.iter().flat_map(|(_, all)| all.iter()) {
            let key = parts(keys).1;
            assert!(mouse.contains(&key) || KEYBOARD.iter().any(|row| row.iter().any(|k| k.0 == key)), "{keys}");
        }
        assert!(KEYBOARD.iter().all(|row| row.iter().map(|k| k.2).sum::<f32>() <= UNITS + 0.01));
    }
}
