import {SET, Sim, live} from '../host.js';
import {keyOk, reasonShort, reasonText} from '../logic/availability.js';
import {clamp, fmt} from '../logic/util.js';
import {S, artistName, curSong, position, seekDrag, store} from '../state.js';
import {artKey} from '../ui/art.js';
import {$, esc} from '../ui/dom.js';
import {MARK, icon} from '../ui/icons.js';
import {appleCreditKey, artistLinkHtml} from '../ui/links.js';
import {logoLabel, scLogo, workLink} from '../soundcloud.js';
import {barCoverHtml, coverInSidebar} from './cover.js';

// The bar is built once; host snapshots arrive every tick, so updates touch only what changed.
// Replacing the buttons would drop clicks in flight, keyboard focus and slider drags.
export const barCache = {};
export function setOnce(key, value, apply) { if (barCache[key] !== value) { barCache[key] = value; apply(value); } }
export function buildBar() {
 $('#bar').innerHTML = '<div class="now" id="barNow"></div>' +
  '<div class="center"><div class="ctrls"><button class="ctl" id="shufBtn" data-act="shuffle" aria-label="Shuffle">' + icon('shuffle') + '</button><button class="ctl" id="prevBtn" data-act="prev" aria-label="Previous">' + icon('prev') + '</button><button class="ctl big" id="playBtn" data-act="toggle"></button><button class="ctl" id="nextBtn" data-act="next" aria-label="Next">' + icon('next') + '</button><button class="ctl" id="repBtn" data-act="repeat"></button></div>' +
  '<div class="prog"><span class="tm" id="tPos">0:00</span><input type="range" id="seek" min="0" max="1" step="1" value="0" aria-label="Seek"><span class="tm" id="tDur">0:00</span></div></div>' +
  '<div class="right"><button class="ctl" id="npBtn" data-act="toggleNP" aria-label="Now playing panel">' + icon('queue') + '</button><button class="ctl" data-act="mute" id="muteBtn" aria-label="Mute"></button><div class="vol"><input type="range" id="vol" min="0" max="100" step="1" aria-label="Volume"></div></div>';
}
export function renderBar() {
 if (!$('#playBtn')) buildBar();
 const s = curSong(), dur = s ? s.durationMs || 0 : 0;
 setOnce('now', s ? s.id + '|' + (s.sc ? [s.title, s.artistName, s.sc.sound, s.art].join('|') + '|' : '') + (s.apple ? [s.title, s.artistName, artKey(s.art), appleCreditKey(s)].join('|') + '|' : '') + (S.cur && S.cur.key) + '|' + (S.cur && S.cur.unavailable || '') + '|' + (S.cur && S.cur.unavailable ? S.canNext : '') + '|' + (S.playPending ? '1' : '') + '|' + (coverInSidebar() ? 'side' : 'bar') : '', () => { $('#barNow').outerHTML = nowHtml(s); });
 setOnce('shuffle', S.shuffle, v => $('#shufBtn').setAttribute('aria-pressed', v));
 setOnce('prev', !s, v => { $('#prevBtn').disabled = v; });
 setOnce('next', !(s && S.canNext), v => { $('#nextBtn').disabled = v; });
 setOnce('playing', S.playing || S.playPending, v => { const b = $('#playBtn'); b.innerHTML = icon(v ? 'pause' : 'play'); b.setAttribute('aria-label', v ? 'Pause' : 'Play'); });
 setOnce('repeat', S.repeat, v => { const b = $('#repBtn'); b.innerHTML = icon(v === 'one' ? 'repeat1' : 'repeat'); b.setAttribute('aria-pressed', v !== 'off'); b.setAttribute('aria-label', v === 'one' ? 'Repeat one song' : v === 'all' ? 'Repeat all' : 'Repeat'); });
 setOnce('dur', dur + '|' + !s, () => { const r = $('#seek'); r.max = Math.max(1, Math.round(dur / 1000)); r.disabled = !s; $('#tDur').textContent = fmt(dur); });
 setOnce('np', store.settings.showNowPlaying, v => { const b = $('#npBtn'); b.classList.toggle('on', v); b.setAttribute('aria-pressed', v); });
 renderVolume(); tickProgress();
}
/* The current entry can be unavailable too. Skip moves on with Next: the host skips only upcoming
   entries. Retry asks the host to try the same entry again. */
