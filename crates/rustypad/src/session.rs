//! Unsaved text outlives the window: a second after a change it is on disk (`unsaved/` in the data folder), and the next
//! start brings it back, after a crash or a power cut too. `state.toml` says which tab each text belongs to.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui_kit::component::input::Rope;
use web_time::{SystemTime, UNIX_EPOCH};

use crate::document::{self, Loaded, OpenError};
use crate::state::{SavedTab, State};

/// Name, colour and text of each.
const SAMPLES: [(&str, Option<usize>, &str); 3] = [
    (
        "Rilis.md",
        None,
        "# Rencana rilis\n\nTarget **Jumat**, jam 10.00 WIB.\n\n- [x] Mode tabel untuk teks berkolom\n- [x] Sinkron antar PC, isi dikunci dulu\n- [ ] Uji di laptop kantor\n- [ ] Kirim installer ke tim\n\n## Catatan\n\nCtrl+F untuk mencari, Ctrl+Shift+P untuk semua perintah.\nhttps://github.com/muhrifqie/rustypad\n",
    ),
    (
        "Akun tim",
        Some(3),
        "email|sandi|paket\nandi@contoh.id|melati-27|Pro //sudah digunakan\nbudi@contoh.id|hujan-sore-4|Basic\ncitra@contoh.id|kopi-tubruk-9|Pro //aktif\ndewi@contoh.id|langit-biru-3|Pro //mati\neka@contoh.id|sepeda-tua-8|Basic\nfajar@contoh.id|rumah-kayu-5|Pro //aktif\n",
    ),
    (
        "salam.rs",
        None,
        "use std::collections::HashMap;\n\n/// Counts how often each word appears.\nfn count(text: &str) -> HashMap<&str, usize> {\n    let mut words = HashMap::new();\n    for word in text.split_whitespace() {\n        *words.entry(word).or_insert(0) += 1;\n    }\n    words\n}\n\nfn main() {\n    let found = count(\"kopi gula kopi susu\");\n    println!(\"kopi: {}\", found[\"kopi\"]);\n}\n",
    ),
];

pub struct Session {
    dir: PathBuf,
    /// What the last run left.
    pub state: State,
    /// The number of the newest snapshot on disk: one that was overtaken is not written.
    written: Arc<Mutex<u64>>,
    next: u64,
}

pub struct Snapshot {
    dir: PathBuf,
    written: Arc<Mutex<u64>>,
    number: u64,
    state: State,
    texts: Vec<(String, Rope)>,
    gone: Vec<String>,
}

/// A tab of the last run, read again.
pub enum Restored {
    File(Loaded),
    /// Text that was not saved, and its file as it is now.
    Unsaved { text: String, on_disk: Option<Loaded> },
}

impl Session {
    pub fn load(dir: PathBuf) -> Self {
        if cfg!(target_family = "wasm") {
            return Self::sample(dir);
        }
        let file = dir.join("state.toml");
        let text = read_patiently(&file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        if toml::from_str::<State>(&text).is_err() {
            let _ = std::fs::copy(&file, dir.join("state.bad.toml"));
        }
        let mut state = State::parse(&text);
        // a text no tab claims (the power went between the two writes, or state.toml is damaged) gets a tab of its own
        for id in texts_in(&dir) {
            if !state.tabs.iter().any(|t| t.unsaved.as_ref() == Some(&id)) {
                state.tabs.push(SavedTab { unsaved: Some(id), ..Default::default() });
            }
        }
        Self { dir, state, written: Arc::default(), next: 1 }
    }

    /// The browser preview has no files: a few texts to play with.
    fn sample(dir: PathBuf) -> Self {
        let tabs = SAMPLES.iter().enumerate().map(|(i, (name, color, _))| SavedTab { name: Some((*name).into()), color: *color, number: i + 1, unsaved: Some(i.to_string()), language: [Some("markdown"), None, Some("rust")][i].map(Into::into), ..Default::default() });
        Self { dir, state: State { tabs: tabs.collect(), ..Default::default() }, written: Arc::default(), next: 1 }
    }

    pub fn dir(&self) -> PathBuf {
        self.dir.clone()
    }

    /// Everything to write, for `Snapshot::write` on any thread.
    pub fn snapshot(&mut self, texts: Vec<(String, Rope)>, gone: Vec<String>) -> Snapshot {
        let number = self.next;
        self.next += 1;
        Snapshot { dir: self.dir.clone(), written: self.written.clone(), number, state: self.state.clone(), texts, gone }
    }

    pub fn read(&self, tab: &SavedTab) -> impl FnOnce() -> Result<Restored, OpenError> + Send + use<> {
        let (dir, tab) = (self.dir.clone(), tab.clone());
        move || {
            let Some(id) = tab.unsaved else {
                return document::load(&tab.path.unwrap_or_default()).map(Restored::File);
            };
            if cfg!(target_family = "wasm") {
                let text = id.parse().ok().and_then(|i: usize| SAMPLES.get(i)).map_or("", |s| s.2);
                return Ok(Restored::Unsaved { text: text.to_string(), on_disk: None });
            }
            let bytes = read_patiently(&text_file(&dir, &id)).map_err(OpenError::Io)?;
            let text = String::from_utf8_lossy(&bytes).into_owned();
            Ok(Restored::Unsaved { text, on_disk: tab.path.and_then(|p| document::load(&p).ok()) })
        }
    }
}

impl Snapshot {
    pub fn has_texts(&self) -> bool {
        !self.texts.is_empty()
    }

