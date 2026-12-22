import {albumLinkHtml, appleCredits, appleLink, artistLinkHtml} from './ui/links.js';
import {fmt} from './logic/util.js';
import {serviceName} from './logic/playlists.js';
import {addonSong, album, albumTitle, artistName, song} from './state.js';
import {scLink, workLink} from './soundcloud.js';
import {$, esc} from './ui/dom.js';
import {toast} from './ui/toast.js';

/* ---------- Song info, credits, copy and share ----------
   Builds the dialog and copy texts from metadata the page actually holds. Local library songs carry title, artist, album and
   duration; optional label/credit and file fields are shown when a future host supplies them and stay "Not provided" when
   they do not. Apple catalog songs add the credited artist names Apple returned, but this page never receives an Apple
   storefront, so an Apple Music link is offered only if a storefront was genuinely supplied; none is invented. SoundCloud
   rows carry their canonical public permalink and can copy it. Local rows never get a link, and a file path is shown and
   separately copyable only when the row actually has one; Share and Copy song info omit it because a local path can reveal
   the account name. */
export const NOT_PROVIDED = 'Not provided';
const str = v => typeof v === 'string' ? v.trim() : '';
const list = v => Array.isArray(v) ? v.map(str).filter(Boolean).join(', ') : str(v);
const APPLE_CATALOG = /^(?=.*[A-Za-z0-9])[A-Za-z0-9._-]{1,64}$/;
const LOCAL_ID = /^l\.[0-9a-f]{32}$/;

/* The store country of the Apple Music account, as Apple answered the host (appleStatus). Empty until it is known. */
let accountStorefront = '';
export function setAppleStorefront(value) { accountStorefront = typeof value === 'string' && /^[a-z]{2}$/.test(value) ? value : ''; }

/* The canonical provider link a page can honestly offer, or null. Local songs have none; Apple requires both a catalog id
   and a real two-letter storefront on the row; SoundCloud uses the validated permalink the host already sent. */
export function providerLink(s) {
 if (!s) return null;
 if (s.sc) {
  const url = scLink(workLink(s));
  return url ? {service: 'SoundCloud', url} : null;
 }
 if (s.apple) {
  const catalog = s.identity && typeof s.identity.catalog === 'string' ? s.identity.catalog : '';
  const own = typeof s.appleStorefront === 'string' ? s.appleStorefront.trim().toLowerCase() : '';
  const storefront = own || accountStorefront;
  if (APPLE_CATALOG.test(catalog) && /^[a-z]{2}$/.test(storefront)) {
   return {service: 'Apple Music', url: 'https://music.apple.com/' + storefront + '/song/' + catalog};
  }
 }
 // A Spotify add-on song names its track as spotify:track:<id>, or by its open.spotify.com page; both give the same page.
 const spotify = spotifyTrackId(s);
 if (spotify) return {service: 'Spotify', url: 'https://open.spotify.com/track/' + spotify};
 return null;
}
const SPOTIFY_TRACK = /^(?:spotify:track:|https:\/\/open\.spotify\.com\/track\/)([A-Za-z0-9]{22})$/;
/* The track id of a Spotify song. A song from the Spotify add-on carries {addon: {source: 'spotify', id: 'spotify:track:<id>'}}
   (what the host sends for an add-on track); a search result also keeps the older {spotify: ...} form and serviceId. */
function spotifyTrackId(s) {
 const identity = s.identity && typeof s.identity === 'object' ? s.identity : {};
 const addon = identity.addon && typeof identity.addon === 'object' && identity.addon.source === 'spotify' ? identity.addon.id : null;
 const own = [addon, identity.spotify, s.service === 'spotify' ? s.serviceId : null].find(v => typeof v === 'string' && SPOTIFY_TRACK.test(v.trim()));
 const m = own ? SPOTIFY_TRACK.exec(own.trim()) : null;
 return m ? m[1] : null;
}
/* Opens the song's page at its provider (SoundCloud, Apple Music, Spotify) in the browser. The desktop app turns a
   new-window request for these exact page forms into the default browser and refuses every other address. */
export function openProviderLink(id) {
 const m = songInfo(id);
 if (!m || !m.link || typeof document === 'undefined') return false;
 const a = document.createElement('a');
 if (!a || typeof a.click !== 'function') return false;
 a.href = m.link.url; a.target = '_blank'; a.rel = 'noopener noreferrer';
 a.click();
 return true;
}

function creditedArtists(s) {
 if (s.apple && Array.isArray(s.appleArtists)) {
  const names = s.appleArtists.map(c => c && str(c.name)).filter(Boolean);
  if (names.length) return names.join(', ');
 }
 return artistName(s) || str(s.artistName);
}

function localYear(s) {
 const own = /^\d{4}$/.test(str(s.year)) ? str(s.year) : '';
 if (own) return own;
 const al = s.albumId ? album(s.albumId) : null;
 const released = al ? str(al.released) : '';
 const match = /^(\d{4})(?:-\d{2}(?:-\d{2})?)?$/.exec(released);
 return match ? match[1] : '';
}

