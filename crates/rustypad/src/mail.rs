//! Throwaway addresses at WaroengMail: made a few at a time, watched together for the codes that arrive. The list holds
//! the keys to the inboxes, so its file opens only for this Windows user.

use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::*;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::history::now;
use crate::notice;
use crate::sound::Tone;

pub const COUNTS: [usize; 5] = [1, 2, 3, 5, 10];
/// How long an address is watched before it has to be asked again.
pub const WATCH: u64 = 15 * 60_000;
const EVERY: Duration = Duration::from_secs(4);
const MOST: usize = 100;
const LETTERS: usize = 20;

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Letter {
    pub id: String,
    pub from: String,
    pub subject: String,
    #[serde(rename = "receivedAt")]
    pub at: u64,
    pub code: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Address {
    pub email: String,
    pub token: String,
    pub made: u64,
    pub until: u64,
    /// The newest first.
    pub letters: Vec<Letter>,
}

impl Address {
    pub fn waiting(&self) -> bool {
        self.until > now()
    }

    /// The newest letter with a code, else the newest.
    pub fn best(&self) -> Option<&Letter> {
        self.letters.iter().find(|l| l.code.is_some()).or(self.letters.first())
    }

    pub fn code(&self) -> Option<&str> {
        self.best()?.code.as_deref()
    }

    /// Takes in what the inbox holds and returns what wasn't known.
    fn receive(&mut self, mut got: Vec<Letter>) -> Vec<Letter> {
        got.sort_by_key(|l| std::cmp::Reverse(l.at));
        got.truncate(LETTERS);
        let new = got.iter().filter(|l| self.letters.iter().all(|k| k.id != l.id)).cloned().collect();
        self.letters = got;
        new
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    /// Empty is a different one for each address.
    pub domain: Option<String>,
    pub copy: bool,
    pub addresses: Vec<Address>,
}

/// A whole letter, to be read.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Full {
    from: String,
    subject: String,
    text_body: Option<String>,
    html_body: Option<String>,
}

impl Full {
    /// As plain text, with the links that only the page had at the end.
    pub fn plain(&self) -> String {
        static GONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<(style|script|head)\b.*?</(style|script|head)\s*>").unwrap());
        static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<(br|/p|/div|/tr|/h[1-6]|/li)\b[^>]*>").unwrap());
        static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
        static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)href\s*=\s*["'](https?://[^"']+)["']"#).unwrap());
        let html = self.html_body.as_deref().unwrap_or_default();
        let body = match self.text_body.as_deref().filter(|t| !t.trim().is_empty()) {
            Some(text) => text.to_string(),
            None => {
                let text = GONE.replace_all(html, "");
                let text = text.replace(['\r', '\n'], " ");
                unescape(&TAG.replace_all(&BREAK.replace_all(&text, "\n"), ""))
            }
        };
        let mut lines: Vec<&str> = Vec::new();
        for line in body.lines().map(str::trim) {
            if !line.is_empty() || lines.last().is_some_and(|l| !l.is_empty()) {
                lines.push(line);
            }
        }
        let mut out = format!("{}\nDari: {}\n\n{}", self.subject, self.from, lines.join("\n").trim_end());
        let mut links: Vec<String> = Vec::new();
        for link in LINK.captures_iter(html).map(|c| unescape(&c[1])) {
            if !links.contains(&link) && !out.contains(&link) && links.len() < 15 {
                links.push(link);
            }
        }
        if !links.is_empty() {
            out += &format!("\n\nTautan:\n{}", links.join("\n"));
        }
        out + "\n"
    }
}

fn unescape(text: &str) -> String {
    text.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

/// One line for each address, with its code behind a bar once it has one.
pub fn lines(addresses: &[Address]) -> String {
    addresses.iter().map(|a| a.code().map_or_else(|| a.email.clone(), |c| format!("{}|{c}", a.email)) + "\n").collect()
}

pub struct Desk {
    pub book: Book,
    pub domains: Vec<String>,
    pub making: bool,
    pub error: Option<String>,
    /// The file couldn't be read: it is left as it is.
    unreadable: bool,
    loaded: bool,
    watch: Option<Task<()>>,
}

struct Held(Entity<Desk>);
impl Global for Held {}

/// The one list, read from its file when it is first asked for.
pub fn desk(cx: &mut App) -> Entity<Desk> {
    if let Some(held) = cx.try_global::<Held>() {
        return held.0.clone();
    }
    let desk = cx.new(|cx| {
        let job = cx.background_executor().spawn(async { real::load() });
        cx.spawn(async move |this: WeakEntity<Desk>, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.loaded = true;
                match result {
                    Ok(book) => this.book = book,
                    Err(e) => (this.error, this.unreadable) = (Some(e), true),
                }
                this.start(cx);
                cx.notify();
            });
        })
        .detach();
        Desk { book: Book::default(), domains: Vec::new(), making: false, error: None, unreadable: false, loaded: false, watch: None }
    });
    cx.set_global(Held(desk.clone()));
    desk
}

