import {lastfmSends, lastfmView} from '../addons.js';
import {appleOn} from '../apple.js';
import {hasOp} from '../host.js';
import {artPath} from '../logic/clean.js';
import {MAC_UNAVAILABLE_NOTE} from '../logic/settingsModel.js';
import {isMacPlatform} from '../shortcuts.js';
import {artHtml} from '../ui/art.js';
import {closeMenu, openMenu} from '../ui/menu.js';
import {$, esc} from '../ui/dom.js';
import {APPLE_FRUIT, MARK, MARK_SMALL} from '../ui/icons.js';
import {H} from '../state.js';
import {btnHtml, card, endHtml, ic, logo, markHtml, moreHtml, row, segHtml, switchHtml, tileHtml} from './settingsKit.js';
import {infoOf} from './settingsPages.js';
import {isLocked, refreshSettings, setSetting, settingsTab, valueOf} from './settings.js';

/* ---------- Settings: Integrations ----------
   The Discord row, then the card's options beside a preview of the card, then Last.fm. Every option is the host's. The preview draws the activities the desktop builds for Discord (`discordPreview`): it never
   decides what the card shows. */

const DISCORD_LOGO = '<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><path fill="#FFFFFF" d="M20.3 4.4A19.8 19.8 0 0 0 15.4 3l-.6 1.3a18.4 18.4 0 0 0-5.6 0L8.6 3a19.7 19.7 0 0 0-4.9 1.5C.6 9.1-.3 13.6.1 18.1A19.9 19.9 0 0 0 6.2 21l1.2-2a12.9 12.9 0 0 1-1.9-.9l.5-.4a14.2 14.2 0 0 0 12.1 0l.5.4c-.6.4-1.2.7-1.9.9l1.2 2a19.8 19.8 0 0 0 6-3c.5-5.2-.9-9.7-3.6-13.6zM8 15.3c-1.2 0-2.2-1.1-2.2-2.4S6.8 10.5 8 10.5s2.2 1.1 2.2 2.4-1 2.4-2.2 2.4zm8 0c-1.2 0-2.2-1.1-2.2-2.4s1-2.4 2.2-2.4 2.2 1.1 2.2 2.4-1 2.4-2.2 2.4z"/></svg>';
const APPLE_LOGO = '<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true" fill="#FFFFFF">' + APPLE_FRUIT + '</svg>';
// Banana's own drawing, not Last.fm's logo: their marks need their written approval, so the tile also leaves out their red.
const LASTFM_LOGO = '<svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><text x="12" y="16" text-anchor="middle" font-family="Inter, sans-serif" font-size="11" font-weight="700" fill="currentColor">fm</text></svg>';
// The page draws only Banana's own pictures: this figure stands in until the host holds the artist's, and if it cannot.
const ARTIST_PICTURE = '<svg viewBox="0 0 100 100" aria-hidden="true"><rect width="100" height="100" fill="#C9A98A"/><circle cx="50" cy="40" r="18" fill="#6B4A3A"/><path d="M18 100a32 32 0 0 1 64 0z" fill="#6B4A3A"/></svg>';

export const LINE_ORDERS = [['songArtistAlbum', 'Song, artist, album'], ['songAlbumArtist', 'Song, album, artist'], ['artistSongAlbum', 'Artist, song, album'], ['artistAlbumSong', 'Artist, album, song'], ['albumSongArtist', 'Album, song, artist'], ['albumArtistSong', 'Album, artist, song']];

