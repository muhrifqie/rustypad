const $ = (id) => document.getElementById(id);
const id = location.pathname.slice(1);
const secret = location.hash.slice(1);
const TABLE_ROWS = 2000;
let about = null;
let sealed = null;
let note = null;

const fromBase64 = (s) => Uint8Array.from(atob(s.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));

async function keyFor(password) {
  const raw = fromBase64(secret);
  if (!password) return crypto.subtle.importKey("raw", raw, "AES-GCM", false, ["decrypt"]);
  const word = await crypto.subtle.importKey("raw", new TextEncoder().encode(password), "PBKDF2", false, ["deriveKey"]);
  const how = { name: "PBKDF2", hash: "SHA-256", salt: raw, iterations: 600000 };
  return crypto.subtle.deriveKey(how, word, { name: "AES-GCM", length: 256 }, false, ["decrypt"]);
}

async function unlock(data, password) {
  const key = await keyFor(password);
  const plain = await crypto.subtle.decrypt({ name: "AES-GCM", iv: data.slice(0, 12) }, key, data.slice(12));
  return JSON.parse(new TextDecoder().decode(plain));
}

function gate(title, text) {
  $("gate-title").textContent = title;
  $("gate-text").textContent = text;
  document.title = `${title} - RustyPad`;
}

const gone = () => {
  $("gate-form").hidden = true;
  $("until").textContent = "";
  gate("Tautan sudah tidak berlaku", "Waktunya habis, sudah pernah dibuka, atau dicabut pengirimnya. Minta tautan baru ke pengirim.");
};

async function open() {
  const password = $("word").value;
  const button = $("gate-form").querySelector("button");
  if (about.password && !password) {
    $("wrong").textContent = "Isi kata sandinya dulu.";
    return $("word").focus();
  }
  button.disabled = true;
  $("wrong").textContent = "";
  try {
    if (!sealed) {
      const answer = await fetch(`/api/notes/${id}/open`, { method: "POST" });
      if (answer.status === 404) return gone();
      if (!answer.ok) throw new Error(String(answer.status));
      sealed = new Uint8Array(await answer.arrayBuffer());
    }
  } catch {
    $("gate-form").hidden = false;
    $("wrong").textContent = "Gagal memuat. Cek koneksi internet, lalu coba lagi.";
    button.disabled = false;
    return;
  }
  try {
    note = await unlock(sealed, about.password ? password : "");
  } catch {
    button.disabled = false;
    if (!about.password) {
      $("gate-form").hidden = true;
      return gate("Tautan tidak lengkap", "Kuncinya tidak cocok. Salin ulang tautannya secara utuh, termasuk bagian setelah tanda #.");
    }
    $("wrong").textContent = about.once ? "Kata sandi salah. Coba lagi, jangan tutup halaman ini." : "Kata sandi salah. Coba lagi.";
    return $("word").select();
  }
  show();
}

// Mirrors the editor's table mode: the separator that cuts every line into the same number of cells.
function cells(text) {
  const lines = text.split(/\r?\n/).filter((l) => l.trim());
  if (lines.length < 2 || lines.length > TABLE_ROWS) return null;
  for (const by of ["|", "\t", ";", ","]) {
    const rows = lines.map((l) => l.split(by).map((c) => c.trim()));
    if (rows[0].length > 1 && rows.every((r) => r.length === rows[0].length)) return rows;
  }
  return null;
}

function make(tag, text) {
  const e = document.createElement(tag);
  if (text !== undefined) e.textContent = text;
  return e;
}

function fill(rows) {
  const table = make("table");
  const head = table.createTHead().insertRow();
  for (const name of rows[0]) {
    const th = make("th", name);
    th.scope = "col";
    head.append(th);
  }
  const body = table.createTBody();
  for (const row of rows.slice(1)) {
    const tr = body.insertRow();
    for (const cell of row) {
      const button = make("button", cell);
      button.title = "Klik untuk menyalin";
      button.onclick = () => copy(cell);
      tr.insertCell().append(button);
    }
  }
  $("table").replaceChildren(table);
}

function view(table) {
  $("table").hidden = !table;
  $("text").hidden = table;
  $("as-table").setAttribute("aria-pressed", table);
  $("as-text").setAttribute("aria-pressed", !table);
}

function show() {
  const name = note.name || "Teks";
  $("gate").hidden = true;
  $("note").hidden = false;
  $("name").textContent = name;
  $("size").textContent = `${note.text.split("\n").length.toLocaleString("id-ID")} baris`;
  $("text").textContent = note.text;
  $("once").hidden = !about.once;
  if (about.once) $("until").textContent = "Sekali buka";
  document.title = `${name} - RustyPad`;
  const rows = cells(note.text);
  $("views").hidden = !rows;
  if (rows) fill(rows);
  view(Boolean(rows));
}

let hiding;
function toast(text) {
  $("toast").textContent = text;
  $("toast").classList.add("on");
  clearTimeout(hiding);
  hiding = setTimeout(() => $("toast").classList.remove("on"), 1600);
}

async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    toast("Tersalin");
  } catch {
    toast("Gagal menyalin. Pilih teksnya lalu tekan Ctrl+C");
  }
}

function save() {
  const a = make("a");
  a.href = URL.createObjectURL(new Blob([note.text], { type: "text/plain;charset=utf-8" }));
  a.download = /\.[a-z0-9]{1,8}$/i.test(note.name) ? note.name : `${note.name || "teks"}.txt`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

async function start() {
  if (!id) return gate("RustyPad", "Teks yang dibagikan dari RustyPad dibuka lewat tautannya.");
  if (!/^[A-Za-z0-9]{12}$/.test(id)) return gone();
  if (!secret) return gate("Tautan tidak lengkap", "Salin ulang tautannya secara utuh, termasuk bagian setelah tanda #.");
  try {
    const answer = await fetch(`/api/notes/${id}`);
    if (answer.status === 404) return gone();
    if (!answer.ok) throw new Error(String(answer.status));
    about = await answer.json();
  } catch {
    return gate("Gagal memuat", "Cek koneksi internet, lalu muat ulang halaman ini.");
  }
  const until = new Date(about.expires).toLocaleString("id-ID", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });
  $("until").textContent = `Berlaku sampai ${until}`;
  if (!about.password && !about.once) return open();
  gate(
    about.once ? "Teks sekali buka" : "Teks berkata sandi",
    about.once ? "Setelah dibuka, tautan ini langsung hangus. Buka kalau sudah siap menyalin." : "Minta kata sandinya ke pengirim.",
  );
  $("word").hidden = $("word-label").hidden = !about.password;
  $("gate-form").hidden = false;
  if (about.password) $("word").focus();
}

$("gate-form").onsubmit = (e) => {
  e.preventDefault();
  open();
};
$("copy").onclick = () => copy(note.text);
$("save").onclick = save;
$("as-table").onclick = () => view(true);
$("as-text").onclick = () => view(false);
addEventListener("hashchange", () => location.reload());
start();
