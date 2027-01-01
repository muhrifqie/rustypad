//! The local API's side of the window: turning it on and off, and what its calls do with the tabs.

use futures::StreamExt as _;
use gpui_kit::component::input::RopeExt as _;
use gpui_kit::*;
use inal_ui::Settings;
use serde_json::{Value, json};

use super::Workspace;
use crate::api::{self, Api, Call, Reply, Server, bad, good};
use crate::notice;
use crate::tab::EditorTab;

const TAKEN_MAX: u64 = 100;

impl Workspace {
    pub(super) fn start_api(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._subs.push(cx.observe_global_in::<Settings>(window, |this, window, cx| this.follow_api(window, cx)));
        self.follow_api(window, cx);
    }

    /// Starts or stops it as the settings say.
    fn follow_api(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = Some(Settings::get(cx)).filter(|s| s.api).map(|s| s.api_port);
        if wanted == self.api_port {
            return;
        }
        self.api_port = wanted;
        // the old one lets go of its port first
        self.api = None;
        let Some(port) = wanted else { return cx.set_global(Api::Off) };
        match Server::start(port) {
            Ok((server, mut asked)) => {
                cx.set_global(Api::On { url: server.url.clone(), token: server.token.clone() });
                let task = cx.spawn_in(window, async move |this, cx| {
                    while let Some(ask) = asked.next().await {
                        let Ok(reply) = this.update_in(cx, |this, window, cx| this.answer(&ask.call, window, cx)) else { break };
                        let _ = ask.reply.send(reply);
                    }
                });
                self.api = Some((server, task));
            }
            Err(e) => {
                log::warn!("the local API on port {port}: {e}");
                cx.set_global(Api::Failed(format!("Port {port} tidak bisa dipakai. Ganti api_port di berkas pengaturan, lalu nyalakan lagi")));
            }
        }
    }

