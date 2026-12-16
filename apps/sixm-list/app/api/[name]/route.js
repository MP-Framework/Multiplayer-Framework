// /api/servers and /api/heartbeat in ONE function, on purpose: the listings
// live in its memory (lib/store.js), and two functions would each have their own.

import * as heartbeat from "../../../routes/heartbeat.js";
import * as servers from "../../../routes/servers.js";

export const dynamic = "force-dynamic";

const nothing = () => new Response("not found", { status: 404 });

const named = (request) => new URL(request.url, "http://list").pathname.replace(/\/+$/, "");

export async function GET(request) {
  return named(request) === "/api/servers" ? servers.GET(request) : nothing();
}

export async function POST(request) {
  return named(request) === "/api/heartbeat" ? heartbeat.POST(request) : nothing();
}
