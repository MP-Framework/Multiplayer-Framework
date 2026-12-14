// Portions ported from GotTwoApples (https://github.com/TideOPL/GotTwoApples), master/src, by TideOPL, GPL-3.0-or-later.
// Tests for abuse limits, trusted-proxy IP parsing, and Upstash Redis enforcement.

import { test } from "node:test";
import assert from "node:assert/strict";
import { generateKeyPairSync, sign } from "node:crypto";
import { request as httpRequest } from "node:http";

import { POST } from "../routes/heartbeat.js";
import { GET } from "../routes/servers.js";
import { createDevServer } from "../dev.js";
import {
  DEFAULT_LIST_BURST,
  DEFAULT_LIST_RATE_PER_MIN,
  DEFAULT_MAX_BODY_BYTES,
  DEFAULT_MAX_SERVERS,
  DEFAULT_MAX_SERVERS_PER_IP,
  canonicalizeIp,
  clientAddress,
  parseTrustedProxy,
  readLimits,
} from "../lib/limits.js";
import { KEEP_FOR, fromAddress } from "../lib/listing.js";
import {
  PRUNE_KEYS_LUA,
  PUT_SERVER_LUA,
  REMOVE_SERVER_LUA,
  TOKEN_BUCKET_LUA,
  createMemoryStore,
  createUpstashStore,
  setStore,
} from "../lib/store.js";

function server() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const key = publicKey.export({ format: "der", type: "spki" }).subarray(12).toString("hex");
  return { key, privateKey };
}

const listing = {
  name: "Test Arena",
  description: "abuse limits test",
  tags: ["test"],
  port: 30120,
  players: ["p1"],
  max_players: 16,
  fingerprint: "cd".repeat(32),
  version: 6,
};

function beat(s, fields, time, headers = { "x-real-ip": "203.0.113.7" }) {
  const payload = JSON.stringify({ key: s.key, time, ...fields });
  const sig = sign(null, Buffer.from(payload), s.privateKey).toString("hex");
  return new Request("http://list/api/heartbeat", {
    method: "POST",
    headers,
    body: JSON.stringify({ payload, sig }),
  });
}

async function withEnv(vars, fn) {
  const prev = {};
  for (const [k, v] of Object.entries(vars)) {
    prev[k] = process.env[k];
    if (v === undefined) delete process.env[k];
    else process.env[k] = String(v);
  }
  try {
    return await fn();
  } finally {
    for (const [k, v] of Object.entries(prev)) {
      if (v === undefined) delete process.env[k];
      else process.env[k] = v;
    }
  }
}

/**
 * Minimal fake Upstash Redis REST `/pipeline` server driven by an explicit clock.
 * Implements the Redis commands and atomic Lua scripts used by `lib/store.js`.
 */
