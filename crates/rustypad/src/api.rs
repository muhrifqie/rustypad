//! The local API: programs on this computer read and change the tabs over HTTP. It listens on 127.0.0.1 only, is off until
//! the user turns it on, and answers nobody without the token. A web page cannot use it: see `refuse`.

use std::ops::Range;

use gpui_kit::Global;
use serde_json::{Value, json};

use crate::extras::Extract;
use crate::text_tools::{self, Tool};
use crate::{accounts, columns, notes, smart};

/// What the settings page says about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Api {
    #[default]
    Off,
    On {
        url: String,
        token: String,
    },
    Failed(String),
}

impl Global for Api {}

#[derive(Debug, PartialEq)]
pub struct Call {
    pub method: String,
    pub path: Vec<String>,
    pub body: Value,
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
}

pub fn good(body: Value) -> Reply {
    Reply { status: 200, body }
}

pub fn bad(status: u16, why: impl Into<String>) -> Reply {
    Reply { status, body: json!({ "kesalahan": why.into() }) }
}

impl Call {
    /// A text in the body. `Err`: what to answer without it.
    pub fn text(&self, name: &str) -> Result<&str, Reply> {
        self.body[name].as_str().ok_or_else(|| bad(400, format!("Isi \"{name}\" (teks) wajib ada")))
    }
}

const TOOLS: [(&str, Tool); 22] = [
    ("urutkan", Tool::SortAsc),
    ("urutkan-turun", Tool::SortDesc),
    ("hapus-dobel", Tool::RemoveDuplicates),
    ("hapus-kosong", Tool::RemoveEmpty),
    ("hapus-spasi", Tool::TrimBoth),
    ("balik", Tool::ReverseLines),
    ("acak", Tool::ShuffleLines),
    ("gabungkan", Tool::JoinLines),
    ("nomori", Tool::NumberLines),
    ("hitung", Tool::Calculate),
    ("kolom-pertama", Tool::FirstColumn),
    ("titik-dua-ke-garis", Tool::ColonToPipe),
    ("garis-ke-excel", Tool::PipeToTab),
    ("excel-ke-garis", Tool::TabToPipe),
    ("huruf-besar", Tool::Upper),
    ("huruf-kecil", Tool::Lower),
    ("rapikan-json", Tool::JsonFormat),
    ("padatkan-json", Tool::JsonMinify),
    ("base64-encode", Tool::Base64Encode),
    ("base64-decode", Tool::Base64Decode),
    ("url-encode", Tool::UrlEncode),
    ("url-decode", Tool::UrlDecode),
];

const LISTS: [(&str, Extract); 5] = [
    ("ambil-email", Extract::Emails),
    ("ambil-tautan", Extract::Links),
    ("ambil-nomor", Extract::Phones),
    ("ambil-dobel", Extract::Doubles),
    ("jumlah-sama", Extract::Tally),
];

const STATUSES: [(&str, Option<notes::Status>); 4] =
    [("digunakan", Some(notes::Status::Used)), ("mati", Some(notes::Status::Dead)), ("aktif", Some(notes::Status::Active)), ("kosong", None)];

/// What needs no tab. `None`: the window has to answer.
pub fn alone(call: &Call) -> Option<Reply> {
    let path: Vec<&str> = call.path.iter().map(String::as_str).collect();
    Some(match (call.method.as_str(), path.as_slice()) {
        ("GET", []) => good(json!({ "aplikasi": "RustyPad", "versi": env!("CARGO_PKG_VERSION"), "panduan": "https://github.com/muhrifqie/rustypad/blob/main/docs/api.md" })),
        ("GET", ["alat"]) => {
            let names: Vec<&str> = TOOLS.iter().map(|t| t.0).chain(LISTS.iter().map(|l| l.0)).chain(["urutkan-kolom"]).collect();
            good(json!({ "alat": names }))
        }
        ("POST", ["alat"]) => match call.text("teks").and_then(|text| work(call, text)) {
            Ok(text) => good(json!({ "teks": text })),
            Err(reply) => reply,
        },
        _ => return None,
    })
}