/* ---------- Controls, with the old long names as their labels ---------- */
const toggle = (k, name, desc = false) => switchHtml(k, {on: valueOf(k), label: name, locked: isLocked(k), desc});
const segmented = (k, name, opts, cls = '') => segHtml(k, opts.map(([v, label, face]) => ({v, name: label, html: face})), {value: valueOf(k), label: name, locked: isLocked(k), cls});
const mark = '<span class="kbanana">' + MARK + '</span>';
const small = name => ic(name, 17);
// What each line of the card holds, as icons in the chosen order.
const ORDER_ICONS = {Song: 'music', Artist: 'artist', Album: 'album'};
const orderIcons = (id, size) => '<span class="kord">' + id.replace(/^\w/, x => x.toUpperCase()).match(/[A-Z][a-z]+/g).map(word => ic(ORDER_ICONS[word], size)).join('') + '</span>';
// Line order opens Banana's own menu (ui/menu.js) from a button that shows the current choice as icons and names it.
function orderButton() {
 const cur = String(valueOf('discordOrder')), pick = LINE_ORDERS.find(([v]) => v === cur) || LINE_ORDERS[0];
 return '<button type="button" class="kdd w124" data-act="lineOrderMenu" aria-haspopup="menu" aria-expanded="false" aria-label="' + esc('Line order: ' + pick[1]) + '" data-tip' + (isLocked('discordOrder') ? ' disabled data-locked="true"' : '') + '><span class="kddv">' + orderIcons(pick[0], 17) + '</span>' + ic('down', 16) + '</button>';
}
export function lineOrderMenu(btn) {
 if (!btn || btn.disabled || isLocked('discordOrder')) return;
 const cur = String(valueOf('discordOrder'));
 openMenu(btn, LINE_ORDERS.map(([id, label]) => ({id, label, icon: orderIcons(id, 16), checked: id === cur})), {
  align: 'right', kind: 'kit',
  onPick: id => { if (LINE_ORDERS.some(([v]) => v === id)) setSetting('discordOrder', id); }
 });
}
// A row with help text names it for the screen reader too (k is the switch it belongs to).
const optionRow = (label, control, info = '', k = '') => '<div class="igrow"><span class="iglabel" aria-hidden="true">' + label + '</span>' + (info ? markHtml({kind: 'info', text: info}) + (k ? '<span class="sr" id="dsc-' + esc(k) + '">' + esc(info) + '</span>' : '') : '') + endHtml(control) + '</div>';
const tile = (cls, face) => '<span class="ktile ' + cls + '">' + face + '</span>';

/* Last.fm: run by its add-on (addons.js `lastfmView`). What it sends is in the mark and who is connected stands after the
   name; anything else the add-on says takes the second line, over the credit Last.fm asks for. Disconnect and the add-on's
   other steps are in the small menu beside the switch. */
