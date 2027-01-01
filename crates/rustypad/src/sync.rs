//! Keeping the notes in step between computers through an account. Everything is locked here before it is sent: the
//! service knows the email address, the sizes and the times, never a text or the password.
//!
//! A round first takes what is new at the service, then sends what changed here. `Known` is the version both sides last
//! agreed on; a note changed on both sides since is kept twice, never overwritten.

// (the browser preview only shows the popup)
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::clips::Quick;
use crate::document::Format;

pub const ADDRESS: &str = "https://waroengmail.com/t";
/// The two items that are not notes.
pub const QUICK: &str = "teks-cepat";
pub const SETTINGS: &str = "pengaturan";
/// Locked and written as letters it has to fit in one row of the service's database.
pub const MAX_BODY: usize = 1_080_000;
pub const SHORTEST_PASSWORD: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub text: String,
    pub number: usize,
    pub name: Option<String>,
    pub language: Option<String>,
    pub format: Option<Format>,
    pub pinned: bool,
    pub color: Option<usize>,
    pub locked: bool,
}

impl Note {
    pub fn title(&self) -> String {
        self.name.clone().unwrap_or_else(|| format!("Tanpa judul {}", self.number))
    }

    pub fn body(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn read(body: &str) -> Option<Note> {
        serde_json::from_str(body).ok()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    pub rev: u64,
    pub hash: String,
    /// The note became a file here: it stays on the other computers and is not followed here any more.
    pub left: bool,
    /// Closed here, and the service has not heard of it yet.
    pub dropped: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub address: String,
    pub email: String,
    /// Empty: signed out. What was agreed on is kept for the next time.
    pub token: String,
    /// The notes' key, as letters.
    pub key: String,
    /// Tells this account's key from another's after it was forgotten.
    pub mark: String,
    pub device: String,
    /// What of the service's changes was seen.
    pub since: u64,
    /// When both sides were last the same.
    pub last: u64,
    pub notes: bool,
    pub quick: bool,
    pub settings: bool,
    pub known: BTreeMap<String, Known>,
}

impl Default for Account {
    fn default() -> Self {
        Self {
            address: ADDRESS.into(),
            email: String::new(),
            token: String::new(),
            key: String::new(),
            mark: String::new(),
            device: String::new(),
            since: 0,
            last: 0,
            notes: true,
            quick: true,
            settings: true,
            known: BTreeMap::new(),
        }
    }
}

impl Account {
    pub fn signed_in(&self) -> bool {
        !self.token.is_empty() && !self.key.is_empty()
    }

    pub fn wants(&self, id: &str) -> bool {
        match id {
            QUICK => self.quick,
            SETTINGS => self.settings,
            _ => self.notes,
        }
    }

    /// Something is to be synced again: what was passed over is looked at once more.
    pub fn look_again(&mut self) {
        self.since = 0;
    }

    pub fn sign_out(&mut self) {
        self.token.clear();
        self.key.clear();
    }

    /// Goes on where an earlier sign-in to the same account stopped.
    pub fn resume(&mut self, old: &Account) {
        (self.notes, self.quick, self.settings) = (old.notes, old.quick, old.settings);
        if self.email == old.email && self.mark == old.mark {
            (self.since, self.last, self.known) = (old.since, old.last, old.known.clone());
        }
    }

    /// Notes both sides knew that have no tab here come back: only closing one deletes it.
    pub fn miss(&mut self, here: &[String]) {
        let all = self.known.len();
        self.known.retain(|id, k| k.left || k.dropped || id == QUICK || id == SETTINGS || here.contains(id));
        if self.known.len() != all {
            self.look_again();
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    Offline,
    SignedOut,
    /// Wrong email, password or recovery code.
    Denied,
    /// The other side has a newer version.
    Changed,
    Taken,
    TooBig,
    Full,
    Slow,
    Other(String),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Fault::Offline => "Tidak ada koneksi. Perubahan dikirim begitu internet kembali.",
            Fault::SignedOut => "Sesi di PC ini sudah berakhir. Masuk lagi untuk lanjut sinkron.",
            Fault::Denied => "Email atau password salah.",
            Fault::Changed => "Ada versi yang lebih baru di PC lain.",
            Fault::Taken => "Email ini sudah punya akun. Coba masuk.",
            Fault::TooBig => "Catatannya terlalu besar untuk disinkronkan.",
            Fault::Full => "Ruang akun sudah penuh.",
            Fault::Slow => "Terlalu banyak percobaan. Tunggu sekitar 15 menit, lalu coba lagi.",
            Fault::Other(e) => e,
        })
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Remote {
    pub id: String,
    pub rev: u64,
    pub seq: u64,
    /// 1 when it was deleted.
    #[serde(default)]
    pub deleted: u8,
    #[serde(default)]
    pub data: String,
}

#[derive(Deserialize)]
pub struct Page {
    pub items: Vec<Remote>,
    #[serde(default)]
    pub more: bool,
}

#[derive(Deserialize)]
pub struct Accepted {
    pub rev: u64,
    pub seq: u64,
}

/// The service, or a stand-in for it.
pub trait Server {
    fn pull(&self, since: u64) -> Result<Page, Fault>;
    fn push(&self, id: &str, base: u64, body: &str) -> Result<Accepted, Fault>;
    fn drop(&self, id: &str, base: u64) -> Result<Accepted, Fault>;
    /// The text of an item; `None` when it can't be unlocked.
    fn open(&self, item: &Remote) -> Option<String>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    New(Item),
    /// `was`: the hash of what stood here when the round began. Something else there now was typed meanwhile.
    Replace { item: Item, was: String },
    Close { id: String, was: String },
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub changes: Vec<Change>,
    pub fault: Option<Fault>,
    /// The service was asked.
    pub asked: bool,
    pub sent: usize,
    /// Too big, or no room left.
    pub left_out: Vec<(String, Fault)>,
    /// Kept twice.
    pub doubled: usize,
}

pub fn new_id() -> String {
    format!("c-{}", random_hex())
}

/// What joins two lists of quick texts: the service's first, then those only this computer has.
fn joined(theirs: &str, ours: &str) -> Option<String> {
    let mut all: Vec<Quick> = serde_json::from_str(theirs).ok()?;
    for quick in serde_json::from_str::<Vec<Quick>>(ours).ok()? {
        if !all.contains(&quick) {
            all.push(quick);
        }
    }
    serde_json::to_string(&all).ok()
}

struct Mine {
    hash: String,
    body: String,
}

/// One item of the service, held against what is here.
fn take(server: &dyn Server, account: &mut Account, mine: &mut BTreeMap<String, Mine>, doubles: &mut Vec<Item>, item: &Remote) {
    let id = item.id.as_str();
    let known = account.known.get(id).cloned();
    if !account.wants(id) || known.as_ref().is_some_and(|k| k.rev == item.rev) {
        return;
    }
    if known.as_ref().is_some_and(|k| k.left) {
        account.known.entry(id.into()).and_modify(|k| k.rev = item.rev);
        return;
    }
    let agreed = |hash: &str| Known { rev: item.rev, hash: hash.into(), ..Default::default() };
    let here = mine.get(id).map(|m| (m.hash.clone(), m.body.clone()));
    let untouched = here.as_ref().zip(known.as_ref()).is_some_and(|((hash, _), k)| *hash == k.hash);
    if item.deleted != 0 {
        if here.is_none() || untouched {
            mine.remove(id);
            account.known.remove(id);
        } else {
            // changed here since: the change brings it back
            account.known.insert(id.into(), agreed(""));
        }
        return;
    }
    let Some(body) = server.open(item) else {
        log::warn!("an item of the service can't be unlocked");
        return;
    };
    let hash = hash(&body);
    let theirs = Mine { hash: hash.clone(), body: body.clone() };
    let Some((our_hash, our_body)) = here else {
        let empty = id != QUICK && id != SETTINGS && Note::read(&body).is_none_or(|n| n.text.is_empty());
        if empty {
            account.known.remove(id);
        } else {
            mine.insert(id.into(), theirs);
            account.known.insert(id.into(), agreed(&hash));
        }
        return;
    };
    if our_hash == hash || untouched {
        mine.insert(id.into(), theirs);
        account.known.insert(id.into(), agreed(&hash));
        return;
    }
    match id {
        // a computer that joins takes the account's settings; later the newest change wins
        SETTINGS if known.is_none() => {
            mine.insert(id.into(), theirs);
            account.known.insert(id.into(), agreed(&hash));
        }
        SETTINGS => drop(account.known.insert(id.into(), agreed(""))),
        QUICK => {
            let body = joined(&body, &our_body).unwrap_or(body);
            mine.insert(id.into(), Mine { hash: self::hash(&body), body });
            account.known.insert(id.into(), agreed(&hash));
        }
        _ => {
            account.known.insert(id.into(), agreed(""));
            let (Some(mut theirs), Some(ours)) = (Note::read(&body), Note::read(&our_body)) else { return };
            if theirs.text != ours.text && !theirs.text.is_empty() {
                theirs.name = Some(format!("{} (dari PC lain)", theirs.title()));
                theirs.locked = false;
                doubles.push(Item { id: new_id(), body: theirs.body() });
            }
        }
    }
}

/// Brings both sides together. `ask`: also look for news when nothing changed here. What it changed in `account` goes
/// with the outcome: both are kept, or neither.
pub fn round(server: &dyn Server, account: &mut Account, locals: Vec<Item>, ask: bool) -> Outcome {
    let mut out = Outcome::default();
    let mut mine: BTreeMap<String, Mine> = locals.into_iter().filter(|i| account.wants(&i.id)).map(|i| (i.id, Mine { hash: hash(&i.body), body: i.body })).collect();
    let before: BTreeMap<String, String> = mine.iter().map(|(id, m)| (id.clone(), m.hash.clone())).collect();
    let differs = |account: &Account, id: &str, m: &Mine| account.known.get(id).is_none_or(|k| !k.left && k.hash != m.hash);
    let news = |account: &Account, mine: &BTreeMap<String, Mine>| account.known.values().any(|k| k.dropped) || mine.iter().any(|(id, m)| m.body.len() <= MAX_BODY && differs(account, id, m));
    if !ask && !news(account, &mine) {
        return out;
    }
    out.asked = true;
    out.fault = (|| {
        for _ in 0..4 {
            let mut doubles = Vec::new();
            loop {
                let page = match server.pull(account.since) {
                    Ok(page) => page,
                    Err(e) => return Some(e),
                };
                for item in &page.items {
                    take(server, account, &mut mine, &mut doubles, item);
                    account.since = account.since.max(item.seq);
                }
                if !page.more || page.items.is_empty() {
                    break;
                }
            }
            let mut again = false;
            // the other computer's version is safe under its new name before ours takes its place
            out.doubled += doubles.len();
            let first: Vec<String> = doubles.iter().map(|d| d.id.clone()).collect();
            mine.extend(doubles.into_iter().map(|d| (d.id, Mine { hash: hash(&d.body), body: d.body })));
            let rest = mine.keys().filter(|id| !first.contains(id)).cloned().collect::<Vec<_>>();
            out.left_out.clear();
            for id in first.iter().chain(&rest) {
                let m = &mine[id];
                if !differs(account, id, m) {
                    continue;
                }
                if m.body.len() > MAX_BODY {
                    out.left_out.push((id.clone(), Fault::TooBig));
                    continue;
                }
                let base = account.known.get(id).map_or(0, |k| k.rev);
                match server.push(id, base, &m.body) {
                    Ok(done) => {
                        out.sent += 1;
                        account.known.insert(id.clone(), Known { rev: done.rev, hash: m.hash.clone(), ..Default::default() });
                        if done.seq == account.since + 1 {
                            account.since = done.seq;
                        }
                    }
                    Err(Fault::Changed) => again = true,
                    Err(e @ (Fault::TooBig | Fault::Full)) if !first.contains(id) => out.left_out.push((id.clone(), e)),
                    Err(e) => return Some(e),
                }
            }
            let dropped: Vec<(String, u64)> = account.known.iter().filter(|(_, k)| k.dropped).map(|(id, k)| (id.clone(), k.rev)).collect();
            for (id, rev) in dropped {
                match server.drop(&id, rev) {
                    Ok(done) => {
                        account.known.remove(&id);
                        if done.seq == account.since + 1 {
                            account.since = done.seq;
                        }
                    }
                    Err(Fault::Changed) => again = true,
                    Err(e) => return Some(e),
                }
            }
            if !again {
                return None;
            }
        }
        None
    })();
    for (id, m) in &mine {
        let item = || Item { id: id.clone(), body: m.body.clone() };
        match before.get(id) {
            None => out.changes.push(Change::New(item())),
            Some(was) if *was != m.hash => out.changes.push(Change::Replace { item: item(), was: was.clone() }),
            _ => {}
        }
    }
    out.changes.extend(before.into_iter().filter(|(id, _)| !mine.contains_key(id)).map(|(id, was)| Change::Close { id, was }));
    out
}

// ---- what the popup shows --------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
pub struct Device {
    pub id: String,
    pub device: String,
    pub created: u64,
    pub last: u64,
    pub here: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Overview {
    pub created: u64,
    pub items: usize,
    pub bytes: u64,
    pub most: u64,
    pub devices: Vec<Device>,
}

#[derive(Clone, Debug)]
pub struct Trashed {
    pub updated: u64,
    pub note: Note,
}

pub fn clean_email(email: &str) -> Option<String> {
    let email = email.trim().to_lowercase();
    let (name, host) = email.split_once('@')?;
    let good = !name.is_empty() && !host.contains('@') && host.rsplit_once('.').is_some_and(|(a, b)| !a.is_empty() && b.len() >= 2) && !email.contains(char::is_whitespace);
    good.then_some(email)
}

/// 0 (not enough) to 4, for the bar under a new password.
pub fn strength(password: &str) -> usize {
    let letters = password.chars().count();
    if letters < SHORTEST_PASSWORD {
        return usize::from(letters > 0);
    }
    let kinds = [char::is_lowercase as fn(char) -> bool, char::is_uppercase, |c| c.is_ascii_digit(), |c| !c.is_alphanumeric()];
    let kinds = kinds.iter().filter(|k| password.chars().any(**k)).count();
    let distinct = password.chars().collect::<std::collections::BTreeSet<_>>().len();
    if distinct < 5 {
        return 1;
    }
    (1 + usize::from(letters >= 12 || kinds >= 3) + usize::from(letters >= 16 || letters >= 10 && kinds >= 3) + usize::from(letters >= 14 && kinds >= 2)).min(4)
}

pub fn file(dir: &Path) -> PathBuf {
    dir.join("sinkron.dat")
}

pub use side::{change_password, delete_account, hash, kick, load, overview, random_hex, recover, run, save, sign_in, sign_out, sign_up, trash};

#[cfg(windows)]
mod side {
    use std::io;
    use std::path::Path;
    use std::time::Duration;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as B64;
    use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
    use ring::rand::{SecureRandom as _, SystemRandom};
    use ring::{digest, hmac, pbkdf2};
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    use super::{Accepted, Account, Fault, Item, Note, Outcome, Overview, Page, Remote, Server, Trashed};
    use crate::share::{Way, guard};

    const ROUNDS: std::num::NonZeroU32 = std::num::NonZeroU32::new(600_000).unwrap();
    /// For the recovery code: 32 signs, without the ones that look alike.
    const SIGNS: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
    const CODE: usize = 24;

    type Key = [u8; 32];

    fn broken<E>(_: E) -> Fault {
        Fault::Other("Penguncian gagal".into())
    }

    fn random<const N: usize>() -> Result<[u8; N], Fault> {
        let mut bytes = [0; N];
        SystemRandom::new().fill(&mut bytes).map_err(broken)?;
        Ok(bytes)
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn random_hex() -> String {
        hex(&random::<16>().expect("Windows gives random numbers"))
    }

    pub fn hash(text: &str) -> String {
        hex(&digest::digest(&digest::SHA256, text.as_bytes()).as_ref()[..16])
    }

    /// One half signs in, the other locks the notes' key; neither leads to the other.
    struct Pair {
        auth: String,
        lock: Key,
    }

    fn halves(master: &[u8]) -> Pair {
        let key = hmac::Key::new(hmac::HMAC_SHA256, master);
        let mut lock = [0; 32];
        lock.copy_from_slice(hmac::sign(&key, b"kunci").as_ref());
        Pair { auth: B64.encode(hmac::sign(&key, b"masuk")), lock }
    }

    fn from_password(email: &str, password: &str) -> Pair {
        let mut master = [0; 32];
        pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, ROUNDS, format!("rustypad-sinkron:{email}").as_bytes(), password.as_bytes(), &mut master);
        halves(&master)
    }

    /// The code is random enough by itself to do without the slow derivation.
    fn from_code(email: &str, code: &str) -> Pair {
        let code: String = code.to_uppercase().chars().filter(char::is_ascii_alphanumeric).collect();
        halves(digest::digest(&digest::SHA256, format!("rustypad-pulih:{email}:{code}").as_bytes()).as_ref())
    }

    fn new_code() -> Result<String, Fault> {
        let signs: Vec<char> = random::<CODE>()?.iter().map(|b| SIGNS[*b as usize % 32] as char).collect();
        Ok(signs.chunks(6).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
    }

    /// `what` is bound to the text: one item can't be passed off as another.
    fn seal(key: &Key, what: &str, text: &[u8]) -> Result<String, Fault> {
        let iv = random::<NONCE_LEN>()?;
        let mut data = text.to_vec();
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).map_err(broken)?);
        key.seal_in_place_append_tag(Nonce::assume_unique_for_key(iv), Aad::from(what.as_bytes()), &mut data).map_err(broken)?;
        data.splice(0..0, iv);
        Ok(B64.encode(data))
    }

    fn unseal(key: &Key, what: &str, data: &str) -> Option<Vec<u8>> {
        let data = B64.decode(data).ok()?;
        let (iv, locked) = data.split_at_checked(NONCE_LEN)?;
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?);
        let mut locked = locked.to_vec();
        let open = key.open_in_place(Nonce::try_assume_unique_for_key(iv).ok()?, Aad::from(what.as_bytes()), &mut locked).ok()?;
        Some(open.to_vec())
    }

    const KEY_NAME: &str = "kunci-catatan";

    fn unwrap(lock: &Key, data: &str) -> Result<Key, Fault> {
        unseal(lock, KEY_NAME, data).and_then(|k| k.try_into().ok()).ok_or_else(|| Fault::Other("Kunci akun tidak bisa dibuka".into()))
    }

    // ---- the file ------------------------------------------------------------------------------------------------------

    /// Only this Windows user can read it.
    pub fn load(path: &Path) -> Option<Account> {
        let data = guard(&std::fs::read(path).ok()?, Way::Unlock).inspect_err(|e| log::warn!("sinkron.dat: {e}")).ok()?;
        toml::from_str(&String::from_utf8_lossy(&data)).inspect_err(|e| log::warn!("sinkron.dat: {}", e.message())).ok()
    }

    pub fn save(path: &Path, account: &Account) -> io::Result<()> {
        let text = toml::to_string(account).map_err(io::Error::other)?;
        inal_ui::paths::write_atomic(path, &guard(text.as_bytes(), Way::Lock)?)
    }

    // ---- the service ---------------------------------------------------------------------------------------------------

    struct Line {
        agent: ureq::Agent,
        address: String,
        token: String,
    }

    impl Line {
        fn new(address: &str, token: &str) -> Self {
            let config = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(40))).timeout_connect(Some(Duration::from_secs(8))).max_redirects(0).http_status_as_error(false);
            Self { agent: config.build().into(), address: format!("{address}/api/akun"), token: token.into() }
        }

        fn ask<T: DeserializeOwned>(&self, method: &str, path: &str, body: Option<&Value>) -> Result<T, Fault> {
            let (url, token) = (format!("{}/{path}", self.address), format!("Bearer {}", self.token));
            let answer = match body {
                Some(body) => {
                    let request = if method == "PUT" { self.agent.put(&url) } else { self.agent.post(&url) };
                    request.header("Authorization", &token).header("Content-Type", "application/json").send(body.to_string().as_bytes())
                }
                None if method == "DELETE" => self.agent.delete(&url).header("Authorization", &token).call(),
                None => self.agent.get(&url).header("Authorization", &token).call(),
            };
            let mut answer = answer.map_err(|e| {
                log::info!("the sync service: {e}");
                Fault::Offline
            })?;
            let status = answer.status().as_u16();
            let text = answer.body_mut().with_config().limit(40_000_000).read_to_string().map_err(|_| Fault::Offline)?;
            if (200..300).contains(&status) {
                return serde_json::from_str(&text).map_err(|_| Fault::Other("Jawaban layanan tidak dikenali".into()));
            }
            let word = serde_json::from_str::<Value>(&text).ok().and_then(|v| Some(v.get("error")?.as_str()?.to_string())).unwrap_or_default();
            Err(match word.as_str() {
                "signed_out" => Fault::SignedOut,
                "denied" => Fault::Denied,
                "changed" => Fault::Changed,
                "taken" => Fault::Taken,
                "too_big" => Fault::TooBig,
                "full" => Fault::Full,
                "slow_down" => Fault::Slow,
                _ => Fault::Other(format!("Layanan menjawab dengan kesalahan {status}. Coba lagi nanti.")),
            })
        }
    }