/// The text after the tool that `call` names.
pub fn work(call: &Call, text: &str) -> Result<String, Reply> {
    let name = call.text("alat")?;
    let text = text.replace("\r\n", "\n");
    if name == "urutkan-kolom" {
        let column = call.body["kolom"].as_u64().filter(|n| *n > 0).ok_or_else(|| bad(400, "Isi \"kolom\" (angka mulai dari 1) wajib ada"))?;
        return sort_column(&text, column as usize - 1, call.body["turun"] == true).ok_or_else(|| bad(422, "Teks ini tidak berkolom"));
    }
    if let Some((_, list)) = LISTS.iter().find(|l| l.0 == name) {
        return Ok(list.run(&text).join("\n"));
    }
    let Some((_, tool)) = TOOLS.iter().find(|t| t.0 == name) else { return Err(bad(400, format!("Alat \"{name}\" tidak ada. Lihat GET /alat"))) };
    let edit = text_tools::run(*tool, &text, 0..text.len()).map_err(|why| bad(422, why))?;
    Ok(match edit {
        Some(edit) => format!("{}{}{}", &text[..edit.range.start], edit.text, &text[edit.range.end..]),
        None => text,
    })
}

/// The lines in the order of one column. A row of titles stays at the top; lines without the column go to the end.
fn sort_column(text: &str, column: usize, down: bool) -> Option<String> {
    let separator = columns::guess(text, Some("//"))?;
    let rows = columns::rows(text, separator, Some("//"));
    let lines: Vec<&str> = text.split('\n').collect();
    let mut sorted: Vec<(&str, &str)> = rows.iter().map(|r| (r.cells.get(column).map_or("", String::as_str), lines[r.line])).collect();
    let head = usize::from(columns::has_titles(&rows));
    sorted[head..].sort_by(|a, b| {
        let order = match (money(a.0), money(b.0)) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            _ => text_tools::natural_cmp(a.0, b.0),
        };
        a.0.is_empty().cmp(&b.0.is_empty()).then(if down { order.reverse() } else { order })
    });
    // (lines that are only a comment keep their places)
    let mut out: Vec<&str> = lines.clone();
    for (row, (_, line)) in rows.iter().zip(sorted) {
        out[row.line] = line;
    }
    Some(out.join("\n"))
}

fn money(cell: &str) -> Option<f64> {
    crate::calc::amount(cell.trim())
}

/// The first `most` accounts nobody has used: what to answer, and the text with them marked as used.
pub fn take(text: &str, sign: &str, most: usize) -> Option<(Value, String)> {
    let found = smart::look(text, Some(sign));
    let rows: Vec<(usize, &str)> = smart::free(text, sign).take(most).collect();
    if rows.is_empty() {
        return None;
    }
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let mut taken = Vec::new();
    for (row, line) in rows {
        let entry = notes::comment_at(line, sign).map_or(line, |at| &line[..at]).trim();
        let cells = found.separator.or_else(|| entry.contains('|').then_some('|')).and_then(|s| columns::rows(entry, s, None).into_iter().next()).map(|r| r.cells);
        taken.push(json!({
            "baris": row + 1,
            "teks": entry,
            "email": accounts::name_in(line).map(|r| &line[r]),
            "kolom": cells.unwrap_or_else(|| vec![entry.to_string()]),
            "pesan": smart::message(line, &found, sign),
        }));
        lines[row] = notes::with_status(line, sign, Some(notes::Status::Used));
    }
    let left = smart::free(text, sign).count() - taken.len();
    Some((json!({ "akun": taken, "sisa": left }), lines.join("\n")))
}

/// Gives every line about `name` the status; how many there are, and the new text.
pub fn mark(text: &str, sign: &str, name: &str, status: &str) -> Result<(usize, String), Reply> {
    let Some((_, status)) = STATUSES.iter().find(|s| s.0 == status) else { return Err(bad(400, "Isi \"status\": digunakan, mati, aktif, atau kosong")) };
    let mut count = 0;
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| match accounts::name_in(line) {
            Some(r) if line[r.clone()].eq_ignore_ascii_case(name.trim()) && notes::comment_at(line, sign).is_none_or(|at| at > r.start) => {
                count += 1;
                notes::with_status(line, sign, *status)
            }
            _ => line.to_string(),
        })
        .collect();
    Ok((count, lines.join("\n")))
}

pub fn tally(text: &str, sign: &str) -> Value {
    let (_, counts) = notes::scan(text, sign, 0);
    let [used, dead, active] = counts.marked;
    json!({ "sisa": smart::free(text, sign).count(), "digunakan": used, "mati": dead, "aktif": active, "dobel": accounts::doubles(&[text.to_string()]).len() })
}

/// The smallest part of `old` to replace for `new`.
pub fn difference(old: &str, new: &str) -> Option<(Range<usize>, String)> {
    text_tools::replace(old, 0..old.len(), new.to_string(), 0..0).map(|e| (e.range, e.text))
}

