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
const SERVICE: &str = "https://waroengmail.com";
/// Letters of an address whose text is looked through for a link, the newest.
const SEARCHED: usize = 3;
const LETTERS: usize = 20;
/// Domains come and go: how old the list may be, and how soon to ask again after a failure.
const FRESH: u64 = 10 * 60_000;
const RETRY: u64 = 60_000;
/// As many addresses of a text are looked into at once.
const AT_ONCE: usize = 20;

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Letter {
    pub id: String,
    pub from: String,
    pub subject: String,
    #[serde(rename = "receivedAt")]
    pub at: u64,
    pub code: Option<String>,
    /// Where the letter wants a click, once its whole text was looked through.
    pub link: Option<String>,
    pub searched: bool,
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

    pub fn link(&self) -> Option<&str> {
        self.letters.iter().find_map(|l| l.link.as_deref())
    }

    /// The inbox on the service's page, with the letters as they were sent.
    pub fn page(&self) -> String {
        format!("{SERVICE}/{}", self.email)
    }

    /// Takes in what the inbox holds and returns what wasn't known.
    fn receive(&mut self, mut got: Vec<Letter>) -> Vec<Letter> {
        got.sort_by_key(|l| std::cmp::Reverse(l.at));
        got.truncate(LETTERS);
        let new = got.iter().filter(|l| self.letters.iter().all(|k| k.id != l.id)).cloned().collect();
        for letter in &mut got {
            if let Some(known) = self.letters.iter_mut().find(|k| k.id == letter.id) {
                (letter.link, letter.searched) = (known.link.take(), known.searched);
            }
        }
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
    /// Every domain that receives, as the service last told.
    pub known: Vec<String>,
    pub addresses: Vec<Address>,
}

/// A domain the service receives for.
pub struct Domain {
    pub name: String,
    /// Someone else's: it may stop at any time, so new addresses aren't made there.
    pub community: bool,
}

/// The addresses in a text, whatever their domain.
pub fn addresses_in(text: &str) -> Vec<String> {
    static EMAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+").unwrap());
    let mut all: Vec<String> = Vec::new();
    for found in EMAIL.find_iter(text) {
        let email = found.as_str().to_lowercase();
        if !all.contains(&email) {
            all.push(email);
        }
    }
    all
}

/// A whole letter.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Full {
    text_body: Option<String>,
    html_body: Option<String>,
}