    struct Real {
        line: Line,
        key: Key,
    }

    impl Real {
        fn new(account: &Account) -> Result<Self, Fault> {
            let key = B64.decode(&account.key).ok().and_then(|k| k.try_into().ok()).ok_or(Fault::SignedOut)?;
            Ok(Self { line: Line::new(&account.address, &account.token), key })
        }
    }

    impl Server for Real {
        fn pull(&self, since: u64) -> Result<Page, Fault> {
            self.line.ask("GET", &format!("catatan?since={since}"), None)
        }

        fn push(&self, id: &str, base: u64, body: &str) -> Result<Accepted, Fault> {
            self.line.ask("PUT", &format!("catatan/{id}"), Some(&json!({ "base": base, "data": seal(&self.key, id, body.as_bytes())? })))
        }

        fn drop(&self, id: &str, base: u64) -> Result<Accepted, Fault> {
            self.line.ask("DELETE", &format!("catatan/{id}?base={base}"), None)
        }

        fn open(&self, item: &Remote) -> Option<String> {
            String::from_utf8(unseal(&self.key, &item.id, &item.data)?).ok()
        }
    }

    pub fn run(account: &mut Account, locals: Vec<Item>, ask: bool) -> Outcome {
        match Real::new(account) {
            Ok(server) => super::round(&server, account, locals, ask),
            Err(fault) => Outcome { fault: Some(fault), ..Default::default() },
        }
    }

