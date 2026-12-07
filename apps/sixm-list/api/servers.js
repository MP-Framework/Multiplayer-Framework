// GET /api/servers: every listed server, most players first.

import * as store from "../lib/store.js";

export async function GET() {
  const servers = (await store.all())
    .map(({ time, ...s }) => s)
    .sort((a, b) => b.players.length - a.players.length || a.name.localeCompare(b.name));
  return new Response(JSON.stringify({ servers, store: store.kind }), {
    headers: {
      "Content-Type": "application/json",
      "Access-Control-Allow-Origin": "*",
      // Browsers and Vercel's edge keep it 5 s: the list is not hammered.
      "Cache-Control": "public, max-age=5, s-maxage=5",
    },
  });
}
