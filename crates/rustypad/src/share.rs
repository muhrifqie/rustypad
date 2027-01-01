//! Sharing a text by link: it is encrypted here, the service keeps only what it can't read, and the key travels in the
//! link's fragment. The list of links and the right to make them are kept in a file only this Windows user can open.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const MAX_BYTES: usize = 1_400_000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Life {
    /// 0 is without an end, until the link is revoked.
    pub seconds: u32,
    pub once: bool,
}

pub const LIVES: [(Life, &str); 5] = [
    (Life { seconds: 0, once: true }, "Sekali buka"),
    (Life { seconds: 3_600, once: false }, "1 jam"),
    (Life { seconds: 86_400, once: false }, "1 hari"),
    (Life { seconds: 7 * 86_400, once: false }, "7 hari"),
    (Life { seconds: 0, once: false }, "Tanpa batas"),
];

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Link {
    pub id: String,
    pub url: String,
    pub name: String,
    pub lines: usize,
    /// 0 is never.
    pub expires: u64,
    pub once: bool,
    pub password: bool,
    /// A link that opens once was opened.
    #[serde(default)]
    pub used: bool,
    /// When it was made; 0 for links from before this was kept.
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub bytes: usize,
    /// How often it was opened, and when last, as the service last told.
    #[serde(default)]
    pub opens: u32,
    #[serde(default)]
    pub last: u64,
}

/// What the service knows about a link.
#[derive(Deserialize)]
pub struct Seen {
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub opens: u32,
    #[serde(default)]
    pub last: u64,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Book {
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub links: Vec<Link>,
}

impl Book {
    pub fn ready(&self) -> bool {
        // in the clear only to a service on this computer
        let safe = self.address.starts_with("https://") || ["http://localhost:", "http://127.0.0.1:"].iter().any(|a| self.address.starts_with(a));
        safe && !self.token.is_empty()
    }
}

#[derive(Clone)]
pub struct Parcel {
    pub name: String,
    pub text: String,
    pub password: String,
    pub life: Life,
}

fn file() -> PathBuf {
    inal_ui::paths::data_dir().join("berbagi.dat")
}

/// What the service's installer leaves for RustyPad to take in: the address and the token.
fn handed_over() -> PathBuf {
    inal_ui::paths::data_dir().join("berbagi-baru.toml")
}

#[cfg(windows)]
pub use real::{Way, guard, load, make, refresh, revoke, save};

#[cfg(windows)]
mod real {
    use std::io;
    use std::time::Duration;

    use ring::aead::{AES_128_GCM, AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
    use ring::pbkdf2;
    use ring::rand::{SecureRandom as _, SystemRandom};
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};

    use super::{Book, Link, MAX_BYTES, Parcel, Seen, file, handed_over};

    /// The page that opens the link derives the key the same way.
    const ROUNDS: std::num::NonZeroU32 = std::num::NonZeroU32::new(600_000).unwrap();

    const CODE_ROUNDS: std::num::NonZeroU32 = std::num::NonZeroU32::new(200_000).unwrap();
    /// Without the letters that look alike: 0 O I l.
    const CODE: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    const ID: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

    /// The ten letters of a link, 58 random bits.
    fn new_code() -> Result<String, String> {
        let random = SystemRandom::new();
        let mut code = String::new();
        while code.len() < 10 {
            let mut byte = [0];
            random.fill(&mut byte).map_err(|_| "Penguncian gagal".to_string())?;
            // 232 is 4 * 58: above it some letters would come up more often
            if byte[0] < 232 {
                code.push(CODE[byte[0] as usize % 58] as char);
            }
        }
        Ok(code)
    }

    /// The note's name at the service and its key. Neither leads back to the code.
    fn read_code(code: &str) -> (String, [u8; 16]) {
        let mut bytes = [0; 28];
        pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, CODE_ROUNDS, b"rustypad", code.as_bytes(), &mut bytes);
        let id = bytes[..12].iter().map(|b| ID[*b as usize % 62] as char).collect();
        let mut secret = [0; 16];
        secret.copy_from_slice(&bytes[12..]);
        (id, secret)
    }

    #[derive(Clone, Copy)]
    pub enum Way {
        Lock,
        Unlock,
    }