function createFakeUpstash({ token = "test-token", now, beforePipeline } = {}) {
  // key -> { type: "string"|"set", value: string|Set<string>, until: number (ms, Infinity = no expiry) }
  const db = new Map();

  function live(key) {
    const rec = db.get(key);
    if (!rec) return null;
    if (rec.until <= now()) {
      db.delete(key);
      return null;
    }
    return rec;
  }

  function getSet(key) {
    const rec = live(key);
    if (!rec) return null;
    if (rec.type !== "set") throw new Error("WRONGTYPE");
    return rec.value;
  }

  function ensureSet(key) {
    let rec = live(key);
    if (!rec) {
      rec = { type: "set", value: new Set(), until: Infinity };
      db.set(key, rec);
    }
    if (rec.type !== "set") throw new Error("WRONGTYPE");
    return rec;
  }

  // How many times each command ran, scripts' inner commands included.
  const ops = new Map();

  function execCmd(cmd) {
    const op = String(cmd[0]).toUpperCase();
    ops.set(op, (ops.get(op) || 0) + 1);
    if (op === "GET") {
      const rec = live(cmd[1]);
      return rec && rec.type === "string" ? rec.value : null;
    }
    if (op === "MGET") {
      return cmd.slice(1).map((k) => {
        const rec = live(k);
        return rec && rec.type === "string" ? rec.value : null;
      });
    }
    if (op === "SET") {
      let until = Infinity;
      for (let i = 3; i < cmd.length; i += 2) {
        if (String(cmd[i]).toUpperCase() === "EX") until = now() + Number(cmd[i + 1]) * 1000;
      }
      db.set(cmd[1], { type: "string", value: String(cmd[2]), until });
      return "OK";
    }
    if (op === "DEL") {
      let n = 0;
      for (const k of cmd.slice(1)) if (db.delete(k)) n++;
      return n;
    }
    if (op === "EXISTS") {
      return live(cmd[1]) ? 1 : 0;
    }
    if (op === "EXPIRE") {
      const rec = live(cmd[1]);
      if (!rec) return 0;
      rec.until = now() + Number(cmd[2]) * 1000;
      return 1;
    }
    if (op === "SADD") {
      const rec = ensureSet(cmd[1]);
      let added = 0;
      for (const m of cmd.slice(2)) {
        if (!rec.value.has(m)) {
          rec.value.add(m);
          added++;
        }
      }
      return added;
    }
    if (op === "SREM") {
      const s = getSet(cmd[1]);
      if (!s) return 0;
      let removed = 0;
      for (const m of cmd.slice(2)) if (s.delete(m)) removed++;
      return removed;
    }
    if (op === "SMEMBERS") {
      const s = getSet(cmd[1]);
      return s ? [...s] : [];
    }
    if (op === "SCARD") {
      const s = getSet(cmd[1]);
      return s ? s.size : 0;
    }
    if (op === "ZADD") {
      let rec = live(cmd[1]);
      if (!rec) {
        rec = { type: "zset", value: new Map(), until: Infinity };
        db.set(cmd[1], rec);
      }
      let added = 0;
      for (let i = 2; i < cmd.length; i += 2) {
        if (!rec.value.has(cmd[i + 1])) added++;
        rec.value.set(cmd[i + 1], Number(cmd[i]));
      }
      return added;
    }
    if (op === "ZREM") {
      const rec = live(cmd[1]);
      if (!rec) return 0;
      let removed = 0;
      for (const m of cmd.slice(2)) if (rec.value.delete(m)) removed++;
      return removed;
    }
    if (op === "ZRANGEBYSCORE") {
      const rec = live(cmd[1]);
      if (!rec) return [];
      const lo = cmd[2] === "-inf" ? -Infinity : Number(cmd[2]);
      const hi = cmd[3] === "+inf" ? Infinity : Number(cmd[3]);
      let out = [...rec.value].filter(([, s]) => s >= lo && s <= hi).sort((a, b) => a[1] - b[1]).map(([m]) => m);
      const li = cmd.findIndex((c) => String(c).toUpperCase() === "LIMIT");
      if (li !== -1) out = out.slice(Number(cmd[li + 1]), Number(cmd[li + 1]) + Number(cmd[li + 2]));
      return out;
    }
    if (op === "ZSCORE") {
      const rec = live(cmd[1]);
      return rec && rec.value.has(cmd[2]) ? String(rec.value.get(cmd[2])) : null;
    }
    if (op === "PTTL") {
      const rec = live(cmd[1]);
      if (!rec) return -2;
      return rec.until === Infinity ? -1 : rec.until - now();
    }
    if (op === "SSCAN") {
      // Cursor "0" starts; later cursors name the last member returned, so
      // members removed during the walk never make it skip others.
      const s = getSet(cmd[1]);
      const members = s ? [...s].sort() : [];
      const ci = cmd.findIndex((c, i) => i > 2 && String(c).toUpperCase() === "COUNT");
      const count = ci === -1 ? 10 : Number(cmd[ci + 1]);
      const after = cmd[2] === "0" ? null : String(cmd[2]).slice(2);
      const rest = after === null ? members : members.filter((m) => m > after);
      const page = rest.slice(0, count);
      const next = page.length === rest.length ? "0" : `c:${page[page.length - 1]}`;
      return [next, page];
    }
    if (op === "ZCARD") {
      const rec = live(cmd[1]);
      return rec ? rec.value.size : 0;
    }
    if (op === "SISMEMBER") {
      const s = getSet(cmd[1]);
      return s && s.has(cmd[2]) ? 1 : 0;
    }
    if (op === "EVAL") {
      const script = cmd[1];
      const numKeys = Number(cmd[2]);
      const keys = cmd.slice(3, 3 + numKeys);
      const argv = cmd.slice(3 + numKeys);
      for (const k of keys) assert.ok(k.length > 0, "EVAL KEYS entries must be non-empty");

      if (script === TOKEN_BUCKET_LUA) {
        const nowMs = Number(argv[0]);
        const cap = Number(argv[1]);
        const rate = Number(argv[2]);
        const ttl = Number(argv[3]);
        const unit = Number(argv[4]);
        let tokens = cap;
        let lastMs = nowMs;
        const cur = execCmd(["GET", keys[0]]);
        if (cur) {
          const sep = cur.indexOf(":");
          if (sep !== -1) {
            const t = Number(cur.slice(0, sep));
            const ts = Number(cur.slice(sep + 1));
            if (Number.isFinite(t) && Number.isFinite(ts)) {
              tokens = t;
              lastMs = ts;
            }
          }
        }
        let elapsed = nowMs - lastMs;
        if (elapsed > 0) {
          const maxElapsed = Math.ceil(cap / rate);
          if (elapsed > maxElapsed) elapsed = maxElapsed;
          tokens = Math.min(cap, tokens + elapsed * rate);
          lastMs = nowMs;
        }
        if (tokens >= unit) {
          tokens -= unit;
          execCmd(["SET", keys[0], `${tokens}:${lastMs}`, "EX", String(ttl)]);
          return [1, 0];
        }
        execCmd(["SET", keys[0], `${tokens}:${lastMs}`, "EX", String(ttl)]);
        const deficit = unit - tokens;
        const waitMs = Math.ceil(deficit / rate);
        return [0, Math.max(1, Math.ceil(waitMs / 1000))];
      }

      if (script === PUT_SERVER_LUA) {
        const [
          key,
          val,
          ttlStr,
          maxSrvStr,
          maxIpStr,
          entryPrefix,
          ipPrefix,
          ownerIp,
          beatTimeStr,
          nowSecStr,
          minIntervalStr,
          nowMsStr,
        ] = argv;
        const nowMsArg = nowMsStr !== "" && nowMsStr !== undefined ? Number(nowMsStr) : null;
        const expKey = `${keys[1]}:exp`;
        const ttl = Number(ttlStr);
        const maxServers = Number(maxSrvStr);
        const maxPerIp = Number(maxIpStr);
        const beatTime = beatTimeStr !== "" && beatTimeStr !== undefined ? Number(beatTimeStr) : null;
        const nowSec = nowSecStr !== "" && nowSecStr !== undefined ? Number(nowSecStr) : null;
        const minInterval = minIntervalStr !== "" && minIntervalStr !== undefined ? Number(minIntervalStr) : 0;

        const curVal = execCmd(["GET", keys[0]]);
        const existing = curVal !== null;

        if (existing && (beatTime !== null || (minInterval > 0 && nowSec !== null))) {
          try {
            const prev = JSON.parse(curVal);
            if (prev && typeof prev === "object") {
              if (beatTime !== null && typeof prev.time === "number" && beatTime <= prev.time) {
                return [0, "old"];
              }
              if (minInterval > 0 && nowSec !== null && typeof prev.seen === "number") {
                const delta = nowSec - prev.seen;
                if (delta < minInterval) {
                  return [0, "interval", Math.max(1, Math.ceil(minInterval - delta))];
                }
              }
            }
          } catch {}
        }

        let oldOwner = execCmd(["GET", keys[2]]);
        if (!oldOwner) oldOwner = null;

        const hasIp = Boolean(ownerIp);
        const ipKey = hasIp ? (keys[3] || `${ipPrefix}${ownerIp}`) : null;

        const ownerPrefix = keys[2].slice(0, keys[2].length - key.length);
        const pruneAndCount = (setKey, setIp = null) => {
          const members = execCmd(["SMEMBERS", setKey]);
          let liveCount = 0;
          for (const m of members) {
            let keep = execCmd(["EXISTS", entryPrefix + m]) === 1;
            if (keep && setIp !== null) keep = execCmd(["GET", ownerPrefix + m]) === setIp;
            if (keep) liveCount++;
            else execCmd(["SREM", setKey, m]);
          }
          return liveCount;
        };

        const scanKey = `${expKey}:scan`;
        const doneKey = `${expKey}:done`;
        const reconcile = (budget, below) => {
          if (nowMsArg === null || execCmd(["GET", doneKey]) !== null) return;
          let cursor = execCmd(["GET", scanKey]) || "0";
          let seen = 0;
          do {
            const [next, page] = execCmd(["SSCAN", keys[1], cursor, "COUNT", "64"]);
            cursor = next;
            for (const m of page) {
              seen++;
              if (execCmd(["ZSCORE", expKey, m]) === null) {
                let left = execCmd(["PTTL", entryPrefix + m]);
                if (left === -2) {
                  execCmd(["SREM", keys[1], m]);
                } else {
                  if (left < 0) left = ttl * 1000;
                  execCmd(["ZADD", expKey, String(nowMsArg + left), m]);
                }
              }
            }
          } while (!(cursor === "0" || seen >= budget || (below !== null && execCmd(["SCARD", keys[1]]) < below)));
          if (cursor === "0") {
            execCmd(["DEL", scanKey]);
            execCmd(["SET", doneKey, "1", "EX", "3600"]);
          } else {
            execCmd(["SET", scanKey, cursor]);
          }
        };

        const sameIp = existing && hasIp && (oldOwner === ownerIp || execCmd(["SISMEMBER", ipKey, key]) === 1);
        if (ipKey !== null && !sameIp) {
          let ipCount = execCmd(["SCARD", ipKey]);
          if (ipCount >= maxPerIp) ipCount = pruneAndCount(ipKey, ownerIp);
          if (ipCount >= maxPerIp) return [0, "ip"];
        }
        reconcile(64, null);
        if (!existing) {
          let gCount = execCmd(["SCARD", keys[1]]);
          if (gCount >= maxServers) {
            if (nowMsArg !== null) {
              for (const m of execCmd(["ZRANGEBYSCORE", expKey, "-inf", String(nowMsArg), "LIMIT", "0", "512"])) {
                if (execCmd(["EXISTS", entryPrefix + m]) === 0) {
                  execCmd(["SREM", keys[1], m]);
                  execCmd(["ZREM", expKey, m]);
                }
              }
            }
            gCount = execCmd(["SCARD", keys[1]]);
          }
          if (gCount >= maxServers) {
            reconcile(512, maxServers);
            gCount = execCmd(["SCARD", keys[1]]);
          }
          if (gCount >= maxServers) return [0, "global"];
        }
        execCmd(["SET", keys[0], val, "EX", String(ttl)]);
        execCmd(["SADD", keys[1], key]);
        if (nowMsArg !== null) execCmd(["ZADD", expKey, String(nowMsArg + ttl * 1000), key]);
        if (oldOwner !== null && oldOwner !== ownerIp) {
          execCmd(["SREM", `${ipPrefix}${oldOwner}`, key]);
        }
        if (hasIp) {
          execCmd(["SET", keys[2], ownerIp, "EX", String(ttl)]);
          execCmd(["SADD", ipKey, key]);
          execCmd(["EXPIRE", ipKey, String(ttl + 60)]);
        } else {
          execCmd(["DEL", keys[2]]);
        }
        return [1, "ok"];
      }

      if (script === REMOVE_SERVER_LUA) {
        const [key, ipPrefix, beatTimeStr] = argv;
        const beatTime = beatTimeStr !== "" && beatTimeStr !== undefined ? Number(beatTimeStr) : null;
        if (beatTime !== null) {
          const curVal = execCmd(["GET", keys[0]]);
          if (curVal !== null) {
            try {
              const prev = JSON.parse(curVal);
              if (prev && typeof prev === "object" && typeof prev.time === "number" && beatTime <= prev.time) {
                return [0, "old"];
              }
            } catch {}
          }
        }
        const oldOwner = execCmd(["GET", keys[2]]);
        execCmd(["DEL", keys[0], keys[2]]);
        execCmd(["SREM", keys[1], key]);
        execCmd(["ZREM", `${keys[1]}:exp`, key]);
        if (oldOwner) execCmd(["SREM", `${ipPrefix}${oldOwner}`, key]);
        return [1, "ok"];
      }

      if (script === PRUNE_KEYS_LUA) {
        const entryPrefix = argv[0];
        let removed = 0;
        for (let i = 1; i < argv.length; i++) {
          const k = argv[i];
          if (execCmd(["EXISTS", entryPrefix + k]) === 0) {
            removed += execCmd(["SREM", keys[0], k]);
            execCmd(["ZREM", `${keys[0]}:exp`, k]);
          }
        }
        return removed;
      }

      throw new Error("unexpected EVAL script");
    }
    throw new Error(`unsupported Redis command: ${op}`);
  }

  async function fetchImpl(url, init) {
    assert.equal(url, "https://fake-upstash.test/pipeline");
    assert.equal(init.method, "POST");
    assert.equal(init.headers.Authorization, `Bearer ${token}`);
    const commands = JSON.parse(init.body);
    if (beforePipeline) await beforePipeline(commands);
    const out = commands.map((c) => {
      try {
        return { result: execCmd(c) };
      } catch (e) {
        return { error: String(e.message || e) };
      }
    });
    return new Response(JSON.stringify(out), { status: 200, headers: { "Content-Type": "application/json" } });
  }

  return { fetchImpl, db, execCmd, ops };
}

