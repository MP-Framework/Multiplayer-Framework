import assert from "node:assert/strict";
import { test } from "node:test";

import { GET, POST } from "../app/api/[name]/route.js";
import { createMemoryStore, setStore } from "../lib/store.js";

test("one function answers both paths, and nothing else", async () => {
  setStore(createMemoryStore());
  try {
    const list = await GET(new Request("https://list.test/api/servers"));
    assert.equal(list.status, 200);
    assert.deepEqual((await list.json()).servers, []);
    assert.equal((await POST(new Request("https://list.test/api/heartbeat", { method: "POST", body: "{}" }))).status, 400);
    assert.equal((await GET(new Request("https://list.test/api/heartbeat"))).status, 404);
    assert.equal((await POST(new Request("https://list.test/api/other", { method: "POST" }))).status, 404);
  } finally {
    setStore(null);
  }
});