    /// Windows' own encryption for the signed-in user.
    pub fn guard(data: &[u8], way: Way) -> io::Result<Vec<u8>> {
        let given = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() };
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `given` points at `data` for the call and is only read; `out` is allocated by Windows and freed once.
        unsafe {
            match way {
                Way::Lock => CryptProtectData(&given, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out),
                Way::Unlock => CryptUnprotectData(&given, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out),
            }
            .map_err(io::Error::from)?;
            let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(Some(HLOCAL(out.pbData.cast())));
            Ok(result)
        }
    }

    pub fn load() -> Result<Book, String> {
        let mut book = match std::fs::read(file()) {
            Ok(data) => {
                let data = guard(&data, Way::Unlock).map_err(|e| format!("berbagi.dat tidak bisa dibuka: {e}"))?;
                toml::from_str(&String::from_utf8_lossy(&data)).map_err(|_| "berbagi.dat rusak".to_string())?
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Book::default(),
            Err(e) => return Err(format!("berbagi.dat tidak bisa dibaca: {e}")),
        };
        if let Ok(text) = std::fs::read_to_string(handed_over())
            && let Ok(new) = toml::from_str::<Book>(text.trim_start_matches('\u{feff}'))
            && new.ready()
        {
            book.address = new.address.trim_end_matches('/').to_string();
            book.token = new.token;
            save(&book)?;
            let _ = std::fs::remove_file(handed_over());
        }
        let now = crate::history::now();
        book.links.retain(|l| l.expires == 0 || l.expires > now);
        Ok(book)
    }

    pub fn save(book: &Book) -> Result<(), String> {
        let text = toml::to_string(book).map_err(|e| e.to_string())?;
        let data = guard(text.as_bytes(), Way::Lock).map_err(|e| e.to_string())?;
        let new = file().with_extension("tmp");
        std::fs::create_dir_all(inal_ui::paths::data_dir())
            .and_then(|()| std::fs::write(&new, data))
            .and_then(|()| std::fs::rename(&new, file()))
            .map_err(|e| format!("Daftar tautan gagal disimpan: {e}"))
    }

    fn seal(parcel: &Parcel, secret: &[u8; 16]) -> Result<Vec<u8>, String> {
        let broken = |_| "Penguncian gagal".to_string();
        let mut data = serde_json::to_vec(&serde_json::json!({ "name": parcel.name, "text": parcel.text })).map_err(|e| e.to_string())?;
        if data.len() > MAX_BYTES {
            return Err("Teksnya terlalu besar. Batasnya sekitar 1,4 MB, coba bagikan sebagian baris saja.".into());
        }
        let mut iv = [0; 12];
        SystemRandom::new().fill(&mut iv).map_err(broken)?;
        let key = if parcel.password.is_empty() {
            UnboundKey::new(&AES_128_GCM, secret)
        } else {
            let mut key = [0; 32];
            pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, ROUNDS, secret, parcel.password.as_bytes(), &mut key);
            UnboundKey::new(&AES_256_GCM, &key)
        };
        LessSafeKey::new(key.map_err(broken)?).seal_in_place_append_tag(Nonce::assume_unique_for_key(iv), Aad::empty(), &mut data).map_err(broken)?;
        data.splice(0..0, iv);
        Ok(data)
    }

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).max_redirects(0).build().into()
    }

    fn say(e: ureq::Error) -> String {
        match e {
            ureq::Error::StatusCode(401) => "Layanan menolak RustyPad ini. Kode aksesnya perlu dipasang ulang.".into(),
            ureq::Error::StatusCode(413) => "Teksnya terlalu besar untuk layanan.".into(),
            ureq::Error::StatusCode(429) => "Batas harian layanan sudah habis. Coba lagi besok.".into(),
            ureq::Error::StatusCode(code) => format!("Layanan menjawab dengan kesalahan {code}. Coba lagi nanti."),
            e => format!("Layanan tidak bisa dihubungi. Cek koneksi internet. ({e})"),
        }
    }

    #[derive(serde::Deserialize)]
    struct Made {
        id: String,
        #[serde(default)]
        created: u64,
        expires: u64,
    }

    pub fn make(address: &str, token: &str, parcel: &Parcel) -> Result<Link, String> {
        let code = new_code()?;
        let (id, secret) = read_code(&code);
        let data = seal(parcel, &secret)?;
        let (once, password) = (parcel.life.once, !parcel.password.is_empty());
        let url = format!("{address}/api/notes?id={id}&seconds={}&once={}&password={}", parcel.life.seconds, once as u8, password as u8);
        let mut answer = agent()
            .post(&url)
            .header("Authorization", &format!("Bearer {token}"))
            .header("Content-Type", "application/octet-stream")
            .send(&data[..])
            .map_err(say)?;
        let text = answer.body_mut().read_to_string().map_err(say)?;
        let made: Made = serde_json::from_str(&text).map_err(|_| "Jawaban layanan tidak dikenali".to_string())?;
        Ok(Link {
            url: format!("{address}#{code}"),
            id: made.id,
            name: parcel.name.clone(),
            lines: parcel.text.lines().count(),
            expires: made.expires,
            once,
            password,
            used: false,
            created: if made.created > 0 { made.created } else { crate::history::now() },
            bytes: parcel.text.len(),
            opens: 0,
            last: 0,
        })
    }

    pub fn revoke(address: &str, token: &str, id: &str) -> Result<(), String> {
        agent().delete(&format!("{address}/api/notes/{id}")).header("Authorization", &format!("Bearer {token}")).call().map(|_| ()).map_err(say)
    }

    /// What the service knows about each link, `None` for one it no longer has. Links it doesn't answer for are left out.
    pub fn refresh(address: &str, ids: &[String]) -> Vec<(String, Option<Seen>)> {
        let agent = agent();
        let ask = |id: &String| match agent.get(&format!("{address}/api/notes/{id}")).call() {
            Ok(mut answer) => Some((id.clone(), Some(serde_json::from_str(&answer.body_mut().read_to_string().ok()?).ok()?))),
            Err(ureq::Error::StatusCode(404)) => Some((id.clone(), None)),
            Err(_) => None,
        };
        // a few at a time
        ids.chunks(8).flat_map(|some| std::thread::scope(|s| some.iter().map(|id| s.spawn(move || ask(id))).collect::<Vec<_>>().into_iter().filter_map(|t| t.join().ok().flatten()).collect::<Vec<_>>())).collect()
    }
}

#[cfg(not(windows))]
mod absent {
    use super::{Book, Link, Parcel, Seen};

    const ONLY: &str = "Berbagi hanya jalan di aplikasi Windows";

    pub fn load() -> Result<Book, String> {
        let _ = (super::file(), super::handed_over());
        Ok(Book::default())
    }
    pub fn save(_: &Book) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn make(_: &str, _: &str, _: &Parcel) -> Result<Link, String> {
        Err(ONLY.into())
    }
    pub fn revoke(_: &str, _: &str, _: &str) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn refresh(_: &str, _: &[String]) -> Vec<(String, Option<Seen>)> {
        Vec::new()
    }
}

#[cfg(not(windows))]
pub use absent::{load, make, refresh, revoke, save};
