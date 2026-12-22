// Ten-band equalizer for Apple Music, in the player page: the sound of MusicKit's own media element goes through Web Audio
// filters on its way to the speakers. The protected stream itself is never read, changed or saved.
//
// Until the first curve that is not flat, nothing here touches the element. Once it is connected the browser has no way back
// for that element, so a flat curve then leads it past the filters, straight to the speakers.
// UMD like controller.js, so the same file runs in the page (global BananaEqualizer) and in node tests with a fake graph.
(function (root, factory) {
  if (typeof module === 'object' && module.exports) module.exports = factory();
  else root.BananaEqualizer = factory();
})(typeof self !== 'undefined' ? self : this, function () {
  'use strict';

  // The bands, the bandwidth and the limits of Banana's own equalizer (banana-core sound.rs, banana-audio dsp.rs).
  var BAND_HZ = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
  var Q = Math.SQRT2;
  var MAX_DB = 12;
  // A new curve glides in, so a slider does not click.
  var GLIDE_S = 0.03;
  // By then a glide to flat is over, and taking the filters away cannot be heard.
  var GLIDE_END_MS = 400;
  // A song that stands still this long lets the audio device go. An open one keeps the PC awake.
  var REST_MS = 5000;
  // Frequencies at which the loudest point of a curve is looked for: 20 Hz to 20 kHz, 24 to an octave.
  var PROBE = [];
  for (var hz = 20; hz <= 20000; hz *= Math.pow(2, 1 / 24)) PROBE.push(hz);

  function createEqualizer(deps) {
    var findMedia = deps.findMedia; // the element that plays, or null
    var createContext = deps.createContext;
    var onContext = deps.onContext || function () {}; // told once about the AudioContext, for the output device
    var later = deps.setTimeout || setTimeout.bind(null);
    var cancel = deps.clearTimeout || clearTimeout.bind(null);
    var wanted = null; // ten gains in dB, or null for flat
    var context = null;
    var preamp = null;
    var filters = [];
    var nodes = new WeakMap(); // element -> its node; an element can be connected only once in its life
    var sources = []; // [element, node] of the elements that still count
    var through = false; // the sources lead through the filters, and not past them
    var past = null; // the timer that leads them past
    var rest = null; // the timer that lets the audio device go

    function flat() {
      return wanted === null;
    }

    // How far the whole curve has to come down so that no frequency ends up louder than it was.
    function headroom() {
      var total = new Float32Array(PROBE.length).fill(1);
      var at = new Float32Array(PROBE);
      var magnitude = new Float32Array(PROBE.length);
      var phase = new Float32Array(PROBE.length);
      BAND_HZ.forEach(function (centre, i) {
        if (!wanted[i]) return;
        var probe = context.createBiquadFilter();
        shape(probe, centre);
        probe.gain.value = wanted[i];
        probe.getFrequencyResponse(at, magnitude, phase);
        for (var k = 0; k < total.length; k += 1) total[k] *= magnitude[k];
      });
      return 1 / Math.max(1, Math.max.apply(null, total));
    }

    function shape(filter, centre) {
      filter.type = 'peaking';
      filter.frequency.value = centre;
      filter.Q.value = Q;
    }

    function build() {
      context = createContext();
      preamp = context.createGain();
      filters = BAND_HZ.map(function (centre) {
        var filter = context.createBiquadFilter();
        shape(filter, centre);
        filter.gain.value = 0;
        return filter;
      });
      [preamp].concat(filters, [context.destination]).reduce(function (from, to) {
        from.connect(to);
        return to;
      });
      onContext(context);
    }

    function lead(node) {
      node.disconnect();
      node.connect(through ? preamp : context.destination);
    }

    function route(filtered) {
      through = filtered;
      sources.forEach(function (entry) {
        lead(entry[1]);
      });
    }

    // The filters start flat and end flat, so neither way in nor out can be heard.
    function apply() {
      var glide = function (param, value) {
        param.setTargetAtTime(value, context.currentTime, GLIDE_S);
      };
      cancel(past);
      if (!flat() && !through) route(true);
      glide(preamp.gain, flat() ? 1 : headroom());
      filters.forEach(function (filter, i) {
        glide(filter.gain, flat() ? 0 : wanted[i]);
      });
      if (flat() && through) {
        past = later(function () {
          route(false);
        }, GLIDE_END_MS);
      }
    }

    // A context that sleeps would hold the song back, so this comes before a song plays.
    function wake() {
      cancel(rest);
      if (context && context.state !== 'running') Promise.resolve(context.resume()).catch(function () {});
    }

    // Nothing plays any more.
    function idle() {
      cancel(rest);
      if (!context) return;
      rest = later(function () {
        Promise.resolve(context.suspend()).catch(function () {});
      }, REST_MS);
    }

    // Connects the element that plays now, when a curve is wanted. True when its sound goes through the filters.
    function follow() {
      if (flat() && !context) return false;
      var media = findMedia();
      if (!media) return false;
      var known = sources.some(function (entry) {
        return entry[0] === media;
      });
      if (!known) {
        // Only a stream that MusicKit feeds itself. A preview comes straight from another site, and the browser gives
        // silence for the sound of another site. An element that was connected before makes no sound of its own any more, so
        // it always gets its way out back.
        var node = nodes.get(media);
        if (!node && (flat() || !/^blob:/.test(media.currentSrc || ''))) return false;
        if (!context) build();
        // Elements that MusicKit took out of the page would otherwise pile up over a long day.
        sources = sources.filter(function (entry) {
          if (entry[0].isConnected || !entry[0].paused) return true;
          entry[1].disconnect();
          return false;
        });
        if (!node) nodes.set(media, (node = context.createMediaElementSource(media)));
        sources.push([media, node]);
        lead(node);
        apply();
      }
      wake();
      return true;
    }

    // Ten gains in dB. All zero is flat.
    function set(bands) {
      var next = bands.map(function (db) {
        return Math.min(MAX_DB, Math.max(-MAX_DB, db));
      });
      wanted = next.some(Boolean) ? next : null;
      if (context) apply();
      return follow();
    }

    return { set: set, follow: follow, wake: wake, idle: idle };
  }

  return { createEqualizer: createEqualizer, BAND_HZ: BAND_HZ };
});
