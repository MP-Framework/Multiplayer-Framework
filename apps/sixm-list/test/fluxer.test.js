// node --test test/  (Fluxer's API stood in for)

import { test } from "node:test";
import assert from "node:assert/strict";
import { generateKeyPairSync, sign } from "node:crypto";

import { GET, POST } from "../routes/fluxer.js";
import { REDIRECT_URIS, signedRequest } from "../lib/fluxer.js";
import { signedBy } from "../lib/listing.js";

const passKey = generateKeyPairSync("ed25519");
const issuer = passKey.publicKey.export({ format: "der", type: "spki" }).subarray(12).toString("hex");

function setUp() {
  process.env.SIXM_FLUXER_CLIENT_SECRET = "test-secret";
  process.env.SIXM_FLUXER_PASS_KEY = passKey.privateKey.export({ format: "der", type: "pkcs8" }).toString("base64");
}

function game() {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  return { key: publicKey.export({ format: "der", type: "spki" }).subarray(12).toString("hex"), privateKey };
}

let ip = 1;
function signIn(g, fields = {}) {
  const code = fields.code ?? "the-code";
  const body = {
    code,
    verifier: "v".repeat(43),
    redirect_uri: REDIRECT_URIS[0],
    key: g.key,
    signature: sign(null, Buffer.from(signedRequest(g.key, code)), g.privateKey).toString("hex"),
    ...fields,
  };
  return new Request("http://list/api/fluxer", {
    method: "POST",
    headers: { "x-forwarded-for": `198.51.100.${ip++}` },
    body: JSON.stringify(body),
  });
}

/** Fluxer, answering as told; what was asked of it is kept. */
function fluxer({ token = 200, tokenBody, user = { id: "1234567890123456789", username: "sam_99", global_name: "Sam", avatar: "a_1f2e", bot: false } } = {}) {
  const asked = [];
  globalThis.fetch = async (url, init = {}) => {
    const path = new URL(url).pathname;
    asked.push({ path, body: init.body ? Object.fromEntries(new URLSearchParams(init.body)) : null, auth: init.headers?.Authorization });
    if (path.endsWith("/oauth2/token")) {
      return Response.json(tokenBody ?? { access_token: "at", refresh_token: "rt", token_type: "Bearer" }, { status: token });
    }
    if (path.endsWith("/oauth2/userinfo")) return Response.json(user);
    if (path.endsWith("/oauth2/token/revoke")) return new Response(null, { status: 200 });
    return new Response(null, { status: 404 });
  };
  return asked;
}

test("a game signs in and gets a pass for its key, signed with the pass key", async () => {
  setUp();
  const asked = fluxer();
  const g = game();
  const r = await POST(signIn(g));
  assert.equal(r.status, 200, await r.clone().text());
  const { pass } = await r.json();
  assert.ok(signedBy(issuer, pass.data, pass.signature));
  const data = JSON.parse(pass.data);
  assert.equal(data.v, 1);
  assert.equal(data.key, g.key);
  assert.equal(data.issuer, issuer);
  assert.equal(data.expires - data.issued, 30 * 24 * 60 * 60);
  assert.deepEqual(data.account, { id: "1234567890123456789", username: "sam_99", global_name: "Sam", avatar: "a_1f2e" });

  const [tokenAsk, userAsk, revokeAsk] = asked;
  assert.equal(tokenAsk.body.client_secret, "test-secret");
  assert.equal(tokenAsk.body.code_verifier, "v".repeat(43));
  assert.equal(tokenAsk.body.redirect_uri, REDIRECT_URIS[0]);
  assert.equal(userAsk.auth, "Bearer at");
  assert.equal(revokeAsk.path, "/api/v1/oauth2/token/revoke");
  assert.deepEqual([revokeAsk.body.token, revokeAsk.body.token_type_hint], ["rt", "refresh_token"]);
});

test("a request not signed by the key it names is refused before Fluxer is asked", async () => {
  setUp();
  const asked = fluxer();
  const g = game();
  const other = game();
  assert.equal((await POST(signIn(g, { key: other.key }))).status, 400);
  assert.equal((await POST(signIn(g, { redirect_uri: "http://127.0.0.1:9999/fluxer" }))).status, 400);
  assert.equal((await POST(signIn(g, { verifier: "short" }))).status, 400);
  assert.equal(asked.length, 0);
});

test("a used or expired code says to sign in again; nothing to revoke", async () => {
  setUp();
  const asked = fluxer({ token: 400, tokenBody: { error: "invalid_grant" } });
  const r = await POST(signIn(game()));
  assert.equal(r.status, 400);
  assert.match((await r.json()).error, /Sign in again/);
  assert.equal(asked.length, 1);
});

test("a bot gets no pass, and its tokens are revoked all the same", async () => {
  setUp();
  const asked = fluxer({ user: { id: "1", username: "helper", bot: true } });
  assert.equal((await POST(signIn(game()))).status, 403);
  assert.equal(asked.at(-1).path, "/api/v1/oauth2/token/revoke");
});

test("without its secrets the list says it can't sign in, and says so on GET", async () => {
  delete process.env.SIXM_FLUXER_CLIENT_SECRET;
  fluxer();
  assert.equal((await POST(signIn(game()))).status, 503);
  assert.deepEqual(await (await GET()).json(), { ready: false, client_id: "1581318667008737280", issuer: null });
  setUp();
  assert.deepEqual(await (await GET()).json(), { ready: true, client_id: "1581318667008737280", issuer });
});

test("one IP gets a few sign-ins a minute", async () => {
  setUp();
  fluxer();
  const g = game();
  const from = () => {
    const req = signIn(g);
    req.headers.set("x-forwarded-for", "192.0.2.50");
    return req;
  };
  const statuses = [];
  for (let i = 0; i < 7; i++) statuses.push((await POST(from())).status);
  assert.ok(statuses.slice(0, 5).every((s) => s === 200), String(statuses));
  assert.equal(statuses.at(-1), 429);
});