test("readLimits defaults and env overrides", () => {
  const def = readLimits({});
  assert.equal(def.maxServers, DEFAULT_MAX_SERVERS);
  assert.equal(def.maxServersPerIp, DEFAULT_MAX_SERVERS_PER_IP);
  assert.equal(def.maxBodyBytes, DEFAULT_MAX_BODY_BYTES);
  assert.equal(def.listRatePerMin, DEFAULT_LIST_RATE_PER_MIN);
  assert.equal(def.listBurst, DEFAULT_LIST_BURST);
  assert.equal(def.heartbeatBurst, 25);
  assert.equal(def.heartbeatRatePerMin, 120);
  assert.equal(def.beatMinInterval, 10);
  assert.equal(def.trustedProxy.kind, "none");

  const custom = readLimits({
    MAX_SERVERS: "500",
    MAX_SERVERS_PER_IP: "40",
    MAX_BODY_BYTES: "8192",
    HEARTBEAT_MIN_INTERVAL_SECS: "0",
    LIST_RATE_PER_MIN: "30",
    LIST_BURST: "5",
    TRUSTED_PROXY: "loopback",
  });
  assert.equal(custom.maxServers, 500);
  assert.equal(custom.maxServersPerIp, 40);
  assert.equal(custom.maxBodyBytes, 8192);
  assert.equal(custom.beatMinInterval, 0);
  assert.equal(custom.heartbeatBurst, 45);
  assert.equal(custom.heartbeatRatePerMin, 180);
  assert.equal(custom.listRatePerMin, 30);
  assert.equal(custom.listBurst, 5);
  assert.equal(custom.trustedProxy.kind, "loopback");

  const invalid = readLimits({ MAX_SERVERS: "0", MAX_BODY_BYTES: "nope", LIST_BURST: "-5" });
  assert.equal(invalid.maxServers, DEFAULT_MAX_SERVERS);
  assert.equal(invalid.maxBodyBytes, DEFAULT_MAX_BODY_BYTES);
  assert.equal(invalid.listBurst, DEFAULT_LIST_BURST);
});

