// Accounts and the notes kept in step between computers. RustyPad derives two keys from the password: one signs in here,
// the other locks the notes' key and never leaves the computer. What is stored here can't be read here.

const MAX_DATA = 1_450_000;
const MAX_BODY = 1_500_000;
const MAX_ITEMS = 500;
const MAX_TOTAL = 30_000_000;
/// Small changes skip the count of the whole account.
const SMALL = 20_000;
const PAGE_BYTES = 3_000_000;
const PAGE_ITEMS = 60;
const TRASH_DAYS = 30;
const DAY = 86_400_000;
const SESSION_DAYS = 180;

const EMAIL = /^[^\s@]{1,64}@[^\s@]{1,190}\.[^\s@]{2,24}$/;
const KEY = /^[A-Za-z0-9+/]{43}=$/;
const WRAPPED = /^[A-Za-z0-9+/]{40,200}={0,2}$/;
const ITEM = /^[a-z0-9-]{4,40}$/;
const DATA = /^[A-Za-z0-9+/]+={0,2}$/;

const json = (body, status = 200) =>
  Response.json(body, { status, headers: { "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff" } });
const no = (error, status = 400) => json({ error }, status);

async function hash(text) {
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)));
  return bytes.toHex();
}

function same(a, b) {
  const [x, y] = [a, b].map((s) => new TextEncoder().encode(s));
  return x.byteLength === y.byteLength && crypto.subtle.timingSafeEqual(x, y);
}

async function read(request) {
  if (Number(request.headers.get("Content-Length")) > MAX_BODY) return null;
  const parts = [];
  let size = 0;
  for await (const part of request.body ?? []) {
    size += part.byteLength;
    if (size > MAX_BODY) return null;
    parts.push(part);
  }
  try {
    const body = JSON.parse(await new Blob(parts).text());
    return body && typeof body === "object" ? body : {};
  } catch {
    return {};
  }
}

const emailOf = (body) => String(body.email ?? "").trim().toLowerCase();
const deviceOf = (body) => String(body.device ?? "").replace(/[\p{C}]/gu, "").trim().slice(0, 60) || "PC Windows";

// ---- guessing ------------------------------------------------------------------------------------------------------

/** Counts a try before it is looked at, so that many at once can't slip past. */
async function tooMany(env, key, most, span) {
  const now = Date.now();
  const row = await env.DB.prepare(
    `INSERT INTO tries (key, count, until) VALUES (?1, 1, ?2)
     ON CONFLICT (key) DO UPDATE SET
       count = CASE WHEN until < ?3 THEN 1 ELSE count + 1 END,
       until = CASE WHEN until < ?3 THEN ?2 ELSE until END
     RETURNING count`,
  )
    .bind(key, now + span, now)
    .first();
  return row.count > most;
}

const ipOf = (request) => request.headers.get("CF-Connecting-IP") ?? "local";

async function guessing(request, env, email) {
  const [one, all] = await Promise.all([
    tooMany(env, `masuk:${await hash(email)}:${ipOf(request)}`, 10, 15 * 60_000),
    tooMany(env, `masuk-ip:${ipOf(request)}`, 60, 60 * 60_000),
  ]);
  return one || all;
}

const calm = (request, env, email) =>
  hash(email).then((h) => env.DB.prepare("DELETE FROM tries WHERE key = ?").bind(`masuk:${h}:${ipOf(request)}`).run());

// ---- accounts ------------------------------------------------------------------------------------------------------

async function newSession(env, user, device) {
  const token = crypto.getRandomValues(new Uint8Array(32)).toHex();
  const now = Date.now();
  await env.DB.prepare("INSERT INTO sessions (token, id, user_id, device, created, last) VALUES (?, ?, ?, ?, ?, ?)")
    .bind(await hash(token), crypto.randomUUID(), user, device, now, now)
    .run();
  return token;
}

