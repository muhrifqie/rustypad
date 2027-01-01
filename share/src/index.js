import { DurableObject } from "cloudflare:workers";

// The text arrives encrypted; its key stays in the link's fragment, which browsers never send.
const MAX_BYTES = 1_500_000;
const MIN_SECONDS = 60;
const MAX_SECONDS = 7 * 24 * 3600;
const ID = /^[A-Za-z0-9]{12}$/;
const LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

const json = (body, status = 200) =>
  Response.json(body, { status, headers: { "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff" } });

function newId() {
  let id = "";
  while (id.length < 12) {
    const [n] = crypto.getRandomValues(new Uint8Array(1));
    if (n < 248) id += LETTERS[n % 62];
  }
  return id;
}

async function isOwner(request, env) {
  const given = (request.headers.get("Authorization") ?? "").replace(/^Bearer /, "");
  if (!env.UPLOAD_TOKEN || !given) return false;
  const hash = (s) => crypto.subtle.digest("SHA-256", new TextEncoder().encode(s));
  const [a, b] = await Promise.all([hash(given), hash(env.UPLOAD_TOKEN)]);
  return crypto.subtle.timingSafeEqual(a, b);
}

async function readUpTo(request, max) {
  if (Number(request.headers.get("Content-Length")) > max) return null;
  const parts = [];
  let size = 0;
  for await (const part of request.body ?? []) {
    size += part.byteLength;
    if (size > max) return null;
    parts.push(part);
  }
  return new Uint8Array(await new Blob(parts).arrayBuffer());
}

async function create(request, env) {
  const url = new URL(request.url);
  const seconds = Number(url.searchParams.get("seconds"));
  if (!Number.isInteger(seconds) || seconds < MIN_SECONDS || seconds > MAX_SECONDS) return json({ error: "seconds" }, 400);
  const data = await readUpTo(request, MAX_BYTES);
  if (!data) return json({ error: "too_big" }, 413);
  if (data.byteLength < 28) return json({ error: "empty" }, 400);
  const id = newId();
  const expires = Date.now() + seconds * 1000;
  await env.NOTES.getByName(id).put(data, {
    expires,
    once: url.searchParams.get("once") === "1",
    password: url.searchParams.get("password") === "1",
  });
  return json({ id, expires }, 201);
}

export default {
  async fetch(request, env) {
    const [, , kind, id, act, more] = new URL(request.url).pathname.split("/");
    if (kind !== "notes" || more !== undefined) return json({ error: "not_found" }, 404);
    if (!id) {
      if (request.method !== "POST") return json({ error: "method" }, 405);
      return (await isOwner(request, env)) ? create(request, env) : json({ error: "denied" }, 401);
    }
    if (!ID.test(id)) return json({ error: "gone" }, 404);
    const note = env.NOTES.getByName(id);
    if (request.method === "DELETE" && !act) {
      if (!(await isOwner(request, env))) return json({ error: "denied" }, 401);
      await note.revoke();
      return json({ ok: true });
    }
    if (request.method === "GET" && !act) {
      const about = await note.about();
      return about ? json(about) : json({ error: "gone" }, 404);
    }
    // a POST, so that the link previews of chat apps don't use up a link that opens once
    if (request.method === "POST" && act === "open") {
      const data = await note.open();
      if (!data) return json({ error: "gone" }, 404);
      return new Response(data, {
        headers: { "Content-Type": "application/octet-stream", "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff" },
      });
    }
    return json({ error: "method" }, 405);
  },
};

export class Note extends DurableObject {
  async put(data, about) {
    await this.ctx.storage.put({ data, about });
    await this.ctx.storage.setAlarm(about.expires);
  }

  async about() {
    const about = await this.ctx.storage.get("about");
    return about && about.expires > Date.now() ? about : null;
  }

  async open() {
    // no other opening may read between the look and the deletion
    return this.ctx.blockConcurrencyWhile(async () => {
      const about = await this.about();
      if (!about) return null;
      const data = await this.ctx.storage.get("data");
      if (about.once) await this.revoke();
      return data;
    });
  }

  async revoke() {
    await this.ctx.storage.deleteAlarm();
    await this.ctx.storage.deleteAll();
  }

  async alarm() {
    await this.ctx.storage.deleteAll();
  }
}
