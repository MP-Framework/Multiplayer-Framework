// A local stand-in for Vercel: `node dev.js [port]` serves public/ and the
// api/ functions (Web Request/Response, as Vercel runs them), with listings
// kept in memory unless the Upstash variables are set.

import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

import * as heartbeat from "./api/heartbeat.js";
import * as servers from "./api/servers.js";
import { kind } from "./lib/store.js";

const root = fileURLToPath(new URL("./public/", import.meta.url));
const routes = { "/api/heartbeat": heartbeat, "/api/servers": servers };
const types = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png" };
const port = Number(process.argv[2] || 3000);

createServer(async (req, res) => {
  try {
    const url = new URL(req.url, `http://${req.headers.host}`);
    const route = routes[url.pathname];
    if (route) {
      const handler = route[req.method];
      if (!handler) {
        res.writeHead(405).end();
        return;
      }
      const body = req.method === "GET" ? undefined : await new Promise((ok) => {
        const parts = [];
        req.on("data", (c) => parts.push(c));
        req.on("end", () => ok(Buffer.concat(parts)));
      });
      const headers = new Headers(req.headers);
      headers.set("x-forwarded-for", req.socket.remoteAddress || "");
      const out = await handler(new Request(url, { method: req.method, headers, body }));
      res.writeHead(out.status, Object.fromEntries(out.headers));
      res.end(Buffer.from(await out.arrayBuffer()));
      return;
    }
    const path = normalize(join(root, url.pathname === "/" ? "index.html" : url.pathname));
    if (!path.startsWith(root)) {
      res.writeHead(403).end();
      return;
    }
    const data = await readFile(path);
    res.writeHead(200, { "Content-Type": types[extname(path)] || "application/octet-stream" }).end(data);
  } catch (e) {
    res.writeHead(e.code === "ENOENT" ? 404 : 500).end(String(e.code === "ENOENT" ? "not found" : e));
  }
}).listen(port, () => console.log(`sixm list on http://127.0.0.1:${port} (listings in ${kind})`));