test("client IP prefers Vercel headers and rightmost untrusted X-Forwarded-For, never leftmost", () => {
  const req = (headers) => new Request("http://list/api/heartbeat", { headers });

  // Vercel header beats spoofed X-Forwarded-For and X-Real-IP.
  assert.equal(
    clientAddress(req({ "x-vercel-forwarded-for": "203.0.113.10", "x-real-ip": "198.51.100.2", "x-forwarded-for": "192.0.2.1, 198.51.100.3" })),
    "203.0.113.10",
  );
  // x-real-ip beats spoofed X-Forwarded-For.
  assert.equal(
    clientAddress(req({ "x-real-ip": "203.0.113.11", "x-forwarded-for": "192.0.2.1, 198.51.100.3" })),
    "203.0.113.11",
  );
  // X-Forwarded-For alone takes rightmost hop, never leftmost.
  assert.equal(
    clientAddress(req({ "x-forwarded-for": "192.0.2.1, 203.0.113.12" })),
    "203.0.113.12",
  );
  // Canonicalizes IPv4-mapped IPv6 and uppercase/expanded IPv6.
  assert.equal(canonicalizeIp("::ffff:203.0.113.7"), "203.0.113.7");
  assert.equal(canonicalizeIp("::ffff:cb00:7107"), "203.0.113.7");
  assert.equal(canonicalizeIp("2001:0DB8:0000:0000::1"), "2001:db8::1");
  assert.equal(clientAddress(req({ "x-forwarded-for": "::ffff:203.0.113.13" })), "203.0.113.13");

  // Trusted proxy allowlist (IPv4, CIDR, IPv6 CIDR): walks right-to-left skipping trusted proxies.
  const proxy = parseTrustedProxy("127.0.0.1, 172.16.0.0/12, 2001:db8:ff::/48");
  assert.equal(
    clientAddress(req({ "x-vercel-forwarded-for": "172.20.5.9", "x-forwarded-for": "192.0.2.99, 203.0.113.55, 127.0.0.1" }), proxy),
    "203.0.113.55",
  );
  // Direct untrusted edge IP ignores spoofed XFF.
  assert.equal(
    clientAddress(req({ "x-vercel-forwarded-for": "198.51.100.5", "x-forwarded-for": "192.0.2.99" }), proxy),
    "198.51.100.5",
  );
  // Invalid hop fails closed (does not trust spoofed leftmost hop).
  assert.equal(
    clientAddress(req({ "x-vercel-forwarded-for": "127.0.0.1", "x-forwarded-for": "192.0.2.99, garbage, 127.0.0.1" }), proxy),
    "127.0.0.1",
  );
  // IPv6 trusted proxy CIDR skipped right-to-left.
  assert.equal(
    clientAddress(req({ "x-forwarded-for": "192.0.2.1, 2001:db8:1::9, 2001:db8:ff::1" }), proxy),
    "2001:db8:1::9",
  );
  // Loopback policy skips 127.0.0.0/8 and ::1.
  const loopback = parseTrustedProxy("loopback");
  assert.equal(
    clientAddress(req({ "x-forwarded-for": "192.0.2.1, 203.0.113.44, ::1, 127.0.0.5" }), loopback),
    "203.0.113.44",
  );
  // `any` policy uses rightmost XFF hop, never leftmost.
  assert.equal(
    clientAddress(req({ "x-forwarded-for": "192.0.2.1, 203.0.113.88" }), parseTrustedProxy("any")),
    "203.0.113.88",
  );
  // fromAddress delegates to the same logic.
  assert.equal(fromAddress(req({ "x-forwarded-for": "192.0.2.1, 203.0.113.9" })), "203.0.113.9");
});

test("body limit rejects oversized bodies by UTF-8 byte length", async () => {
  const s = server();
  const nowMs = 1_750_000_000_000;
  setStore(createMemoryStore({ now: () => nowMs }));
  try {
    // A body of exactly the limit passes the size check (fails JSON parse with 400, not 413).
    const exact = new Request("http://list/api/heartbeat", {
      method: "POST",
      headers: { "x-real-ip": "203.0.113.20" },
      body: "a".repeat(DEFAULT_MAX_BODY_BYTES),
    });
    assert.equal((await POST(exact)).status, 400);

    // One byte over the limit is rejected with 413.
    const big = new Request("http://list/api/heartbeat", {
      method: "POST",
      headers: { "x-real-ip": "203.0.113.20" },
      body: "a".repeat(DEFAULT_MAX_BODY_BYTES + 1),
    });
    assert.equal((await POST(big)).status, 413);

    // Multi-byte UTF-8 counts bytes, not characters: 3-byte chars past the limit, though .length is a third of it.
    const utf8Big = new Request("http://list/api/heartbeat", {
      method: "POST",
      headers: { "x-real-ip": "203.0.113.20" },
      body: "\u2603".repeat(Math.ceil((DEFAULT_MAX_BODY_BYTES + 1) / 3)),
    });
    assert.equal((await POST(utf8Big)).status, 413);

    // Oversized Content-Length is rejected immediately with 413.
    const clBig = new Request("http://list/api/heartbeat", {
      method: "POST",
      headers: { "x-real-ip": "203.0.113.20", "content-length": String(DEFAULT_MAX_BODY_BYTES + 10) },
      body: "{}",
    });
    assert.equal((await POST(clBig)).status, 413);

    // Env override MAX_BODY_BYTES lowers the cutoff.
    await withEnv({ MAX_BODY_BYTES: "200" }, async () => {
      const r = await POST(beat(s, listing, Math.floor(nowMs / 1000)));
      assert.equal(r.status, 413);
    });
  } finally {
    setStore(null);
  }
});