    // ---- the account ---------------------------------------------------------------------------------------------------

    fn device() -> String {
        std::env::var("COMPUTERNAME").ok().filter(|n| !n.is_empty()).unwrap_or_else(|| "PC Windows".into())
    }

    fn signed_in(address: &str, email: &str, token: String, key: &Key) -> Account {
        let key = B64.encode(key);
        Account { address: address.into(), email: email.into(), token, mark: hash(&key), key, device: device(), ..Default::default() }
    }

    #[derive(serde::Deserialize)]
    struct Entry {
        token: String,
        #[serde(default)]
        wrapped: String,
    }

    /// The account and its recovery code, which is shown once and kept nowhere.
    pub fn sign_up(address: &str, email: &str, password: &str) -> Result<(Account, String), Fault> {
        let (key, code) = (random::<32>()?, new_code()?);
        let (by_password, by_code) = (from_password(email, password), from_code(email, &code));
        let body = json!({
            "email": email, "device": device(),
            "auth": by_password.auth, "wrapped": seal(&by_password.lock, KEY_NAME, &key)?,
            "recovery_auth": by_code.auth, "recovery_wrapped": seal(&by_code.lock, KEY_NAME, &key)?,
        });
        let entry: Entry = Line::new(address, "").ask("POST", "daftar", Some(&body))?;
        Ok((signed_in(address, email, entry.token, &key), code))
    }

