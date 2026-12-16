# Proposal for optional friend presence

A player could let confirmed friends see when they play on a public server.
This proposal needs review. It changes no settings or network behaviour.

A [character name](../players/privacy.md) can change or match someone else's.
The [signed listing heartbeat](../../apps/sixm-list/routes/heartbeat.js)
identifies a server. It cannot tell a community site which member joined.
Matching a roster to display names would show the wrong friends online.

## What players control

Leave sharing off until the player pairs a community profile and opts in.
Offer three choices. Stay hidden, show online, or also show the public
server to confirmed friends. Start with online only when pairing is approved.
Show the audience and an unlink action in both places. A server never
receives a profile name, a friend list or a browser session.

Check friendship, blocks and visibility on each read. Hide activity as soon
as either person blocks or removes the other. Keep website activity separate.
When a game session ends, a visible website session can still show online.
Never expose game activity in search, public profiles or public listings.

## A possible flow

1. The client creates a separate device key for the chosen service. The
   player approves a short-lived, single-use pairing request in the browser.
   Confirm the same device code on both screens. Bind approval to the
   device key and service. Keep the game identity separate.
2. After admission, a paired client can ask for a fresh challenge from the
   service. The client passes an opaque random challenge to the connected
   server only if both ends negotiated a presence capability under the
   [network contract](network.md). No server script is needed.
3. The server checks that the player is still connected and publicly listed
   play is enabled. It signs a fixed presence record with its listing key.
   Define a separate signature domain, version, listing key, challenge and
   expiry. Never sign arbitrary client bytes. Rate limit per connection.
4. The client returns the record over the paired device channel. The service
   checks the device proof, single-use challenge, expiry, server signature
   and current public listing key. Reject stale, private and missing listings.
   A host can misrepresent activity on its own server. Never use activity
   as proof of ownership, admission or rewards.
5. Renew every 30 seconds with a fresh challenge. Expire after 90 seconds
   without renewal. Bind challenges to the current session generation.
   On switch, disconnect or unlink, end that generation and reject late
   replies. Drop the public server reference when only online is shared.
   Keep no play history. Redact pairing and presence data from logs.

Run all service requests off the game thread with short timeouts and bounded
queues. A failed request must never delay joining or playing. A friend who
follows a public listing still goes through the normal admission checks.

## Before enabling it

- Agree on the service trust model, exact signed bytes and test vectors.
  Keep service selection under player control. A host cannot set the destination.
- Test old and new builds in both directions. Without mutual support, skip
  presence. Universal coverage requires adoption by public hosts and clients.
- Use two local clients and a local test directory. Try duplicate names,
  private sessions, server switches, disconnects, crashes and listing loss.
  Check replay rejection, key rotation, unlinking and blocks during renewal.
- Measure traffic and join latency with sharing on and off. Review the
  consent and privacy text before any rollout.