// Run the full abuse-limit matrix against both the in-memory store and fake Upstash Redis.
for (const backend of ["memory", "upstash"]) {
  test(`[${backend}] a rate of 1 a minute refills exactly one token at 60,000 ms, not before`, async () => {
    let nowMs = 1_750_000_000_000;
    const now = () => nowMs;
    const store = backend === "memory"
      ? createMemoryStore({ now })
      : createUpstashStore({ url: "https://fake-upstash.test", token: "test-token", fetchImpl: createFakeUpstash({ now }).fetchImpl, now });
    const take = () => store.takeToken("hb", "203.0.113.60", 1, 1);
    assert.deepEqual(await take(), { ok: true });
    const start = nowMs;
    nowMs = start + 59_999;
    const early = await take();
    assert.equal(early.ok, false, "59,999 ms is not yet a whole token");
    assert.equal(early.retryAfter, 1, "1 ms short rounds up to a 1 s Retry-After");
    nowMs = start + 60_000;
    assert.deepEqual(await take(), { ok: true }, "60,000 ms at 1/min is exactly one token");
    // The refused try at 59,999 ms took nothing: the next token is due 60 s after the last one.
    nowMs = start + 119_999;
    assert.equal((await take()).ok, false);
    nowMs = start + 120_000;
    assert.deepEqual(await take(), { ok: true });
  });

  test(`[${backend}] per-IP token bucket limits heartbeats and GET /api/servers and refills over time`, async () => {
    let nowMs = 1_750_000_000_000;
    const now = () => nowMs;
    let fake = null;
    if (backend === "memory") {
      setStore(createMemoryStore({ now }));
    } else {
      fake = createFakeUpstash({ now });
      setStore(createUpstashStore({ url: "https://fake-upstash.test", token: "test-token", fetchImpl: fake.fetchImpl, now }));
    }

    try {
      await withEnv({
        HEARTBEAT_RATE_PER_MIN: "60", // 1 token / sec
        HEARTBEAT_BURST: "3",
        LIST_RATE_PER_MIN: "60", // 1 token / sec
        LIST_BURST: "2",
      }, async () => {
        const t = Math.floor(nowMs / 1000);
        // 3 distinct keys from the same IP consume the burst of 3.
        for (let i = 0; i < 3; i++) {
          const r = await POST(beat(server(), listing, t, { "x-real-ip": "203.0.113.30" }));
          assert.equal(r.status, 200);
        }
        // 4th request from the same IP is rate limited with Retry-After.
        const limited = await POST(beat(server(), listing, t, { "x-real-ip": "203.0.113.30" }));
        assert.equal(limited.status, 429);
        assert.ok(Number(limited.headers.get("retry-after")) >= 1);
        assert.equal(limited.headers.get("cache-control"), "no-store");

        // Another IP has its own bucket.
        const other = await POST(beat(server(), listing, t, { "x-real-ip": "203.0.113.31" }));
        assert.equal(other.status, 200);

        // Advance 1 s -> 1 token refills.
        nowMs += 1000;
        const refilled = await POST(beat(server(), listing, Math.floor(nowMs / 1000), { "x-real-ip": "203.0.113.30" }));
        assert.equal(refilled.status, 200);

        // GET /api/servers per-IP rate limit (burst 2).
        const g1 = await GET(new Request("http://list/api/servers", { headers: { "x-real-ip": "198.51.100.10" } }));
        assert.equal(g1.status, 200);
        const body1 = await g1.json();
        assert.equal(body1.store, backend);
        assert.equal((await GET(new Request("http://list/api/servers", { headers: { "x-real-ip": "198.51.100.10" } }))).status, 200);

        const g3 = await GET(new Request("http://list/api/servers", { headers: { "x-real-ip": "198.51.100.10" } }));
        assert.equal(g3.status, 429);
        assert.ok(Number(g3.headers.get("retry-after")) >= 1);
        assert.equal(g3.headers.get("cache-control"), "no-store");
        assert.equal(g3.headers.get("access-control-allow-origin"), "*");

        // Different IP is unaffected; advancing 1 s refills original IP.
        assert.equal((await GET(new Request("http://list/api/servers", { headers: { "x-real-ip": "198.51.100.11" } }))).status, 200);
        nowMs += 1000;
        assert.equal((await GET(new Request("http://list/api/servers", { headers: { "x-real-ip": "198.51.100.10" } }))).status, 200);
      });
    } finally {
      setStore(null);
    }
  });

  test(`[${backend}] per-IP active server cap, refresh, gone, expiry, migration, and owner IP privacy`, async () => {
    let nowMs = 1_750_000_000_000;
    const now = () => nowMs;
    if (backend === "memory") {
      setStore(createMemoryStore({ now }));
    } else {
      const fake = createFakeUpstash({ now });
      setStore(createUpstashStore({ url: "https://fake-upstash.test", token: "test-token", fetchImpl: fake.fetchImpl, now }));
    }

    try {
      await withEnv({
        MAX_SERVERS_PER_IP: "2",
        MAX_SERVERS: "10",
        HEARTBEAT_BURST: "50",
        HEARTBEAT_RATE_PER_MIN: "600",
      }, async () => {
        const s1 = server();
        const s2 = server();
        const s3 = server();
        const s4 = server();
        const t = () => Math.floor(nowMs / 1000);

        // Two fresh keys from IP A succeed (using --public address to verify owner IP is not leaked).
        assert.equal((await POST(beat(s1, { ...listing, address: "tunnel1.example.net" }, t(), { "x-real-ip": "203.0.113.40" }))).status, 200);
        assert.equal((await POST(beat(s2, listing, t(), { "x-real-ip": "203.0.113.40" }))).status, 200);

        // 3rd fresh key from IP A is rejected with 429.
        assert.equal((await POST(beat(s3, listing, t(), { "x-real-ip": "203.0.113.40" }))).status, 429);

        // Verify GET /api/servers never leaks private `owner` field.
        const listed = (await (await GET()).json()).servers;
        assert.equal(listed.length, 2);
        for (const srv of listed) {
          assert.equal("owner" in srv, false, "owner IP must not be exposed publicly");
          assert.equal("time" in srv, false);
        }
        assert.equal(listed.find((x) => x.key === s1.key).join, "tunnel1.example.net:30120");

        // Another IP (IP B) can still register.
        assert.equal((await POST(beat(s4, listing, t(), { "x-real-ip": "203.0.113.41" }))).status, 200);

        // Existing server s1 can still refresh from IP A even while IP A is at its cap.
        nowMs += 11_000;
        assert.equal((await POST(beat(s1, { ...listing, address: "tunnel1.example.net" }, t(), { "x-real-ip": "203.0.113.40" }))).status, 200);

        // Moving s4 from IP B to full IP A is refused with 429.
        assert.equal((await POST(beat(s4, listing, t(), { "x-real-ip": "203.0.113.40" }))).status, 429);

        // Moving s2 from IP A to IP B (1/2) succeeds and frees a slot on IP A.
        assert.equal((await POST(beat(s2, listing, t(), { "x-real-ip": "203.0.113.41" }))).status, 200);
        // IP B is now full (s4 + s2).
        assert.equal((await POST(beat(server(), listing, t(), { "x-real-ip": "203.0.113.41" }))).status, 429);
        // IP A now has room for s3.
        assert.equal((await POST(beat(s3, listing, t(), { "x-real-ip": "203.0.113.40" }))).status, 200);

        // Removing s3 via `gone: true` frees a slot on IP A.
        assert.equal((await POST(beat(s3, { gone: true }, t() + 1, { "x-real-ip": "203.0.113.40" }))).status, 200);
        assert.equal((await POST(beat(server(), listing, t() + 1, { "x-real-ip": "203.0.113.40" }))).status, 200);

        // Expiring all servers frees IP A's slots (prunes stale entries in Redis).
        nowMs += (KEEP_FOR + 5) * 1000;
        assert.equal((await POST(beat(server(), listing, t(), { "x-real-ip": "203.0.113.40" }))).status, 200);
      });
    } finally {
      setStore(null);
    }
  });

  test(`[${backend}] a listing that expired on one IP and came back on another does not count against the first`, async () => {
    let nowMs = 1_750_000_000_000;
    const now = () => nowMs;
    if (backend === "memory") {
      setStore(createMemoryStore({ now }));
    } else {
      const fake = createFakeUpstash({ now });
      setStore(createUpstashStore({ url: "https://fake-upstash.test", token: "test-token", fetchImpl: fake.fetchImpl, now }));
    }
    try {
      await withEnv({ MAX_SERVERS_PER_IP: "1", MAX_SERVERS: "10", HEARTBEAT_BURST: "50", HEARTBEAT_RATE_PER_MIN: "600" }, async () => {
        const t = () => Math.floor(nowMs / 1000);
        const a = "203.0.113.50";
        const b = "203.0.113.51";
        const moved = server();
        assert.equal((await POST(beat(moved, listing, t(), { "x-real-ip": a }))).status, 200);
        // It expires on A; A's set outlives it by a minute.
        nowMs += (KEEP_FOR + 5) * 1000;
        // Back from B inside that minute.
        assert.equal((await POST(beat(moved, listing, t(), { "x-real-ip": b }))).status, 200);
        // A owns nothing live, so a new server from A fits under a cap of 1.
        assert.equal((await POST(beat(server(), listing, t(), { "x-real-ip": a }))).status, 200);
        // And B is full with the one that moved.
        assert.equal((await POST(beat(server(), listing, t(), { "x-real-ip": b }))).status, 429);
      });
    } finally {
      setStore(null);
    }
  });

  test(`[${backend}] global active server cap returns 503, allows refreshes, and frees slots on gone/expiry`, async () => {
    let nowMs = 1_750_000_000_000;
    const now = () => nowMs;
    if (backend === "memory") {
      setStore(createMemoryStore({ now }));
    } else {
      const fake = createFakeUpstash({ now });
      setStore(createUpstashStore({ url: "https://fake-upstash.test", token: "test-token", fetchImpl: fake.fetchImpl, now }));
    }

    try {
      await withEnv({
        MAX_SERVERS: "3",
        MAX_SERVERS_PER_IP: "10",
        HEARTBEAT_BURST: "50",
        HEARTBEAT_RATE_PER_MIN: "600",
      }, async () => {
        const t = () => Math.floor(nowMs / 1000);
        const s1 = server();
        const s2 = server();
        const s3 = server();
        const s4 = server();

        assert.equal((await POST(beat(s1, listing, t(), { "x-real-ip": "203.0.113.51" }))).status, 200);
        assert.equal((await POST(beat(s2, listing, t(), { "x-real-ip": "203.0.113.52" }))).status, 200);
        assert.equal((await POST(beat(s3, listing, t(), { "x-real-ip": "203.0.113.53" }))).status, 200);

        // 4th server from a new IP hits the global cap -> 503.
        assert.equal((await POST(beat(s4, listing, t(), { "x-real-ip": "203.0.113.54" }))).status, 503);

        // Existing server s1 can still refresh while globally full.
        nowMs += 11_000;
        assert.equal((await POST(beat(s1, listing, t(), { "x-real-ip": "203.0.113.51" }))).status, 200);

        // `gone: true` frees a global slot -> s4 succeeds.
        assert.equal((await POST(beat(s2, { gone: true }, t(), { "x-real-ip": "203.0.113.52" }))).status, 200);
        assert.equal((await POST(beat(s4, listing, t(), { "x-real-ip": "203.0.113.54" }))).status, 200);
        assert.equal((await POST(beat(server(), listing, t(), { "x-real-ip": "203.0.113.55" }))).status, 503);

        // Let s3 expire (s3 was last refreshed at t0; s1 and s4 were refreshed at t0 + 11s).
        nowMs += (KEEP_FOR - 5) * 1000;
        assert.equal((await POST(beat(server(), listing, t(), { "x-real-ip": "203.0.113.55" }))).status, 200);

        // `all()` cleans up any expired entries cleanly.
        nowMs += (KEEP_FOR + 10) * 1000;
        const listed = (await (await GET()).json()).servers;
        assert.equal(listed.length, 0);
      });
    } finally {
      setStore(null);
    }
  });
}