    pub fn sign_in(address: &str, email: &str, password: &str) -> Result<Account, Fault> {
        let pair = from_password(email, password);
        let entry: Entry = Line::new(address, "").ask("POST", "masuk", Some(&json!({ "email": email, "auth": pair.auth, "device": device() })))?;
        Ok(signed_in(address, email, entry.token, &unwrap(&pair.lock, &entry.wrapped)?))
    }

    pub fn recover(address: &str, email: &str, code: &str, password: &str) -> Result<Account, Fault> {
        #[derive(serde::Deserialize)]
        struct Held {
            recovery_wrapped: String,
        }
        let (line, old) = (Line::new(address, ""), from_code(email, code));
        let held: Held = line.ask("POST", "pulihkan", Some(&json!({ "email": email, "recovery_auth": old.auth })))?;
        let key = unwrap(&old.lock, &held.recovery_wrapped)?;
        let new = from_password(email, password);
        let body = json!({ "email": email, "device": device(), "recovery_auth": old.auth, "auth": new.auth, "wrapped": seal(&new.lock, KEY_NAME, &key)? });
        let entry: Entry = line.ask("POST", "pulihkan", Some(&body))?;
        Ok(signed_in(address, email, entry.token, &key))
    }

    fn line_of(account: &Account) -> Line {
        Line::new(&account.address, &account.token)
    }

