// How many people are on a server. Listings may hide names, so player_count
// can be higher than the names given; keep in step with lib/listing.js.
export const occupancy = (s) =>
  Number.isInteger(s.player_count)
    ? Math.max(s.players.length, Math.min(s.max_players, s.player_count))
    : s.players.length;