test("dev.js HTTP adapter enforces MAX_BODY_BYTES on chunked uploads and destroys oversized requests", async () => {
  const nowMs = 1_750_000_000_000;
  setStore(createMemoryStore({ now: () => nowMs }));
  const srv = createDevServer();
  await new Promise((ok) => srv.listen(0, "127.0.0.1", ok));
  const { port } = srv.address();

  try {
    await withEnv({ MAX_BODY_BYTES: "600" }, async () => {
      // 1. Valid chunked upload under the limit succeeds and strips spoofed Vercel headers.
      const s = server();
      const payload = JSON.stringify({ key: s.key, time: Math.floor(nowMs / 1000), ...listing });
      const sig = sign(null, Buffer.from(payload), s.privateKey).toString("hex");
      const rawBody = Buffer.from(JSON.stringify({ payload, sig }), "utf8");
      assert.ok(rawBody.length < 600);

      const okRes = await new Promise((resolve, reject) => {
        const req = httpRequest(
          {
            hostname: "127.0.0.1",
            port,
            path: "/api/heartbeat",
            method: "POST",
            headers: {
              "Transfer-Encoding": "chunked",
              "Content-Type": "application/json",
              "x-vercel-forwarded-for": "192.0.2.99",
            },
          },
          (res) => {
            const chunks = [];
            res.on("data", (c) => chunks.push(c));
            res.on("end", () => resolve({ status: res.statusCode, body: Buffer.concat(chunks).toString("utf8") }));
          },
        );
        req.on("error", reject);
        const mid = Math.floor(rawBody.length / 2);
        req.write(rawBody.subarray(0, mid));
        req.write(rawBody.subarray(mid));
        req.end();
      });
      assert.equal(okRes.status, 200, okRes.body);
      assert.equal(JSON.parse(okRes.body).join, "127.0.0.1:30120");

      // 2. Oversized chunked upload gets 413 immediately without waiting for the upload to end,
      // and the server destroys/closes the request socket.
      const overRes = await new Promise((resolve, reject) => {
        let settled = false;
        let response = null;
        let reqClosed = false;
        const req = httpRequest(
          {
            hostname: "127.0.0.1",
            port,
            path: "/api/heartbeat",
            method: "POST",
            headers: { "Transfer-Encoding": "chunked", "Content-Type": "application/json" },
          },
          (res) => {
            const chunks = [];
            res.on("data", (c) => chunks.push(c));
            res.on("end", () => {
              response = { status: res.statusCode, headers: res.headers, body: Buffer.concat(chunks).toString("utf8") };
              if ((req.destroyed || reqClosed) && !settled) {
                settled = true;
                resolve({ ...response, closed: true });
              }
            });
          },
        );
        req.on("close", () => {
          reqClosed = true;
          if (response && !settled) {
            settled = true;
            resolve({ ...response, closed: true });
          }
        });
        req.on("error", (err) => {
          // Server closing the socket after flushing 413 may abort our unfinished request stream.
          if (response && !settled) {
            settled = true;
            resolve({ ...response, closed: true });
          } else if (!settled) {
            reject(err);
          }
        });
        req.write("a".repeat(250));
        setTimeout(() => {
          if (!req.destroyed) req.write("b".repeat(450));
          // Intentionally do NOT call req.end(): the server must answer 413 and destroy the request.
        }, 15);
      });
      assert.equal(overRes.status, 413);
      assert.equal(overRes.headers.connection, "close");
      assert.equal(overRes.closed, true);
      assert.deepEqual(JSON.parse(overRes.body), { error: "too big" });

      // 3. Oversized Content-Length gets 413 without reading the body.
      const clRes = await new Promise((resolve, reject) => {
        let settled = false;
        const req = httpRequest(
          {
            hostname: "127.0.0.1",
            port,
            path: "/api/heartbeat",
            method: "POST",
            headers: { "Content-Length": "100000", "Content-Type": "application/json" },
          },
          (res) => {
            const chunks = [];
            res.on("data", (c) => chunks.push(c));
            res.on("end", () => {
              if (!settled) {
                settled = true;
                resolve({ status: res.statusCode, body: Buffer.concat(chunks).toString("utf8") });
              }
            });
          },
        );
        req.on("error", (err) => {
          if (!settled) reject(err);
        });
        req.flushHeaders();
      });
      assert.equal(clRes.status, 413);
      assert.deepEqual(JSON.parse(clRes.body), { error: "too big" });
    });
  } finally {
    setStore(null);
    await new Promise((ok) => srv.close(ok));
  }
});