    pub fn change_password(account: &Account, old: &str, new: &str) -> Result<(), Fault> {
        let key = Real::new(account)?.key;
        let (old, new) = (from_password(&account.email, old), from_password(&account.email, new));
        line_of(account).ask::<Value>("POST", "sandi", Some(&json!({ "auth": old.auth, "new_auth": new.auth, "wrapped": seal(&new.lock, KEY_NAME, &key)? }))).map(|_| ())
    }

    pub fn delete_account(account: &Account, password: &str) -> Result<(), Fault> {
        line_of(account).ask::<Value>("POST", "hapus", Some(&json!({ "auth": from_password(&account.email, password).auth }))).map(|_| ())
    }

    pub fn sign_out(account: &Account) -> Result<(), Fault> {
        line_of(account).ask::<Value>("POST", "keluar", Some(&json!({}))).map(|_| ())
    }

    pub fn overview(account: &Account) -> Result<Overview, Fault> {
        line_of(account).ask("GET", "saya", None)
    }

    pub fn kick(account: &Account, device: &str) -> Result<(), Fault> {
        line_of(account).ask::<Value>("DELETE", &format!("perangkat/{device}"), None).map(|_| ())
    }

    pub fn trash(account: &Account) -> Result<Vec<Trashed>, Fault> {
        #[derive(serde::Deserialize)]
        struct Old {
            id: String,
            updated: u64,
            data: String,
        }
        #[derive(serde::Deserialize)]
        struct Bin {
            items: Vec<Old>,
        }
        let key = Real::new(account)?.key;
        let bin: Bin = line_of(account).ask("GET", "sampah", None)?;
        let read = |old: Old| {
            let note = Note::read(&String::from_utf8(unseal(&key, &old.id, &old.data)?).ok()?)?;
            (!note.text.trim().is_empty()).then_some(Trashed { updated: old.updated, note })
        };
        Ok(bin.items.into_iter().filter_map(read).collect())
    }

