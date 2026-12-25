import {lastfmView} from '../addons.js';
import {appleOn} from '../apple.js';
import {artPath} from '../logic/clean.js';
import {artHtml} from '../ui/art.js';
import {closeMenu, openMenu} from '../ui/menu.js';
import {$, esc} from '../ui/dom.js';
import {APPLE_FRUIT, MARK_SMALL, icon} from '../ui/icons.js';
import {H} from '../state.js';
import {isLocked, lockOf, refreshSettings, setSetting, settingsTab, valueOf} from './settings.js';

/* ---------- Settings: Integrations ----------
   The Discord row, then the card's options beside a preview of the card, then Last.fm. Every option is the host's, as before;
   only the page changed. The preview draws the activities the desktop builds for Discord (`discordPreview`): it never
   decides what the card shows. */

const DISCORD_LOGO = '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path fill="#FFFFFF" d="M20.3 4.4A19.8 19.8 0 0 0 15.4 3l-.6 1.3a18.4 18.4 0 0 0-5.6 0L8.6 3a19.7 19.7 0 0 0-4.9 1.5C.6 9.1-.3 13.6.1 18.1A19.9 19.9 0 0 0 6.2 21l1.2-2a12.9 12.9 0 0 1-1.9-.9l.5-.4a14.2 14.2 0 0 0 12.1 0l.5.4c-.6.4-1.2.7-1.9.9l1.2 2a19.8 19.8 0 0 0 6-3c.5-5.2-.9-9.7-3.6-13.6zM8 15.3c-1.2 0-2.2-1.1-2.2-2.4S6.8 10.5 8 10.5s2.2 1.1 2.2 2.4-1 2.4-2.2 2.4zm8 0c-1.2 0-2.2-1.1-2.2-2.4s1-2.4 2.2-2.4 2.2 1.1 2.2 2.4-1 2.4-2.2 2.4z"/></svg>';
const APPLE_LOGO = '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true" fill="#FFFFFF">' + APPLE_FRUIT + '</svg>';
// Banana's own drawing, not Last.fm's logo: their marks need their written approval, so the tile also leaves out their red.
const LASTFM_LOGO = '<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><text x="12" y="16" text-anchor="middle" font-family="Inter, sans-serif" font-size="11" font-weight="700" fill="currentColor">fm</text></svg>';
// The page draws only Banana's own pictures: this figure stands in until the host holds the artist's, and if it cannot.
const ARTIST_PICTURE = '<svg viewBox="0 0 100 100" aria-hidden="true"><rect width="100" height="100" fill="#C9A98A"/><circle cx="50" cy="40" r="18" fill="#6B4A3A"/><path d="M18 100a32 32 0 0 1 64 0z" fill="#6B4A3A"/></svg>';

export const LINE_ORDERS = [['songArtistAlbum', 'Song, artist, album'], ['songAlbumArtist', 'Song, album, artist'], ['artistSongAlbum', 'Artist, song, album'], ['artistAlbumSong', 'Artist, album, song'], ['albumSongArtist', 'Album, song, artist'], ['albumArtistSong', 'Album, artist, song']];

/* ---------- Controls: the app's switch, segmented control and select, with the old long names as their labels ---------- */
const lockAttr = k => isLocked(k) ? ' disabled data-locked="true"' : '';
const toggle = (k, name) => '<button class="switch" role="switch" data-set="' + k + '" aria-checked="' + !!valueOf(k) + '" aria-label="' + esc(name) + '"' + lockAttr(k) + '></button>';
const segmented = (k, name, opts) => {
 const cur = String(valueOf(k));
 return '<div class="seg" role="radiogroup" aria-label="' + esc(name) + '">' + opts.map(([v, t]) => '<button role="radio" data-set="' + k + '" data-val="' + v + '" aria-checked="' + (cur === v) + '" tabindex="' + (cur === v ? 0 : -1) + '"' + lockAttr(k) + '>' + t + '</button>').join('') + '</div>';
};
const dropdown = (k, name, opts) => {
 const cur = String(valueOf(k));
 return '<span class="select"><select data-set="' + k + '" aria-label="' + esc(name) + '"' + lockAttr(k) + '>' + opts.map(([v, t]) => '<option value="' + esc(v) + '"' + (cur === v ? ' selected' : '') + '>' + esc(t) + '</option>').join('') + '</select>' + icon('down', 2) + '</span>';
};
// Line order opens Banana's own menu (ui/menu.js) from a button that shows and names the current choice.
const menuButton = (k, name, opts) => {
 const cur = String(valueOf(k));
 const pick = opts.find(([v]) => v === cur) || opts[0];
 return '<button type="button" class="igselect" data-act="lineOrderMenu" aria-haspopup="menu" aria-expanded="false" aria-label="' + esc(name + ': ' + pick[1]) + '"' + lockAttr(k) + '><span class="igselect-value">' + esc(pick[1]) + '</span>' + icon('down', 2) + '</button>';
};
export function lineOrderMenu(btn) {
 if (!btn || btn.disabled || isLocked('discordOrder')) return;
 const cur = String(valueOf('discordOrder'));
 openMenu(btn, LINE_ORDERS.map(([id, label]) => ({id, label, checked: id === cur})), {
  align: 'right', kind: 'line-order',
  onPick: id => { if (LINE_ORDERS.some(([v]) => v === id)) setSetting('discordOrder', id); }
 });
}
const optionRow = (label, control) => '<div class="igrow"><span class="iglabel" aria-hidden="true">' + label + '</span>' + control + '</div>';
const serviceRow = (tile, cls, title, sub, control) => '<div class="igservice"><span class="igtile ' + cls + '">' + tile + '</span><span class="igname"><span class="igtitle">' + title + '</span><span class="igsub">' + esc(sub) + '</span></span>' + control + '</div>';