test("[upstash] atomic ownership prevents duplicate IP sets across concurrent moves and removals", async () => {
  let nowMs = 1_750_000_000_000;
  const now = () => nowMs;
  let hook = null;
  const fake = createFakeUpstash({
    now,
    beforePipeline: async (cmds) => {
      if (hook) await hook(cmds);
    },
  });
  setStore(createUpstashStore({ url: "https://fake-upstash.test", token: "test-token", fetchImpl: fake.fetchImpl, now }));

  try {
    await withEnv({
      MAX_SERVERS_PER_IP: "1",
      MAX_SERVERS: "10",
      HEARTBEAT_MIN_INTERVAL_SECS: "0",
      HEARTBEAT_BURST: "50",
      HEARTBEAT_RATE_PER_MIN: "600",
    }, async () => {
      const s = server();
      const t0 = Math.floor(nowMs / 1000);

      // Register under IP A.
      assert.equal((await POST(beat(s, listing, t0, { "x-real-ip": "203.0.113.60" }))).status, 200);
      assert.equal(fake.execCmd(["GET", `sixm:owner:${s.key}`]), "203.0.113.60");
      assert.deepEqual(fake.execCmd(["SMEMBERS", "sixm:ip:203.0.113.60"]), [s.key]);

      // Simulate two concurrent moves (A->B at t0+1, A->C at t0+2) that both read before=A:
      // when B's PUT_SERVER_LUA is about to execute, interleave C's move first so B becomes stale.
      let injected = false;
      hook = async (cmds) => {
        if (!injected && cmds[0][0] === "EVAL" && cmds[0][1] === PUT_SERVER_LUA) {
          injected = true;
          const prevHook = hook;
          hook = null;
          const rC = await POST(beat(s, listing, t0 + 2, { "x-real-ip": "203.0.113.62" }));
          assert.equal(rC.status, 200);
          hook = prevHook;
        }
      };
      const rB = await POST(beat(s, listing, t0 + 1, { "x-real-ip": "203.0.113.61" }));
      hook = null;
      assert.equal(rB.status, 409, "stale concurrent move must be rejected inside Lua");
      assert.equal(fake.execCmd(["GET", `sixm:owner:${s.key}`]), "203.0.113.62");
      assert.equal(fake.execCmd(["SCARD", "sixm:ip:203.0.113.60"]), 0);
      assert.equal(fake.execCmd(["SCARD", "sixm:ip:203.0.113.61"]), 0);
      assert.deepEqual(fake.execCmd(["SMEMBERS", "sixm:ip:203.0.113.62"]), [s.key]);

      // Now simulate two valid concurrent moves in timestamp order: both read before=C;
      // D (t0+3) commits right before E (t0+4) runs PUT_SERVER_LUA.
      // Because Lua reads sixm:owner:<key> itself (D, not stale C), D's IP set is cleaned up!
      injected = false;
      hook = async (cmds) => {
        if (!injected && cmds[0][0] === "EVAL" && cmds[0][1] === PUT_SERVER_LUA) {
          injected = true;
          hook = null;
          const rD = await POST(beat(s, listing, t0 + 3, { "x-real-ip": "203.0.113.63" }));
          assert.equal(rD.status, 200);
        }
      };
      const rE = await POST(beat(s, listing, t0 + 4, { "x-real-ip": "203.0.113.64" }));
      assert.equal(rE.status, 200);
      assert.equal(fake.execCmd(["GET", `sixm:owner:${s.key}`]), "203.0.113.64");
      assert.equal(fake.execCmd(["SCARD", "sixm:ip:203.0.113.62"]), 0);
      assert.equal(fake.execCmd(["SCARD", "sixm:ip:203.0.113.63"]), 0);
      assert.deepEqual(fake.execCmd(["SMEMBERS", "sixm:ip:203.0.113.64"]), [s.key]);
      // IP D is not blocked by an orphaned entry (MAX_SERVERS_PER_IP=1).
      assert.equal((await POST(beat(server(), listing, t0 + 4, { "x-real-ip": "203.0.113.63" }))).status, 200);

      // Concurrent stale removal (t0+5) after a newer move (E->F at t0+6) is rejected with 409.
      injected = false;
      hook = async (cmds) => {
        if (!injected && cmds[0][0] === "EVAL" && cmds[0][1] === REMOVE_SERVER_LUA) {
          injected = true;
          hook = null;
          const rF = await POST(beat(s, listing, t0 + 6, { "x-real-ip": "203.0.113.65" }));
          assert.equal(rF.status, 200);
        }
      };
      const staleGone = await POST(beat(s, { gone: true }, t0 + 5, { "x-real-ip": "203.0.113.64" }));
      assert.equal(staleGone.status, 409);
      assert.equal(fake.execCmd(["GET", `sixm:owner:${s.key}`]), "203.0.113.65");
      assert.deepEqual(fake.execCmd(["SMEMBERS", "sixm:ip:203.0.113.65"]), [s.key]);

      // Concurrent move (F->G at t0+7) just before valid removal (t0+8):
      // REMOVE_SERVER_LUA reads sixm:owner:<key> (G, not stale F) and frees G's IP set.
      injected = false;
      hook = async (cmds) => {
        if (!injected && cmds[0][0] === "EVAL" && cmds[0][1] === REMOVE_SERVER_LUA) {
          injected = true;
          hook = null;
          const rG = await POST(beat(s, listing, t0 + 7, { "x-real-ip": "203.0.113.66" }));
          assert.equal(rG.status, 200);
        }
      };
      const validGone = await POST(beat(s, { gone: true }, t0 + 8, { "x-real-ip": "203.0.113.65" }));
      assert.equal(validGone.status, 200);
      assert.equal(fake.execCmd(["GET", `sixm:owner:${s.key}`]), null);
      assert.equal(fake.execCmd(["SCARD", "sixm:ip:203.0.113.65"]), 0);
      assert.equal(fake.execCmd(["SCARD", "sixm:ip:203.0.113.66"]), 0);
      // IP G's slot is immediately available for a new server.
      assert.equal((await POST(beat(server(), listing, t0 + 8, { "x-real-ip": "203.0.113.66" }))).status, 200);
    });
  } finally {
    setStore(null);
  }
});

test("[upstash] after an upgrade, a full keys set with no expiry index still takes a new listing", async () => {
  let nowMs = 1_750_000_000_000;
  const now = () => nowMs;
  const fake = createFakeUpstash({ now });
  const store = createUpstashStore({ url: "https://fake-upstash.test", token: "test-token", fetchImpl: fake.fetchImpl, now });
  const cap = { maxServers: 6, maxServersPerIp: 10_000 };

  // What the old version leaves: a full keys set, three listings still live,
  // three long expired, and no expiry index at all. Nothing reads the list in
  // between, so no GET cleans it first.
  for (const k of ["live0", "live1", "live2"]) {
    fake.execCmd(["SET", `sixm:srv:${k}`, JSON.stringify({ key: k }), "EX", String(KEEP_FOR)]);
  }
  fake.execCmd(["SADD", "sixm:keys", "live0", "live1", "live2", "dead0", "dead1", "dead2"]);
  assert.equal(fake.execCmd(["ZCARD", "sixm:keys:exp"]), 0);

  assert.deepEqual(await store.put("fresh", { key: "fresh" }, KEEP_FOR, cap), { ok: true });
  const members = fake.execCmd(["SMEMBERS", "sixm:keys"]).sort();
  assert.deepEqual(members, ["fresh", "live0", "live1", "live2"]);
  // The live ones are now indexed at their real expiry, so they leave on time.
  for (const k of ["live0", "live1", "live2"]) {
    assert.equal(Number(fake.execCmd(["ZSCORE", "sixm:keys:exp", k])), nowMs + KEEP_FOR * 1000);
  }
  const listed = (await store.all()).map((s) => s.key).sort();
  assert.deepEqual(listed, ["fresh", "live0", "live1", "live2"]);
});