async function signUp(request, env, body) {
  const email = emailOf(body);
  if (!EMAIL.test(email)) return no("email");
  if (![body.auth, body.recovery_auth].every((k) => KEY.test(k)) || ![body.wrapped, body.recovery_wrapped].every((k) => WRAPPED.test(k))) return no("keys");
  if (await tooMany(env, `daftar:${ipOf(request)}`, 8, DAY)) return no("slow_down", 429);
  const id = crypto.randomUUID();
  const made = await env.DB.prepare(
    `INSERT INTO users (id, email, auth, recovery_auth, wrapped, recovery_wrapped, created) VALUES (?, ?, ?, ?, ?, ?, ?)
     ON CONFLICT (email) DO NOTHING RETURNING id`,
  )
    .bind(id, email, await hash(body.auth), await hash(body.recovery_auth), body.wrapped, body.recovery_wrapped, Date.now())
    .first();
  if (!made) return no("taken", 409);
  return json({ token: await newSession(env, id, deviceOf(body)) }, 201);
}

async function signIn(request, env, body) {
  const email = emailOf(body);
  if (!EMAIL.test(email) || !KEY.test(body.auth)) return no("denied", 401);
  if (await guessing(request, env, email)) return no("slow_down", 429);
  const user = await env.DB.prepare("SELECT id, auth, wrapped FROM users WHERE email = ?").bind(email).first();
  if (!same(await hash(body.auth), user?.auth ?? "")) return no("denied", 401);
  await calm(request, env, email);
  return json({ token: await newSession(env, user.id, deviceOf(body)), wrapped: user.wrapped });
}

/** With the recovery code: first the locked key is handed out, then it comes back locked with the new password. */
async function recover(request, env, body) {
  const email = emailOf(body);
  if (!EMAIL.test(email) || !KEY.test(body.recovery_auth)) return no("denied", 401);
  if (await guessing(request, env, email)) return no("slow_down", 429);
  const user = await env.DB.prepare("SELECT id, recovery_auth, recovery_wrapped FROM users WHERE email = ?").bind(email).first();
  if (!same(await hash(body.recovery_auth), user?.recovery_auth ?? "")) return no("denied", 401);
  await calm(request, env, email);
  if (body.auth === undefined) return json({ recovery_wrapped: user.recovery_wrapped });
  if (!KEY.test(body.auth) || !WRAPPED.test(body.wrapped)) return no("keys");
  await env.DB.batch([
    env.DB.prepare("UPDATE users SET auth = ?, wrapped = ? WHERE id = ?").bind(await hash(body.auth), body.wrapped, user.id),
    env.DB.prepare("DELETE FROM sessions WHERE user_id = ?").bind(user.id),
  ]);
  return json({ token: await newSession(env, user.id, deviceOf(body)) });
}

async function sessionOf(request, env) {
  const given = (request.headers.get("Authorization") ?? "").replace(/^Bearer /, "");
  if (!/^[0-9a-f]{64}$/.test(given)) return null;
  const session = await env.DB.prepare(
    "SELECT s.token, s.id, s.user_id, s.last, u.email, u.seq, u.created FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.token = ?",
  )
    .bind(await hash(given))
    .first();
  const now = Date.now();
  if (!session || session.last < now - SESSION_DAYS * DAY) return null;
  if (session.last < now - 5 * 60_000) await env.DB.prepare("UPDATE sessions SET last = ? WHERE token = ?").bind(now, session.token).run();
  return session;
}

async function overview(env, session) {
  const [devices, sum] = await env.DB.batch([
    env.DB.prepare("SELECT id, device, created, last FROM sessions WHERE user_id = ? ORDER BY last DESC LIMIT 50").bind(session.user_id),
    env.DB.prepare("SELECT COUNT(*) AS items, COALESCE(SUM(size), 0) AS bytes FROM items WHERE user_id = ? AND deleted = 0").bind(session.user_id),
  ]);
  return json({
    created: session.created,
    ...sum.results[0],
    most: MAX_TOTAL,
    devices: devices.results.map((d) => ({ ...d, here: d.id === session.id })),
  });
}

