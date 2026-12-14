// POST /api/fluxer: a game finishes signing in with Fluxer (lib/fluxer.js).
// GET /api/fluxer: whether this list signs players in, and the key its
// passes are signed with.

import * as store from "../lib/store.js";
import { fromAddress } from "../lib/listing.js";
import { readBoundedBody, readLimits } from "../lib/limits.js";
import { CLIENT_ID, issuePass, readFluxer, readRequest, redeem } from "../lib/fluxer.js";

/** At most this many sign-ins a minute from one IP, and this many at once. */
export const SIGN_IN_RATE_PER_MIN = 6;
export const SIGN_IN_BURST = 5;
const MAX_BODY = 4 * 1024;

const json = (status, body, extraHeaders = {}) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json", "Cache-Control": "no-store", ...extraHeaders },
  });

export async function GET() {
  const app = readFluxer();
  return json(200, { ready: app !== null, client_id: app?.clientId ?? CLIENT_ID, issuer: app?.issuer ?? null });
}

export async function POST(request) {
  const raw = await readBoundedBody(request, MAX_BODY);
  if (raw === null) return json(413, { error: "too big" });
  const ip = fromAddress(request, readLimits().trustedProxy);
  if (ip) {
    const rl = await store.takeToken("fx", ip, SIGN_IN_RATE_PER_MIN, SIGN_IN_BURST);
    if (!rl.ok) return json(429, { error: "Too many sign-ins from here: wait a minute." }, { "Retry-After": String(rl.retryAfter) });
  }
  const app = readFluxer();
  if (!app) return json(503, { error: "Signing in with Fluxer is not set up on this list yet." });
  let body;
  try {
    body = JSON.parse(raw);
  } catch {
    return json(400, { error: "not JSON" });
  }
  const req = readRequest(body);
  if (typeof req === "string") return json(400, { error: req });
  const got = await redeem(app, req);
  if (got.error) return json(got.status, { error: got.error });
  const now = Math.floor(store.now() / 1000);
  return json(200, { pass: issuePass(app, got.account, req.key, now) });
}