/* Last.fm: the Discord row's shape, run by its add-on (addons.js `lastfmView`). The line offers Last.fm's page again while
   it waits; Disconnect and the add-on's other steps are in the small menu beside the switch. */
function lastfmHtml() {
 const v = lastfmView();
 const id = esc(v.id);
 const tag = v.tag ? ' <span class="addonver">Not from Banana</span>' : '';
 const again = v.link ? ' <button type="button" class="iglink" data-act="addonOpenSignIn" data-addon="' + id + '">' + (v.link === 'again' ? 'Open it again' : 'Open link') + '</button>' : '';
 const more = v.menu.length ? '<button class="btn ghost addonmore" data-act="addonMore" data-addon="' + id + '" aria-haspopup="menu" aria-expanded="false" aria-label="More for Last.fm">' + icon('more', 2).replace('<svg', '<svg width="18" height="18"') + '</button>' : '';
 const control = v.confirm
  ? '<button class="btn ghost acctbtn" data-act="cancelUninstallAddon" data-addon="' + id + '">Keep</button><button class="btn ghost acctbtn" data-act="confirmUninstallAddon" data-addon="' + id + '">Remove</button>'
  : '<button class="switch" role="switch" data-act="lastfmSwitch" aria-checked="' + v.on + '" aria-label="Send what I play to Last.fm"' + (v.disabled || v.busy ? ' disabled' : '') + (v.busy ? ' aria-busy="true"' : '') + '></button>';
 const row = '<div class="igservice" data-addon-row="' + id + '" tabindex="-1"><span class="igtile lastfm">' + LASTFM_LOGO + '</span><span class="igname"><span class="igtitle">Last.fm' + tag + '</span><span class="igsub" role="status">' + esc(v.sub) + again + '</span></span>' + more + control + '</div>';
 return row + '<p class="ighelp igcredit"><a href="https://www.last.fm/" target="_blank" rel="noopener noreferrer">Powered by AudioScrobbler and Last.fm</a></p>';
}

/* ---------- The preview's song: what the host last sent, and the state shown ---------- */
let preview = null;
let receivedAt = 0;
let mode = 'playing';
let shownOn = null;
let timer = 0;