/** What can't be undone asks for the password once more, also from a computer that is signed in. */
async function knowsPassword(request, env, session, auth) {
  if (!KEY.test(auth)) return no("denied", 403);
  if (await guessing(request, env, session.email)) return no("slow_down", 429);
  const user = await env.DB.prepare("SELECT auth FROM users WHERE id = ?").bind(session.user_id).first();
  if (!same(await hash(auth), user?.auth ?? "")) return no("denied", 403);
  await calm(request, env, session.email);
  return null;
}

async function changePassword(request, env, session, body) {
  const refused = await knowsPassword(request, env, session, body.auth);
  if (refused) return refused;
  if (!KEY.test(body.new_auth) || !WRAPPED.test(body.wrapped)) return no("keys");
  await env.DB.batch([
    env.DB.prepare("UPDATE users SET auth = ?, wrapped = ? WHERE id = ?").bind(await hash(body.new_auth), body.wrapped, session.user_id),
    env.DB.prepare("DELETE FROM sessions WHERE user_id = ? AND token <> ?").bind(session.user_id, session.token),
  ]);
  return json({ ok: true });
}

async function deleteAccount(request, env, session, body) {
  const refused = await knowsPassword(request, env, session, body.auth);
  if (refused) return refused;
  await env.DB.batch([
    env.DB.prepare("DELETE FROM items WHERE user_id = ?").bind(session.user_id),
    env.DB.prepare("DELETE FROM sessions WHERE user_id = ?").bind(session.user_id),
    env.DB.prepare("DELETE FROM users WHERE id = ?").bind(session.user_id),
  ]);
  return json({ ok: true });
}

// ---- notes ---------------------------------------------------------------------------------------------------------

async function pull(env, session, since) {
  if (since >= session.seq) return json({ items: [], more: false });
  const { results } = await env.DB.prepare("SELECT id, seq, size FROM items WHERE user_id = ? AND seq > ? ORDER BY seq LIMIT ?")
    .bind(session.user_id, since, PAGE_ITEMS + 1)
    .all();
  let bytes = 0;
  const some = results.slice(0, PAGE_ITEMS).filter((item, i) => (bytes += item.size) <= PAGE_BYTES || i === 0);
  if (!some.length) return json({ items: [], more: false });
  const last = some.at(-1).seq;
  const items = await env.DB.prepare(
    "SELECT id, rev, seq, deleted, updated, CASE WHEN deleted THEN '' ELSE data END AS data FROM items WHERE user_id = ? AND seq > ? AND seq <= ? ORDER BY seq",
  )
    .bind(session.user_id, since, last)
    .all();
  return json({ items: items.results, more: results.length > some.length });
}

async function isFull(env, session, id, size) {
  const sum = await env.DB.prepare("SELECT COUNT(*) AS items, COALESCE(SUM(size), 0) AS bytes FROM items WHERE user_id = ? AND deleted = 0 AND id <> ?")
    .bind(session.user_id, id)
    .first();
  return sum.items >= MAX_ITEMS || sum.bytes + size > MAX_TOTAL;
}

/** Takes a change only when it was made from the newest version: else the other one has to be looked at first. */
async function push(env, session, id, body) {
  const base = body.base;
  if (!ITEM.test(id) || !Number.isInteger(base) || base < 0) return no("item");
  if (typeof body.data !== "string" || body.data.length > MAX_DATA) return no("too_big", 413);
  if (!DATA.test(body.data)) return no("item");
  const size = body.data.length;
  if ((base === 0 || size > SMALL) && (await isFull(env, session, id, size))) return no("full", 507);
  const [, done] = await env.DB.batch([
    env.DB.prepare("UPDATE users SET seq = seq + 1 WHERE id = ?").bind(session.user_id),
    env.DB.prepare(
      `INSERT INTO items (user_id, id, rev, seq, deleted, updated, size, data)
       SELECT ?1, ?2, ?3 + 1, seq, 0, ?4, ?5, ?6 FROM users WHERE id = ?1
       ON CONFLICT (user_id, id) DO UPDATE SET rev = items.rev + 1, seq = excluded.seq, deleted = 0, updated = excluded.updated, size = excluded.size, data = excluded.data
       WHERE items.rev = ?3
       RETURNING rev, seq`,
    ).bind(session.user_id, id, base, Date.now(), size, body.data),
  ]);
  return done.results[0] ? json(done.results[0]) : no("changed", 409);
}