    /// The texts first, then the list that names them, then the texts nobody needs go: stopped at any point, nothing is
    /// lost.
    pub fn write(self) -> io::Result<()> {
        if cfg!(target_family = "wasm") {
            return Ok(());
        }
        let mut written = self.written.lock().unwrap_or_else(|e| e.into_inner());
        if self.number < *written {
            return Ok(());
        }
        // one that fails does not keep the others from being written
        let mut failed = None;
        for (id, text) in &self.texts {
            if let Err(e) = inal_ui::paths::write_atomic(&text_file(&self.dir, id), text.to_string().as_bytes()) {
                failed.get_or_insert(e);
            }
        }
        let state = toml::to_string_pretty(&self.state).map_err(io::Error::other)?;
        inal_ui::paths::write_atomic(&self.dir.join("state.toml"), state.as_bytes())?;
        *written = self.number;
        for id in &self.gone {
            let _ = std::fs::remove_file(text_file(&self.dir, id));
        }
        failed.map_or(Ok(()), Err)
    }
}

/// A virus scanner or a backup program may hold the file for a moment.
fn read_patiently(path: &Path) -> io::Result<Vec<u8>> {
    for _ in 0..4 {
        match std::fs::read(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(150)),
            done => return done,
        }
    }
    std::fs::read(path)
}

/// A name for a text that no other has.
pub fn new_id() -> String {
    static LAST: Mutex<u128> = Mutex::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    *last = now.max(*last + 1);
    format!("{:x}", *last)
}

fn text_file(dir: &Path, id: &str) -> PathBuf {
    // (state.toml can be edited by hand: a name never leads out of the folder)
    let id: String = id.chars().filter(char::is_ascii_alphanumeric).collect();
    dir.join("unsaved").join(format!("{id}.txt"))
}

fn texts_in(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir.join("unsaved")) else { return Vec::new() };
    let mut ids: Vec<String> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .filter_map(|p| Some(p.file_stem()?.to_str()?.to_string()))
        .collect();
    ids.sort();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rustypad-session-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_text_without_its_list_comes_back() {
        let d = dir("orphan");
        let mut s = Session::load(d.clone());
        s.snapshot(vec![("a1".into(), Rope::from("penting"))], vec![]).write().unwrap();
        std::fs::write(d.join("state.toml"), "rusak = = ").unwrap();
        let s = Session::load(d);
        assert_eq!(s.state.tabs.len(), 1);
        match s.read(&s.state.tabs[0])() {
            Ok(Restored::Unsaved { text, on_disk: None }) => assert_eq!(text, "penting"),
            _ => panic!("the text is lost"),
        }
    }

    #[test]
    fn an_overtaken_snapshot_does_not_win() {
        let d = dir("order");
        let mut s = Session::load(d.clone());
        let old = s.snapshot(vec![], vec!["b2".into()]);
        s.state.active = 7;
        s.snapshot(vec![("b2".into(), Rope::from("x"))], vec![]).write().unwrap();
        old.write().unwrap();
        let s = Session::load(d);
        assert_eq!(s.state.active, 7);
        assert_eq!(s.state.tabs.len(), 1);
    }

    #[test]
    fn a_name_stays_in_the_folder() {
        assert_eq!(text_file(Path::new("d"), "../../x"), Path::new("d").join("unsaved").join("x.txt"));
        assert_ne!(new_id(), new_id());
    }
}