export function curFixButtons() {
 const dk = S.cur && keyOk(S.cur.key) ? ' data-key="' + esc(S.cur.key) + '"' : ' disabled';
 return '<button class="mini" data-act="skipCur"' + (S.canNext ? '' : ' disabled') + '>Skip</button><button class="mini" data-act="retryU"' + dk + '>Retry</button>';
}
/* The bar's reason cell is narrow: a short visible label keeps the whole line readable, with the full instruction as
   its tooltip and as screen-reader text instead of truncating the only explanation. */
function warnBar(r) {
 const full = reasonText(r), short = reasonShort(r);
 if (short === full) return '<span class="warn">' + esc(full) + '</span>';
 return '<span class="warn" title="' + esc(full) + '"><span aria-hidden="true">' + esc(short) + '</span><span class="sr">' + esc(full) + '</span></span>';
}
export function nowHtml(s) {
 if (!s) return '<div class="now" id="barNow"><span class="art nowblank"><span class="nowmark">' + MARK + '</span></span><div class="ar">Nothing playing</div></div>';
 const un = S.cur && S.cur.unavailable;
 // With the big cover in the sidebar the small cover leaves the bar and the text slides into its place.
 const side = coverInSidebar();
 const art = side ? '' : barCoverHtml(s);
 const reason = un ? warnBar(un) : '';
 // A SoundCloud item keeps its whole credit in the text column: title, the uploader (also beside an
 // error), then the linked logo on its own line. A sibling logo would take the title's width.
 const by = s.sc ? esc(artistName(s)) + (un ? ' · ' + reason : '') : un ? reason : artistLinkHtml(s);
 const starting = S.playPending ? '<span class="starting" role="status">Starting...</span>' : '';
 const sub = starting ? starting + (by ? ' · ' : '') + by : by;
 const text = '<div class="ellipsis' + (s.sc ? ' sctext' : '') + '"><div class="tl ellipsis">' + esc(s.title) + '</div><div class="ar ellipsis">' + sub + '</div>' + (s.sc ? scLogo(workLink(s), logoLabel(s), 'sclogo-bar') : '') + '</div>';
 if (!un) return '<div class="now' + (side ? ' no-cover' : '') + '" id="barNow">' + art + text + '</div>';
 // Unavailable: one inner row the bar restacks (title, reason, then Skip and Retry) when the
 // buttons would squeeze the title out. player.css sizes it by the width .now really gets.
 return '<div class="now un' + (side ? ' no-cover' : '') + '" id="barNow"><div class="nowin' + (side ? ' no-cover' : '') + '">' + art + text + '<span class="nowfix">' + curFixButtons() + '</span></div></div>';
}
export function renderVolume() {
 const v = $('#vol'); if (!v) return;
 const waiting = live && !SET.got, b = $('#muteBtn');
 v.disabled = b.disabled = waiting;
 const val = waiting || S.muted ? 0 : S.volume;
 setOnce('vol', val, () => { if (document.activeElement !== v || +v.value !== val) v.value = val; v.style.setProperty('--p', val + '%'); v.setAttribute('aria-valuetext', val + '%'); });
 setOnce('mute', waiting || S.muted || !S.volume, m => { b.innerHTML = icon(m ? 'mute' : 'volume'); });
 setOnce('muteLabel', S.muted, muted => b.setAttribute('aria-label', muted ? 'Unmute' : 'Mute'));
}
export function tickProgress() {
 const r = $('#seek'); if (!r) return;
 const s = curSong(), dur = s ? s.durationMs || 0 : 0;
 const pos = seekDrag ? +r.value * 1000 : position();
 if (!seekDrag) r.value = Math.round(pos / 1000);
 r.style.setProperty('--p', (dur ? clamp(pos / dur * 100, 0, 100) : 0) + '%');
 r.setAttribute('aria-valuetext', fmt(pos) + ' of ' + fmt(dur));
 $('#tPos').textContent = fmt(pos);
 if (!live && S.playing && dur && pos >= dur && !seekDrag) Sim.skip(true);
}
