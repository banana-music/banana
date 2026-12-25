/* Parts of Banana that are built but held back in this version. Each one is a single switch here.

   spotifyPlaylists: the Spotify account's playlists in the sidebar. Held back until a real Spotify account has opened its
   playlists with the add-on that asks the playlist service for protobuf (banana-spotify #20). While it is false the page
   never asks for the account's playlists, and "Show my Spotify library" and its lines name only liked songs. Liked songs
   stay. Before turning it on, give the playlists a question of their own: people said yes to liked songs only.
   The page tests set it to true (tests/ui/env.mjs). */
export const SWITCHES = {spotifyPlaylists: false};
