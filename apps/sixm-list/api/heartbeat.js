// POST /api/heartbeat: a sixm-server says it is up (or, with "gone", that it
// is going). Only a heartbeat signed by the listing's own key changes it.

import * as store from "../lib/store.js";
import { BEAT_AT_MOST_EVERY, CLOCK_SLACK, KEEP_FOR, fromAddress, listingOf, signedBy } from "../lib/listing.js";

const json = (status, body) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json", "Cache-Control": "no-store" } });

export async function POST(request) {
  let beat;
  try {
    const raw = await request.text();
    if (raw.length > 32_000) return json(413, { error: "too big" });
    beat = JSON.parse(raw);
  } catch {
    return json(400, { error: "not JSON" });
  }
  if (typeof beat?.payload !== "string") return json(400, { error: "no payload" });
  let p;
  try {
    p = JSON.parse(beat.payload);
  } catch {
    return json(400, { error: "the payload is not JSON" });
  }
  if (!signedBy(p.key, beat.payload, beat.sig)) return json(401, { error: "not signed by its key" });
  const now = Math.floor(Date.now() / 1000);
  if (!Number.isInteger(p.time) || Math.abs(now - p.time) > CLOCK_SLACK) return json(400, { error: "the time is off (check the server's clock)" });

  const before = await store.get(p.key);
  // A heartbeat seen before (or older) is not taken again.
  if (before && p.time <= before.time) return json(409, { error: "an old heartbeat" });

  if (p.gone === true) {
    await store.remove(p.key);
    return json(200, { ok: true, gone: true });
  }
  if (before && now - before.seen < BEAT_AT_MOST_EVERY) return json(429, { error: `at most one heartbeat every ${BEAT_AT_MOST_EVERY} s` });

  const listing = listingOf(p, fromAddress(request));
  if (typeof listing === "string") return json(400, { error: listing });
  const entry = { ...listing, key: p.key, time: p.time, seen: now, since: before?.since ?? now };
  await store.put(p.key, entry, KEEP_FOR);
  return json(200, { ok: true, join: entry.join, keep_for: KEEP_FOR });
}
