const $ = (id) => document.getElementById(id);
// a short link is /t#code; the first links were /id#secret, sent on to /t/id
let id = location.pathname.replace(/^\/t\/?/, "");
const secret = location.hash.slice(1);
const code = id ? "" : secret;
const LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
let raw;
const TABLE_ROWS = 2000;
const NUMBERED = 20000;
let about = null;
let sealed = null;
let note = null;

const fromBase64 = (s) => Uint8Array.from(atob(s.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));

/** The note's name and key out of the code, the way RustyPad makes them. Slow on purpose: every guess has to pay it. */
async function readCode() {
  const text = new TextEncoder();
  const word = await crypto.subtle.importKey("raw", text.encode(code), "PBKDF2", false, ["deriveBits"]);
  const how = { name: "PBKDF2", hash: "SHA-256", salt: text.encode("rustypad"), iterations: 200000 };
  const bytes = new Uint8Array(await crypto.subtle.deriveBits(how, word, 224));
  id = Array.from(bytes.slice(0, 12), (b) => LETTERS[b % 62]).join("");
  raw = bytes.slice(12);
}

async function keyFor(password) {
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
  name(glyph === "lock" ? "Ada teks untuk dibuka" : "Teks tidak bisa dibuka");
}

function name(text) {
  $("tab").textContent = text;
  document.title = `${text} - WaroengMail`;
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
      const answer = await fetch(`/t/api/notes/${id}/open`, { method: "POST" });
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

// ---- the table: rows to pick, and the one in front shown in full beside it

const SECRET = /pass|sandi|pwd|\bpin\b|secret/i;
const sheet = { titles: [], rows: [], at: -1, picked: new Set(), from: 0, masked: false };
let plain = []; // the numbered lines of the text view: { raw, status, el }
let isTable = false;
let only = null; // the status shown, when not all

function readTable(rows, lines) {
  // a first row with an address or a digit in it is data, not titles
  const titled = !rows[0].cells.some((c) => /[@\d]/.test(c));
  const data = titled ? rows.slice(1) : rows;
  const guess = (i) => (data[0].cells[0].includes("@") && ["Email", "Password"][i]) || `Kolom ${i + 1}`;
  sheet.titles = titled ? [...rows[0].cells] : rows[0].cells.map((_, i) => guess(i));
  const notes = data.some((r) => r.note);
  if (notes) sheet.titles.push("Komentar");
  sheet.notes = notes;
  sheet.rows = data.map((r) => ({
    line: r.line,
    raw: lines[r.line - 1],
    status: r.status,
    values: notes ? [...r.cells, r.note.trim().replace(/^\/\/\s*/, "")] : r.cells,
  }));
}

const isNote = (x) => sheet.notes && x === sheet.titles.length - 1;
const shown = (x, value) => (sheet.masked && SECRET.test(sheet.titles[x]) ? "•".repeat(8) : value);

function fill() {
  const table = make("table");
  const head = table.createTHead().insertRow();
  const all = make("th", undefined, "no");
  const pickAllButton = tick("Pilih semua baris", () => pickAll(sheet.picked.size < visible().length));
  all.append(pickAllButton);
  head.append(all);
  sheet.all = pickAllButton;
  sheet.titles.forEach((title, x) => {
    const th = make("th");
    const button = make("button", title);
    th.scope = "col";
    button.title = `Salin semua isi ${title}`;
    button.append(glyph("copy"));
    button.onclick = () => {
      const values = target().map((r) => r.values[x]).filter(Boolean);
      copy(values.join("\n"), `${title} disalin, ${number(values.length)} baris`);
    };
    th.append(button);
    head.append(th);
  });
  const body = table.createTBody();
  sheet.rows.forEach((row, y) => {
    const tr = (row.el = body.insertRow());
    if (row.status) tr.className = `is-${row.status}`;
    const no = make("td", undefined, "no");
    row.tick = tick(`Pilih baris ${row.line}`, (e) => pick(y, e.shiftKey), row.line);
    no.append(row.tick);
    tr.append(no);
    row.cells = row.values.map((value, x) => {
      const td = tr.insertCell();
      if (!value) {
        td.className = "blank";
        return null;
      }
      td.dataset.label = sheet.titles[x];
      const button = make("button", undefined, isNote(x) ? "" : `c${x % 5}`);
      button.append(make("span", value));
      button.title = "Klik untuk menyalin";
      button.onclick = () => {
        goTo(y);
        copy(value, `${sheet.titles[x]} disalin`);
      };
      td.append(button);
      return button.firstChild;
    });
  });
  $("table").replaceChildren(table);
}

function tick(label, act, text = "") {
  const button = make("button", undefined, "tick");
  button.setAttribute("role", "checkbox");
  button.setAttribute("aria-checked", "false");
  button.setAttribute("aria-label", label);
  button.append(make("span", String(text)), glyph("check"));
  button.onclick = act;
  return button;
}

const number = (n) => n.toLocaleString("id-ID");
const list = () => (isTable ? sheet.rows : plain);
const visible = () => list().filter((r) => !r.el.hidden);
/** What copying and downloading act on: the picked rows, or what is shown. */
const target = () => (isTable && sheet.picked.size ? sheet.rows.filter((r) => sheet.picked.has(r)) : visible());
const isWhole = () => target().length === list().length;

function pick(y, range) {
  const row = sheet.rows[y];
  const on = range ? true : !sheet.picked.has(row);
  const [a, b] = range ? [Math.min(y, sheet.from), Math.max(y, sheet.from)] : [y, y];
  for (const r of sheet.rows.slice(a, b + 1)) if (!r.el.hidden) on ? sheet.picked.add(r) : sheet.picked.delete(r);
  sheet.from = y;
  goTo(y);
  tell();
}

function pickAll(on) {
  sheet.picked = new Set(on ? visible() : []);
  tell();
}

/** Brings the buttons and ticks in line with what is picked and shown. */
function tell() {
  for (const r of sheet.rows) {
    const on = sheet.picked.has(r);
    r.tick.setAttribute("aria-checked", on);
    r.el.classList.toggle("picked", on);
  }
  const n = target().length;
  if (sheet.all) sheet.all.setAttribute("aria-checked", sheet.picked.size > 0 && sheet.picked.size === visible().length);
  $("copy-label").textContent = isWhole() && !sheet.picked.size ? "Salin semua" : `Salin ${number(n)} baris`;
  $("copy").disabled = $("save").disabled = !n;
  const total = list().length;
  $("size").textContent = isTable && sheet.picked.size ? `${number(n)} dari ${number(total)} dipilih` : n === total ? `${number(total)} baris` : `${number(n)} dari ${number(total)} baris`;
}

function goTo(y, scroll) {
  if (!sheet.rows[y]) return;
  sheet.rows[sheet.at]?.el.classList.remove("at");
  sheet.at = y;
  sheet.rows[y].el.classList.add("at");
  if (scroll) sheet.rows[y].el.scrollIntoView({ block: "nearest" });
  drawCard();
}

function step(by) {
  let y = sheet.at + by;
  while (sheet.rows[y]?.el.hidden) y += by;
  if (sheet.rows[y]) goTo(y, true);
}

const asMessage = (row) => row.values.flatMap((v, x) => (v && !isNote(x) ? [`${sheet.titles[x]}: ${v}`] : [])).join("\n");

/** An address worth opening: a whole web address, or a bare site name. */
function site(value) {
  const text = /^https?:\/\//i.test(value) ? value : /^([a-z0-9-]+\.)+[a-z]{2,}$/i.test(value) ? `https://${value}` : null;
  return text && URL.canParse(text) ? text : null;
}

function drawCard() {
  const row = sheet.rows[sheet.at];
  const top = make("div", undefined, "card-top");
  const turn = (name, label, by) => {
    const button = make("button", undefined, "tool");
    button.title = label;
    button.setAttribute("aria-label", label);
    button.append(glyph(name));
    button.onclick = () => step(by);
    return button;
  };
  top.append(make("h2", `Baris ${number(row.line)}`), turn("up", "Baris sebelumnya", -1), turn("down", "Baris berikutnya", 1));
  const fields = make("dl");
  row.values.forEach((value, x) => {
    if (!value) return;
    const kind = isNote(x) ? (row.status ? `is-${row.status} said-note` : "") : `c${x % 5}`;
    const dd = make("dd");
    const url = site(value);
    dd.append(make("span", shown(x, value), kind));
    if (url) {
      const a = make("a", undefined, "tool");
      Object.assign(a, { href: url, target: "_blank", rel: "noopener noreferrer", title: `Buka ${new URL(url).host}` });
      a.setAttribute("aria-label", a.title);
      a.append(glyph("open"));
      dd.append(a);
    }
    const button = make("button", undefined, "tool");
    button.title = `Salin ${sheet.titles[x]}`;
    button.setAttribute("aria-label", button.title);
    button.append(glyph("copy"));
    button.onclick = () => copy(value, `${sheet.titles[x]} disalin`);
    dd.append(button);
    fields.append(make("dt", sheet.titles[x]), dd);
  });
  const send = make("button", undefined, "send");
  send.append(glyph("chat"), "Salin sebagai pesan");
  send.onclick = () => copy(asMessage(row), "Pesan disalin");
  top.append(send);
  $("card").replaceChildren(top, fields);
}

// ---- finding, and showing only one status

function sift() {
  const words = $("find").value.trim().toLowerCase();
  let hits = 0;
  for (const r of list()) {
    const fits = (!words || r.raw.toLowerCase().includes(words)) && (!only || (only === "open" ? !r.status && r.raw.trim() : r.status === only));
    r.el.hidden = !fits;
    if (fits) hits++;
    else sheet.picked.delete(r);
  }
  $("hits").textContent = words ? number(hits) : "";
  $("nothing").hidden = hits > 0;
  for (const b of $("marks").children) b.setAttribute("aria-pressed", b.dataset.kind === only);
  light(words);
  if (isTable && hits && sheet.rows[sheet.at]?.el.hidden) goTo(sheet.rows.findIndex((r) => !r.el.hidden));
  tell();
}

function light(words) {
  if (!window.Highlight) return;
  CSS.highlights.delete("found");
  if (!words) return;
  const ranges = [];
  const walk = document.createTreeWalker(isTable ? $("table").querySelector("tbody") : $("text"), NodeFilter.SHOW_TEXT);
  while (walk.nextNode() && ranges.length < 2000) {
    const node = walk.currentNode;
    const text = node.data.toLowerCase();
    if (text.length !== node.data.length) continue;
    for (let at = text.indexOf(words); at >= 0; at = text.indexOf(words, at + words.length)) {
      const range = new Range();
      range.setStart(node, at);
      range.setEnd(node, at + words.length);
      ranges.push(range);
    }
  }
  CSS.highlights.set("found", new Highlight(...ranges));
}

function drawMarks() {
  const counts = { used: 0, dead: 0, active: 0, open: 0 };
  for (const r of list()) if (r.raw.trim()) counts[r.status ?? "open"]++;
  const kinds = [...SAYS, ["open", "tanpa tanda"]].filter(([k]) => counts[k]);
  const buttons = kinds.map(([k, word]) => {
    const button = make("button", `${number(counts[k])} ${word}`, `is-${k}`);
    button.dataset.kind = k;
    button.title = "Klik untuk menampilkan ini saja";
    button.onclick = () => {
      only = only === k ? null : k;
      sift();
    };
    return button;
  });
  // without a single status there is nothing to choose between
  $("marks").replaceChildren(...(counts.used + counts.dead + counts.active ? buttons : []));
}

function view(table) {
  isTable = table;
  $("sheet").hidden = !table;
  $("text").hidden = table;
  $("wrap").hidden = table;
  $("mask").hidden = !table || !sheet.titles.some((t) => SECRET.test(t));
  $("as-table").setAttribute("aria-pressed", table);
  $("as-text").setAttribute("aria-pressed", !table);
  drawMarks();
  sift();
}

/** Puts a text in the editor; numbered lines up to a length the browser can still lay out quickly. */
function put(text) {
  const lines = text.split(/\r?\n/);
  if (lines.length > NUMBERED) {
    $("text").classList.add("huge");
    $("text").textContent = text;
    $("finder").hidden = true;
    plain = [{ raw: text, status: null, el: $("text") }];
  } else {
    plain = lines.map((raw) => ({ raw, status: parts(raw).status, el: line(raw) }));
    $("text").replaceChildren(...plain.map((r) => r.el));
  }
  return lines;
}

function show() {
  $("gate").hidden = $("cipher").hidden = true;
  $("tools").hidden = $("acts").hidden = false;
  name(note.name || "Teks");
  const lines = put(note.text);
  const rows = cells(lines);
  $("once").hidden = !about.once;
  details(true);
  fact("size", "", `${number(note.text.length)} huruf, ${bytes(new TextEncoder().encode(note.text).length)}`);
  $("views").hidden = !rows;
  for (const b of document.querySelectorAll(".of-table")) b.hidden = !rows;
  if (rows) {
    readTable(rows, lines);
    fill();
  }
  view(Boolean(rows));
  if (rows) goTo(0);
  reveal(rows ? $("sheet") : $("text"));
}

// ---- how long the link still works

const date = (at) => new Date(at).toLocaleDateString("id-ID", { day: "numeric", month: "short", year: "numeric" });
const hour = (at) => new Date(at).toLocaleTimeString("id-ID", { hour: "2-digit", minute: "2-digit" });
const bytes = (n) => (n < 1024 ? `${n} byte` : n < 1048576 ? `${number(+(n / 1024).toFixed(1))} KB` : `${number(+(n / 1048576).toFixed(1))} MB`);

function length(ms) {
  const minutes = Math.max(0, Math.round(ms / 60000));
  const [days, hours] = [Math.floor(minutes / 1440), Math.floor((minutes % 1440) / 60)];
  if (days) return days < 7 && hours ? `${days} hari ${hours} jam` : `${days} hari`;
  return hours ? `${hours} jam ${minutes % 60} menit` : `${minutes} menit`;
}
const ago = (at) => (Date.now() - at < 60000 ? "baru saja" : `${length(Date.now() - at)} lalu`);

function fact(id, text, note = "") {
  $("facts").hidden = false;
  $(id).parentElement.hidden = false;
  $(id).textContent = text;
  $(`${id}-note`).textContent = note;
}

let clock;
function stopClock() {
  clearInterval(clock);
  $("facts").hidden = true;
}

/** What is known about the link; `opened` once the text is on the page. */
function details(opened) {
  clearInterval(clock);
  const tick = () => {
    if (about.created) fact("made", date(about.created), `${hour(about.created)}, ${ago(about.created)}`);
    if (about.once) fact("until", "Sekali buka", opened ? "sudah hangus" : "hangus begitu dibuka");
    else if (!about.expires) fact("until", "Tanpa batas", "sampai dicabut");
    else fact("until", date(about.expires), `${hour(about.expires)}, ${about.expires > Date.now() ? `${length(about.expires - Date.now())} lagi` : "sudah habis"}`);
  };
  tick();
  clock = setInterval(tick, 20000);
  if (about.opens !== undefined && !about.once) {
    const count = about.opens + (opened ? 1 : 0);
    fact("opens", count ? `${number(count)} kali` : "Belum pernah", about.last ? `sebelumnya ${ago(about.last)}` : opened ? "ini yang pertama" : "");
  }
  if (!opened && about.size) fact("size", bytes(about.size), "masih terkunci");
  fact("lock", about.password ? "Kata sandi" : "Lewat tautan", about.password ? "dan tautannya" : "tanpa kata sandi");
  postmark(new Date(about.created || Date.now()));
}

function postmark(day) {
  $("day").textContent = day.getDate();
  $("month").textContent = day.toLocaleDateString("id-ID", { month: "short", year: "numeric" }).toUpperCase();
}

// ---- out of the page: clipboard and files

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

async function copy(text, said) {
  try {
    await navigator.clipboard.writeText(text);
    toast(said);
  } catch {
    if (copyOldWay(text)) return toast(said);
    toast("Gagal menyalin, pilih teksnya lalu Ctrl+C");
  }
}

const rawText = () => (isWhole() ? note.text : target().map((r) => r.raw).join("\n"));

function copyAll() {
  const n = target().length;
  copy(rawText(), isWhole() ? "Semua teks disalin" : `${number(n)} baris disalin`);
}

/** Excel splits a CSV at the sign its language uses: ";" where decimals have a comma. */
function csv(rows) {
  const by = (1.5).toLocaleString(navigator.language).includes(",") ? ";" : ",";
  const cell = (v) => (/[";,\r\n]/.test(v) ? `"${v.replaceAll('"', '""')}"` : v);
  return "\ufeff" + [sheet.titles, ...rows.map((r) => r.values)].map((r) => r.map(cell).join(by)).join("\r\n");
}

function save(kind) {
  // the text view may show other lines than the table: a table file comes from the table's rows
  const rows = isTable ? target() : sheet.rows;
  const files = {
    txt: [rawText, "text/plain"],
    csv: [() => csv(rows), "text/csv"],
    json: [() => JSON.stringify(rows.map((r) => Object.fromEntries(sheet.titles.map((t, x) => [t || `Kolom ${x + 1}`, r.values[x]]))), null, 2), "application/json"],
  };
  const [text, type] = files[kind];
  const title = (note.name || "teks").replace(/[\\/:*?"<>|]/g, "_");
  const a = make("a");
  a.href = URL.createObjectURL(new Blob([text()], { type: `${type};charset=utf-8` }));
  a.download = kind === "txt" && /\.[a-z0-9]{1,8}$/i.test(title) ? title : `${title.replace(/\.[a-z0-9]{1,8}$/i, "")}.${kind}`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
  toast(`${a.download} diunduh`);
}

function menu(open) {
  $("save-menu").hidden = !open;
  $("save").setAttribute("aria-expanded", open);
}

function keys(e) {
  if (!note) return;
  const typing = e.target.matches("input");
  const key = e.key.toLowerCase();
  const ctrl = (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey;
  if (key === "escape") {
    if (!$("save-menu").hidden) {
      menu(false);
      return $("save").focus();
    }
    if ($("find").value || only) {
      $("find").value = "";
      only = null;
      return sift();
    }
    return pickAll(false);
  }
  if (ctrl && key === "f" && !$("finder").hidden) {
    e.preventDefault();
    return $("find").select();
  }
  if (typing) return;
  if (ctrl && key === "a") {
    // the page around the text stays out of it
    e.preventDefault();
    if (isTable) pickAll(true);
    else getSelection().selectAllChildren($("text"));
  } else if (ctrl && key === "c" && isTable && sheet.picked.size && getSelection().isCollapsed) {
    e.preventDefault();
    copyAll();
  } else if (ctrl && key === "s") {
    e.preventDefault();
    save("txt");
  } else if (isTable && (key === "arrowdown" || key === "arrowup")) {
    e.preventDefault();
    step(key === "arrowdown" ? 1 : -1);
  }
}

function welcome() {
  name("Kirim teks lewat tautan");
  $("lead").textContent = "Tulis di RustyPad, kirim tautannya, dan hanya pemegang tautan yang bisa membacanya.";
  $("panel").hidden = true;
}

async function start() {
  postmark(new Date());
  if (!id && !code) return welcome();
  scramble();
  if (code) {
    if (!/^[1-9A-Za-z]{10}$/.test(code)) return gate("Tautan tidak lengkap", "Salin ulang tautannya secara utuh.", "off");
    await readCode();
  }
  if (!/^[A-Za-z0-9]{12}$/.test(id)) return gone();
  if (!secret) return gate("Tautan tidak lengkap", "Salin ulang tautannya secara utuh, termasuk bagian setelah tanda #.", "off");
  raw ??= fromBase64(secret);
  try {
    const answer = await fetch(`/t/api/notes/${id}`);
    if (answer.status === 404) return gone();
    if (!answer.ok) throw new Error(String(answer.status));
    about = await answer.json();
  } catch {
    return gate("Gagal memuat", "Cek koneksi internet, lalu muat ulang halaman ini.", "off");
  }
  details(false);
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
$("copy").onclick = copyAll;
$("save").onclick = () => menu($("save-menu").hidden);
$("save-menu").onclick = (e) => {
  const kind = e.target.closest("button")?.dataset.kind;
  menu(false);
  if (kind) save(kind);
};
$("find").oninput = sift;
$("mask").onclick = () => {
  sheet.masked = !sheet.masked;
  $("mask").setAttribute("aria-pressed", sheet.masked);
  for (const r of sheet.rows) r.cells.forEach((cell, x) => cell && (cell.textContent = shown(x, r.values[x])));
  drawCard();
  sift();
};
addEventListener("keydown", keys);
// not links: what follows the # is the key, and has to stay
for (const b of document.querySelectorAll("[data-to]")) b.onclick = () => $(b.dataset.to).scrollIntoView({ behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
addEventListener("pointerdown", (e) => e.target.closest(".drop") || menu(false));
$("as-table").onclick = () => view(true);
$("as-text").onclick = () => view(false);
$("wrap").onclick = () => $("wrap").setAttribute("aria-pressed", !$("text").classList.toggle("loose"));
$("theme").onclick = () => {
  const root = document.documentElement;
  const dark = root.dataset.theme ? root.dataset.theme === "dark" : matchMedia("(prefers-color-scheme: dark)").matches;
  root.dataset.theme = dark ? "light" : "dark";
  try {
    localStorage.setItem("tmail_theme", root.dataset.theme);
  } catch {}
};
addEventListener("hashchange", () => location.reload());
start();
