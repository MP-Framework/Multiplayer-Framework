// Where listings live: Upstash Redis over its REST API when the deployment
// has it (Vercel's Upstash integration sets the variables), else memory (for
// `node dev.js`; on Vercel memory isn't shared between requests, so a real
// deployment needs the database).

const URL_ = process.env.UPSTASH_REDIS_REST_URL || process.env.KV_REST_API_URL;
const TOKEN = process.env.UPSTASH_REDIS_REST_TOKEN || process.env.KV_REST_API_TOKEN;

const KEYS = "sixm:keys";
const entry = (key) => `sixm:srv:${key}`;

// Memory: key -> { value, until (ms) }.
const memory = new Map();

async function redis(commands) {
  const r = await fetch(`${URL_}/pipeline`, {
    method: "POST",
    headers: { Authorization: `Bearer ${TOKEN}`, "Content-Type": "application/json" },
    body: JSON.stringify(commands),
  });
  if (!r.ok) throw new Error(`database: ${r.status}`);
  const out = await r.json();
  for (const o of out) if (o.error) throw new Error(`database: ${o.error}`);
  return out.map((o) => o.result);
}

export const kind = URL_ && TOKEN ? "upstash" : "memory";

/** The stored entry for `key`, or null. */
export async function get(key) {
  if (kind === "memory") {
    const m = memory.get(key);
    return m && m.until > Date.now() ? m.value : null;
  }
  const [v] = await redis([["GET", entry(key)]]);
  return v ? JSON.parse(v) : null;
}

/** Keeps `value` for `key` for `seconds`. */
export async function put(key, value, seconds) {
  if (kind === "memory") {
    memory.set(key, { value, until: Date.now() + seconds * 1000 });
    return;
  }
  await redis([
    ["SET", entry(key), JSON.stringify(value), "EX", String(seconds)],
    ["SADD", KEYS, key],
  ]);
}

export async function remove(key) {
  if (kind === "memory") {
    memory.delete(key);
    return;
  }
  await redis([["DEL", entry(key)], ["SREM", KEYS, key]]);
}

/** Every live entry. */
export async function all() {
  if (kind === "memory") {
    const now = Date.now();
    const out = [];
    for (const [k, m] of memory) {
      if (m.until > now) out.push(m.value);
      else memory.delete(k);
    }
    return out;
  }
  const [keys] = await redis([["SMEMBERS", KEYS]]);
  if (!keys || keys.length === 0) return [];
  const [values] = await redis([["MGET", ...keys.map(entry)]]);
  const gone = keys.filter((_, i) => !values[i]);
  if (gone.length) await redis([["SREM", KEYS, ...gone]]);
  return values.filter(Boolean).map((v) => JSON.parse(v));
}