test("[upstash] after an upgrade at a 2,000 cap, the first new listing gets in with bounded work", async () => {
  let nowMs = 1_750_000_000_000;
  const now = () => nowMs;
  const fake = createFakeUpstash({ now });
  const store = createUpstashStore({ url: "https://fake-upstash.test", token: "test-token", fetchImpl: fake.fetchImpl, now });
  const cap = { maxServers: 2_000, maxServersPerIp: 10_000 };

  const old = [];
  for (let i = 0; i < 2_000; i++) old.push(`old${String(i).padStart(4, "0")}`);
  const live = old.filter((_, i) => i % 200 === 0); // 10 still live, spread through the set
  for (const k of live) fake.execCmd(["SET", `sixm:srv:${k}`, JSON.stringify({ key: k }), "EX", String(KEEP_FOR)]);
  fake.execCmd(["SADD", "sixm:keys", ...old]);

  fake.ops.clear();
  assert.deepEqual(await store.put("fresh", { key: "fresh" }, KEEP_FOR, cap), { ok: true });
  // One call: the 64-member step plus at most the 512-member step at the cap.
  assert.ok((fake.ops.get("PTTL") || 0) <= 64 + 512, `PTTL ran ${fake.ops.get("PTTL")} times`);
  for (const k of live) assert.equal(fake.execCmd(["SISMEMBER", "sixm:keys", k]), 1);

  // Later writes finish the pass; then the whole set is indexed and the pass rests.
  for (let i = 0; i < 40; i++) assert.deepEqual(await store.put(`more${i}`, { key: `more${i}` }, KEEP_FOR, cap), { ok: true });
  assert.equal(fake.execCmd(["EXISTS", "sixm:keys:exp:done"]), 1);
  const members = fake.execCmd(["SMEMBERS", "sixm:keys"]);
  assert.equal(members.length, live.length + 41);
  for (const m of members) assert.notEqual(fake.execCmd(["ZSCORE", "sixm:keys:exp", m]), null, `${m} not indexed`);
});

test("[upstash] at the global cap, a new listing checks only listings that have expired", async () => {
  let nowMs = 1_750_000_000_000;
  const now = () => nowMs;
  const fake = createFakeUpstash({ now });
  const store = createUpstashStore({ url: "https://fake-upstash.test", token: "test-token", fetchImpl: fake.fetchImpl, now });
  const cap = { maxServers: 2_000, maxServersPerIp: 10_000 };
  const put = (key) => store.put(key, { key }, KEEP_FOR, { ...cap, ownerIp: "203.0.113.70" });

  // 1,990 listings now, 10 a minute later: the cap is full.
  for (let i = 0; i < 1_990; i++) assert.deepEqual(await put(`old${i}`), { ok: true });
  nowMs += 60_000;
  for (let i = 0; i < 10; i++) assert.deepEqual(await put(`new${i}`), { ok: true });
  assert.equal((await put("refused")).reason, "global");

  // Once the first 1,990 have expired, a new listing gets in, and the check
  // touches at most one batch of expired listings, never the live ones.
  nowMs += (KEEP_FOR - 30) * 1000;
  fake.ops.clear();
  assert.deepEqual(await put("fresh"), { ok: true });
  assert.ok((fake.ops.get("EXISTS") || 0) <= 512, `EXISTS ran ${fake.ops.get("EXISTS")} times`);
  // The next new listing finds the rest of the expired ones.
  for (let i = 0; i < 5; i++) assert.deepEqual(await put(`more${i}`), { ok: true });
  const listed = (await store.all()).map((s) => s.key).sort();
  assert.equal(listed.length, 16);
  assert.ok(listed.every((k) => k.startsWith("new") || k === "fresh" || k.startsWith("more")));
});

test("[upstash] all() cleanup does not drop a listing renewed between MGET and PRUNE_KEYS_LUA", async () => {
  let nowMs = 1_750_000_000_000;
  const now = () => nowMs;
  let hook = null;
  const fake = createFakeUpstash({
    now,
    beforePipeline: async (cmds) => {
      if (hook) await hook(cmds);
    },
  });
  setStore(createUpstashStore({ url: "https://fake-upstash.test", token: "test-token", fetchImpl: fake.fetchImpl, now }));

  try {
    await withEnv({
      MAX_SERVERS: "1",
      MAX_SERVERS_PER_IP: "10",
      HEARTBEAT_BURST: "50",
      HEARTBEAT_RATE_PER_MIN: "600",
    }, async () => {
      const s1 = server();
      const s2 = server();
      const t = () => Math.floor(nowMs / 1000);

      // Register s1 and s2 under a larger cap, then let both expire.
      await withEnv({ MAX_SERVERS: "5" }, async () => {
        assert.equal((await POST(beat(s1, listing, t(), { "x-real-ip": "203.0.113.70" }))).status, 200);
        assert.equal((await POST(beat(s2, listing, t(), { "x-real-ip": "203.0.113.71" }))).status, 200);
      });
      nowMs += (KEEP_FOR + 5) * 1000;

      // During GET /api/servers, after MGET sees [null, null] and right before PRUNE_KEYS_LUA runs,
      // renew s1. PRUNE_KEYS_LUA must recheck EXISTS and keep s1 while dropping expired s2.
      let renewed = false;
      hook = async (cmds) => {
        if (!renewed && cmds[0][0] === "EVAL" && cmds[0][1] === PRUNE_KEYS_LUA) {
          renewed = true;
          hook = null;
          const r = await POST(beat(s1, listing, t(), { "x-real-ip": "203.0.113.70" }));
          assert.equal(r.status, 200);
        }
      };

      const firstList = await GET();
      assert.equal(firstList.status, 200);
      assert.equal(renewed, true);

      // s1 must remain in sixm:keys (visible to GET and counted against global cap MAX_SERVERS=1),
      // while expired s2 was pruned.
      assert.deepEqual(fake.execCmd(["SMEMBERS", "sixm:keys"]), [s1.key]);
      const secondList = (await (await GET()).json()).servers;
      assert.equal(secondList.length, 1);
      assert.equal(secondList[0].key, s1.key);
      assert.equal((await POST(beat(server(), listing, t(), { "x-real-ip": "203.0.113.72" }))).status, 503);
    });
  } finally {
    setStore(null);
  }
});