impl Full {
    /// The link that verifies, activates or signs in: told by its words, never guessed.
    pub fn link(&self) -> Option<String> {
        static ANCHOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<a\b[^>]*?\bhref\s*=\s*["'](https?://[^"'\s]+)["'][^>]*>(.*?)</a\s*>"#).unwrap());
        static ALT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\balt\s*=\s*["']([^"']*)"#).unwrap());
        static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
        static PLAIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https?://[^\s<>"'\])]+"#).unwrap());
        const VERIFY: [&str; 9] = ["verif", "confirm", "konfirmasi", "activat", "aktif", "aktivasi", "validat", "reset", "magic"];
        // (a footer has these too)
        const ENTER: [&str; 9] = ["sign in", "signin", "sign-in", "log in", "login", "masuk", "accept", "terima undangan", "invit"];
        const OTHER: [&str; 12] = ["unsubscribe", "berhenti berlangganan", "privacy", "privasi", "terms", "ketentuan", "help", "bantuan", "support", "faq", "preferences", "apps.apple.com"];
        let has = |text: &str, words: &[&str]| words.iter().any(|w| text.contains(w));
        let html = self.html_body.as_deref().unwrap_or_default();
        let anchors = ANCHOR.captures_iter(html).map(|c| {
            let alt = ALT.captures_iter(&c[2]).map(|a| a[1].to_string()).collect::<Vec<_>>().join(" ");
            (unescape(&c[1]), format!("{} {alt}", TAG.replace_all(&c[2], " ")).to_lowercase())
        });
        let plain = PLAIN.find_iter(self.text_body.as_deref().unwrap_or_default()).map(|m| (m.as_str().trim_end_matches(['.', ',']).to_string(), String::new()));
        let mut best: Option<(u8, String)> = None;
        for (url, words) in anchors.chain(plain) {
            let path = url.to_lowercase();
            if has(&words, &OTHER) || (words.trim().is_empty() && has(&path, &OTHER)) {
                continue;
            }
            let score = [(&words, &VERIFY), (&path, &VERIFY), (&words, &ENTER), (&path, &ENTER)].iter().fold(0, |sum, (text, wanted)| 2 * sum + u8::from(has(text, &wanted[..])));
            if score > best.as_ref().map_or(0, |(s, _)| *s) {
                best = Some((score, url));
            }
        }
        best.map(|(_, url)| url)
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
    /// When the domains may be asked for again.
    stale_at: u64,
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
        Desk { book: Book::default(), domains: Vec::new(), making: false, error: None, unreadable: false, loaded: false, watch: None, stale_at: 0 }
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
        self.ask_domains(true, cx);
        let all = self.book.addresses.iter().map(|a| a.token.clone()).collect();
        cx.spawn(async move |this, cx| Self::look(&this, all, cx).await).detach();
    }

    /// Those of `emails` that the service receives for. An old list of domains is asked for anew.
    pub fn ours(&mut self, emails: Vec<String>, cx: &mut Context<Self>) -> Vec<String> {
        if !cfg!(test) && !emails.is_empty() && self.loaded && self.stale_at <= now() {
            self.ask_domains(false, cx);
        }
        let known = &self.book.known;
        emails.into_iter().filter(|e| e.rsplit_once('@').is_some_and(|(_, d)| known.iter().any(|k| k == d))).take(AT_ONCE).collect()
    }

    fn ask_domains(&mut self, aloud: bool, cx: &mut Context<Self>) {
        self.stale_at = now() + RETRY;
        let job = cx.background_executor().spawn(async { real::domains() });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(all) => {
                        this.stale_at = now() + FRESH;
                        let known: Vec<_> = all.iter().map(|d| d.name.clone()).collect();
                        let domains: Vec<_> = all.into_iter().filter(|d| !d.community).map(|d| d.name).collect();
                        if this.book.known != known {
                            this.book.known = known;
                            this.keep();
                        }
                        if this.book.domain.as_ref().is_some_and(|d| !domains.contains(d)) {
                            this.book.domain = None;
                        }
                        this.domains = domains;
                    }
                    Err(e) if aloud => this.error = Some(e),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Puts addresses of a text on top of the list and looks for their codes.
    pub fn check(&mut self, emails: Vec<String>, cx: &mut Context<Self>) {
        if !self.loaded || self.making || emails.is_empty() {
            return;
        }
        let (mut top, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.book.addresses).into_iter().partition(|a| emails.contains(&a.email));
        for a in &mut top {
            a.until = now() + WATCH;
        }
        let new: Vec<String> = emails.into_iter().filter(|e| top.iter().all(|a| a.email != *e)).collect();
        self.book.addresses = top.into_iter().chain(rest).collect();
        if new.is_empty() {
            self.keep();
            self.start(cx);
        } else if self.has_room(new.len()) {
            self.take_in(cx.background_executor().spawn(async move { real::claim(&new) }), false, cx);
        }
        cx.notify();
    }

    fn has_room(&mut self, count: usize) -> bool {
        let fits = self.book.addresses.len() + count <= MOST;
        if !fits {
            self.error = Some(format!("Daftarnya sudah penuh ({MOST} alamat). Hapus yang tidak dipakai dulu."));
        }
        fits
    }

    pub fn make(&mut self, count: usize, cx: &mut Context<Self>) {
        if !self.ready() {
            return;
        }
        if !self.has_room(count) {
            return cx.notify();
        }
        let start = now() as usize;
        let wanted: Vec<String> =
            (0..count).map(|i| self.book.domain.clone().unwrap_or_else(|| self.domains[start.wrapping_add(i) % self.domains.len()].clone())).collect();
        self.take_in(cx.background_executor().spawn(async move { real::make(&wanted) }), true, cx);
    }

    fn take_in(&mut self, job: Task<(Vec<Address>, Option<String>)>, new: bool, cx: &mut Context<Self>) {
        (self.making, self.error) = (true, None);
        cx.spawn(async move |this, cx| {
            let (made, error) = job.await;
            let _ = this.update(cx, |this, cx| {
                this.making = false;
                this.error = error;
                if !made.is_empty() {
                    if new {
                        notice::say(format!("{} email dibuat", made.len()), Tone::Save, cx);
                    }
                    let tokens = made.iter().map(|a| a.token.clone()).collect();
                    this.book.addresses.splice(0..0, made);
                    this.keep();
                    this.start(cx);
                    if !new {
                        cx.spawn(async move |this, cx| Self::look(&this, tokens, cx).await).detach();
                    }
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
        Self::search(this, cx).await;
    }

    /// Looks through the new letters for what has to be clicked.
    async fn search(this: &WeakEntity<Self>, cx: &mut AsyncApp) {
        let wanted = this.read_with(cx, |this, _| {
            let of = |a: &Address| a.letters.iter().take(SEARCHED).filter(|l| !l.searched).map(|l| (a.token.clone(), l.id.clone())).collect::<Vec<_>>();
            this.book.addresses.iter().flat_map(of).take(AT_ONCE).collect::<Vec<_>>()
        });
        let Ok(wanted) = wanted else { return };
        if wanted.is_empty() {
            return;
        }
        let job = cx.background_executor().spawn(async move {
            wanted.into_iter().filter_map(|(token, id)| real::read(&token, &id).ok().map(|full| (token, id, full.link()))).collect::<Vec<_>>()
        });
        let found = job.await;
        let _ = this.update(cx, |this, cx| {
            for (token, id, link) in found {
                let letters = this.book.addresses.iter_mut().filter(|a| a.token == token).flat_map(|a| &mut a.letters);
                for letter in letters.filter(|l| l.id == id) {
                    (letter.link, letter.searched) = (link.clone(), true);
                }
            }
            this.keep();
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

#[cfg(windows)]
mod real {
    use std::path::PathBuf;
    use std::time::Duration;

    use serde::Deserialize;
    use serde::de::DeserializeOwned;

    use super::{Address, Book, Domain, Full, Letter, SERVICE, WATCH, now};
    use crate::share::{Way, guard};

    fn file() -> PathBuf {
        inal_ui::paths::data_dir().join("email.dat")
    }

    pub fn load() -> Result<Book, String> {
        if cfg!(test) {
            return Ok(Book::default());
        }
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
            ureq::Error::StatusCode(400) => "WaroengMail menolak alamatnya: domainnya sudah tidak aktif, atau namanya tidak bisa dipakai.".into(),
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

    /// The domains that receive right now.
    pub fn domains() -> Result<Vec<Domain>, String> {
        #[derive(Deserialize)]
        struct Told {
            name: String,
            #[serde(default)]
            community: bool,
            #[serde(default)]
            live: Option<bool>,
        }
        #[derive(Deserialize)]
        struct Answer {
            details: Vec<Told>,
        }
        let answer: Answer = take(agent().get(format!("{SERVICE}/api/domains")).call())?;
        Ok(answer.details.into_iter().filter(|d| d.live != Some(false)).map(|d| Domain { name: d.name.to_lowercase(), community: d.community }).collect())
    }

    /// Those that could be made, and what went wrong with the rest.
    pub fn make(domains: &[String]) -> (Vec<Address>, Option<String>) {
        post(domains.iter().map(|d| serde_json::json!({ "domain": d })))
    }

    /// Opens the inboxes of addresses that have a name already. One the service didn't know is made and receives from now on.
    pub fn claim(emails: &[String]) -> (Vec<Address>, Option<String>) {
        post(emails.iter().filter_map(|e| e.rsplit_once('@')).map(|(name, domain)| serde_json::json!({ "domain": domain, "localPart": name })))
    }

    fn post(bodies: impl Iterator<Item = serde_json::Value>) -> (Vec<Address>, Option<String>) {
        #[derive(Deserialize)]
        struct Made {
            email: String,
            token: String,
        }
        let (agent, mut all, mut error) = (agent(), Vec::new(), None);
        for body in bodies {
            match take::<Made>(agent.post(format!("{SERVICE}/api/addresses")).header("Content-Type", "application/json").send(body.to_string())) {
                Ok(m) => all.push(Address { email: m.email, token: m.token, made: now(), until: now() + WATCH, letters: Vec::new() }),
                Err(e) => error = Some(e),
            }
        }
        (all, error)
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
    use super::{Address, Book, Domain, Full, Letter, WATCH, now};

    pub fn load() -> Result<Book, String> {
        Ok(Book::default())
    }
    pub fn save(_: &Book) -> Result<(), String> {
        Ok(())
    }
    pub fn claim(emails: &[String]) -> (Vec<Address>, Option<String>) {
        let (mut all, _) = make(emails);
        for (a, email) in all.iter_mut().zip(emails) {
            a.email = email.clone();
        }
        (all, None)
    }
    pub fn domains() -> Result<Vec<Domain>, String> {
        Ok(["contoh.com", "contoh.id", "contoh.net"].map(|d| Domain { name: d.into(), community: false }).into())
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
            (now() > at).then(|| Letter { id: token.clone(), from: "CapCut <noreply@contoh.com>".into(), subject: "Kode verifikasi kamu".into(), at, code: (i != 1).then(|| (made % 900_000 + 100_000).to_string()), ..Letter::default() })
        };
        tokens.iter().map(|t| (t.clone(), Ok(letter(t).into_iter().collect()))).collect()
    }
    pub fn read(_: &str, _: &str) -> Result<Full, String> {
        Ok(Full { html_body: Some("<a href=\"https://contoh.com/verify?a=1\">Verifikasi email</a>".into()), text_body: None })
    }
}

#[cfg(test)]
mod tests {
    use super::{Address, Full, Letter, addresses_in, lines};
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
    fn finds_addresses() {
        assert_eq!(addresses_in("Satu@Beli.id|sandi@1\nsatu@beli.id dua.b@c.web.id, x+y@d.id."), ["satu@beli.id", "dua.b@c.web.id", "x+y@d.id"]);
    }

    #[test]
    fn reads_what_the_service_sends() {
        let l: Letter = serde_json::from_str(r#"{"id":"x","from":"A","subject":"B","receivedAt":5,"hasAttachments":false,"preview":"p","code":null}"#).unwrap();
        assert_eq!((l.at, l.code), (5, None));
    }

    #[test]
    fn finds_the_link_to_click() {
        let html = |html: &str| Full { html_body: Some(html.into()), text_body: None }.link();
        let page = r#"<a href="https://a.id/"><img alt="Logo"></a><a href="https://a.id/help/login">Bantuan</a>
            <a class="b" href='https://click.a.id/x?u=1&amp;v=2'><b>Verifikasi
            email</b></a><a href="https://a.id/login">Masuk</a><a href="https://a.id/unsubscribe?confirm=1">Unsubscribe</a>"#;
        assert_eq!(html(page).as_deref(), Some("https://click.a.id/x?u=1&v=2"));
        assert_eq!(html(r#"<a href="https://a.id/promo">Lihat promo</a>"#), None);
        assert_eq!(html(r#"<a href="javascript:verify()">Verify</a>"#), None);
        let text = Full { html_body: None, text_body: Some("Buka https://a.id/promo lalu https://a.id/verify?t=9.".into()) };
        assert_eq!(text.link().as_deref(), Some("https://a.id/verify?t=9"));
    }

    #[test]
    fn a_link_stays_with_its_letter() {
        let mut a = Address::default();
        a.receive(vec![letter("1", 10, None)]);
        (a.letters[0].link, a.letters[0].searched) = (Some("https://a.id/v".into()), true);
        a.receive(vec![letter("2", 20, Some("2222")), letter("1", 10, None)]);
        assert_eq!((a.link(), a.letters[1].searched, a.letters[0].searched), (Some("https://a.id/v"), true, false));
    }

    /// The real service: makes an address and looks into it.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn live_mail() {
        let domains = real::domains().unwrap();
        let (made, error) = real::make(&[domains[0].name.clone()]);
        assert_eq!((made.len(), error), (1, None));
        // asked for by name it is the same inbox
        let (again, error) = real::claim(&[made[0].email.clone()]);
        assert_eq!((&again[0].token, error), (&made[0].token, None));
        assert_eq!(real::look(&[made[0].token.clone()])[0].1, Ok(Vec::new()));
    }
}