/** The text stays for a while, to be taken back. */
async function drop(env, session, id, base) {
  if (!ITEM.test(id) || !Number.isInteger(base)) return no("item");
  const [, done] = await env.DB.batch([
    env.DB.prepare("UPDATE users SET seq = seq + 1 WHERE id = ?").bind(session.user_id),
    env.DB.prepare(
      `UPDATE items SET deleted = 1, rev = rev + 1, updated = ?4, seq = (SELECT seq FROM users WHERE id = ?1)
       WHERE user_id = ?1 AND id = ?2 AND rev = ?3 AND deleted = 0 RETURNING rev, seq`,
    ).bind(session.user_id, id, base, Date.now()),
  ]);
  return done.results[0] ? json(done.results[0]) : no("changed", 409);
}

async function trash(env, session) {
  const { results } = await env.DB.prepare(
    "SELECT id, updated, data FROM items WHERE user_id = ? AND deleted = 1 AND size > 0 AND size < 200000 ORDER BY updated DESC LIMIT 20",
  )
    .bind(session.user_id)
    .all();
  return json({ items: results });
}

// ---- the ways in ---------------------------------------------------------------------------------------------------

export async function account(request, env, url, what, id) {
  const method = request.method;
  const body = ["POST", "PUT"].includes(method) ? await read(request) : {};
  if (!body) return no("too_big", 413);
  if (what === "daftar" && method === "POST") return signUp(request, env, body);
  if (what === "masuk" && method === "POST") return signIn(request, env, body);
  if (what === "pulihkan" && method === "POST") return recover(request, env, body);
  const session = await sessionOf(request, env);
  if (!session) return no("signed_out", 401);
  switch (`${method} ${what}`) {
    case "GET saya":
      return overview(env, session);
    case "POST hapus":
      return deleteAccount(request, env, session, body);
    case "POST sandi":
      return changePassword(request, env, session, body);
    case "POST keluar":
      await env.DB.prepare("DELETE FROM sessions WHERE token = ?").bind(session.token).run();
      return json({ ok: true });
    case "DELETE perangkat":
      await env.DB.prepare("DELETE FROM sessions WHERE user_id = ? AND id = ?").bind(session.user_id, id ?? "").run();
      return json({ ok: true });
    case "GET catatan":
      return pull(env, session, Math.max(0, Math.trunc(Number(url.searchParams.get("since"))) || 0));
    case "PUT catatan":
      return push(env, session, id ?? "", body);
    case "DELETE catatan":
      return drop(env, session, id ?? "", Number(url.searchParams.get("base") ?? NaN));
    case "GET sampah":
      return trash(env, session);
  }
  return no("not_found", 404);
}

/** Once a day: what was deleted long ago loses its text. The row stays, so that a computer that was off hears of it. */
export async function tidy(env) {
  const now = Date.now();
  await env.DB.batch([
    env.DB.prepare("UPDATE items SET data = '', size = 0 WHERE deleted = 1 AND size > 0 AND updated < ?").bind(now - TRASH_DAYS * DAY),
    env.DB.prepare("DELETE FROM sessions WHERE last < ?").bind(now - SESSION_DAYS * DAY),
    env.DB.prepare("DELETE FROM tries WHERE until < ?").bind(now),
  ]);
}
