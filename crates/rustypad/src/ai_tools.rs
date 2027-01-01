//! Orders that are carried out here: the AI only reads the order and what the columns are called, and answers with the
//! tools to use. The text itself stays on this PC.

use regex::RegexBuilder;
use serde_json::Value;

use crate::api::{self, Call};
use crate::columns;
use crate::notes::{self, Kind, Status};

const SIGN: &str = "//";
const MOST: usize = 12;

pub const RULES: &str = r#"Kamu memilih alat untuk mengolah teks baris demi baris. Kamu TIDAK melihat isinya, hanya bentuknya. Balas HANYA dengan array JSON berisi langkah berurutan, tanpa penjelasan. Kolom dihitung mulai dari 1; pakai judul kolom kalau diberikan.

Langkah yang ada:
{"alat":"urutkan"} A-Z, {"alat":"urutkan-turun"} Z-A, {"alat":"urutkan-kolom","kolom":2,"turun":false} angka, harga, atau teks
{"alat":"hapus-dobel"} baris yang sama persis, {"alat":"hapus-dobel","kolom":1} dobel menurut satu kolom
{"alat":"saring","berisi":"kata"} sisakan baris yang berisi kata, {"alat":"buang","berisi":"kata"} buang baris yang berisi kata
saring dan buang juga menerima "kolom":2 (cari di kolom itu saja), "lebih":5000 atau "kurang":5000 (angka di "kolom"), atau "status":"digunakan"|"mati"|"aktif"|"kosong" (tanda status akun; kosong = belum ditandai)
{"alat":"ambil-kolom","kolom":[1,3]} sisakan kolom itu dengan urutan itu
{"alat":"ambil-baris","dari":1,"sampai":10}
{"alat":"ganti","cari":"a","jadi":"b"} ganti teks, tambahkan "pola":true kalau cari adalah regex ($1 untuk grup)
{"alat":"tambah","awal":"","akhir":""} tambahkan teks di awal dan akhir tiap baris
{"alat":"hapus-kosong"}, {"alat":"hapus-spasi"}, {"alat":"balik"}, {"alat":"acak"}, {"alat":"nomori"}, {"alat":"gabungkan"} jadi satu baris, {"alat":"hitung"} isi hasil hitungan
{"alat":"huruf-besar"}, {"alat":"huruf-kecil"}, {"alat":"rapikan-json"}, {"alat":"padatkan-json"}
{"alat":"titik-dua-ke-garis"}, {"alat":"garis-ke-excel"}, {"alat":"excel-ke-garis"}
{"alat":"ambil-email"}, {"alat":"ambil-tautan"}, {"alat":"ambil-nomor"}, {"alat":"ambil-dobel"}, {"alat":"jumlah-sama"}

Kalau perintahnya butuh memahami isi teks (menerjemahkan, meringkas, memperbaiki ejaan) atau tidak bisa dengan alat di atas, balas []."#;

/// What the AI is told about the text: how it is laid out, and the titles of its columns if they are nothing but titles.
pub fn shape(text: &str) -> String {
    let lines = text.lines().count();
    let signs = if text.lines().any(|l| matches!(notes::kind(l, SIGN), Kind::Marked(_))) { ", sebagian baris punya tanda status (pakai \"status\")" } else { "" };
    let Some(separator) = columns::guess(text, Some(SIGN)) else { return format!("{lines} baris, tanpa kolom{signs}") };
    let rows = columns::rows(text, separator, Some(SIGN));
    let count = rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
    let name = if separator == '\t' { "tab".to_string() } else { separator.to_string() };
    let plain = |c: &String| c.len() <= 24 && c.chars().all(|c| c.is_alphabetic() || c == ' ' || c == '_');
    let titles = rows.first().filter(|r| columns::has_titles(&rows) && r.cells.iter().all(plain)).map(|r| format!(", judul kolom: {}", r.cells.join(", ")));
    format!("{lines} baris, {count} kolom dipisah {name}{}{signs}", titles.unwrap_or_default())
}

