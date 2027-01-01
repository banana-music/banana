// Runs inside the SoundCloud player frame on a Mac. After a jump the player asks for the same jump again, a millionth of a
// second further each time, until the song moves. WebKit starts over each time: the song can stay where it is, or go on
// without sound until its next piece arrives. A repeat is dropped while the first one is on its way.
(() => {
  "use strict";
  if (location.origin !== "https://w.soundcloud.com" || window.parent === window) return;
  // A jump that takes longer than this may be asked for again.
  const patience = 3000;
  const media = HTMLMediaElement.prototype;
  const { set: jumpTo } = Object.getOwnPropertyDescriptor(media, "currentTime");
  const jumps = new WeakMap();
  // Without a getter here, the one that is there stays.
  Object.defineProperty(media, "currentTime", {
    set(seconds) {
      const last = jumps.get(this);
      const now = performance.now();
      if (this.seeking && last && Math.abs(seconds - last.to) < 0.01 && now - last.at < patience) return;
      jumps.set(this, { to: seconds, at: now });
      jumpTo.call(this, seconds);
    },
  });
})();