function sourceName(s) {
 if (s.sc) return 'SoundCloud';
 if (s.service === 'spotify' || (s.identity && (typeof s.identity.spotify === 'string' || (s.identity.addon && s.identity.addon.source === 'spotify')))) return 'Spotify';
 if (s.apple || s.service === 'apple' || (s.identity && s.identity.catalog !== undefined)) return 'Apple Music';
 if (s.identity && s.identity.local !== undefined) return 'Local file';
 if (addonSong(s)) return serviceName(s.service) || 'Add-on';
 return 'Library';
}

function measure(value, unit) {
 if (typeof value === 'number' && Number.isFinite(value) && value > 0) return Math.round(value) + ' ' + unit;
 return str(value);
}

export function songInfo(id, s = song(id)) {
 if (!s) return null;
 const identity = s.identity && typeof s.identity === 'object' ? s.identity : {};
 const local = identity.local !== undefined;
 const durationMs = +s.durationMs;
 const duration = Number.isFinite(durationMs) && durationMs > 0 ? fmt(durationMs) : '';
 const m = {
  id: id || s.id || '', title: str(s.title), artists: creditedArtists(s), album: albumTitle(s) || str(s.albumName),
  year: localYear(s), duration, source: sourceName(s),
  local, apple: !!s.apple, sc: !!s.sc,
  label: str(s.label) || str(s.recordLabel), writers: list(s.writers) || str(s.writer),
  producers: list(s.producers) || str(s.producer), composers: list(s.composers) || str(s.composer),
  format: '', bitrate: '', sampleRate: '', filePath: '', link: providerLink(s),
  copy: {info: '', title: '', artistTitle: '', path: '', link: ''}
 };
 if (local) {
  m.format = str(s.format) || str(s.fileFormat) || str(s.codec);
  m.bitrate = measure(s.bitrateKbps, 'kbps') || measure(s.bitrate, 'kbps');
  m.sampleRate = measure(s.sampleRateHz, 'Hz') || str(s.sampleRate);
  m.filePath = str(s.filePath) || str(s.path);
 }
 m.copy.title = m.title;
 m.copy.artistTitle = [m.artists, m.title].filter(Boolean).join(' - ');
 m.copy.path = m.filePath;
 m.copy.link = m.link ? m.link.url : '';
 const lines = [];
 if (m.title) lines.push('Title: ' + m.title);
 if (m.artists) lines.push('Artist: ' + m.artists);
 if (m.album) lines.push('Album: ' + m.album);
 if (m.year) lines.push('Year: ' + m.year);
 if (m.duration) lines.push('Duration: ' + m.duration);
 if (m.source) lines.push('Source: ' + m.source);
 if (m.label) lines.push('Label: ' + m.label);
 if (m.writers) lines.push('Writers: ' + m.writers);
 if (m.producers) lines.push('Producers: ' + m.producers);
 if (m.composers) lines.push('Composers: ' + m.composers);
 if (m.format) lines.push('Format: ' + m.format);
 if (m.bitrate) lines.push('Bitrate: ' + m.bitrate);
 if (m.sampleRate) lines.push('Sample rate: ' + m.sampleRate);
 if (m.link) lines.push('Link: ' + m.link.url);
 m.copy.info = lines.join('\n');
 return m;
}

const row = (label, value) => '<div class="infoRow"><dt>' + esc(label) + '</dt><dd>' + (value ? value : '<span class="notprovided">' + NOT_PROVIDED + '</span>') + '</dd></div>';
const textRow = (label, value) => row(label, value ? esc(value) : '');
/* Song info lists Apple's named credits one by one, so each of them opens its own page. */
function artistsHtml(s) {
 const named = appleCredits(s).filter(c => c && str(c.name));
 return named.length ? named.map(c => c.id ? appleLink(c.id, str(c.name)) : esc(str(c.name))).join(', ') : artistLinkHtml(s);
}
/* A name with a page shows as its link, else as plain text. */
const linkRow = (label, html, text) => html.includes('class="textlink"') ? row(label, html) : textRow(label, text);

