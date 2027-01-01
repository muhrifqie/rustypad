//! Looking for new versions, and printing: what leaves the window for the rest of the computer.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::*;

use super::Workspace;
use crate::sound::Tone;
use crate::tab::veiled;
#[cfg(windows)]
use crate::update::Update;
use crate::{extras, notice};

/// The browser has read the page long before.
const PAGE_KEPT: Duration = Duration::from_secs(60);

fn page_file() -> PathBuf {
    inal_ui::paths::data_dir().join("cetak.html")
}

impl Workspace {
    pub(super) fn start_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(any(test, target_family = "wasm")) {
            return;
        }
        let _ = std::fs::remove_file(page_file());
        #[cfg(windows)]
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(15)).await;
            loop {
                let Ok(()) = this.update_in(cx, |this, window, cx| {
                    if inal_ui::Settings::get(cx).check_updates && cx.try_global::<Update>().is_none_or(|u| *u == Update::None) {
                        this.look_for_update(false, window, cx);
                    }
                }) else {
                    break;
                };
                cx.background_executor().timer(Duration::from_secs(12 * 3600)).await;
            }
        })
        .detach();
        #[cfg(not(windows))]
        let _ = (window, cx);
    }

    /// The next step: look, install what was found, or start again with it.
    #[cfg(windows)]
    pub(super) fn step_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::update::{self, PAGE};
        match cx.try_global::<Update>().cloned().unwrap_or_default() {
            Update::None => self.look_for_update(true, window, cx),
            Update::Fetching(_) => {}
            Update::Ready(_) if !update::installed_here() => cx.open_url(PAGE),
            Update::Ready(new) => {
                self.set_update(Update::Fetching(new.clone()), cx);
                cx.spawn_in(window, async move |this, cx| {
                    let task = new.clone();
                    let done = cx.background_executor().spawn(async move { update::install(&task) }).await;
                    let _ = this.update_in(cx, |this, _, cx| match done {
                        Ok(()) => {
                            this.set_update(Update::Installed(new.version.clone()), cx);
                            notice::say(format!("RustyPad {} terpasang", new.version), Tone::Save, cx);
                        }
                        Err(why) => {
                            this.set_update(Update::Ready(new), cx);
                            this.toast("Pembaruan gagal", why, true, cx);
                        }
                    });
                })
                .detach();
            }
            Update::Installed(_) => {
                if self.may_close(window, cx) {
                    // the program that runs now has been moved aside
                    if let Some(dir) = crate::setup::place() {
                        cx.set_restart_path(dir.join("rustypad.exe"));
                    }
                    cx.restart();
                }
            }
        }
    }

    #[cfg(not(windows))]
    pub(super) fn step_update(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        notice::say("Pembaruan hanya ada di aplikasi Windows", Tone::Error, cx);
    }

    #[cfg(windows)]
    fn set_update(&mut self, now: Update, cx: &mut Context<Self>) {
        cx.set_global(now);
        cx.refresh_windows();
    }

    /// `asked`: by the user, who then hears about "nothing new" and about failures too.
    #[cfg(windows)]
    fn look_for_update(&mut self, asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        let found = cx.background_executor().spawn(async { crate::update::check() });
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| match found {
                Ok(Some(new)) => {
                    if asked {
                        notice::say(format!("Versi {} tersedia", new.version), Tone::Copy, cx);
                    }
                    this.set_update(Update::Ready(new), cx);
                }
                Ok(None) if asked => notice::say("RustyPad sudah versi terbaru", Tone::Save, cx),
                Err(why) if asked => this.toast("Cek pembaruan", why, true, cx),
                Ok(None) => {}
                Err(why) => log::info!("looking for an update: {why}"),
            });
        })
        .detach();
    }

    /// The selection, or the whole text, as a page the browser prints.
    pub(super) fn print(&mut self, cx: &mut Context<Self>) {
        if cfg!(target_family = "wasm") {
            return notice::say("Cetak hanya ada di aplikasi Windows", Tone::Error, cx);
        }
        let Some(tab) = self.active_tab(cx) else { return };
        let (title, mut text) = (tab.read(cx).title(), tab.read(cx).chosen(cx));
        if text.trim().is_empty() {
            return notice::say("Belum ada teks untuk dicetak", Tone::Error, cx);
        }
        if veiled(cx) {
            text = extras::cover(&text);
        }
        let file = page_file();
        let written = std::fs::create_dir_all(inal_ui::paths::data_dir()).and_then(|()| std::fs::write(&file, extras::page(&title, &text)));
        if let Err(e) = written {
            return self.toast("Gagal mencetak", crate::document::io_message(&e), true, cx);
        }
        cx.open_with_system(&file);
        // (a page printed meanwhile gets its own full time)
        self.printed = Some(cx.background_executor().spawn({
            let timer = cx.background_executor().timer(PAGE_KEPT);
            async move {
                timer.await;
                let _ = std::fs::remove_file(file);
            }
        }));
    }
}