    #[cfg(test)]
    mod tests {
        use super::{from_code, from_password, new_code, seal, unseal};

        #[test]
        fn a_locked_text_opens_with_its_key_and_name_only() {
            let (key, other) = ([7; 32], [8; 32]);
            let locked = seal(&key, "c-1", b"rahasia").unwrap();
            assert_eq!(unseal(&key, "c-1", &locked).unwrap(), b"rahasia");
            assert!(unseal(&key, "c-2", &locked).is_none() && unseal(&other, "c-1", &locked).is_none());
            assert!(unseal(&key, "c-1", "AAAA").is_none());
        }

        #[test]
        fn the_code_is_read_as_people_type_it() {
            let code = new_code().unwrap();
            assert_eq!(code.len(), 27);
            let typed = format!(" {} ", code.to_lowercase().replace('-', " "));
            assert_eq!(from_code("a@b.id", &typed).auth, from_code("a@b.id", &code).auth);
            assert_ne!(from_code("c@b.id", &code).auth, from_code("a@b.id", &code).auth);
        }

        #[test]
        fn what_signs_in_does_not_unlock() {
            use base64::Engine as _;
            let pair = from_password("a@b.id", "password panjang");
            assert_ne!(super::B64.decode(pair.auth).unwrap(), pair.lock);
        }
    }
}

/// The browser preview has no service: an account to look at.
#[cfg(not(windows))]
mod side {
    use std::path::Path;

    use super::{Account, Device, Fault, Item, Note, Outcome, Overview, Trashed};

    const HOUR: u64 = 3_600_000;

    fn demo(email: &str) -> Account {
        Account { email: email.into(), token: "contoh".into(), key: "contoh".into(), device: "PC ini".into(), last: crate::history::now(), ..Default::default() }
    }

    pub fn random_hex() -> String {
        crate::session::new_id()
    }

    pub fn hash(text: &str) -> String {
        use std::hash::{DefaultHasher, Hash as _, Hasher as _};
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        format!("{:x}", hasher.finish())
    }

