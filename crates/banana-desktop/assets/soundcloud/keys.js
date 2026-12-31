// Runs inside the SoundCloud player frame on a Mac, before the player. macOS gives the media keys to the page that plays,
// and the player would act on them without Banana. They go to Banana's own player page instead, which passes them on.
(() => {
  "use strict";
  const session = navigator.mediaSession;
  if (location.origin !== "https://w.soundcloud.com" || window.parent === window || !session) return;
  const banana = "banana-soundcloud://localhost";
  const parent = window.parent;
  for (const key of ["play", "pause", "nexttrack", "previoustrack", "seekto"]) {
    session.setActionHandler(key, details => {
      parent.postMessage({ banana: "mediaKey", key, positionMs: details.seekTime * 1000 }, banana);
    });
  }
  // The player asks for the keys as well, once it plays. The ones above stay.
  MediaSession.prototype.setActionHandler = () => {};
})();
