/* A page that lists more songs in the background (an artist's song list) tells a running Play or Shuffle that a page arrived,
   or failed. soundcloud.js sets `wake`; this leaf module lets addons.js reach it without importing the player code. */
export const runBus = {wake: () => {}};
