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

  var equalizer = window.BananaEqualizer.createEqualizer({
    findMedia: function () {
      var all = Array.prototype.slice.call(document.querySelectorAll('audio,video'));
      return all.filter(function (m) { return !m.paused; })[0] || null;
    },
    createContext: function () {
      return new AudioContext();
    },
    // The sound then leaves through this context and no longer through the element, so the output device is set on it.
    onContext: function (context) {
      if (window.BananaOutput) window.BananaOutput.attach(context);
    },
  });

  var controller = window.BananaController.createController({
    equalizer: equalizer,
    // The element MusicKit plays the song with, also while paused: MusicKit feeds it itself (blob:).
    findTimeMedia: function () {
      var all = Array.prototype.slice.call(document.querySelectorAll('audio,video'));
      return all.filter(function (m) { return !m.paused; })[0] ||
        all.filter(function (m) { return /^blob:/.test(m.currentSrc || ''); })[0] || null;
    },
    getMusicKit: function () {
      return window.MusicKit;
    },
    send: send,
  });

  // Before MusicKit is loaded, so whatever it makes sound with is seen.
  var output = window.BananaOutputKit.install(window, function (status) {
    send('outputStatus', status);
  });
  // Other code in this page that makes its own AudioContext hands it in here.
  window.BananaOutput = output;

  bridge.onCommand(function (cmd) {
    if (cmd && cmd.op === 'output') {
      output.set(cmd.payload);
      return;
    }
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
