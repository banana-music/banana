// Runs inside the SoundCloud player frame, after web/output.js of the Apple player, and takes the output device from
// Banana's own player page. It does nothing in any other frame.
(() => {
  "use strict";
  const kit = window.BananaOutputKit;
  delete window.BananaOutputKit;
  if (location.origin !== "https://w.soundcloud.com" || window.parent === window || !kit) return;

  const banana = "https://banana-soundcloud.localhost";
  const parent = window.parent;
  const post = message => parent.postMessage(message, banana);
  const output = kit.install(window, status => post({ banana: "outputStatus", seq: status.seq, ok: status.ok }));
  window.addEventListener("message", event => {
    if (event.source === parent && event.origin === banana && event.data?.banana === "output") {
      output.set(event.data.target);
    }
  });
  post({ banana: "outputHello" });
})();