#[cfg(windows)]
pub use server::{Server, new_token};

#[cfg(windows)]
mod server {
    use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
    use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc::{Sender, channel};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
    use serde_json::{Value, json};

    use super::{Call, Reply, alone, bad};

    const HEAD_MAX: u64 = 16 << 10;
    const BODY_MAX: u64 = 10 << 20;
    const CALLS_MAX: usize = 32;
    const WAIT: Duration = Duration::from_secs(10);

    /// A call the window answers.
    pub struct Ask {
        pub call: Call,
        pub reply: Sender<Reply>,
    }

    pub struct Server {
        pub url: String,
        pub token: String,
        at: SocketAddr,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    fn file() -> PathBuf {
        inal_ui::paths::data_dir().join("api.json")
    }

    /// A fresh token, in the file where scripts find it.
    pub fn new_token(url: &str) -> io::Result<String> {
        use ring::rand::SecureRandom as _;
        let mut bytes = [0u8; 24];
        ring::rand::SystemRandom::new().fill(&mut bytes).map_err(|_| io::Error::other("Windows tidak memberi angka acak"))?;
        let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        keep(url, &token)?;
        Ok(token)
    }

    fn keep(url: &str, token: &str) -> io::Result<()> {
        std::fs::create_dir_all(inal_ui::paths::data_dir())?;
        std::fs::write(file(), serde_json::to_string_pretty(&json!({ "alamat": url, "token": token }))?)
    }

    impl Server {
        pub fn start(port: u16) -> io::Result<(Server, UnboundedReceiver<Ask>)> {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
            let at = listener.local_addr()?;
            let url = format!("http://{at}");
            let old = std::fs::read_to_string(file()).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
            let token = match old.as_ref().and_then(|v| v["token"].as_str()).filter(|t| t.len() >= 32) {
                Some(token) => {
                    keep(&url, token)?;
                    token.to_string()
                }
                None => new_token(&url)?,
            };
            let (asks, asked) = unbounded();
            let stop = Arc::new(AtomicBool::new(false));
            let thread = std::thread::Builder::new().name("api".into()).spawn({
                let (stop, token) = (stop.clone(), Arc::<str>::from(token.as_str()));
                move || listen(&listener, &stop, &token, &asks)
            })?;
            Ok((Server { url, token, at, stop, thread: Some(thread) }, asked))
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            // (the thread waits for a visitor)
            if TcpStream::connect_timeout(&self.at, Duration::from_secs(1)).is_ok()
                && let Some(thread) = self.thread.take()
            {
                let _ = thread.join();
            }
        }
    }