    /// The old token stops working at once.
    pub(super) fn renew_api_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((server, _)) = &self.api else { return };
        match api::new_token(&server.url) {
            Ok(_) => {
                self.api_port = None;
                self.follow_api(window, cx);
                notice::say("Token API diganti", crate::sound::Tone::Save, cx);
            }
            Err(e) => self.toast("Ganti token", e.to_string(), true, cx),
        }
    }

    /// By its number, its name, or "aktif".
    fn called(&self, name: &str, cx: &App) -> Result<Entity<EditorTab>, Reply> {
        if name == "aktif" {
            return self.active_tab(cx).ok_or_else(|| bad(404, "Tidak ada tab teks yang aktif"));
        }
        let mut own = self.tabs.iter().filter(|t| !t.read(cx).is_copy());
        if let Ok(id) = name.parse::<u64>()
            && let Some(tab) = own.clone().find(|t| t.entity_id().as_u64() == id)
        {
            return Ok(tab.clone());
        }
        let first = own.find(|t| t.read(cx).title().as_ref() == name).ok_or_else(|| bad(404, format!("Tab \"{name}\" tidak ada. Lihat GET /tab")))?;
        match own.any(|t| t.read(cx).title().as_ref() == name) {
            true => Err(bad(409, format!("Ada beberapa tab bernama \"{name}\". Pakai nomor id dari GET /tab"))),
            false => Ok(first.clone()),
        }
    }

    fn describe(&self, tab: &Entity<EditorTab>, cx: &App) -> Value {
        let t = tab.read(cx);
        json!({
            "id": tab.entity_id().as_u64(),
            "nama": t.title().as_ref(),
            "berkas": t.path().map(|p| p.display().to_string()),
            "aktif": self.active_tab(cx).is_some_and(|a| a == *tab),
            "terkunci": t.is_locked(),
            "belum_disimpan": t.is_dirty(),
            "baris": t.state.read(cx).text().lines_len(),
        })
    }

    pub(crate) fn answer(&mut self, call: &Call, window: &mut Window, cx: &mut Context<Self>) -> Reply {
        self.try_answer(call, window, cx).unwrap_or_else(|reply| reply)
    }

    fn try_answer(&mut self, call: &Call, window: &mut Window, cx: &mut Context<Self>) -> Result<Reply, Reply> {
        let text_of = |tab: &Entity<EditorTab>, cx: &App| tab.read(cx).state.read(cx).text().to_string();
        let sign_of = |tab: &Entity<EditorTab>, cx: &App| tab.read(cx).note_sign().ok_or_else(|| bad(422, "Akun hanya ada di teks biasa dan Markdown"));
        let write = |tab: &Entity<EditorTab>, old: &str, new: &str, window: &mut Window, cx: &mut Context<Self>| {
            if tab.read(cx).is_locked() {
                return Err(bad(423, "Tab ini dikunci"));
            }
            if let Some((range, text)) = api::difference(old, new) {
                tab.update(cx, |t, cx| t.edit_from_outside(range, text, window, cx));
            }
            Ok(())
        };
        let path: Vec<&str> = call.path.iter().map(String::as_str).collect();
        match (call.method.as_str(), path.as_slice()) {
            ("GET", ["tab"]) => {
                let all: Vec<Value> = self.tabs.iter().filter(|t| !t.read(cx).is_copy()).map(|t| self.describe(t, cx)).collect();
                Ok(good(json!({ "tab": all })))
            }
            ("POST", ["tab"]) => {
                let text = call.body["teks"].as_str().unwrap_or("").replace("\r\n", "\n");
                let before = self.active_tab(cx).and_then(|t| self.place_of(t.entity_id(), cx));
                self.new_tab(window, cx);
                let tab = self.active_tab(cx).ok_or_else(|| bad(500, "Tab tidak bisa dibuat"))?;
                tab.update(cx, |t, cx| {
                    if let Some(name) = call.body["nama"].as_str() {
                        t.rename(name.trim().chars().take(120).collect(), cx);
                    }
                    t.fill(text, window, cx);
                });
                // whoever is typing stays where they are
                if call.body["tampilkan"] != true
                    && let Some((pane, item)) = before
                {
                    self.panes.update(cx, |p, cx| p.select_tab(pane, item, window, cx));
                }
                notice::tell("Tab baru dari API", cx);
                Ok(good(self.describe(&tab, cx)))
            }
            ("GET", ["tab", name]) => {
                let tab = self.called(name, cx)?;
                let mut body = self.describe(&tab, cx);
                body["teks"] = text_of(&tab, cx).into();
                Ok(good(body))
            }
            ("PUT", ["tab", name]) => {
                let tab = self.called(name, cx)?;
                let new = call.text("teks")?.replace("\r\n", "\n");
                write(&tab, &text_of(&tab, cx), &new, window, cx)?;
                notice::tell(format!("{} diubah lewat API", tab.read(cx).title()), cx);
                Ok(good(self.describe(&tab, cx)))
            }
            ("POST", ["tab", name, "tambah"]) => {
                let tab = self.called(name, cx)?;
                let (old, more) = (text_of(&tab, cx), call.text("teks")?.replace("\r\n", "\n"));
                let gap = if old.is_empty() || old.ends_with('\n') { "" } else { "\n" };
                write(&tab, &old, &format!("{old}{gap}{more}"), window, cx)?;
                notice::tell(format!("{} ditambah lewat API", tab.read(cx).title()), cx);
                Ok(good(self.describe(&tab, cx)))
            }
            ("POST", ["tab", name, "alat"]) => {
                let tab = self.called(name, cx)?;
                let old = text_of(&tab, cx);
                let new = api::work(call, &old)?;
                write(&tab, &old, &new, window, cx)?;
                notice::tell(format!("{} diubah lewat API", tab.read(cx).title()), cx);
                Ok(good(self.describe(&tab, cx)))
            }
            ("GET", ["akun", name]) => {
                let tab = self.called(name, cx)?;
                let sign = sign_of(&tab, cx)?;
                Ok(good(api::tally(&text_of(&tab, cx), sign)))
            }
            ("POST", ["akun", name, "ambil"]) => {
                let tab = self.called(name, cx)?;
                let sign = sign_of(&tab, cx)?;
                let most = match &call.body["jumlah"] {
                    Value::Null => 1,
                    n => n.as_u64().filter(|n| (1..=TAKEN_MAX).contains(n)).ok_or_else(|| bad(400, format!("\"jumlah\" harus 1 sampai {TAKEN_MAX}")))?,
                };
                let old = text_of(&tab, cx);
                let (answer, new) = api::take(&old, sign, most as usize).ok_or_else(|| bad(404, "Tidak ada akun yang belum ditandai"))?;
                write(&tab, &old, &new, window, cx)?;
                notice::tell(format!("Akun diambil lewat API, sisa {}", answer["sisa"]), cx);
                Ok(good(answer))
            }
            ("POST", ["akun", name, "tandai"]) => {
                let tab = self.called(name, cx)?;
                let sign = sign_of(&tab, cx)?;
                let old = text_of(&tab, cx);
                let (count, new) = api::mark(&old, sign, call.text("email")?, call.text("status")?)?;
                if count == 0 {
                    return Err(bad(404, "Akun itu tidak ada di tab ini"));
                }
                write(&tab, &old, &new, window, cx)?;
                notice::tell("Akun ditandai lewat API", cx);
                Ok(good(json!({ "ditandai": count })))
            }
            _ => Err(bad(404, "Alamat atau metode tidak dikenal. Lihat docs/api.md")),
        }
    }
}