export function songInfoHtml(id, s = song(id)) {
 const m = songInfo(id, s);
 if (!m) return '';
 const linkValue = m.link ? '<a class="textlink" href="' + esc(m.link.url) + '" target="_blank" rel="noopener noreferrer">' + esc(m.link.url) + '</a>' : '';
 let html = '<div class="prompt songinfo" role="document"><h2 id="songInfoTitle">Song info</h2>' +
  '<p class="infoStatus" id="songInfoStatus" role="status" aria-live="polite" hidden></p>' +
  '<dl class="infoRows" aria-label="Song details">' +
  textRow('Title', m.title) + linkRow('Artists', artistsHtml(s), m.artists) + linkRow('Album', albumLinkHtml(s), m.album) + textRow('Year', m.year) + textRow('Duration', m.duration) + textRow('Source', m.source) +
  ((m.apple || m.sc || m.link) ? row('Link', linkValue) : '') + '</dl>' +
  '<h3>Credits</h3><dl class="infoRows" aria-label="Credits">' +
  textRow('Label', m.label) + textRow('Writers', m.writers) + textRow('Producers', m.producers) + textRow('Composers', m.composers) + '</dl>';
 if (m.apple && !m.label && !m.writers && !m.producers && !m.composers) html += '<p class="infoNote">Apple Music\'s helper does not send label, writer, producer or composer credits to Banana, so these fields stay Not provided rather than guessed.</p>';
 if (m.apple && !m.link) html += '<p class="infoNote">Apple Music doesn\'t share the storefront with Banana here, so there is no provider link to copy and none is invented.</p>';
 if (m.local) {
  html += '<h3>File</h3><dl class="infoRows" aria-label="File details">' + textRow('Format', m.format) + textRow('Bitrate', m.bitrate) + textRow('Sample rate', m.sampleRate) + textRow('File path', m.filePath) + '</dl>';
  if (!m.format && !m.bitrate && !m.sampleRate && !m.filePath) html += '<p class="infoNote">The library scanner has not sent file format, bitrate, sample rate or path to this page yet, so these fields stay Not provided.</p>';
 }
 const button = (act, label) => '<button class="btn ghost" data-act="' + act + '" data-id="' + esc(m.id) + '">' + esc(label) + '</button>';
 html += '<div class="infoActions">' + button('copyInfo', 'Copy song info') + button('copyTitle', 'Copy title') + button('copyArtistTitle', 'Copy artist and title');
 if (m.copy.path) html += button('copyPath', 'Copy file path');
 if (m.link) html += button('copyLink', 'Copy ' + m.link.service + ' link');
 html += button('share', 'Share') + '<button class="btn ghost" data-act="closeInfo">Close</button></div></div>';
 return html;
}

export function openSongInfo(id) {
 const target = id;
 const s = target ? song(target) : null;
 if (!s) return false;
 const d = $('#songInfo');
 if (!d) return false;
 d.innerHTML = songInfoHtml(target, s);
 d.dataset.id = String(target);
 const status = $('#songInfoStatus');
 if (status) { status.innerHTML = ''; status.hidden = true; }
 if (!d.open) d.showModal();
 return true;
}

export function closeSongInfo() {
 const d = $('#songInfo');
 if (d && d.open) d.close();
}

export async function copyText(text) {
 const value = typeof text === 'string' ? text : '';
 if (!value) return false;
 const nav = typeof navigator !== 'undefined' ? navigator : null;
 if (nav && nav.clipboard && typeof nav.clipboard.writeText === 'function') {
  try { await nav.clipboard.writeText(value); return true; } catch { /* try the selection fallback below */ }
 }
 try {
  if (typeof document === 'undefined' || typeof document.createElement !== 'function' || typeof document.execCommand !== 'function') return false;
  const ta = document.createElement('textarea');
  ta.value = value;
  ta.setAttribute('readonly', '');
  ta.style.position = 'fixed'; ta.style.left = '-9999px'; ta.style.top = '0';
  const host = document.body || document.documentElement;
  if (host && typeof host.append === 'function') host.append(ta);
  if (typeof ta.select === 'function') ta.select();
  if (typeof ta.setSelectionRange === 'function') ta.setSelectionRange(0, value.length);
  const ok = document.execCommand('copy');
  if (typeof ta.remove === 'function') ta.remove(); else if (ta.parentNode) ta.parentNode.removeChild(ta);
  return ok === true;
 } catch { return false; }
}

export async function copySongField(id, field) {
 const m = songInfo(id);
 if (!m) return false;
 const pick = {copyInfo: [m.copy.info, 'Copied song info'], copyTitle: [m.copy.title, 'Copied title'], copyArtistTitle: [m.copy.artistTitle, 'Copied artist and title'], copyPath: [m.copy.path, 'Copied file path'], copyLink: [m.copy.link, 'Copied ' + (m.link ? m.link.service + ' link' : 'link')]}[field];
 if (!pick) return false;
 if (!pick[0]) { toast(field === 'copyPath' ? 'No file path is available for this song.' : 'No provider link is available for this song.'); return false; }
 const ok = await copyText(pick[0]);
 toast(ok ? pick[1] : 'Couldn\'t copy to clipboard.');
 return ok;
}

/* Share copies the song's link from the service it plays from. A song with no link (one on this PC) copies its title and
   artist instead and says so. A file path is never copied. */
export async function shareSong(id) {
 const m = songInfo(id);
 if (!m) return false;
 const link = m.copy.link;
 const text = link || (m.artists ? (m.title || 'Song') + ' by ' + m.artists : m.title || 'Song');
 const ok = await copyText(text);
 toast(!ok ? 'Couldn\'t copy to clipboard.' : link ? 'Link copied' : 'No link for this song. Copied title and artist.');
 return ok;
}
