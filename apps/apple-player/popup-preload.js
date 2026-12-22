'use strict';
// Preload of the Apple sign in popup only (sandboxed, nothing exposed to the page, no require).
//
// Apple's authorize page can only send the sign in result back to the player page when its sessionStorage key `ac` holds the
// opener's URL: it takes the origin of that URL as the target of its postMessage. Apple fills `ac` from document.referrer, and
// Chromium sends no referrer from a page on a custom scheme, so `ac` stays empty, the page has nobody to send the result to, and
// the popup closes without telling the player. This sets `ac` to the player page's own URL, only on Apple's authorize origin and
// only when it is missing. It writes one fixed value. It never reads `ap` or any other key, and never touches a token.
//
// The value must stay equal to PLAYER_ORIGIN + '/index.html' in lib/allowlist.js (a test checks it).
(function () {
  var PLAYER_URL = 'banana-apple://player/index.html';
  function setAc() {
    try {
      if (location.origin !== 'https://authorize.music.apple.com') return;
      if (sessionStorage.getItem('ac')) return;
      sessionStorage.setItem('ac', PLAYER_URL);
    } catch (_) {
      /* storage is not available on this page: nothing to do */
    }
  }
  // Before Apple's scripts run, and again once the page is parsed and loaded in case a script cleared storage meanwhile.
  setAc();
  document.addEventListener('DOMContentLoaded', setAc);
  window.addEventListener('load', setAc);
})();
