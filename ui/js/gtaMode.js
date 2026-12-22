// Banana GTA VI easter egg. Generated from the same source as the design board.
const GTA_TIMING = { wipeInMs: 3000, colorDelayMs: 3000, colorMs: 3000, inMs: 6000, darkenMs: 600, wipeOutDelayMs: 600, wipeOutMs: 2000, outMs: 2600, firstSweepMs: 250, sweepEveryMs: 6000, sweepMs: 900, fadeMs: 200 };

// A track counts as GTA VI when its album says "Grand Theft Auto VI" (or 6, or GTA VI / GTA 6),
// or it is one of the songs from the official trailers. Edit these lines to change it.
const GTA_ALBUM = /grand\s+theft\s+auto[\s:\-\u2013\u2014]*(vi|6)\b|\bgta[\s\-]?(vi|6)\b/i;
const GTA_TRAILER_SONGS = [
  { title: 'love is a long road', artist: 'tom petty' },
  { title: 'hot together', artist: 'pointer sisters' },
  { title: 'flower in a hurricane', artist: 'justice' },
];
function gtaNorm(s) {
  return String(s || '').toLowerCase().normalize('NFKD').replace(/[\u0300-\u036f]/g, '').replace(/[^a-z0-9]+/g, ' ').trim();
}
function isGtaTrack(track) {
  if (!track) return false;
  if (GTA_ALBUM.test(track.album || '')) return true;
  const title = gtaNorm(track.title), artist = ' ' + gtaNorm(track.artist) + ' ';
  return GTA_TRAILER_SONGS.some(s => (title === s.title || title.startsWith(s.title + ' ')) && artist.includes(' ' + s.artist + ' '));
}

// Swap and sweep timing. apply({ phase, reduced, sweeping }) is called on every change.
// phase: 'off' -> 'in' -> 'on' -> 'out' -> 'off'. A swap always finishes before the next one starts.
function createGtaController(apply, opts) {
  const o = Object.assign({ reducedMotion: () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches }, opts || {});
  const T = GTA_TIMING;
  let phase = 'off', target = false, reduced = false, sweeping = false, swapTimer = null, sweepTimer = null, sweepEnd = null;
  const emit = () => apply({ phase: phase, reduced: reduced, sweeping: sweeping });
  function sweep() {
    if (phase !== 'on' || o.reducedMotion()) return;
    sweeping = true; emit();
    sweepEnd = setTimeout(() => { sweeping = false; emit(); }, T.sweepMs);
  }
  function stopSweeps() {
    clearTimeout(sweepTimer); clearInterval(sweepTimer); clearTimeout(sweepEnd);
    sweepTimer = sweepEnd = null; sweeping = false;
  }
  function step() {
    if (phase === 'in' || phase === 'out') return;
    if (target && phase === 'off') {
      reduced = o.reducedMotion(); phase = 'in'; emit();
      swapTimer = setTimeout(() => {
        phase = 'on'; emit();
        sweepTimer = setTimeout(() => { sweep(); sweepTimer = setInterval(sweep, T.sweepEveryMs); }, T.firstSweepMs);
        step();
      }, reduced ? T.fadeMs : T.inMs);
    } else if (!target && phase === 'on') {
      stopSweeps(); reduced = o.reducedMotion(); phase = 'out'; emit();
      swapTimer = setTimeout(() => { phase = 'off'; emit(); step(); }, reduced ? T.fadeMs : T.outMs);
    }
  }
  emit();
  return {
    set(on) { target = !!on; step(); },
    get phase() { return phase; },
    destroy() { clearTimeout(swapTimer); stopSweeps(); },
  };
}

// Wires the controller to the sidebar brand. assets is the folder holding gta-logo.svg (default './').
function createGtaMode(brand, opts) {
  const o = Object.assign({ assets: './' }, opts || {});
  let gta = brand.querySelector('.bn-gta');
  if (!gta) {
    gta = document.createElement('div');
    gta.className = 'bn-gta';
    gta.setAttribute('aria-hidden', 'true');
    gta.innerHTML = "<img class=\"bn-gta__art\" src=\"ASSET/gta-logo.svg\" alt=\"\" width=\"141.35\" height=\"26.28\"><div class=\"bn-gta__shine\"><div class=\"bn-gta__band\"></div></div>".replace('ASSET/', o.assets);
    brand.appendChild(gta);
  }
  return createGtaController(s => {
    brand.dataset.gta = s.phase;
    brand.dataset.gtaRm = s.reduced ? '1' : '0';
    gta.classList.toggle('is-sweeping', s.sweeping);
  }, o);
}

export { GTA_TIMING, GTA_ALBUM, GTA_TRAILER_SONGS, isGtaTrack, createGtaController, createGtaMode };