    pub fn load(_: &Path) -> Option<Account> {
        None
    }
    pub fn save(_: &Path, _: &Account) -> std::io::Result<()> {
        Ok(())
    }
    pub fn run(_: &mut Account, _: Vec<Item>, _: bool) -> Outcome {
        Outcome { asked: true, ..Default::default() }
    }
    pub fn sign_up(_: &str, email: &str, _: &str) -> Result<(Account, String), Fault> {
        Ok((demo(email), "CONTOH-K7M2QX-9RTVBN-4HJWPZ".into()))
    }
    pub fn sign_in(_: &str, email: &str, password: &str) -> Result<Account, Fault> {
        if password == "salah" { Err(Fault::Denied) } else { Ok(demo(email)) }
    }
    pub fn recover(_: &str, email: &str, _: &str, _: &str) -> Result<Account, Fault> {
        Ok(demo(email))
    }
    pub fn change_password(_: &Account, _: &str, _: &str) -> Result<(), Fault> {
        Ok(())
    }
    pub fn delete_account(_: &Account, _: &str) -> Result<(), Fault> {
        Ok(())
    }
    pub fn sign_out(_: &Account) -> Result<(), Fault> {
        Ok(())
    }
    pub fn overview(_: &Account) -> Result<Overview, Fault> {
        let now = crate::history::now();
        let device = |id: &str, name: &str, last, here| Device { id: id.into(), device: name.into(), created: now - 90 * HOUR, last, here };
        Ok(Overview { created: now - 90 * HOUR, items: 14, bytes: 2_340_000, most: 30_000_000, devices: vec![device("1", "PC-KANTOR", now, true), device("2", "LAPTOP-RUMAH", now - 5 * HOUR, false)] })
    }
    pub fn kick(_: &Account, _: &str) -> Result<(), Fault> {
        Ok(())
    }
    pub fn trash(_: &Account) -> Result<Vec<Trashed>, Fault> {
        let now = crate::history::now();
        let note = |ago, name: &str, text: &str| Trashed { updated: now - ago * HOUR, note: Note { name: Some(name.into()), text: text.into(), ..Default::default() } };
        Ok(vec![note(2, "Daftar belanja", "kopi 2\ngula 1\nteh 4"), note(30, "Ide konten", "video pendek soal catatan")])
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::{Accepted, Account, Change, Fault, Item, Known, Note, Outcome, Page, QUICK, Remote, SETTINGS, Server, clean_email, round, strength};

    /// The service's rules, in memory and in the clear.
    #[derive(Default)]
    struct Fake {
        seq: RefCell<u64>,
        items: RefCell<BTreeMap<String, Remote>>,
        offline: RefCell<bool>,
    }

    impl Fake {
        fn put(&self, id: &str, base: u64, data: &str, deleted: u8) -> Result<Accepted, Fault> {
            if *self.offline.borrow() {
                return Err(Fault::Offline);
            }
            *self.seq.borrow_mut() += 1;
            let (seq, mut items) = (*self.seq.borrow(), self.items.borrow_mut());
            if items.get(id).is_some_and(|i| i.rev != base || deleted == 1 && i.deleted == 1) {
                return Err(Fault::Changed);
            }
            items.insert(id.into(), Remote { id: id.into(), rev: base + 1, seq, deleted, data: data.into() });
            Ok(Accepted { rev: base + 1, seq })
        }
    }

    impl Server for Fake {
        fn pull(&self, since: u64) -> Result<Page, Fault> {
            if *self.offline.borrow() {
                return Err(Fault::Offline);
            }
            let mut items: Vec<Remote> = self.items.borrow().values().filter(|i| i.seq > since).cloned().collect();
            items.sort_by_key(|i| i.seq);
            let more = items.len() > 2;
            items.truncate(2);
            Ok(Page { items, more })
        }
        fn push(&self, id: &str, base: u64, body: &str) -> Result<Accepted, Fault> {
            self.put(id, base, body, 0)
        }
        fn drop(&self, id: &str, base: u64) -> Result<Accepted, Fault> {
            self.put(id, base, "", 1)
        }
        fn open(&self, item: &Remote) -> Option<String> {
            Some(item.data.clone())
        }
    }

    /// A computer: its account and its notes.
    #[derive(Default)]
    struct Pc {
        account: Account,
        notes: BTreeMap<String, String>,
    }

    impl Pc {
        fn sync(&mut self, server: &Fake) -> Outcome {
            let locals = self.notes.iter().map(|(id, body)| Item { id: id.clone(), body: body.clone() }).collect();
            let out = round(server, &mut self.account, locals, true);
            for change in &out.changes {
                match change {
                    Change::New(item) | Change::Replace { item, .. } => drop(self.notes.insert(item.id.clone(), item.body.clone())),
                    Change::Close { id, .. } => drop(self.notes.remove(id)),
                }
            }
            out
        }
        fn write(&mut self, id: &str, text: &str) {
            self.notes.insert(id.into(), Note { text: text.into(), number: 1, ..Default::default() }.body());
        }
        fn close(&mut self, id: &str) {
            self.notes.remove(id);
            self.account.known.get_mut(id).unwrap().dropped = true;
        }
        fn texts(&self) -> Vec<String> {
            let mut all: Vec<String> = self.notes.values().map(|b| Note::read(b).unwrap().text).collect();
            all.sort();
            all
        }
    }

    #[test]
    fn notes_travel_both_ways_and_rest() {
        let (server, mut a, mut b) = (Fake::default(), Pc::default(), Pc::default());
        for i in 0..5 {
            a.write(&format!("c-{i}"), &format!("catatan {i}"));
        }
        assert_eq!(a.sync(&server).sent, 5);
        assert_eq!(b.sync(&server).changes.len(), 5);
        b.write("c-3", "diubah");
        b.sync(&server);
        a.sync(&server);
        assert_eq!(a.texts(), b.texts());
        assert!(a.texts().contains(&"diubah".to_string()));
        for pc in [&mut a, &mut b] {
            let out = pc.sync(&server);
            assert!(out.sent == 0 && out.changes.is_empty());
        }
        let out = round(&server, &mut a.account.clone(), a.notes.iter().map(|(id, body)| Item { id: id.clone(), body: body.clone() }).collect(), false);
        assert!(!out.asked, "nothing changed: the service is left alone");
    }

    #[test]
    fn a_note_changed_on_both_sides_is_kept_twice() {
        let (server, mut a, mut b) = (Fake::default(), Pc::default(), Pc::default());
        a.write("c-1", "asal");
        a.sync(&server);
        b.sync(&server);
        a.write("c-1", "versi a");
        b.write("c-1", "versi b");
        a.sync(&server);
        assert_eq!(b.sync(&server).doubled, 1);
        a.sync(&server);
        assert_eq!(a.texts(), ["versi a", "versi b"]);
        assert_eq!(b.texts(), a.texts());
        assert!(b.notes.values().any(|n| n.contains("(dari PC lain)")));
        assert_eq!(b.sync(&server).doubled + a.sync(&server).doubled, 0);
    }

    #[test]
    fn closing_deletes_everywhere_but_a_newer_change_wins() {
        let (server, mut a, mut b) = (Fake::default(), Pc::default(), Pc::default());
        a.write("c-1", "satu");
        a.write("c-2", "dua");
        a.sync(&server);
        b.sync(&server);
        a.close("c-1");
        a.close("c-2");
        b.write("c-2", "dua, lebih baru");
        b.sync(&server);
        a.sync(&server);
        b.sync(&server);
        assert_eq!(a.texts(), ["dua, lebih baru"]);
        assert_eq!(b.texts(), a.texts());
        // and the other way round: deleted there, changed here
        a.close("c-2");
        a.sync(&server);
        b.write("c-2", "hidup lagi");
        b.sync(&server);
        a.sync(&server);
        assert_eq!(a.texts(), ["hidup lagi"]);
    }

    #[test]
    fn without_a_connection_nothing_is_lost() {
        let (server, mut a, mut b) = (Fake::default(), Pc::default(), Pc::default());
        *server.offline.borrow_mut() = true;
        a.write("c-1", "ditulis di kereta");
        assert_eq!(a.sync(&server).fault, Some(Fault::Offline));
        *server.offline.borrow_mut() = false;
        assert_eq!(a.sync(&server).fault, None);
        b.sync(&server);
        assert_eq!(b.texts(), ["ditulis di kereta"]);
    }

    #[test]
    fn a_note_that_became_a_file_stays_elsewhere() {
        let (server, mut a, mut b) = (Fake::default(), Pc::default(), Pc::default());
        a.write("c-1", "satu");
        a.sync(&server);
        b.sync(&server);
        a.notes.remove("c-1");
        a.account.known.get_mut("c-1").unwrap().left = true;
        b.write("c-1", "satu lagi");
        b.sync(&server);
        assert!(a.sync(&server).changes.is_empty());
        assert_eq!(b.sync(&server).changes.len(), 0);
        assert_eq!(b.texts(), ["satu lagi"]);
    }

    #[test]
    fn a_note_that_got_lost_here_comes_back() {
        let (server, mut a) = (Fake::default(), Pc::default());
        a.write("c-1", "satu");
        a.sync(&server);
        a.notes.clear();
        a.account.miss(&[]);
        a.sync(&server);
        assert_eq!(a.texts(), ["satu"]);
    }

    #[test]
    fn a_computer_that_joins_takes_the_settings_and_adds_its_quick_texts() {
        let (server, mut a, mut b) = (Fake::default(), Pc::default(), Pc::default());
        let quick = |names: &[&str]| format!("[{}]", names.iter().map(|n| format!(r#"{{"nama":"{n}","isi":"x"}}"#)).collect::<Vec<_>>().join(","));
        a.notes.extend([(SETTINGS.to_string(), "gelap".to_string()), (QUICK.to_string(), quick(&["salam"]))]);
        b.notes.extend([(SETTINGS.to_string(), "terang".to_string()), (QUICK.to_string(), quick(&["alamat"]))]);
        a.sync(&server);
        b.sync(&server);
        a.sync(&server);
        assert_eq!(b.notes[SETTINGS], "gelap");
        assert_eq!(b.notes[QUICK], quick(&["salam", "alamat"]));
        assert_eq!(a.notes, b.notes);
        b.account.settings = false;
        b.notes.insert(SETTINGS.into(), "hitam".into());
        assert_eq!(b.sync(&server).sent, 0, "switched off");
    }

    #[test]
    fn the_same_account_goes_on_where_it_stopped() {
        let old = Account { email: "a@b.id".into(), mark: "1".into(), since: 9, known: [("c-1".to_string(), Known::default())].into(), quick: false, ..Default::default() };
        let mut new = Account { email: "a@b.id".into(), mark: "1".into(), ..Default::default() };
        new.resume(&old);
        assert!(new.since == 9 && new.known.len() == 1 && !new.quick);
        let mut other = Account { email: "a@b.id".into(), mark: "2".into(), ..Default::default() };
        other.resume(&old);
        assert!(other.since == 0 && other.known.is_empty());
        assert_eq!(toml::from_str::<Account>(&toml::to_string(&old).unwrap()).unwrap(), old);
    }

    #[test]
    fn emails_and_passwords_are_looked_at() {
        assert_eq!(clean_email("  Andi@Contoh.ID ").as_deref(), Some("andi@contoh.id"));
        assert!(["", "andi", "andi@", "andi@contoh", "a b@contoh.id", "a@b@c.id"].iter().all(|e| clean_email(e).is_none()));
        assert!(strength("") == 0 && strength("pendek") == 1 && strength("aaaaaaaaaaaaaaaa") == 1);
        assert!(strength("kopisusu") < strength("kopi susu gula aren") && strength("Kopi-Susu-Gula-77") == 4);
    }
}