/// The steps in an answer.
pub fn plan(answer: &str) -> Result<Vec<Value>, String> {
    let inner = answer.find('[').zip(answer.rfind(']')).filter(|(a, b)| a < b).map(|(a, b)| &answer[a..=b]);
    let steps: Vec<Value> = inner.and_then(|t| serde_json::from_str(t).ok()).ok_or("Jawaban AI tidak bisa dibaca. Coba tulis perintahnya dengan kata lain.")?;
    if steps.is_empty() {
        return Err("Alat lokal tidak bisa mengerjakan ini. Coba lagi dengan Ubah teks: di situ AI membaca isinya.".into());
    }
    if steps.len() > MOST {
        return Err("Perintahnya butuh terlalu banyak langkah. Pecah jadi beberapa perintah.".into());
    }
    Ok(steps)
}

/// A step in words, to show what was done.
pub fn told(step: &Value) -> String {
    let name = step["alat"].as_str().unwrap_or("?").replace('-', " ");
    let rest = step.as_object().into_iter().flatten().filter(|(k, _)| *k != "alat").filter_map(|(k, v)| match v {
        Value::Bool(false) | Value::Null => None,
        Value::Bool(true) => Some(k.clone()),
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(format!("{k} \"{s}\"")),
        Value::Array(all) => Some(format!("{k} {}", all.iter().map(Value::to_string).collect::<Vec<_>>().join(", "))),
        v => Some(format!("{k} {v}")),
    });
    std::iter::once(name).chain(rest).collect::<Vec<_>>().join(" ")
}

/// The text after all steps.
pub fn carry_out(steps: &[Value], text: &str) -> Result<String, String> {
    steps.iter().try_fold(text.replace("\r\n", "\n"), |text, step| one(step, &text))
}

/// The lines with their cells, and whether the first one holds titles.
struct Table<'a> {
    lines: Vec<&'a str>,
    /// By line; `None` for blank lines and headings.
    cells: Vec<Option<Vec<String>>>,
    separator: Option<char>,
    titles: Option<usize>,
}

impl<'a> Table<'a> {
    fn of(text: &'a str) -> Self {
        let lines: Vec<&str> = text.split('\n').collect();
        let mut cells = vec![None; lines.len()];
        let separator = columns::guess(text, Some(SIGN));
        let mut titles = None;
        if let Some(separator) = separator {
            let rows = columns::rows(text, separator, Some(SIGN));
            titles = columns::has_titles(&rows).then(|| rows[0].line);
            for row in rows {
                cells[row.line] = Some(row.cells);
            }
        }
        Table { lines, cells, separator, titles }
    }

    fn cell(&self, line: usize, column: usize) -> Option<&str> {
        self.cells[line].as_ref()?.get(column).map(|c| c.trim())
    }

    /// The lines that `keep` wants, and the titles.
    fn only(&self, mut keep: impl FnMut(usize, &str) -> bool) -> String {
        let all = self.lines.iter().enumerate().filter(|(i, l)| Some(*i) == self.titles || keep(*i, l));
        all.map(|(_, l)| *l).collect::<Vec<_>>().join("\n")
    }
}

fn state(word: &str) -> Option<Status> {
    match word.trim_start_matches(['/', ' ']).trim_start_matches("sudah ") {
        "digunakan" | "dipakai" | "terpakai" => Some(Status::Used),
        "mati" => Some(Status::Dead),
        "aktif" => Some(Status::Active),
        _ => None,
    }
}

