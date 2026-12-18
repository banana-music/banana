// Player page glue. Runs in the hidden window on banana-apple://player. External file, no inline script.
(function () {
  'use strict';
  var bridge = window.bananaBridge;
  if (!bridge) return;

  function send(op, payload, replyTo) {
    var ev = { op: op, payload: payload };
    if (replyTo !== undefined) ev.replyTo = replyTo;
    bridge.send(ev);
  }

  var controller = window.BananaController.createController({
    getMusicKit: function () {
      return window.MusicKit;
    },
    send: send,
    // Apple's own saved answer to whether this sign-in restricts explicit content: MusicKit keeps it under
    // `music.<team>.itre` as "1" or "0". Only key names are scanned and only that one value is read; nothing is written and
    // no other stored value (the sign-in itself among them) is ever read. null when Apple sent no answer.
    restrictionAnswer: function () {
      try {
        var store = window.localStorage;
        for (var i = 0; i < store.length; i++) {
          var key = store.key(i);
          if (typeof key === 'string' && /^music\.[0-9a-z]{1,32}\.itre$/.test(key)) {
            var value = store.getItem(key);
            return value === '1' || value === '0' ? value : null;
          }
        }
      } catch (_) {
        return null;
      }
      return null;
    },
  });

  bridge.onCommand(function (cmd) {
    controller.handleCommand(cmd);
  });

  document.addEventListener('securitypolicyviolation', function (e) {
    controller.reportViolation(e.violatedDirective, e.blockedURI);
  });

  // MusicKit JS is loaded live from Apple's CDN, never bundled or cached.
  var MUSICKIT_URL = 'https://js-cdn.music.apple.com/musickit/v3/musickit.js';
  var settled = false;
  function loaded() {
    if (settled) return;
    settled = true;
    send('musickit', { state: 'loaded', version: String((window.MusicKit && window.MusicKit.version) || '0').replace(/[^0-9A-Za-z.+-]/g, '').slice(0, 31) || '0' });
  }
  function failed() {
    if (settled) return;
    settled = true;
    send('musickit', { state: 'unavailable' });
  }
  document.addEventListener('musickitloaded', loaded);
  var el = document.createElement('script');
  el.async = true;
  el.src = MUSICKIT_URL;
  el.addEventListener('error', failed);
  el.addEventListener('load', function () {
    if (window.MusicKit) loaded();
  });
  setTimeout(failed, 20000);
  document.head.appendChild(el);
  send('musickit', { state: 'loading' });
})();
