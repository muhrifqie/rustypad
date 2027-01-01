//! What was copied before, and the quick texts that are kept to be used again. The copies are only in memory: they may be
//! passwords.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use gpui_kit::*;
use serde::{Deserialize, Serialize};

const KEPT: usize = 30;
/// A copy above this size is not kept.
const LARGEST: usize = 2_000_000;

#[derive(Default)]
pub struct Clips(VecDeque<SharedString>);

impl Global for Clips {}

impl Clips {
    /// The newest first; the same text only once.
    fn push(&mut self, text: &str) {
        if text.trim().is_empty() || text.len() > LARGEST {
            return;
        }
        self.0.retain(|t| t != text);
        self.0.push_front(text.to_string().into());
        self.0.truncate(KEPT);
    }
}

pub fn keep(text: &str, cx: &mut App) {
    cx.default_global::<Clips>().push(text);
}

pub fn all(cx: &App) -> Vec<SharedString> {
    cx.try_global::<Clips>().map(|c| c.0.iter().cloned().collect()).unwrap_or_default()
}

pub fn forget(cx: &mut App) {
    cx.default_global::<Clips>().0.clear();
}

/// One line that tells a text from others.
pub fn short(text: &str) -> String {
    const SHOWN: usize = 70;
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let mut out: String = line.chars().take(SHOWN).collect();
    if line.chars().count() > SHOWN {
        out.push('…');
    }
    out
}

// ---- quick texts ---------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quick {
    #[serde(rename = "nama")]
    pub name: String,
    #[serde(rename = "isi")]
    pub text: String,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default, rename = "teks")]
    all: Vec<Quick>,
}

pub fn file() -> PathBuf {
    inal_ui::paths::data_dir().join("teks-cepat.toml")
}

const HELP: &str = "# Teks cepat RustyPad. Dibuka dengan Ctrl+Alt+V.\n# {tanggal} {jam} {hari} dan {salinan} (isi clipboard) diisi otomatis saat dipakai.\n\n";

/// The file's texts; two to begin with while there is no file.
pub fn read(path: &Path) -> Result<Vec<Quick>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str::<File>(&text).map(|f| f.all).map_err(|e| e.message().to_string()),
        Err(_) => Ok([("Tanggal dan jam", "{hari}, {tanggal} {jam}"), ("Salam pembuka", "Halo kak, terima kasih sudah menghubungi kami.")]
            .map(|(name, text)| Quick { name: name.into(), text: text.into() })
            .to_vec()),
    }
}

pub fn write(path: &Path, all: Vec<Quick>) -> Result<(), String> {
    let text = toml::to_string_pretty(&File { all }).map_err(|e| e.to_string())?;
    inal_ui::paths::write_atomic(path, format!("{HELP}{text}").as_bytes()).map_err(|e| crate::document::io_message(&e))
}

/// Adds one, in the place of the one with its name. A file that can't be read is left as it is.
pub fn add(path: &Path, new: Quick) -> Result<(), String> {
    let mut all = read(path)?;
    all.retain(|q| q.name != new.name);
    all.insert(0, new);
    write(path, all)
}

#[cfg(test)]
mod tests {
    use super::{Clips, KEPT, Quick, add, read, short};

    #[test]
    fn copies_are_kept_once_and_newest_first() {
        let mut clips = Clips::default();
        for t in ["a", "b", " \n", "a"] {
            clips.push(t);
        }
        assert_eq!(clips.0, ["a", "b"]);
        (0..99).for_each(|i| clips.push(&i.to_string()));
        assert_eq!(clips.0.len(), KEPT);
        assert_eq!(short("\n  halo \nx"), "halo");
    }

    #[test]
    fn quick_texts_survive_and_replace_by_name() {
        let path = std::env::temp_dir().join(format!("rustypad-quick-{}.toml", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert_eq!(read(&path).unwrap().len(), 2);
        for text in ["satu", "dua\n\"'''\\\nbaris"] {
            add(&path, Quick { name: "Salam pembuka".into(), text: text.into() }).unwrap();
        }
        let all = read(&path).unwrap();
        assert_eq!((all.len(), all[0].text.as_str()), (2, "dua\n\"'''\\\nbaris"));
        std::fs::write(&path, "rusak = = 1").unwrap();
        assert!(add(&path, all[0].clone()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "rusak = = 1");
        std::fs::remove_file(path).unwrap();
    }
}