    fn listen(listener: &TcpListener, stop: &AtomicBool, token: &Arc<str>, asks: &UnboundedSender<Ask>) {
        let busy = Arc::new(AtomicUsize::new(0));
        let port = listener.local_addr().map_or(0, |a| a.port());
        for stream in listener.incoming() {
            if stop.load(Ordering::Acquire) {
                return;
            }
            let Ok(stream) = stream else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            if busy.load(Ordering::Acquire) >= CALLS_MAX {
                continue;
            }
            busy.fetch_add(1, Ordering::AcqRel);
            let (token, asks, done) = (token.clone(), asks.clone(), busy.clone());
            let started = std::thread::Builder::new().spawn(move || {
                let _ = serve(stream, port, &token, &asks);
                done.fetch_sub(1, Ordering::AcqRel);
            });
            if started.is_err() {
                busy.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }

    fn serve(stream: TcpStream, port: u16, token: &str, asks: &UnboundedSender<Ask>) -> io::Result<()> {
        stream.set_read_timeout(Some(WAIT))?;
        stream.set_write_timeout(Some(WAIT))?;
        let mut out = stream.try_clone()?;
        let mut input = BufReader::new(stream);
        let reply = match read(&mut input, &mut out, port, token) {
            Ok(call) => alone(&call).unwrap_or_else(|| {
                let (reply, answer) = channel();
                let sent = asks.unbounded_send(Ask { call, reply }).is_ok();
                sent.then(|| answer.recv_timeout(WAIT).ok()).flatten().unwrap_or_else(|| bad(503, "RustyPad sedang sibuk. Coba lagi"))
            }),
            Err(reply) => reply,
        };
        let body = reply.body.to_string();
        let reason = match reply.status {
            200 => "OK",
            _ => "Error",
        };
        write!(
            out,
            "HTTP/1.1 {} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{body}",
            reply.status,
            body.len()
        )?;
        out.flush()?;
        out.shutdown(std::net::Shutdown::Write)?;
        // what was not read yet would reset the connection before the answer arrives
        let _ = io::copy(&mut input.take(BODY_MAX), &mut io::sink());
        Ok(())
    }

    #[derive(Default)]
    struct Head {
        host: String,
        token: String,
        from_page: bool,
        length: u64,
        chunked: bool,
        waits: bool,
    }

    /// A page in a browser sends `Origin`, or reaches this under a name of its own; neither gets in, token or not.
    fn refuse(head: &Head, port: u16, token: &str) -> Option<Reply> {
        let ours = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
        if head.from_page || !ours.contains(&head.host) {
            return Some(bad(403, "API ini tidak bisa dipakai dari halaman web"));
        }
        let same = head.token.len() == token.len() && head.token.bytes().zip(token.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0;
        (!same).then(|| bad(401, "Token salah. Kirim header \"Authorization: Bearer <token>\""))
    }

    fn read(input: &mut BufReader<TcpStream>, out: &mut TcpStream, port: u16, token: &str) -> Result<Call, Reply> {
        let broken = || bad(400, "Permintaan tidak lengkap");
        let mut top = input.by_ref().take(HEAD_MAX);
        let mut line = String::new();
        let mut next = |line: &mut String| {
            line.clear();
            match top.read_line(line) {
                Ok(n) if n > 0 && line.ends_with('\n') => Ok(()),
                _ => Err(broken()),
            }
        };
        next(&mut line)?;
        let mut words = line.split_whitespace();
        let (method, target) = (words.next().ok_or_else(broken)?.to_string(), words.next().ok_or_else(broken)?.to_string());
        let mut head = Head::default();
        loop {
            next(&mut line)?;
            let Some((name, value)) = line.split_once(':') else {
                if line.trim().is_empty() {
                    break;
                }
                return Err(broken());
            };
            let value = value.trim();
            match name.to_ascii_lowercase().as_str() {
                "host" => head.host = value.to_ascii_lowercase(),
                "authorization" => head.token = value.strip_prefix("Bearer ").unwrap_or("").trim().into(),
                "origin" => head.from_page = true,
                "content-length" => head.length = value.parse().map_err(|_| broken())?,
                "transfer-encoding" => head.chunked = true,
                "expect" => head.waits = true,
                _ => {}
            }
        }
        if let Some(reply) = refuse(&head, port, token) {
            return Err(reply);
        }
        if head.chunked {
            return Err(bad(411, "Kirim isi dengan Content-Length"));
        }
        if head.length > BODY_MAX {
            return Err(bad(413, "Isi lebih dari 10 MB"));
        }
        if head.waits && head.length > 0 {
            out.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").map_err(|_| broken())?;
        }
        let mut body = vec![0; head.length as usize];
        input.read_exact(&mut body).map_err(|_| broken())?;
        let body = match body.is_empty() {
            true => Value::Null,
            false => {
                let text = std::str::from_utf8(&body).map_err(|_| bad(400, "Isi harus UTF-8"))?;
                serde_json::from_str(text).map_err(|e| bad(400, format!("Isi bukan JSON yang benar: {e}")))?
            }
        };
        let path = target.split(['?', '#']).next().unwrap_or("");
        let path = path.split('/').filter(|p| !p.is_empty()).map(plain).collect::<Option<Vec<_>>>().ok_or_else(broken)?;
        Ok(Call { method, path, body })
    }

    /// "Akun%20tim" as it is meant.
    fn plain(part: &str) -> Option<String> {
        let mut out = Vec::with_capacity(part.len());
        let mut rest = part.bytes();
        while let Some(b) = rest.next() {
            let digit = |b: Option<u8>| (b? as char).to_digit(16);
            out.push(if b == b'%' { (digit(rest.next())? * 16 + digit(rest.next())?) as u8 } else { b });
        }
        String::from_utf8(out).ok()
    }

    #[cfg(test)]
    mod tests {
        use std::io::{Read as _, Write as _};
        use std::net::TcpStream;

        use futures::StreamExt as _;

        use super::{Head, Server, plain, refuse};
        use crate::api::good;

        fn send(server: &Server, text: &str) -> String {
            let mut s = TcpStream::connect(server.at).unwrap();
            s.write_all(text.as_bytes()).unwrap();
            let mut all = String::new();
            s.read_to_string(&mut all).unwrap();
            all
        }

        #[test]
        fn who_gets_in() {
            let head = |host: &str, token: &str, from_page| Head { host: host.into(), token: token.into(), from_page, ..Head::default() };
            let status = |h| refuse(&h, 80, "abc").map(|r| r.status);
            assert_eq!(status(head("127.0.0.1:80", "abc", false)), None);
            assert_eq!(status(head("127.0.0.1:80", "abd", false)), Some(401));
            assert_eq!(status(head("127.0.0.1:80", "", false)), Some(401));
            assert_eq!(status(head("jahat.com:80", "abc", false)), Some(403));
            assert_eq!(status(head("127.0.0.1:80", "abc", true)), Some(403));
            assert_eq!(plain("Akun%20tim").as_deref(), Some("Akun tim"));
            assert_eq!(plain("%zz"), None);
        }

        #[test]
        fn answers_over_the_wire() {
            crate::tests::own_config();
            let (server, mut asked) = Server::start(0).unwrap();
            let (host, token) = (server.at, server.token.clone());
            let ask = |line: &str, body: &str| format!("{line} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            let sorted = send(&server, &ask("POST /alat", r#"{"alat":"urutkan","teks":"b\na"}"#));
            assert!(sorted.starts_with("HTTP/1.1 200") && sorted.ends_with(r#"{"teks":"a\nb"}"#), "{sorted}");
            assert!(send(&server, &ask("POST /alat", "{")).starts_with("HTTP/1.1 400"));
            assert!(send(&server, &format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n")).starts_with("HTTP/1.1 401"));
            assert!(send(&server, &ask("GET /", "").replace("Content-Length: 0", "Content-Length: 99999999")).starts_with("HTTP/1.1 413"));
            let window = std::thread::spawn(move || {
                let ask = futures::executor::block_on(asked.next()).unwrap();
                let _ = ask.reply.send(good(serde_json::json!(ask.call.path)));
            });
            assert!(send(&server, &ask("GET /tab/Akun%20tim", "")).ends_with(r#"["tab","Akun tim"]"#));
            window.join().unwrap();
            drop(server);
            assert!(TcpStream::connect(host).is_err());
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Call, alone, mark, take, tally, work};

    const LIST: &str = "Email|Password|Harga\nb@contoh.com|abc|10.000\na@contoh.com|def|9.000 //digunakan\nc@contoh.com|ghi|200.000\n";

    fn call(body: serde_json::Value) -> Call {
        Call { method: "POST".into(), path: vec!["alat".into()], body }
    }

    #[test]
    fn sorts_by_a_column() {
        let sorted = work(&call(json!({ "alat": "urutkan-kolom", "kolom": 3 })), LIST).unwrap();
        assert_eq!(sorted, "Email|Password|Harga\na@contoh.com|def|9.000 //digunakan\nb@contoh.com|abc|10.000\nc@contoh.com|ghi|200.000\n");
        let down = work(&call(json!({ "alat": "urutkan-kolom", "kolom": 1, "turun": true })), LIST).unwrap();
        assert!(down.starts_with("Email|Password|Harga\nc@"));
        assert_eq!(work(&call(json!({ "alat": "urutkan-kolom" })), LIST).unwrap_err().status, 400);
        assert_eq!(work(&call(json!({ "alat": "tidak-ada" })), LIST).unwrap_err().status, 400);
        assert_eq!(alone(&call(json!({ "alat": "ambil-email", "teks": LIST }))).unwrap().body["teks"], "b@contoh.com\na@contoh.com\nc@contoh.com");
    }

    #[test]
    fn takes_and_marks_accounts() {
        let (answer, text) = take(LIST, "//", 1).unwrap();
        assert_eq!((answer["akun"][0]["email"].as_str(), answer["akun"][0]["kolom"][1].as_str(), answer["sisa"].as_u64()), (Some("b@contoh.com"), Some("abc"), Some(1)));
        assert!(text.contains("b@contoh.com|abc|10.000 //digunakan\n"));
        let (answer, text) = take(&text, "//", 5).unwrap();
        assert_eq!((answer["akun"].as_array().unwrap().len(), answer["sisa"].as_u64()), (1, Some(0)));
        assert!(take(&text, "//", 1).is_none());
        let (count, text) = mark(&text, "//", "C@contoh.com", "kosong").unwrap();
        assert_eq!((count, tally(&text, "//")["sisa"].as_u64()), (1, Some(1)));
        assert_eq!(mark(&text, "//", "x@contoh.com", "mati").unwrap().0, 0);
        assert!(mark(&text, "//", "x@contoh.com", "hilang").is_err());
    }
}