const text = (v, max = 256) => typeof v === 'string' ? v.slice(0, max) : '';
const time = v => Number.isFinite(v) && v >= 0 ? v : null;
function cleanActivity(a) {
 if (!a || typeof a !== 'object' || Array.isArray(a)) return null;
 const assets = a.assets && typeof a.assets === 'object' ? a.assets : {};
 const ts = a.timestamps && typeof a.timestamps === 'object' ? a.timestamps : {};
 const buttons = Array.isArray(a.buttons) ? a.buttons.slice(0, 2).map(b => text(b && b.label, 32)).filter(Boolean) : [];
 return {
  details: text(a.details), state: text(a.state), third: text(assets.large_text), large: text(assets.large_image, 512), small: text(assets.small_image, 512),
  start: time(ts.start), end: time(ts.end), buttons, member: [0, 1, 2].includes(a.status_display_type) ? a.status_display_type : 0
 };
}
export function cleanDiscordPreview(p) {
 if (!p || typeof p !== 'object' || Array.isArray(p)) return null;
 const playing = cleanActivity(p.playing);
 if (!playing || !time(p.now)) return null;
 return {playing, paused: cleanActivity(p.paused), advancing: p.advancing === true, now: p.now, art: text(p.art, 512) || null, artistArt: artPath(p.artistArt) || null, cover: text(p.cover, 512), logo: text(p.logo, 512), smallLogo: text(p.smallLogo, 512), sample: p.sample === true};
}
export function onDiscordPreview(p) {
 preview = cleanDiscordPreview(p);
 receivedAt = Date.now();
 if ($('#settings')?.open && settingsTab === 'integrations') refreshSettings();
}
// Opening the page starts the preview on Playing; it is never saved.
export function resetDiscordPreview() { mode = 'playing'; }
export function setDiscordPreviewMode(m) { if (m === 'playing' || m === 'paused') mode = m; }
export const discordPreviewState = () => ({preview, mode});