function lastfmHtml() {
 const v = lastfmView(), data = {addon: v.id}, id = esc(v.id);
 const said = v.connected && v.sub.startsWith('Connected');
 // The name stays while the second line tells a problem with the connected account.
 const account = v.connected && (v.account || said) ? '<span class="kacct"><span class="sr">' + esc(v.account ? 'Connected as ' : 'Connected') + '</span>' + esc(v.account) + '</span>' : '';
 const tag = v.tag ? '<span class="kacct">Not from Banana</span>' : '';
 // The sign-in page is a round `external` button beside the switch, and a step under way a turning one (SPEC 5).
 const link = v.link ? btnHtml('addonOpenSignIn', v.link === 'again' ? 'Open it again' : 'Open link', 'external', {data}) : '';
 const working = v.busy ? btnHtml(null, v.sub, 'refresh-cw', {state: 'working'}) : '';
 const status = said || v.sub === lastfmSends() ? '' : '<span class="igstatus" role="status">' + esc(v.sub) + '</span>';
 const credit = '<a class="iglink" href="https://www.last.fm/" target="_blank" rel="noopener noreferrer">Powered by AudioScrobbler and Last.fm</a>';
 const control = v.confirm
  ? btnHtml('cancelUninstallAddon', 'Keep', 'x', {data}) + btnHtml('confirmUninstallAddon', 'Remove', 'trash-2', {data})
  : '<button type="button" class="ksw" role="switch" data-act="lastfmSwitch" aria-checked="' + v.on + '" aria-label="Send what I play to Last.fm" aria-describedby="dsc-lastfm"' + (v.disabled || v.busy ? ' disabled' : '') + (v.busy ? ' aria-busy="true"' : '') + '><i></i></button>';
 // On a Mac there are no add-ons yet, so nothing here can send it.
 const why = isMacPlatform() && !hasOp('installAddon') ? [{kind: 'info', text: MAC_UNAVAILABLE_NOTE}] : [];
 return row({k: 'lastfm', leadHtml: tileHtml('Last.fm', LASTFM_LOGO, {on: v.connected, cls: 'lastfm'}), nameHtml: 'Last.fm' + account + tag, marks: [{kind: 'send', text: lastfmSends()}, ...why], lineHtml: status + credit, tile: true,
  attrs: ' data-addon-row="' + id + '" tabindex="-1"', control: (v.ask || '') + link + working + (v.menu.length ? moreHtml('addonMore', 'More for Last.fm', data) : '') + control});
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
 return {playing, paused: cleanActivity(p.paused), advancing: p.advancing === true, now: p.now, art: text(p.art, 512) || null, artistArt: artPath(p.artistArt) || null, cover: text(p.cover, 512), logo: text(p.logo, 512), smallLogo: text(p.smallLogo, 512)};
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
  : a.small ? '<span class="dcsmall dcartist' + (preview.artistArt ? ' haspic' : '') + '">' + ARTIST_PICTURE + (preview.artistArt ? '<img alt="" src="' + preview.artistArt + '">' : '') + '</span>' : '';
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
 const shown = a ? cardHtml(a) : '<div class="dchidden">Nothing shows while paused</div>';
 const member = '<div class="dcmember"><span class="dcavatar" aria-hidden="true"></span><span class="dcwho"><span class="dcname">you</span><span class="dcstatus">' + esc(memberLine(a)) + '</span></span></div>';
 const switcher = '<div class="igmode">' + segHtml('', [{v: 'playing', name: 'Playing', icon: 'play'}, {v: 'paused', name: 'Paused', icon: 'pause'}], {value: mode, label: 'Preview state', act: 'discordPreview'}) + '</div>';
 return '<section class="igpreview" aria-label="Preview">' + shown + member + switcher + '</section>';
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
const LYRICS_NOTE = 'Others can see these lines on your Discord profile. They can lag, because Discord limits how often the card changes.';
export function integrationsHtml() {
 const on = !!valueOf('discord');
 const reveal = on && shownOn === false;
 shownOn = on;
 const why = infoOf('discord');
 const discord = row({k: 'discord', leadHtml: tile('discord', DISCORD_LOGO), name: 'Discord status', tile: true, marks: [{kind: 'send', text: 'Shows the song you\'re playing on your profile.'}, ...why], control: toggle('discord', 'Show what I am playing on Discord', true)});
 // Apple Music is offered only where Banana has it, or when it is the saved choice.
 const apple = appleOn() || valueOf('discordOpenIn') === 'apple' ? [['apple', 'Apple Music', logo('appleMusic', 17)]] : [];
 const openIn = valueOf('discordSongButton') ? segmented('discordOpenIn', 'Open Song in', [['match', 'Match', small('equal')], ...apple, ['soundcloud', 'SoundCloud', logo('soundcloud', 17)], ['spotify', 'Spotify', logo('spotify', 17)]], 'sl') : '';
 const options = '<div class="igoptions">' +
  optionRow('Album cover', toggle('discordCover', 'Show album cover')) +
  optionRow('Small image', segmented('discordSmallImage', 'Small image', [['logo', 'Logo', mark], ['artist', 'Artist', small('artist')], ['none', 'None', small('noPick')]])) +
  optionRow('Time', segmented('discordTime', 'Time', [['bar', 'Bar', small('timebar')], ['passed', 'Elapsed', small('timer')], ['off', 'Off', small('noPick')]])) +
  optionRow('Line order', orderButton()) +
  optionRow('Member list', segmented('discordName', 'Name in the member list', [['song', 'Song', small('music')], ['artist', 'Artist', small('artist')], ['banana', 'Banana', mark]])) +
  optionRow('When paused', segmented('discordPaused', 'When paused', [['show', 'Show', small('eye')], ['hide', 'Hide', small('eye-off')]])) +
  optionRow('Live lyrics', toggle('discordLiveLyrics', 'Show lyrics on the card', true), LYRICS_NOTE, 'discordLiveLyrics') +
  optionRow('Open song', openIn + toggle('discordSongButton', 'Open Song button')) +
  optionRow('Listen on Banana', toggle('discordBananaButton', 'Listen on Banana button')) +
  '</div>';
 const body = on ? '<div class="igbody' + (reveal ? ' reveal' : '') + (preview ? '' : ' solo') + '">' + options + (preview ? previewHtml() : '') + '</div>' : '';
 if (on && preview && !timer) timer = setInterval(tick, 1000);
 return card('Discord', [discord, body]) + card('Other services', [lastfmHtml(), appleArtHtml()]);
}

/* Apple Music artist art: a host this build can't ask Apple with leaves the setting out, and then there is no row. A Mac
   has none until it has the artist pages. The listener's answer to the question on the first Spotify or SoundCloud artist
   page shows here too. */
export const APPLE_ART = {
 title: 'Apple Music artist art',
 line: 'Asks Apple about the Spotify and SoundCloud artists you open.',
 question: 'Ask Apple Music for the videos and logos of the artists you open?',
 yes: 'Yes',
 no: 'No'
};
function appleArtHtml() {
 if (!H.settings || !('appleArtistLook' in H.settings) || !hasOp('artistLook')) return '';
 return row({k: 'appleArtistLook', leadHtml: tile('applemusic', APPLE_LOGO), name: APPLE_ART.title, marks: [{kind: 'send', text: APPLE_ART.line}], control: toggle('appleArtistLook', 'Show artist art from Apple Music', true)});
}
