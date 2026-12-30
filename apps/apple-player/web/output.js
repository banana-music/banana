// Plays a page's audio on the output device chosen in Banana. Used by the Apple player page and, with the glue in
// crates/banana-desktop/assets/soundcloud/output.js, inside the SoundCloud player frame.
// UMD so node tests can drive it with fake devices.
(function (root, factory) {
  if (typeof module === 'object' && module.exports) module.exports = factory();
  else root.BananaOutputKit = factory();
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // Chromium names an output as Windows does, and adds a USB or Bluetooth suffix to some.
  var SUFFIX = /^ \((?:[0-9a-f]{4}:[0-9a-f]{4}|Bluetooth)\)$/;
  // On a Mac it says instead how every device but a USB one is connected (TransportTypeToString in media/audio/mac).
  var MAC_SUFFIX = /^ \((?:[0-9a-f]{4}:[0-9a-f]{4}|Built-in|Aggregate|AutoAggregate|Virtual|PCI|FireWire|Bluetooth|Bluetooth LE|HDMI|DisplayPort|AirPlay|AVB|Thunderbolt)\)$/;
  function sameName(label, name, mac) {
    return label === name || (label.indexOf(name) === 0 && (mac ? MAC_SUFFIX : SUFFIX).test(label.slice(name.length)));
  }

  // The page's id of the chosen device, or null when the page cannot tell which one it is.
  function findDevice(devices, chosen, mac) {
    var same = devices.filter(function (d) {
      return d.kind === 'audiooutput' && d.deviceId !== 'default' && d.deviceId !== 'communications' &&
        sameName(d.label, chosen.name, mac);
    });
    // Namesakes are told apart by the system's order, which only holds when both sides see the same number of them.
    return same.length === chosen.of && same[chosen.nth] ? same[chosen.nth].deviceId : null;
  }

  // `report({seq, ok})` says whether the page plays on the chosen output. It is called for every target, and again when
  // that answer changes.
  function createOutput(mediaDevices, report, mac) {
    var target = null; // { seq, device }; null until Banana sent one, and nothing is touched before that
    var held = new Set(); // media elements and audio contexts that were seen
    var sourced = new WeakSet(); // elements whose sound goes through an audio context, which then decides the device
    var reported = null;
    var chain = Promise.resolve();

    function answer(ok) {
      var key = target.seq + ':' + ok;
      if (key === reported) return;
      reported = key;
      report({ seq: target.seq, ok: ok });
    }

    async function apply() {
      if (!target) return;
      var at = target;
      var id = '';
      if (at.device) {
        try {
          id = findDevice(await mediaDevices.enumerateDevices(), at.device, mac);
        } catch (_) {
          id = null;
        }
      }
      var ok = id !== null;
      var list = Array.from(held);
      for (var i = 0; i < list.length; i += 1) {
        var t = list[i];
        if (t.state === 'closed') {
          held.delete(t);
          continue;
        }
        if (sourced.has(t) || typeof t.setSinkId !== 'function') continue;
        try {
          // '' is the system default.
          await t.setSinkId(ok ? id : '');
        } catch (_) {
          ok = false;
        }
      }
      if (at === target) answer(ok);
    }

    function queue() {
      chain = chain.then(apply, apply).catch(function () {});
      return chain;
    }

    return {
      set: function (next) {
        target = { seq: next.seq, device: next.device || null };
        reported = null;
        // The system default needs no watching: Chromium follows it by itself. Listening here starts Chromium's audio and
        // video capture processes, and the second one is of no other use. The same listener counts once.
        if (target.device && mediaDevices && mediaDevices.addEventListener) mediaDevices.addEventListener('devicechange', queue);
        return queue();
      },
      // A media element or an AudioContext that will make sound.
      attach: function (t) {
        if (!t || held.has(t)) return chain;
        // Elements that stopped and left the page are let go, so one per song does not pile up. play() brings one back.
        held.forEach(function (other) {
          if (other.paused === true && other.isConnected === false) held.delete(other);
        });
        held.add(t);
        return target ? queue() : chain;
      },
      // An element whose sound was handed to an audio context.
      source: function (el) {
        sourced.add(el);
      },
    };
  }

  // Watches `win` for the things that make sound, also those that are never put into the document.
  function install(win, report) {
    var nav = win.navigator;
    var output = createOutput(nav && nav.mediaDevices, report, !!nav && /^Mac/.test(nav.platform));
    var media = win.HTMLMediaElement && win.HTMLMediaElement.prototype;
    if (media && media.play) {
      var play = media.play;
      media.play = function () {
        output.attach(this);
        return play.apply(this, arguments);
      };
    }
    ['AudioContext', 'webkitAudioContext'].forEach(function (name) {
      var Context = win[name];
      if (!Context) return;
      var make = Context.prototype.createMediaElementSource;
      var Watched = class extends Context {
        constructor(options) {
          super(options);
          output.attach(this);
        }
      };
      if (make) {
        Watched.prototype.createMediaElementSource = function (el) {
          var node = make.call(this, el);
          output.source(el);
          return node;
        };
      }
      win[name] = Watched;
    });
    return output;
  }

  return { createOutput: createOutput, findDevice: findDevice, install: install };
});