impl Desk {
    pub fn ready(&self) -> bool {
        self.loaded && !self.making && !self.domains.is_empty()
    }

    pub fn keep(&mut self) {
        if !self.unreadable
            && let Err(e) = real::save(&self.book)
        {
            self.error = Some(e);
        }
    }

    /// The domains on offer, and one look into every inbox.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        let job = cx.background_executor().spawn(async { real::domains() });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(domains) => {
                        if this.book.domain.as_ref().is_some_and(|d| !domains.contains(d)) {
                            this.book.domain = None;
                        }
                        this.domains = domains;
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        let all = self.book.addresses.iter().map(|a| a.token.clone()).collect();
        cx.spawn(async move |this, cx| Self::look(&this, all, cx).await).detach();
    }

    pub fn make(&mut self, count: usize, cx: &mut Context<Self>) {
        if !self.ready() {
            return;
        }
        if self.book.addresses.len() + count > MOST {
            self.error = Some(format!("Daftarnya sudah penuh ({MOST} alamat). Hapus yang tidak dipakai dulu."));
            return cx.notify();
        }
        (self.making, self.error) = (true, None);
        let start = now() as usize;
        let wanted: Vec<String> =
            (0..count).map(|i| self.book.domain.clone().unwrap_or_else(|| self.domains[start.wrapping_add(i) % self.domains.len()].clone())).collect();
        let job = cx.background_executor().spawn(async move { real::make(&wanted) });
        cx.spawn(async move |this, cx| {
            let (made, error) = job.await;
            let _ = this.update(cx, |this, cx| {
                this.making = false;
                this.error = error;
                if !made.is_empty() {
                    notice::say(format!("{} email dibuat", made.len()), Tone::Save, cx);
                    this.book.addresses.splice(0..0, made);
                    this.keep();
                    this.start(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn wait_again(&mut self, token: &str, cx: &mut Context<Self>) {
        if let Some(a) = self.book.addresses.iter_mut().find(|a| a.token == token) {
            a.until = now() + WATCH;
            self.keep();
            self.start(cx);
            cx.notify();
        }
    }

    pub fn forget(&mut self, token: Option<&str>, cx: &mut Context<Self>) {
        self.book.addresses.retain(|a| token.is_some_and(|t| a.token != t));
        self.keep();
        cx.notify();
    }

    /// Looks every few seconds for as long as an address waits, also with the popup closed.
    fn start(&mut self, cx: &mut Context<Self>) {
        if self.watch.is_some() || !self.book.addresses.iter().any(Address::waiting) {
            return;
        }
        self.watch = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(EVERY).await;
                let waiting = this.update(cx, |this, cx| {
                    let all: Vec<_> = this.book.addresses.iter().filter(|a| a.waiting()).map(|a| a.token.clone()).collect();
                    if all.is_empty() {
                        this.watch = None;
                        cx.notify();
                    }
                    all
                });
                match waiting {
                    Ok(all) if !all.is_empty() => Self::look(&this, all, cx).await,
                    _ => return,
                }
            }
        }));
    }

    async fn look(this: &WeakEntity<Self>, tokens: Vec<String>, cx: &mut AsyncApp) {
        if tokens.is_empty() {
            return;
        }
        let got = cx.background_executor().spawn(async move { real::look(&tokens) }).await;
        let _ = this.update(cx, |this, cx| {
            const LOST: &str = "WaroengMail tidak bisa dihubungi. Dicoba lagi terus.";
            if got.iter().all(|(_, r)| r.is_err()) {
                this.error = Some(LOST.into());
            } else if this.error.as_deref() == Some(LOST) {
                this.error = None;
            }
            let mut fresh = Vec::new();
            for (token, letters) in got {
                if let (Ok(letters), Some(a)) = (letters, this.book.addresses.iter_mut().find(|a| a.token == token)) {
                    fresh.extend(a.receive(letters).into_iter().map(|l| (a.email.clone(), l)));
                }
            }
            if !fresh.is_empty() {
                this.keep();
                this.arrived(&fresh, cx);
            }
            cx.notify();
        });
    }

    fn arrived(&mut self, fresh: &[(String, Letter)], cx: &mut Context<Self>) {
        let (email, letter) = fresh.iter().filter(|(_, l)| l.code.is_some()).max_by_key(|(_, l)| l.at).unwrap_or(&fresh[0]);
        match &letter.code {
            Some(code) => {
                if self.book.copy {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                }
                let done = if self.book.copy { " disalin" } else { "" };
                notice::say(format!("Kode {code}{done} untuk {email}"), Tone::Take, cx);
            }
            None => notice::say(format!("Email masuk di {email}"), Tone::Take, cx),
        }
    }
}

pub fn read(token: &str, id: &str) -> Result<Full, String> {
    real::read(token, id)
}

#[cfg(windows)]
mod real {
    use std::path::PathBuf;
    use std::time::Duration;

    use serde::Deserialize;
    use serde::de::DeserializeOwned;

    use super::{Address, Book, Full, Letter, WATCH, now};
    use crate::share::{Way, guard};

    const SERVICE: &str = "https://waroengmail.com";

    fn file() -> PathBuf {
        inal_ui::paths::data_dir().join("email.dat")
    }

    pub fn load() -> Result<Book, String> {
        match std::fs::read(file()) {
            Ok(data) => {
                let data = guard(&data, Way::Unlock).map_err(|e| format!("email.dat tidak bisa dibuka: {e}"))?;
                serde_json::from_slice(&data).map_err(|_| "email.dat rusak".into())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Book::default()),
            Err(e) => Err(format!("email.dat tidak bisa dibaca: {e}")),
        }
    }

    pub fn save(book: &Book) -> Result<(), String> {
        let data = serde_json::to_vec(book).map_err(|e| e.to_string())?;
        let data = guard(&data, Way::Lock).map_err(|e| e.to_string())?;
        let new = file().with_extension("tmp");
        std::fs::create_dir_all(inal_ui::paths::data_dir())
            .and_then(|()| std::fs::write(&new, data))
            .and_then(|()| std::fs::rename(&new, file()))
            .map_err(|e| format!("Daftar email gagal disimpan: {e}"))
    }

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).max_redirects(0).user_agent("RustyPad").build().into()
    }

    fn say(e: ureq::Error) -> String {
        match e {
            ureq::Error::StatusCode(404) => "Email ini sudah tidak ada di WaroengMail.".into(),
            ureq::Error::StatusCode(429) => "Terlalu banyak email dibuat. Tunggu satu menit.".into(),
            ureq::Error::StatusCode(code) => format!("WaroengMail menjawab dengan kesalahan {code}. Coba lagi nanti."),
            e => format!("WaroengMail tidak bisa dihubungi. Cek koneksi internet. ({e})"),
        }
    }

    fn take<T: DeserializeOwned>(answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<T, String> {
        let text = answer.map_err(say)?.body_mut().read_to_string().map_err(say)?;
        serde_json::from_str(&text).map_err(|_| "Jawaban WaroengMail tidak dikenali".into())
    }

    /// The service's own domains that receive right now. Those of others may stop at any time.
    pub fn domains() -> Result<Vec<String>, String> {
        #[derive(Deserialize)]
        struct Domain {
            name: String,
            #[serde(default)]
            community: bool,
            #[serde(default)]
            live: Option<bool>,
        }
        #[derive(Deserialize)]
        struct Answer {
            details: Vec<Domain>,
        }
        let answer: Answer = take(agent().get(format!("{SERVICE}/api/domains")).call())?;
        Ok(answer.details.into_iter().filter(|d| !d.community && d.live != Some(false)).map(|d| d.name).collect())
    }

    /// Those that could be made, and what went wrong with the rest.
    pub fn make(domains: &[String]) -> (Vec<Address>, Option<String>) {
        #[derive(Deserialize)]
        struct Made {
            email: String,
            token: String,
        }
        let (agent, mut all) = (agent(), Vec::new());
        for domain in domains {
            let body = serde_json::json!({ "domain": domain }).to_string();
            match take::<Made>(agent.post(format!("{SERVICE}/api/addresses")).header("Content-Type", "application/json").send(body)) {
                Ok(m) => all.push(Address { email: m.email, token: m.token, made: now(), until: now() + WATCH, letters: Vec::new() }),
                Err(e) => return (all, Some(e)),
            }
        }
        (all, None)
    }

    pub fn look(tokens: &[String]) -> Vec<(String, Result<Vec<Letter>, String>)> {
        #[derive(Deserialize)]
        struct Inbox {
            messages: Vec<Letter>,
        }
        let agent = agent();
        let ask = |token: &String| {
            // (an address that is gone has no letters; only a silent service is a failure)
            let answer = match agent.get(format!("{SERVICE}/api/inbox/{token}")).call() {
                Err(ureq::Error::StatusCode(404)) => Ok(Vec::new()),
                answer => take::<Inbox>(answer).map(|i| i.messages),
            };
            (token.clone(), answer)
        };
        tokens
            .chunks(8)
            .flat_map(|some| std::thread::scope(|s| some.iter().map(|t| s.spawn(move || ask(t))).collect::<Vec<_>>().into_iter().filter_map(|t| t.join().ok()).collect::<Vec<_>>()))
            .collect()
    }

    pub fn read(token: &str, id: &str) -> Result<Full, String> {
        take(agent().get(format!("{SERVICE}/api/inbox/{token}/{id}")).call())
    }
}

/// Made-up answers for the preview in a browser.
#[cfg(not(windows))]
mod real {
    use super::{Address, Book, Full, Letter, WATCH, now};

    pub fn load() -> Result<Book, String> {
        Ok(Book::default())
    }
    pub fn save(_: &Book) -> Result<(), String> {
        Ok(())
    }
    pub fn domains() -> Result<Vec<String>, String> {
        Ok(["beligmail.id", "meitu.id", "capcutku.id", "shopeebot.com"].map(String::from).to_vec())
    }
    pub fn make(domains: &[String]) -> (Vec<Address>, Option<String>) {
        let at = now();
        let one = |(i, d): (usize, &String)| Address { email: format!("contoh{}@{d}", at % 9_000 + i as u64), token: format!("{}-{i}", at), made: at, until: at + WATCH, letters: Vec::new() };
        (domains.iter().enumerate().map(one).collect(), None)
    }
    pub fn look(tokens: &[String]) -> Vec<(String, Result<Vec<Letter>, String>)> {
        let letter = |token: &String| {
            let (made, i) = token.split_once('-')?;
            let (made, i): (u64, u64) = (made.parse().ok()?, i.parse().ok()?);
            let at = made + 6_000 * (i + 1);
            (now() > at).then(|| Letter { id: token.clone(), from: "CapCut <noreply@contoh.com>".into(), subject: "Kode verifikasi kamu".into(), at, code: (i != 1).then(|| (made % 900_000 + 100_000).to_string()) })
        };
        tokens.iter().map(|t| (t.clone(), Ok(letter(t).into_iter().collect()))).collect()
    }
    pub fn read(_: &str, _: &str) -> Result<Full, String> {
        Ok(Full { from: "CapCut".into(), subject: "Aktifkan akun".into(), html_body: Some("<p>Klik untuk aktif</p><a href=\"https://contoh.com/a\">Aktif</a>".into()), text_body: None })
    }
}

#[cfg(test)]
mod tests {
    use super::{Address, Full, Letter, lines};
    #[cfg(windows)]
    use super::real;

    fn letter(id: &str, at: u64, code: Option<&str>) -> Letter {
        Letter { id: id.into(), at, code: code.map(Into::into), ..Letter::default() }
    }

    #[test]
    fn tells_new_letters_from_known_ones() {
        let mut a = Address { email: "a@b.id".into(), ..Address::default() };
        assert_eq!(a.receive(vec![letter("1", 10, Some("1111"))]).len(), 1);
        assert!(a.receive(vec![letter("1", 10, Some("1111"))]).is_empty());
        let new = a.receive(vec![letter("1", 10, Some("1111")), letter("2", 20, Some("2222")), letter("3", 30, None)]);
        assert_eq!(new.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["3", "2"]);
        // the newest code, although a letter without one came after it
        assert_eq!(a.code(), Some("2222"));
        let none = Address { email: "c@d.id".into(), ..Address::default() };
        assert_eq!(lines(&[a, none]), "a@b.id|2222\nc@d.id\n");
    }

    #[test]
    fn reads_what_the_service_sends() {
        let l: Letter = serde_json::from_str(r#"{"id":"x","from":"A","subject":"B","receivedAt":5,"hasAttachments":false,"preview":"p","code":null}"#).unwrap();
        assert_eq!((l.at, l.code), (5, None));
        let f: Full = serde_json::from_str(
            r#"{"from":"A","subject":"B","textBody":"","htmlBody":"<head><title>x</title></head><header>Hai</header><p>Satu&amp;dua</p><style>p{}</style><a href=\"https://a.b/c?d=1&amp;e=2\">Buka</a>"}"#,
        )
        .unwrap();
        assert_eq!(f.plain(), "B\nDari: A\n\nHaiSatu&dua\nBuka\n\nTautan:\nhttps://a.b/c?d=1&e=2\n");
    }

    /// The real service: makes an address and looks into it.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn live_mail() {
        let domains = real::domains().unwrap();
        let (made, error) = real::make(&domains[..1]);
        assert_eq!((made.len(), error), (1, None));
        assert_eq!(real::look(&[made[0].token.clone()])[0].1, Ok(Vec::new()));
    }
}
