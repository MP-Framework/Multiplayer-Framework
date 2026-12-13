# Save a practice score

Follow [delivery](../../../examples/delivery/server.luau). The resource keeps a running job by temporary player number, removes it before awarding, then saves a point under the server's private player key. Never show or send that key. Do not bundle store.json.

Finish once, restart the resource and finish again using the same identity. Expect two points on a fresh store. Leaving cancels an unfinished job, not an earned point.

A write can fail after memory changed. The example reports failure rather than retrying a reward. Check disk space and the store size before continuing. This is a practice score, not a transaction or proof of vehicle use. Do not use it for money.