fn one(step: &Value, text: &str) -> Result<String, String> {
    let name = step["alat"].as_str().unwrap_or("");
    let word = |key: &str| step[key].as_str().filter(|s| !s.is_empty());
    let number = |v: &Value| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
    let column = |v: &Value| number(v).filter(|n| *n >= 1.).map(|n| n as usize - 1);
    let table = || {
        let table = Table::of(text);
        if table.separator.is_some() { Ok(table) } else { Err("Perintah ini butuh teks berkolom, misalnya dipisah |".to_string()) }
    };
    Ok(match name {
        "hapus-dobel" if column(&step["kolom"]).is_some() => {
            let (table, at) = (table()?, column(&step["kolom"]).unwrap_or(0));
            let mut seen = std::collections::HashSet::new();
            table.only(|i, _| table.cell(i, at).is_none_or(|c| seen.insert(c.to_lowercase())))
        }
        "saring" | "buang" => {
            let keep = name == "saring";
            let mut at = column(&step["kolom"]);
            let (more, less) = (number(&step["lebih"]), number(&step["kurang"]));
            let mut part = word("berisi").map(str::to_lowercase);
            // (an AI that cannot see the text may look for the word of a status in some column)
            let marked = part.as_deref().and_then(state).filter(|s| text.lines().any(|l| notes::kind(l, SIGN) == Kind::Marked(*s)));
            if marked.is_some() {
                (at, part) = (if more.is_some() || less.is_some() { at } else { None }, None);
            }
            let status = match word("status") {
                None if marked.is_some() => Some(marked),
                None => None,
                Some("kosong") => Some(None),
                Some(other) => Some(Some(state(other).ok_or_else(|| format!("Status \"{other}\" tidak dikenal"))?)),
            };
            if part.is_none() && status.is_none() && more.is_none() && less.is_none() {
                return Err("AI tidak menyebut baris mana yang dimaksud. Tulis perintahnya lebih jelas.".into());
            }
            let table = if at.is_some() || more.is_some() || less.is_some() { table()? } else { Table::of(text) };
            if (more.is_some() || less.is_some()) && at.is_none() {
                return Err("AI tidak menyebut kolom angkanya. Sebutkan kolom ke berapa.".into());
            }
            table.only(|i, line| {
                // (blank lines and headings are not what was asked about)
                if line.trim().is_empty() {
                    return true;
                }
                let place = at.map_or(Some(line), |at| table.cell(i, at));
                let words = part.as_ref().is_none_or(|p| place.is_some_and(|c| c.to_lowercase().contains(p)));
                let state = status.is_none_or(|s| match notes::kind(line, SIGN) {
                    Kind::Marked(is) => s == Some(is),
                    Kind::Open => s.is_none(),
                    Kind::Blank | Kind::Comment => false,
                });
                let amount = place.and_then(crate::calc::amount);
                let big = more.is_none_or(|m| amount.is_some_and(|a| a > m)) && less.is_none_or(|m| amount.is_some_and(|a| a < m));
                (words && state && big) == keep
            })
        }
        "ambil-kolom" => {
            let table = table()?;
            let wanted: Vec<usize> = match &step["kolom"] {
                Value::Array(all) => all.iter().filter_map(column).collect(),
                v => column(v).into_iter().collect(),
            };
            if wanted.is_empty() {
                return Err("AI tidak menyebut kolom yang diambil.".into());
            }
            let separator = table.separator.unwrap_or('|').to_string();
            let lines = table.lines.iter().enumerate().map(|(i, line)| match &table.cells[i] {
                Some(cells) => wanted.iter().map(|c| cells.get(*c).map_or("", |c| c.trim())).collect::<Vec<_>>().join(&separator),
                None => line.to_string(),
            });
            lines.collect::<Vec<_>>().join("\n")
        }
        "ambil-baris" => {
            let from = column(&step["dari"]).unwrap_or(0);
            let to = number(&step["sampai"]).map_or(usize::MAX, |n| n.max(0.) as usize);
            text.split('\n').take(to).skip(from).collect::<Vec<_>>().join("\n")
        }
        "ganti" => {
            let Some(find) = word("cari") else { return Err("AI tidak menyebut teks yang diganti.".into()) };
            let with = step["jadi"].as_str().unwrap_or("");
            if step["pola"] == true {
                let find = RegexBuilder::new(find).multi_line(true).size_limit(1 << 20).build().map_err(|_| "Pola dari AI tidak bisa dipakai. Coba perintah lain.")?;
                find.replace_all(text, with).into_owned()
            } else {
                text.replace(find, with)
            }
        }
        "tambah" => {
            let (head, tail) = (word("awal").unwrap_or(""), word("akhir").unwrap_or(""));
            text.split('\n').map(|l| if l.trim().is_empty() { l.to_string() } else { format!("{head}{l}{tail}") }).collect::<Vec<_>>().join("\n")
        }
        _ => {
            let call = Call { method: String::new(), path: Vec::new(), body: step.clone() };
            return api::work(&call, text).map_err(|reply| reply.body["kesalahan"].as_str().unwrap_or("Langkah dari AI tidak bisa dijalankan").to_string());
        }
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{carry_out, plan, shape, told};

    const LIST: &str = "email|sandi|harga\nb@contoh.com|x1|9.000 //mati\na@contoh.com|x2|12.000\nB@contoh.com|x3|5.000 //aktif\n";

    fn run(step: serde_json::Value) -> String {
        carry_out(&[step], LIST).unwrap()
    }

    #[test]
    fn only_the_shape_is_told() {
        assert_eq!(shape(LIST), "4 baris, 3 kolom dipisah |, judul kolom: email, sandi, harga, sebagian baris punya tanda status (pakai \"status\")");
        assert_eq!(shape("a@contoh.com|x1\nb@contoh.com|x2"), "2 baris, 2 kolom dipisah |");
        assert_eq!(shape("rahasia\nlain"), "2 baris, tanpa kolom");
    }

    #[test]
    fn steps_keep_the_titles() {
        assert_eq!(run(json!({"alat": "buang", "status": "mati"})), "email|sandi|harga\na@contoh.com|x2|12.000\nB@contoh.com|x3|5.000 //aktif\n");
        assert_eq!(run(json!({"alat": "buang", "berisi": "mati", "kolom": 3})), run(json!({"alat": "buang", "status": "mati"})));
        assert_eq!(run(json!({"alat": "saring", "kolom": 3, "lebih": 8000})), "email|sandi|harga\nb@contoh.com|x1|9.000 //mati\na@contoh.com|x2|12.000\n");
        assert_eq!(run(json!({"alat": "hapus-dobel", "kolom": 1})), "email|sandi|harga\nb@contoh.com|x1|9.000 //mati\na@contoh.com|x2|12.000\n");
        assert_eq!(run(json!({"alat": "ambil-kolom", "kolom": [3, 1]})), "harga|email\n9.000|b@contoh.com\n12.000|a@contoh.com\n5.000|B@contoh.com\n");
        assert!(run(json!({"alat": "urutkan-kolom", "kolom": 3})).starts_with("email|sandi|harga\nB@contoh.com"));
    }

    #[test]
    fn simple_steps_follow_each_other() {
        let steps = plan("Ini: ```json\n[{\"alat\":\"ganti\",\"cari\":\"^a(\\\\d)\",\"jadi\":\"$1-\",\"pola\":true},{\"alat\":\"tambah\",\"awal\":\"> \"},{\"alat\":\"ambil-baris\",\"dari\":2,\"sampai\":3}]\n```").unwrap();
        assert_eq!(carry_out(&steps, "a1x\na2y\n\na3").unwrap(), "> 2-y\n");
        assert_eq!(told(&steps[2]), "ambil baris dari 2 sampai 3");
    }

    #[test]
    fn what_makes_no_sense_changes_nothing() {
        assert!(plan("[]").unwrap_err().contains("Ubah teks"));
        assert!(plan("tidak bisa").is_err());
        for step in [json!({"alat": "buang"}), json!({"alat": "format-disk"}), json!({"alat": "ganti", "cari": "(", "pola": true}), json!({"alat": "saring", "lebih": 5}), json!("x")] {
            assert!(carry_out(&[step], LIST).is_err());
        }
    }
}