/* ---------- The card, drawn from one activity ---------- */
const clock = () => preview.now + (preview.advancing ? Math.max(0, Date.now() - receivedAt) : 0);
const mmss = ms => { const s = Math.max(0, Math.floor(ms / 1000)); return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0'); };
// The played part of the bar, out of 1000.
const share = t => String(Math.round(t.elapsed / t.total * 1000));
function timeParts(a) {
 if (a.start === null) return null;
 const elapsed = Math.max(0, clock() - a.start);
 if (a.end === null) return {elapsed};
 const total = Math.max(1, a.end - a.start);
 return {elapsed: Math.min(elapsed, total), total};
}
function cardHtml(a) {
 const lines = [a.details, a.state, a.third].filter(Boolean);
 const cover = a.large && a.large !== preview.logo ? artHtml({art: preview.art}, 'dccover', {tint: false}) : '<span class="dccover dclogo">' + MARK_SMALL + '</span>';
 const badge = a.small === preview.smallLogo
  ? '<span class="dcsmall dcwave">' + MARK_SMALL + '</span>'
  : a.small ? '<span class="dcsmall dcartist">' + ARTIST_PICTURE + (preview.artistArt ? '<img alt="" src="' + preview.artistArt + '">' : '') + '</span>' : '';
 const t = timeParts(a);
 const elapsedLine = t && t.total === undefined ? '<div class="dcline dcelapsed"><span class="dcnow">' + mmss(t.elapsed) + '</span> elapsed</div>' : '';
 // An SVG bar: the page's rules allow no style attribute in generated markup.
 const bar = t && t.total !== undefined ? '<div class="dcbar"><span class="dcnow">' + mmss(t.elapsed) + '</span><svg class="dctrack" viewBox="0 0 1000 4" preserveAspectRatio="none" aria-hidden="true"><rect class="bg" width="1000" height="4"/><rect class="fill" width="' + share(t) + '" height="4"/></svg><span>' + mmss(t.total) + '</span></div>' : '';
 const buttons = a.buttons.length ? '<div class="dcbuttons">' + a.buttons.map(b => '<span class="dcbutton">' + esc(b) + '</span>').join('') + '</div>' : '';
 return '<div class="dccard"><div class="dchead">LISTENING TO BANANA</div><div class="dcmain"><div class="dcart">' + cover + badge + '</div><div class="dclines">' +
  lines.map((l, i) => '<div class="dcline' + (i ? '' : ' first') + '">' + esc(l) + '</div>').join('') + elapsedLine + '</div></div>' + bar + buttons + '</div>';
}
function memberLine(a) {
 if (!a) return 'Online';
 const named = a.member === 1 ? a.state : a.member === 2 ? a.details : '';
 return 'Listening to ' + (named || 'Banana');
}
function previewHtml() {
 const paused = mode === 'paused', a = paused ? preview.paused : preview.playing;
 const card = a ? cardHtml(a) : '<div class="dchidden">Nothing shows while paused</div>';
 const member = '<div class="dcmember"><span class="dcavatar" aria-hidden="true"></span><span class="dcwho"><span class="dcname">you</span><span class="dcstatus">' + esc(memberLine(a)) + '</span></span></div>';
 const states = [['playing', 'Playing'], ['paused', 'Paused']];
 const switcher = '<div class="igmode"><div class="seg" role="radiogroup" aria-label="Preview state">' + states.map(([v, t]) => '<button role="radio" data-act="discordPreview" data-val="' + v + '" aria-checked="' + (mode === v) + '" tabindex="' + (mode === v ? 0 : -1) + '">' + t + '</button>').join('') + '</div></div>';
 // Before anything has played, the desktop sends the design's sample song under the current choices; the page says so.
 const sample = preview.sample ? '<span class="igsample">Sample song</span>' : '';
 return '<section class="igpreview" aria-label="Preview"><h3>Preview' + (sample ? ' ' + sample : '') + '</h3>' + card + member + switcher + '</section>';
}
// The time on the card moves on while the page is open, as Discord's does.
function tick() {
 const panel = $('#settings .igpreview');
 if (!panel || !$('#settings').open || settingsTab !== 'integrations' || !preview) { clearInterval(timer); timer = 0; return; }
 const a = mode === 'paused' ? preview.paused : preview.playing, t = a && timeParts(a);
 if (!t) return;
 for (const el of panel.querySelectorAll('.dcnow')) el.textContent = mmss(t.elapsed);
 const fill = panel.querySelector('.dctrack .fill');
 if (fill && t.total) fill.setAttribute('width', share(t));
}

/* ---------- The page ---------- */
export function integrationsHtml() {
 const on = !!valueOf('discord');
 const reveal = on && shownOn === false;
 shownOn = on;
 const lock = lockOf('discord');
 const discord = serviceRow(DISCORD_LOGO, 'discord', 'Discord status', lock && lock.note ? lock.note : 'Show the song you\'re playing on your profile', toggle('discord', 'Show what I am playing on Discord'));
 // Apple Music is offered only where Banana has it, or when it is the saved choice.
 const apple = appleOn() || valueOf('discordOpenIn') === 'apple' ? [['apple', 'Apple Music']] : [];
 const options = '<div class="igoptions"><section class="iggroup" aria-label="Card"><h3>Card</h3>' +
  optionRow('Album cover', toggle('discordCover', 'Show album cover')) +
  optionRow('Small image', segmented('discordSmallImage', 'Small image', [['logo', 'Logo'], ['artist', 'Artist'], ['none', 'None']])) +
  optionRow('Time', segmented('discordTime', 'Time', [['bar', 'Bar'], ['passed', 'Elapsed'], ['off', 'Off']])) +
  optionRow('Line order', menuButton('discordOrder', 'Line order', LINE_ORDERS)) +
  optionRow('Member list', segmented('discordName', 'Name in the member list', [['song', 'Song'], ['artist', 'Artist'], ['banana', 'Banana']])) +
  optionRow('When paused', segmented('discordPaused', 'When paused', [['show', 'Show'], ['hide', 'Hide']])) +
  optionRow('Live lyrics', toggle('discordLiveLyrics', 'Show lyrics on the card')) +
  '<p class="ighelp">Others can see these lines on your Discord profile. They can lag, because Discord limits how often the card changes.</p>' +
  '</section><section class="iggroup" aria-label="Buttons"><h3>Buttons</h3>' +
  optionRow('Open song', toggle('discordSongButton', 'Open Song button')) +
  (valueOf('discordSongButton') ? optionRow('Open song in', dropdown('discordOpenIn', 'Open Song in', [['match', 'Match'], ...apple, ['soundcloud', 'SoundCloud'], ['spotify', 'Spotify']])) : '') +
  optionRow('Listen on Banana', toggle('discordBananaButton', 'Listen on Banana button')) +
  '</section></div>';
 const body = on ? '<div class="igbody' + (reveal ? ' reveal' : '') + (preview ? '' : ' solo') + '">' + options + (preview ? previewHtml() : '') + '</div>' : '';
 if (on && preview && !timer) timer = setInterval(tick, 1000);
 return '<div class="integ">' + discord + body + lastfmHtml() + appleArtHtml() + '</div>';
}

/* Apple Music artist art: a host this build can't ask Apple with leaves the setting out, and then there is no row. The
   listener's answer to the question on the first Spotify or SoundCloud artist page shows here too. */
export const APPLE_ART = {
 title: 'Apple Music artist art',
 line: 'Asks Apple about the Spotify and SoundCloud artists you open.',
 question: 'Ask Apple Music for the videos and logos of the artists you open?',
 yes: 'Yes',
 no: 'No'
};
function appleArtHtml() {
 if (!H.settings || !('appleArtistLook' in H.settings)) return '';
 return serviceRow(APPLE_LOGO, 'applemusic', APPLE_ART.title, APPLE_ART.line, toggle('appleArtistLook', 'Show artist art from Apple Music'));
}
