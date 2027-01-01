const $ = (id) => document.getElementById(id);
const id = location.pathname.slice(1);
const secret = location.hash.slice(1);
const TABLE_ROWS = 2000;
const NUMBERED = 20000;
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

const icon = (at, name) => $(at).setAttribute("href", `#i-${name}`);

function gate(title, text, glyph = "lock") {
  $("gate-title").textContent = title;
  $("gate-text").textContent = text;
  icon("gate-icon", glyph);
  $("gate").hidden = false;
  name(title);
}

function name(text) {
  $("tab").textContent = $("title").textContent = text;
  document.title = `${text} - RustyPad`;
}

const gone = () => {
  $("gate-form").hidden = true;
  stopClock();
  gate("Tautan sudah tidak berlaku", "Waktunya habis, sudah pernah dibuka, atau dicabut pengirimnya. Minta tautan baru ke pengirim.", "off");
};

// ---- locked text: letters that mean nothing until the key turns them into the real ones

const NOISE = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789+/=";
const noise = (length) => Array.from(crypto.getRandomValues(new Uint8Array(length)), (n) => NOISE[n % NOISE.length]).join("");

function scramble() {
  const rows = Math.ceil($("cipher").clientHeight / 22);
  for (let i = 0; i < rows; i++) $("cipher").append(line(noise(24 + (crypto.getRandomValues(new Uint8Array(1))[0] % 72))));
}

const REVEAL = 620;

/** Turns what is on screen from noise into its text, left to right. */
function reveal(box) {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const bottom = innerHeight;
  const parts = [];
  const walk = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
  while (walk.nextNode() && parts.length < 400) {
    const node = walk.currentNode;
    if (node.parentElement.getBoundingClientRect().top > bottom) break;
    if (node.data.trim() && node.data.length < 2000) parts.push({ node, text: node.data });
  }
  const start = performance.now();
  const step = (now) => {
    const t = Math.min((now - start) / REVEAL, 1);
    for (const { node, text } of parts) {
      const done = Math.floor(text.length * t);
      node.data = text.slice(0, done) + noise(text.length - done);
    }
    if (t < 1) requestAnimationFrame(step);
    else for (const { node, text } of parts) node.data = text;
  };
  step(start);
}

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
    if ($("gate").hidden) gate("Teks belum termuat", "");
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
      return gate("Tautan tidak lengkap", "Kuncinya tidak cocok. Salin ulang tautannya secara utuh, termasuk bagian setelah tanda #.", "off");
    }
    $("wrong").textContent = about.once ? "Kata sandi salah. Coba lagi, jangan tutup halaman ini." : "Kata sandi salah. Coba lagi.";
    return $("word").select();
  }
  show();
}

// ---- what a line says, as the editor reads it

const SAYS = [
  ["used", "digunakan", ["digunakan", "dipakai", "terpakai", "kepakai", "terjual", "laku", "sold", "used"]],
  ["dead", "mati", ["mati", "nonaktif", "banned", "ban", "diban", "suspend", "suspended", "expired", "kedaluwarsa", "kadaluarsa", "invalid", "dead", "rusak"]],
  ["active", "aktif", ["aktif", "active", "hidup", "valid", "live", "ready", "tersedia"]],
];
const NOT = ["belum", "blm", "tidak", "tak", "tdk", "gak", "ga", "gk", "nggak", "ngga", "enggak", "bukan", "not"];

function parts(text) {
  const at = text.search(/(^|\s)\/\//);
  if (at < 0) return { entry: text, note: "", status: null };
  const entry = text.slice(0, at);
  const note = text.slice(at);
  const words = note.toLowerCase().match(/[a-z]+/g) ?? [];
  for (let i = 0; i < words.length; i++) {
    const found = SAYS.find(([, , list]) => list.includes(words[i]));
    if (!found) continue;
    const not = NOT.includes(words[i - 1]) || NOT.includes(words[i - 2]);
    return { entry, note, status: !not ? found[0] : found[0] === "active" ? "dead" : null };
  }
  return { entry, note, status: null };
}

/** The separator that cuts every line into the same number of cells. */
function cells(lines) {
  const full = lines.map((text, i) => ({ ...parts(text), line: i + 1 })).filter((l) => l.entry.trim());
  if (full.length < 2 || full.length > TABLE_ROWS) return null;
  for (const by of ["|", "\t", ";", ","]) {
    const rows = full.map((l) => ({ ...l, cells: l.entry.split(by).map((c) => c.trim()) }));
    if (rows[0].cells.length > 1 && rows.every((r) => r.cells.length === rows[0].cells.length)) return rows;
  }
  return null;
}

function make(tag, text, kind) {
  const e = document.createElement(tag);
  if (text !== undefined) e.textContent = text;
  if (kind) e.className = kind;
  return e;
}

function line(text) {
  const row = make("span", undefined, "row");
  const { entry, note, status } = parts(text);
  if (!note) row.append(text);
  else row.append(make("span", entry, status ? `is-${status}` : ""), make("span", note, status ? `is-${status} note` : "note"));
  return row;
}

function glyph(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const use = document.createElementNS("http://www.w3.org/2000/svg", "use");
  svg.setAttribute("class", "i");
  use.setAttribute("href", `#i-${name}`);
  svg.append(use);
  return svg;
}

function fill(rows) {
  // a first row with an address or a digit in it is data, not titles
  const titled = !rows[0].cells.some((c) => /[@\d]/.test(c));
  const data = titled ? rows.slice(1) : rows;
  const titles = titled ? [...rows[0].cells] : rows[0].cells.map((_, i) => `Kolom ${i + 1}`);
  const notes = data.some((r) => r.note);
  const note = (r) => r.note.trim().replace(/^\/\/\s*/, "");
  const columns = titles.map((_, i) => data.map((r) => r.cells[i]));
  if (notes) {
    titles.push("Komentar");
    columns.push(data.map(note));
  }
  const table = make("table");
  const head = table.createTHead().insertRow();
  head.append(make("th", "", "no"));
  titles.forEach((title, i) => {
    const th = make("th");
    const button = make("button", title);
    th.scope = "col";
    button.title = `Salin semua isi ${title}`;
    button.append(glyph("copy"));
    button.onclick = () => copy(columns[i].filter(Boolean).join("\n"), `${title} disalin, ${data.length} baris`);
    th.append(button);
    head.append(th);
  });
  const body = table.createTBody();
  data.forEach((row, y) => {
    const tr = body.insertRow();
    if (row.status) tr.className = `is-${row.status}`;
    tr.append(make("td", String(row.line), "no"));
    columns.forEach((column, x) => {
      const cell = column[y];
      const td = tr.insertCell();
      if (!cell) return;
      const button = make("button", cell, notes && x === columns.length - 1 ? "" : `c${x % 5}`);
      button.title = "Klik untuk menyalin";
      button.onclick = () => copy(cell, `${titles[x]} disalin`);
      td.append(button);
    });
  });
  $("table").replaceChildren(table);
}

function view(table) {
  $("table").hidden = !table;
  $("text").hidden = table;
  $("wrap").hidden = table;
  $("as-table").setAttribute("aria-pressed", table);
  $("as-text").setAttribute("aria-pressed", !table);
}

/** Puts a text in the editor; numbered lines up to a length the browser can still lay out quickly. */
function put(text) {
  const lines = text.split(/\r?\n/);
  if (lines.length > NUMBERED) {
    $("text").classList.add("huge");
    $("text").textContent = text;
  } else {
    $("text").replaceChildren(...lines.map(line));
  }
  const counts = { used: 0, dead: 0, active: 0 };
  for (const l of lines) {
    const { entry, status } = parts(l);
    if (status && entry.trim()) counts[status]++;
  }
  $("marks").replaceChildren(...SAYS.filter(([k]) => counts[k]).map(([k, word]) => make("span", `${counts[k].toLocaleString("id-ID")} ${word}`, `is-${k}`)));
  $("size").textContent = `${lines.length.toLocaleString("id-ID")} baris`;
  return lines;
}

function show() {
  $("gate").hidden = $("cipher").hidden = true;
  $("tools").hidden = false;
  icon("tab-icon", "text");
  name(note.name || "Teks");
  const rows = cells(put(note.text));
  $("once").hidden = !about.once;
  if (about.once) stopClock("Sekali buka, sudah terpakai");
  $("views").hidden = !rows;
  if (rows) fill(rows);
  view(Boolean(rows));
  reveal(rows ? $("table") : $("text"));
}

// ---- how long the link still works

let clock;
function stopClock(text = "") {
  clearInterval(clock);
  $("until").textContent = text;
}

function startClock(expires) {
  const tick = () => {
    const minutes = Math.max(0, Math.ceil((expires - Date.now()) / 60000));
    const [days, hours] = [Math.floor(minutes / 1440), Math.floor((minutes % 1440) / 60)];
    const left = days ? `${days} hari ${hours} jam` : hours ? `${hours} jam ${minutes % 60} menit` : `${minutes} menit`;
    $("until").textContent = minutes ? `Berlaku ${left} lagi` : "Masa berlaku habis";
  };
  tick();
  clock = setInterval(tick, 20000);
}

let hiding;
function toast(text) {
  $("toast").textContent = text;
  $("toast").classList.add("on");
  clearTimeout(hiding);
  hiding = setTimeout(() => $("toast").classList.remove("on"), 2200);
}

/** For browsers, and in-app browsers of chat apps, that refuse the clipboard API. */
function copyOldWay(text) {
  const area = make("textarea", undefined, "offstage");
  const before = document.activeElement;
  area.value = text;
  area.readOnly = true;
  document.body.append(area);
  area.select();
  area.setSelectionRange(0, text.length);
  const done = document.execCommand("copy");
  area.remove();
  before?.focus();
  return done;
}

async function copy(text, said = "Semua teks disalin") {
  try {
    await navigator.clipboard.writeText(text);
    toast(said);
  } catch {
    if (copyOldWay(text)) return toast(said);
    toast("Gagal menyalin, pilih teksnya lalu Ctrl+C");
  }
}

function save() {
  const a = make("a");
  a.href = URL.createObjectURL(new Blob([note.text], { type: "text/plain;charset=utf-8" }));
  a.download = /\.[a-z0-9]{1,8}$/i.test(note.name) ? note.name : `${note.name || "teks"}.txt`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

const WELCOME = `RustyPad
Editor teks untuk Windows. Teks dari sana bisa dikirim lewat tautan seperti halaman ini.

// Membuka teks dari tautan
Buka tautannya secara utuh, termasuk bagian setelah tanda #. Bagian itu kuncinya.

// Yang disimpan server
`;

function welcome() {
  name("Selamat datang");
  icon("tab-icon", "text");
  $("cipher").hidden = true;
  $("text").hidden = false;
  put(WELCOME + [64, 58, 41].map(noise).join("\n"));
  [...$("text").children].slice(-3).forEach((row) => row.classList.add("locked"));
}

async function start() {
  if (!id) return welcome();
  scramble();
  if (!/^[A-Za-z0-9]{12}$/.test(id)) return gone();
  if (!secret) return gate("Tautan tidak lengkap", "Salin ulang tautannya secara utuh, termasuk bagian setelah tanda #.", "off");
  try {
    const answer = await fetch(`/api/notes/${id}`);
    if (answer.status === 404) return gone();
    if (!answer.ok) throw new Error(String(answer.status));
    about = await answer.json();
  } catch {
    return gate("Gagal memuat", "Cek koneksi internet, lalu muat ulang halaman ini.", "off");
  }
  startClock(about.expires);
  if (!about.password && !about.once) return open();
  const once = "Setelah dibuka, tautan ini langsung hangus. Buka kalau sudah siap menyalin.";
  gate(about.once ? "Teks sekali buka" : "Teks berkata sandi", about.once ? once : "Minta kata sandinya ke pengirim.");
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
$("wrap").onclick = () => $("wrap").setAttribute("aria-pressed", !$("text").classList.toggle("loose"));
$("theme").onclick = () => {
  const root = document.documentElement;
  const dark = root.dataset.theme ? root.dataset.theme === "dark" : matchMedia("(prefers-color-scheme: dark)").matches;
  root.dataset.theme = dark ? "light" : "dark";
  try {
    localStorage.setItem("theme", root.dataset.theme);
  } catch {}
};
addEventListener("hashchange", () => location.reload());
start();
